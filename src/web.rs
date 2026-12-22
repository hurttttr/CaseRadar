use crate::{db, ledger, panel};
use anyhow::{Context, Result, ensure};
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{get, patch, post, put},
};
use rand_core::{OsRng, RngCore};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env,
    io::{Read, Write},
    net::TcpStream,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{Semaphore, mpsc, oneshot};

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}
fn token() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn path() -> String {
    env::var("DB_PATH").unwrap_or_else(|_| "monitor.sqlite3".into())
}
fn open() -> Result<Connection> {
    let db = Connection::open(path())?;
    db::init(&db)?;
    Ok(db)
}
fn needs_admin(db: &Connection) -> Result<bool> {
    Ok(db.query_row("SELECT NOT EXISTS(SELECT 1 FROM admin)", [], |r| r.get(0))?)
}
fn hash_password(pass: &str) -> Result<String> {
    ensure!(
        pass.chars().count() >= 12 && pass.len() <= 256,
        "密码至少 12 个字符，最多 256 字节"
    );
    Ok(Argon2::default()
        .hash_password(pass.as_bytes(), &SaltString::generate(&mut OsRng))
        .map_err(|_| anyhow::anyhow!("密码设置失败"))?
        .to_string())
}
fn create_admin(db: &mut Connection, hash: &str) -> Result<()> {
    let tx = db.transaction()?;
    ensure!(
        tx.execute("INSERT OR IGNORE INTO admin VALUES (1,?)", [hash])? == 1,
        "管理员已设置，请刷新后登录"
    );
    tx.execute(
        "INSERT OR REPLACE INTO service_state VALUES ('onboarding','source')",
        [],
    )?;
    tx.commit()?;
    Ok(())
}
fn setup() -> Result<()> {
    let mut db = open()?;
    ensure!(needs_admin(&db)?, "管理员已设置");
    let pass = rpassword::prompt_password("设置管理员密码（至少 12 个字符） ")?;
    let hash = hash_password(&pass)?;
    ensure!(
        pass == rpassword::prompt_password("再次输入密码 ")?,
        "密码不一致"
    );
    create_admin(&mut db, &hash)?;
    println!("管理员已设置");
    Ok(())
}
fn health() -> Result<()> {
    let mut stream = TcpStream::connect("127.0.0.1:8080")?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.write_all(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;
    let mut buf = [0; 12];
    stream.read_exact(&mut buf)?;
    ensure!(&buf == b"HTTP/1.1 200", "服务不可用");
    // Container-local diagnostics only. External provider outages must not fail liveness.
    if let Ok(db) = Connection::open_with_flags(path(), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        && db.busy_timeout(Duration::from_millis(100)).is_ok()
        && let Ok(summary) = db.query_row(
            "SELECT count(distinct item),count(distinct case when bid>0 then item end),
             count(distinct case when currency='JPY' and bid>0 then item end),
             (select count(*) from market_volume where at>=?1),
             (select count(*) from tracking t left join watch w on t.item=w.item where coalesce(w.enabled,1)=1),
             coalesce(group_concat(distinct currency),'none')
             FROM market_samples WHERE at>=?1 AND steam_at>=?1",
            [now()-900],
            |r| Ok(format!("Steam 15m: orderbook={} CNY={} from_JPY={} volumes={} enabled={} currencies={}",
                r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?,r.get::<_,i64>(4)?,r.get::<_,String>(5)?))
        ) {
            println!("{summary}");
        }
    Ok(())
}
fn backup(dest: &str) -> Result<()> {
    ensure!(std::path::Path::new(&path()).is_file(), "找不到数据库");
    std::fs::File::create_new(dest)?;
    let db = Connection::open(path())?;
    db.backup("main", dest, None)?;
    let check: String =
        Connection::open(dest)?.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    ensure!(check == "ok", "备份完整性检测失败");
    Ok(())
}
pub fn command(args: &[String]) -> Option<Result<()>> {
    Some(match args.first()?.as_str() {
        "admin" if args.get(1).map(String::as_str) == Some("setup") => setup(),
        "backup" if args.len() == 2 => backup(&args[1]),
        "healthcheck" => health(),
        "serve" => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(serve()),
        _ => return None,
    })
}

mod steam;
const SHORT_SESSION_SECONDS: i64 = 43200;
const REMEMBER_SESSION_SECONDS: i64 = 30 * 86400;

fn hash_token(raw: &str) -> String {
    format!("{:x}", Sha256::digest(raw.as_bytes()))
}
pub(crate) struct Store {
    source: crate::steamdt::Source,
    pub(crate) db: Connection,
}
type Job = Box<dyn FnOnce(&mut Store) + Send>;
#[derive(Default)]
struct Auth {
    sessions: Vec<(String, String, i64, steam::Account)>,
    attempts: Vec<i64>,
}
#[derive(Clone)]
pub(crate) struct App {
    lan: bool,
    steam: Arc<steam::Service>,
    poll: Arc<Semaphore>,
    tx: mpsc::Sender<Job>,
    auth: Arc<Mutex<Auth>>,
    login: Arc<Semaphore>,
}
pub(crate) type Error = (StatusCode, String);
pub(crate) type Reply = std::result::Result<Json<Value>, Error>;
fn busy() -> Error {
    (StatusCode::SERVICE_UNAVAILABLE, "服务繁忙，请重试".into())
}
impl App {
    pub(crate) async fn run(
        &self,
        f: impl FnOnce(&mut Store) -> Result<Value> + Send + 'static,
    ) -> Reply {
        self.execute(f).await.map(Json)
    }
    pub(crate) async fn execute<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Store) -> Result<T> + Send + 'static,
    ) -> std::result::Result<T, Error> {
        let (tx, rx) = oneshot::channel();
        self.tx
            .try_send(Box::new(move |s| {
                let _ = tx.send(f(s));
            }))
            .map_err(|_| busy())?;
        rx.await.map_err(|_| busy())?.map_err(|e| {
            if e.is::<rusqlite::Error>() {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "数据库操作失败，请检查记录".into(),
                );
            }
            let msg = e.to_string();
            (
                if msg.contains("冲突") {
                    StatusCode::CONFLICT
                } else {
                    StatusCode::BAD_REQUEST
                },
                msg,
            )
        })
    }
}
fn cookie_name(lan: bool) -> &'static str {
    if lan { "radar-lan" } else { "__Host-radar" }
}
fn session_cookie(lan: bool, id: &str, max_age: i64) -> String {
    let secure = if lan { "" } else { "; Secure" };
    let age = if id.is_empty() { 0 } else { max_age.max(0) };
    format!(
        "{}={id}; Path=/; HttpOnly{secure}; SameSite=Strict; Max-Age={age}",
        cookie_name(lan)
    )
}
fn cookie(headers: &HeaderMap, lan: bool) -> &str {
    headers
        .get(header::COOKIE)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("")
        .split(';')
        .find_map(|p| {
            p.trim()
                .split_once('=')
                .filter(|(k, _)| *k == cookie_name(lan))
                .map(|(_, v)| v)
        })
        .unwrap_or("")
}
async fn local_only(
    State(app): State<App>,
    axum::extract::ConnectInfo(addr): axum::extract::ConnectInfo<std::net::SocketAddr>,
    req: Request,
    next: Next,
) -> Response {
    if app.lan {
        let ip = addr.ip().to_canonical();
        let local = ip.is_loopback()
            || match ip {
                std::net::IpAddr::V4(v) => v.is_private() || v.is_link_local(),
                std::net::IpAddr::V6(v) => v.is_unique_local() || v.is_unicast_link_local(),
            };
        if !local {
            return StatusCode::FORBIDDEN.into_response();
        }
    }
    next.run(req).await
}
async fn guard(State(app): State<App>, req: Request, next: Next) -> Response {
    {
        let key = hash_token(cookie(req.headers(), app.lan));
        let a = app.auth.lock().unwrap();
        let Some((_, csrf, _, _)) = a
            .sessions
            .iter()
            .find(|(id, _, until, _)| *id == key && *until > now())
        else {
            return StatusCode::UNAUTHORIZED.into_response();
        };
        if req.method() != "GET"
            && req
                .headers()
                .get("x-csrf-token")
                .and_then(|v| v.to_str().ok())
                != Some(csrf.as_str())
        {
            return StatusCode::FORBIDDEN.into_response();
        }
    }
    next.run(req).await
}
async fn login(
    State(app): State<App>,
    Json(v): Json<Value>,
) -> std::result::Result<Response, Error> {
    let pass = v["password"].as_str().unwrap_or("").to_owned();
    let denied = || {
        (
            StatusCode::UNAUTHORIZED,
            "密码错误或尚未设置管理员".to_string(),
        )
    };
    if pass.len() > 256 {
        return Err(denied());
    }
    let permit = app.login.clone().try_acquire_owned().map_err(|_| busy())?;
    {
        let mut a = app.auth.lock().unwrap();
        a.attempts.retain(|t| *t > now() - 300);
        if a.attempts.len() >= 6 {
            return Err((StatusCode::TOO_MANY_REQUESTS, "尝试过多，请稍后再试".into()));
        }
        a.attempts.push(now());
    }
    let hash = app
        .run(|s| {
            Ok(json!(
                s.db.query_row("SELECT hash FROM admin", [], |r| r.get::<_, String>(0))
                    .optional()?
            ))
        })
        .await?
        .0;
    let ok = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        PasswordHash::new(hash.as_str().unwrap_or("")).is_ok_and(|h| {
            Argon2::default()
                .verify_password(pass.as_bytes(), &h)
                .is_ok()
        })
    })
    .await
    .map_err(|_| busy())?;
    if !ok {
        return Err(denied());
    }
    let remember = v["remember"].as_bool().unwrap_or(false);
    start_session(&app, remember).await
}
async fn start_session(app: &App, remember: bool) -> std::result::Result<Response, Error> {
    let id = token();
    let id_hash = hash_token(&id);
    let csrf = token();
    let created = now();
    let ttl = if remember {
        REMEMBER_SESSION_SECONDS
    } else {
        SHORT_SESSION_SECONDS
    };
    let expires = created + ttl;
    let db_hash = id_hash.clone();
    let db_csrf = csrf.clone();
    app.execute(move |s| {
        s.db.execute("DELETE FROM sessions WHERE expires<=?", [created])?;
        s.db.execute(
            "INSERT INTO sessions(id_hash,csrf,expires,created,steam_id) VALUES(?,?,?,?,NULL)",
            rusqlite::params![db_hash, db_csrf, expires, created],
        )?;
        s.db.execute(
            "DELETE FROM sessions WHERE id_hash NOT IN (SELECT id_hash FROM sessions ORDER BY created DESC LIMIT 16)",
            [],
        )?;
        Ok(())
    })
    .await?;
    {
        let mut a = app.auth.lock().unwrap();
        a.attempts.clear();
        a.sessions.retain(|(_, _, t, _)| *t > created);
        while a.sessions.len() >= 16 {
            a.sessions.remove(0);
        }
        a.sessions
            .push((id_hash, csrf, expires, Default::default()));
    }
    Ok((
        [(header::SET_COOKIE, session_cookie(app.lan, &id, ttl))],
        Json(json!(true)),
    )
        .into_response())
}
async fn initialize(
    State(app): State<App>,
    headers: HeaderMap,
    Json(v): Json<Value>,
) -> std::result::Result<Response, Error> {
    // Require a same-origin script request even before a session exists.
    if headers.get("x-radar-setup").is_none_or(|h| h != "1") {
        return Err((StatusCode::FORBIDDEN, "请从首次设置页面提交".into()));
    }
    let permit = app.login.clone().try_acquire_owned().map_err(|_| busy())?;
    if !app.execute(|s| needs_admin(&s.db)).await? {
        return Err((StatusCode::CONFLICT, "管理员已设置，请刷新后登录".into()));
    }
    let pass = v["password"].as_str().unwrap_or("").to_owned();
    let hash = tokio::task::spawn_blocking(move || hash_password(&pass))
        .await
        .map_err(|_| busy())?
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    app.execute(move |s| {
        let _permit = permit;
        create_admin(&mut s.db, &hash)
    })
    .await?;
    let remember = v["remember"].as_bool().unwrap_or(true);
    start_session(&app, remember).await
}
async fn dashboard(State(app): State<App>, headers: HeaderMap) -> Reply {
    let key = hash_token(cookie(&headers, app.lan));
    let (csrf, steam_id) = app
        .auth
        .lock()
        .unwrap()
        .sessions
        .iter()
        .find(|(id, _, _, _)| *id == key)
        .map(|(_, c, _, a)| (c.clone(), a.id.clone()))
        .ok_or_else(busy)?;
    let steam = app.steam.clone();
    app.run(move |s| {
        let mut value = steam.dashboard(s)?;
        value["revision"] = json!(s.db.total_changes());
        value["steamId"] = json!(steam_id);
        value["csrf"] = json!(csrf);
        value["onboarding"] = json!(crate::preferences::onboarding(&s.db)?);

        Ok(value)
    })
    .await
}
#[derive(serde::Deserialize)]
struct Range {
    days: Option<i64>,
    daily: Option<bool>,
}
async fn history(State(a): State<App>, Path(id): Path<i64>, Query(q): Query<Range>) -> Reply {
    a.run(move |s| {
        if q.daily.unwrap_or(false) {
            crate::live::daily(&s.db, id, q.days.unwrap_or(30), now())
        } else {
            panel::history(&s.db, id, q.days.unwrap_or(30), now())
        }
    })
    .await
}
async fn settings(State(a): State<App>, Json(v): Json<Value>) -> Reply {
    a.run(move |s| panel::settings(&s.db, &v, now())).await
}
async fn buy(State(a): State<App>, Json(v): Json<Value>) -> Reply {
    a.run(move |s| ledger::record(&mut s.db, "buy", 0, &v, now()))
        .await
}
async fn sell(State(a): State<App>, Path(id): Path<i64>, Json(v): Json<Value>) -> Reply {
    a.run(move |s| ledger::record(&mut s.db, "sell", id, &v, now()))
        .await
}
async fn update(State(a): State<App>, Path(id): Path<i64>, Json(v): Json<Value>) -> Reply {
    a.run(move |s| ledger::record(&mut s.db, "update", id, &v, now()))
        .await
}

async fn save_preferences(State(app): State<App>, Json(v): Json<Value>) -> Reply {
    let permit = app.poll.clone().try_acquire_owned().map_err(|_| busy())?;
    app.run(move |s| {
        let _permit = permit;
        s.source = crate::preferences::save(&mut s.db, &s.source, v, now())?;
        Ok(json!(true))
    })
    .await
}
async fn serve() -> Result<()> {
    let db = open()?;
    let source = crate::preferences::source(&db)?;
    let steam_network = crate::steam_accel::AccelConfig::load(&db)?;
    let t = now();
    db.execute("DELETE FROM sessions WHERE expires<=?", [t])?;
    let loaded_sessions = {
        let mut stmt = db.prepare(
            "SELECT id_hash,csrf,expires,steam_id FROM sessions WHERE expires>? ORDER BY created DESC LIMIT 16",
        )?;
        stmt.query_map([t], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                steam::Account::from_id(r.get::<_, Option<String>>(3)?),
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
    };
    db.execute("DELETE FROM live_items", [])?;
    crate::monitor::setup(&db)?;
    let _ = crate::strategy::setup_candidates(&db, t)?;
    if source.configured() {
        crate::review::initialize(&db, t, source.interval)?;
    }
    crate::notify::sync(&db, &crate::preferences::channels(&db)?, true)?;
    let (tx, mut rx) = mpsc::channel::<Job>(32);
    let worker = std::thread::spawn(move || {
        let mut store = Store { db, source };
        while let Some(job) = rx.blocking_recv() {
            job(&mut store)
        }
    });
    let app = App {
        lan: env::var("LAN_HTTP").as_deref() == Ok("1"),
        steam: Arc::new(steam::Service::new(steam_network)?),
        poll: Arc::new(Semaphore::new(1)),
        tx,
        auth: Arc::new(Mutex::new(Auth {
            sessions: loaded_sessions,
            attempts: Vec::new(),
        })),
        login: Arc::new(Semaphore::new(1)),
    };
    let volumes = tokio::spawn(steam::volumes(app.clone()));
    let market = tokio::spawn(steam::watch(app.clone()));
    let hk_task = tokio::spawn(steam::hangknife_sync(app.clone()));
    let scheduler = {
        let state = app.clone();
        tokio::spawn(async move {
            let mut timer = tokio::time::interval(Duration::from_secs(10));
            timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                timer.tick().await;
                if collect(state.clone(), false).await.is_err() {
                    eprintln!("采集调度异常，稍后重试")
                }
            }
        })
    };
    let transport = crate::channels::Transport::new()?;
    let delivery_task = tokio::spawn(deliveries(app.clone(), transport));
    let maintain_task = tokio::spawn(maintenance(app.clone()));
    let api = Router::new()
        .route("/steam/login", post(steam::login))
        .route("/steam/verify", post(steam::verify))
        .route("/steam/unlink", post(steam::unlink))
        .route("/steam/inventory", post(steam::inventory))
        .route(
            "/steam/network",
            get(steam::get_network).put(steam::save_network),
        )
        .route("/steam/test", post(steam::test_network))
        .route("/analytics", get(analytics))
        .route("/lots/{id}/cost", patch(correction))
        .route("/notifications/qq-official/status", get(notify_status))
        .route(
            "/notifications/qq-official/captured",
            get(crate::qq_webhook::get_captured),
        )
        .route(
            "/notifications/qq-official/bind",
            post(crate::qq_webhook::bind),
        )
        .route(
            "/notifications/qq-official/clear",
            post(crate::qq_webhook::clear),
        )
        .route("/notifications/log", get(notify_status))
        .route("/notifications/qq-official/{action}", post(notify_action))
        .route(
            "/notifications/{action}",
            post(notify_action).put(notify_action),
        )
        .route(
            "/validation",
            get(|State(app): State<App>| async move {
                app.run(|s| crate::validation::report(&s.db, now())).await
            })
            .post(|State(app): State<App>, Json(v): Json<Value>| async move {
                app.run(move |s| crate::validation::record(&s.db, &v, now()))
                    .await
            }),
        )
        .route("/sources", get(sources))
        .route("/sources/poll", post(manual_poll))
        .route("/sources/hangknife/sync", post(steam::refresh_hangknife))
        .route("/items/{id}/check", post(steam::check_item))
        .route("/review", get(review_report))
        .route("/coverage", get(coverage))
        .route("/signals/{id}/review", post(signal_review))
        .route(
            "/revision",
            get(|State(app): State<App>| async move {
                app.run(|s| Ok(json!(s.db.total_changes()))).await
            }),
        )
        .route("/dashboard", get(dashboard))
        .route("/opportunities", get(opportunities))
        .route("/items/{id}/history", get(history))
        .route("/lots", post(buy))
        .route("/lots/{id}/sales", post(sell))
        .route("/sales/{id}", patch(update))
        .route("/watchlist", put(settings))
        .route("/watchlist/bulk", post(|State(app): State<App>, Json(v): Json<Value>| async move {
            app.run(move |s| crate::strategy::bulk_enroll(&mut s.db, &v, now())).await
        }))
        .route(
            "/strategy",
            get(|State(app): State<App>| async move {
                app.run(|s| Ok(json!(crate::strategy::load(&s.db)?))).await
            })
            .put(|State(app): State<App>, Json(v): Json<Value>| async move {
                app.run(move |s| Ok(json!(crate::strategy::save(&s.db, &v)?))).await
            }),
        )
        .route(
            "/strategy/candidates",
            get(|State(app): State<App>| async move {
                app.run(|s| Ok(json!(crate::strategy::candidates_status(&s.db)?))).await
            }),
        )
        .route(
            "/alerts/read",
            post(|State(app): State<App>, Json(v): Json<Value>| async move {
                app.run(move |s| crate::strategy::mark_alerts_read(&s.db, &v, now())).await
            }),
        )
        .route("/settings", put(settings))
        .route(
            "/onboarding/finish",
            post(|State(app): State<App>| async move {
                app.run(|s| {
                    s.db.execute(
                        "DELETE FROM service_state WHERE key='onboarding' AND value='channels'",
                        [],
                    )?;
                    Ok(json!(true))
                })
                .await
            }),
        )
        .route(
            "/preferences",
            get(|State(app): State<App>| async move {
                app.run(|s| crate::preferences::summary(&s.db, &s.source))
                    .await
            })
            .put(save_preferences),
        )
        .route(
            "/preferences/channel",
            put(|State(app): State<App>, Json(v): Json<Value>| async move {
                app.run(move |s| crate::preferences::channel(&mut s.db, v))
                    .await
            }),
        )
        .route("/preferences/channel/test", post(test_channel))
        .route(
            "/logout",
            post(|State(app): State<App>, h: HeaderMap| async move {
                let key = hash_token(cookie(&h, app.lan));
                app.auth
                    .lock()
                    .unwrap()
                    .sessions
                    .retain(|(id, _, _, _)| *id != key);
                let _ = app
                    .execute(move |s| {
                        s.db.execute("DELETE FROM sessions WHERE id_hash=?", [key])?;
                        Ok(())
                    })
                    .await;
                (
                    [(header::SET_COOKIE, session_cookie(app.lan, "", 0))],
                    Json(json!(true)),
                )
            }),
        )
        .route_layer(middleware::from_fn_with_state(app.clone(), guard));
    let router = Router::new()
        .nest("/api", api)
        .route("/api/login", post(login))
        .route("/api/setup", post(initialize))
        .route(
            "/api/webhooks/qq/{id}",
            get(crate::qq_webhook::health).post(crate::qq_webhook::receive),
        )
        .route(
            "/api/access",
            get(|State(app): State<App>| async move {
                let lan = app.lan;
                app.run(move |s| Ok(json!({"lan":lan,"setup":needs_admin(&s.db)?})))
                    .await
            }),
        )
        .route(
            "/healthz",
            get(|State(a): State<App>| async move {
                a.run(|s| {
                    s.db.query_row("SELECT count(*) FROM admin", [], |_| Ok(()))?;
                    Ok(json!(true))
                })
                .await
            }),
        )
        .merge(
            Router::new()
                .route(
                    "/",
                    get(|| async { Html(include_str!("../static/index.html")) }),
                )
                .route(
                    "/app.js",
                    get(|| async {
                        (
                            [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                            concat!(
                                include_str!("../static/charts.js"),
                                "\n",
                                include_str!("../static/validation.js"),
                                "\n",
                                include_str!("../static/app.js")
                            ),
                        )
                    }),
                )
                .route(
                    "/app.css",
                    get(|| async {
                        (
                            [(header::CONTENT_TYPE, "text/css")],
                            include_str!("../static/app.css"),
                        )
                    }),
                )
                .layer(tower_http::compression::CompressionLayer::new().gzip(true)),
        )
        .layer(DefaultBodyLimit::max(65536))
        .layer(middleware::map_response(|mut r: Response| async move {
            r.headers_mut()
                .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
            r.headers_mut().insert(
                header::CONTENT_SECURITY_POLICY,
                "default-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'"
                    .parse()
                    .unwrap(),
            );
            r
        }))
        .layer(middleware::from_fn_with_state(app.clone(), local_only))
        .with_state(app);
    let addr = env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".into());
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        #[cfg(unix)]
        {
            let mut term =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap();
            tokio::select! {_=term.recv()=>{},_=tokio::signal::ctrl_c()=>{}}
        }
        #[cfg(not(unix))]
        let _ = tokio::signal::ctrl_c().await;
    })
    .await?;
    volumes.abort();
    let _ = volumes.await;
    market.abort();
    let _ = market.await;
    hk_task.abort();
    let _ = hk_task.await;
    scheduler.abort();
    let _ = scheduler.await;
    delivery_task.abort();
    maintain_task.abort();
    let _ = delivery_task.await;
    let _ = maintain_task.await;
    let _ = worker.join();
    Ok(())
}

#[derive(serde::Deserialize)]
struct Filters {
    category: Option<String>,
    platform: Option<String>,
    max_ratio: Option<String>,
    page: Option<usize>,
}
async fn opportunities(State(app): State<App>, Query(f): Query<Filters>) -> Reply {
    let steam = app.steam.clone();
    app.run(move |s| {
        let mut snapshot = steam.dashboard(s)?;
        let limit = if let Some(raw) = f.max_ratio {
            let (whole, fraction) = raw.split_once('.').unwrap_or((&raw, ""));
            ensure!(
                matches!(whole, "0" | "1")
                    && fraction.len() <= 4
                    && fraction.bytes().all(|b| b.is_ascii_digit()),
                "比例格式无效"
            );
            let bp = format!("{whole}{fraction:0<4}").parse::<i128>()?;
            ensure!(bp <= 10000, "比例应为 0 到 1");
            Some(bp)
        } else {
            None
        };
        let mut rows = vec![];
        for mut i in snapshot["items"].as_array_mut().unwrap().drain(..) {
            if i["enabled"] != true || f.category.as_ref().is_some_and(|c| i["category"] != *c) {
                continue;
            }
            let choices = i["choices"].as_array_mut().unwrap();
            choices.retain(|c| f.platform.as_ref().is_none_or(|p| c["platform"] == *p));
            if let Some(c) = choices.first() {
                let cost = i128::from(ledger::num(c, "cost")?);
                let net = i128::from(ledger::num(c, "net")?);
                if limit.is_some_and(|bp| cost * 10000 > net * bp) {
                    continue;
                }
                rows.push((cost, net, i))
            } else if limit.is_none() {
                if i["reason"].is_null() {
                    i["reason"] = json!("所选平台无有效报价")
                }
                rows.push((1, 0, i))
            }
        }
        rows.sort_by(|a, b| (a.0 * b.1).cmp(&(b.0 * a.1)));
        let total = rows.len();
        let items: Vec<_> = rows
            .into_iter()
            .skip(f.page.unwrap_or(1).saturating_sub(1).saturating_mul(50))
            .take(50)
            .map(|r| r.2)
            .collect();
        Ok(json!({"items":items,"total":total}))
    })
    .await
}

async fn collect(app: App, manual: bool) -> Reply {
    let _permit = app.poll.clone().try_acquire_owned().map_err(|_| busy())?;
    let (reservation, src) = app
        .execute(move |s| {
            let r = if !manual && (!s.source.configured() || !s.source.automatic) {
                Value::Null
            } else {
                crate::monitor::reserve(&mut s.db, now(), manual, &s.source)?
            };
            Ok((r, s.source.clone()))
        })
        .await?;
    if reservation.is_null() {
        return Ok(Json(Value::Null));
    }
    let id = reservation["id"].as_i64().ok_or_else(busy)?;
    let names: Vec<String> =
        serde_json::from_value(reservation["names"].clone()).map_err(|_| busy())?;
    let start = std::time::Instant::now();
    let result = src.fetch(&names).await;
    let elapsed = start.elapsed().as_millis() as i64;
    let steam = app.steam.clone();
    // Once a request has been made, wait for queue capacity to persist its outcome.
    let (tx, rx) = oneshot::channel();
    app.tx
        .send(Box::new(move |s| {
            let outcome = crate::monitor::finish(&mut s.db, id, result, now(), elapsed, &src);
            if outcome.as_ref().is_ok_and(|v| v["result"] == "采集成功")
                && steam.record(s, None).is_err()
            {
                eprintln!("行情历史写入失败")
            }
            let _ = tx.send(outcome);
        }))
        .await
        .map_err(|_| busy())?;
    rx.await.map_err(|_| busy())?.map(Json).map_err(|_| busy())
}
async fn manual_poll(State(app): State<App>) -> Reply {
    tokio::spawn(collect(app, true)).await.map_err(|_| busy())?
}
async fn sources(State(app): State<App>) -> Reply {
    app.run(move |s| crate::monitor::status(&s.db, &s.source, now()))
        .await
}

#[derive(serde::Deserialize)]
struct ReviewPeriod {
    period: Option<String>,
}
async fn review_report(State(app): State<App>, Query(q): Query<ReviewPeriod>) -> Reply {
    app.run(move |s| {
        let period = q.period.as_deref().unwrap_or("first");
        let t = now();
        let mut value = crate::review::report(&s.db, period, t)?;
        value["coverage"] = crate::review::coverage(&s.db, period, t)?;
        Ok(value)
    })
    .await
}
async fn coverage(State(app): State<App>, Query(q): Query<ReviewPeriod>) -> Reply {
    app.run(move |s| crate::review::coverage(&s.db, q.period.as_deref().unwrap_or("first"), now()))
        .await
}
async fn signal_review(State(app): State<App>, Path(id): Path<i64>, Json(v): Json<Value>) -> Reply {
    app.run(move |s| crate::review::check(&s.db, id, &v, now()))
        .await
}

async fn analytics(State(app): State<App>, Query(q): Query<crate::analytics::Query>) -> Reply {
    app.run(move |s| crate::analytics::report(&s.db, q, now()))
        .await
}
async fn correction(State(app): State<App>, Path(id): Path<i64>, Json(v): Json<Value>) -> Reply {
    app.run(move |s| crate::analytics::correct(&mut s.db, id, &v, now()))
        .await
}
async fn test_channel(State(app): State<App>, Json(v): Json<Value>) -> Reply {
    let channel = if v["data"].is_object() {
        crate::channels::Channel::from_web(&v)
            .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?
    } else {
        let id = v["id"].as_str().unwrap_or("").trim().to_owned();
        if id.is_empty() {
            return Err((StatusCode::BAD_REQUEST, "缺少渠道编号".into()));
        }
        app.execute(move |s| {
            let cfg = crate::preferences::channels(&s.db)?;
            cfg.get(&id).cloned().context("未找到指定通知渠道")
        })
        .await?
    };
    let transport = crate::channels::Transport::new()
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "无法初始化 HTTP 客户端".into()))?;
    Ok(Json(transport.test_channel(&channel).await))
}
async fn notify_status(State(app): State<App>) -> Reply {
    app.run(|s| {
        let cfg = crate::preferences::channels(&s.db)?;
        crate::notify::sync(&s.db, &cfg, false)?;
        crate::notify::status(&s.db, &cfg)
    })
    .await
}
async fn notify_action(
    State(app): State<App>,
    Path(action): Path<String>,
    Json(v): Json<Value>,
) -> Reply {
    app.run(move |s| {
        let cfg = crate::preferences::channels(&s.db)?;
        crate::notify::sync(&s.db, &cfg, false)?;
        crate::notify::action(&mut s.db, &action, &v, now())
    })
    .await
}
async fn deliveries(app: App, transport: crate::channels::Transport) {
    let mut last = 0;
    loop {
        let scan = now() - last >= 30;
        let claimed = app
            .execute(move |s| {
                let registry = crate::preferences::channels(&s.db)?;
                let tx = s.db.transaction()?;
                crate::notify::sync(&tx, &registry, false)?;
                if scan {
                    crate::notify::generate(&tx, now())?;
                }
                tx.commit()?;
                Ok((crate::notify::claim(&mut s.db, now())?, registry))
            })
            .await;
        if let Ok((task, cfg)) = claimed {
            if scan {
                last = now()
            }
            if let Some(channel) = task["id"].as_str().and_then(|id| cfg.get(id))
                && task["fp"] == channel.fingerprint
            {
                let outcome = transport.send(channel, &task["payload"]).await;
                let (tx, rx) = oneshot::channel();
                if app
                    .tx
                    .send(Box::new(move |s| {
                        let _ = tx.send(crate::notify::complete(&mut s.db, &task, outcome, now()));
                    }))
                    .await
                    .is_err()
                {
                    return;
                }
                if !matches!(rx.await, Ok(Ok(()))) {
                    eprintln!("通知结果写入失败")
                }
                continue;
            }
        } else {
            eprintln!("通知队列暂时不可用")
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}
fn enough_space(available: u64, size: u64) -> bool {
    available > size.saturating_mul(2).saturating_add(4194304)
}
fn daily_backup(day: i64) -> Result<()> {
    let db = std::path::PathBuf::from(path());
    let folder = db.parent().context("数据库目录不可用")?.join("snapshots");
    std::fs::create_dir_all(&folder)?;
    let dest = folder.join(format!("case-{day}.sqlite3"));
    if !dest.exists() {
        let needed = std::fs::metadata(&db)?.len()
            + std::fs::metadata(format!("{}-wal", path())).map_or(0, |m| m.len());
        ensure!(
            enough_space(fs2::available_space(&folder)?, needed),
            "备份空间不足"
        );
        let tmp = folder.join(format!("{}.part", token()));
        if let Err(err) = backup(tmp.to_str().context("路径无效")?) {
            let _ = std::fs::remove_file(&tmp);
            return Err(err);
        }
        std::fs::rename(tmp, dest)?;
    } else {
        let check: String =
            Connection::open_with_flags(dest, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?
                .query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        ensure!(check == "ok", "快照损坏");
    }
    let mut files = std::fs::read_dir(&folder)?
        .filter_map(|entry| {
            let f = entry.ok()?;
            let name = f.file_name();
            let n = name
                .to_str()?
                .strip_prefix("case-")?
                .strip_suffix(".sqlite3")?
                .parse::<i64>()
                .ok()?;
            if !f.file_type().ok()?.is_file() || n > day || (n + 28800) % 86400 != 0 {
                return None;
            }
            Some((n, f.path()))
        })
        .collect::<Vec<_>>();
    files.sort_by_key(|(n, _)| *n);
    for (_, file) in files.iter().rev().skip(7) {
        std::fs::remove_file(file)?;
    }
    Ok(())
}

async fn maintenance(app: App) {
    loop {
        let t = now();
        let day = crate::analytics::boundary(t);
        let due = app
            .run(move |s| Ok(json!(crate::analytics::due(&s.db, t)?)))
            .await;
        if matches!(due, Ok(Json(Value::Bool(true)))) {
            let result = tokio::task::spawn_blocking(move || daily_backup(day)).await;
            let low_space = matches!(&result,Ok(Err(e)) if e.to_string()=="备份空间不足");
            let ok = matches!(result, Ok(Ok(())));
            let _ = app
                .run(move |s| {
                    if low_space || ok {
                        s.db.execute(
                            "INSERT OR REPLACE INTO service_state VALUES ('low_space',?)",
                            [if low_space { "yes" } else { "no" }],
                        )?;
                    }
                    if !ok {
                        crate::notify::event(
                            &s.db,
                            &format!("backup:{day}"),
                            "fault",
                            now(),
                            "备份失败",
                            "请检查存储空间和权限，原始数据清理已暂停。",
                            None,
                        )?;
                    } else if s.db.query_row(
                        "SELECT EXISTS(SELECT 1 FROM notify_events WHERE id=?)",
                        [format!("backup:{day}")],
                        |r| r.get::<_, bool>(0),
                    )? {
                        crate::notify::event(
                            &s.db,
                            &format!("backup-ok:{day}"),
                            "fault",
                            now(),
                            "备份恢复",
                            "已完成完整性校验。",
                            None,
                        )?;
                    }
                    Ok(json!(ok))
                })
                .await;
            if ok {
                loop {
                    let step = app
                        .run(move |s| Ok(json!(crate::analytics::archive(&mut s.db, t)?)))
                        .await;
                    match step {
                        Ok(Json(Value::Bool(true))) => {
                            tokio::time::sleep(Duration::from_millis(150)).await
                        }
                        Ok(_) => break,
                        Err(_) => {
                            eprintln!("归档未完成，保留原始数据");
                            break;
                        }
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(60)).await;
    }
}

#[test]
fn reserve_storage_before_backup() {
    assert!(!enough_space(4000000, 100));
    assert!(!enough_space(10000000, 3000000));
    assert!(enough_space(11000000, 3000000));
}

#[test]
fn secure_and_lan_sessions_are_separate() {
    assert!(session_cookie(false, "a", REMEMBER_SESSION_SECONDS).starts_with("__Host-radar=a;"));
    assert!(session_cookie(false, "a", REMEMBER_SESSION_SECONDS).contains("; Secure"));
    assert!(session_cookie(false, "a", REMEMBER_SESSION_SECONDS).contains("Max-Age=2592000"));
    assert!(!session_cookie(true, "a", SHORT_SESSION_SECONDS).contains("; Secure"));
    assert!(session_cookie(true, "a", SHORT_SESSION_SECONDS).contains("Max-Age=43200"));
    let mut h = HeaderMap::new();
    h.insert(
        header::COOKIE,
        "radar-lan=test; __Host-radar=safe".parse().unwrap(),
    );
    assert_eq!(cookie(&h, true), "test");
    assert_eq!(cookie(&h, false), "safe");
    for lan in [true, false] {
        let clear = session_cookie(lan, "", REMEMBER_SESSION_SECONDS);
        assert!(clear.contains("HttpOnly;") && clear.contains("SameSite=Strict; Max-Age=0"));
    }
}

#[test]
fn persistent_sessions_store_hashed_tokens_for_30_days() -> Result<()> {
    let db = Connection::open_in_memory()?;
    db::init(&db)?;
    let raw = "secret-session-token";
    let hashed = hash_token(raw);
    assert_ne!(hashed, raw);
    let t = 1800000000i64;
    let expires = t + REMEMBER_SESSION_SECONDS;
    db.execute(
        "INSERT INTO sessions(id_hash,csrf,expires,created,steam_id) VALUES(?,?,?,?,?)",
        rusqlite::params![hashed, "csrf-1", expires, t, "76561198000000000"],
    )?;
    let (got_exp, got_sid): (i64, Option<String>) = db.query_row(
        "SELECT expires,steam_id FROM sessions WHERE id_hash=?",
        [&hashed],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    assert_eq!(got_exp - t, 30 * 86400);
    assert_eq!(got_sid.as_deref(), Some("76561198000000000"));
    Ok(())
}

#[test]
fn first_admin_is_created_once_and_onboarding_resumes() -> Result<()> {
    let mut db = Connection::open_in_memory()?;
    db::init(&db)?;
    assert!(needs_admin(&db)?);
    assert!(hash_password("密码太短").is_err());
    create_admin(&mut db, "initial")?;
    assert!(!needs_admin(&db)?);
    assert!(create_admin(&mut db, "replacement").is_err());
    assert_eq!(
        db.query_row("SELECT hash FROM admin", [], |r| r.get::<_, String>(0))?,
        "initial"
    );
    let src = crate::preferences::source(&db)?;
    let mut options = json!({"onboarding":true,"key":"sample","minutes":0,"automatic":true});
    assert!(crate::preferences::save(&mut db, &src, options.clone(), 1800000000).is_err());
    assert_eq!(
        crate::preferences::onboarding(&db)?.as_deref(),
        Some("source")
    );
    options["minutes"] = json!(18);
    let saved = crate::preferences::save(&mut db, &src, options.clone(), 1800000000)?;
    assert!(saved.automatic && saved.configured());
    db::init(&db)?;
    assert_eq!(
        crate::preferences::onboarding(&db)?.as_deref(),
        Some("channels")
    );
    assert!(crate::preferences::save(&mut db, &saved, options, 1800000001).is_err());
    Ok(())
}
#[test]
fn existing_admin_skips_onboarding() -> Result<()> {
    let db = Connection::open_in_memory()?;
    db::init(&db)?;
    db.execute("INSERT INTO admin VALUES (1,'existing')", [])?;
    db::init(&db)?;
    assert!(!needs_admin(&db)?);
    assert!(crate::preferences::onboarding(&db)?.is_none());
    Ok(())
}
