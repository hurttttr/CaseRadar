use crate::{db, import, ledger, panel};
use anyhow::{Context, Result, ensure};
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query, Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{get, patch, post, put},
};
use rand_core::{OsRng, RngCore};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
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
fn setup() -> Result<()> {
    let db = open()?;
    ensure!(
        !db.query_row("SELECT EXISTS(SELECT 1 FROM admin)", [], |r| r
            .get::<_, bool>(0))?,
        "管理员已设置"
    );
    let pass = rpassword::prompt_password("设置管理员密码（至少 12 个字符） ")?;
    ensure!(
        pass.chars().count() >= 12 && pass.len() <= 256,
        "密码长度无效"
    );
    ensure!(
        pass == rpassword::prompt_password("再次输入密码 ")?,
        "密码不一致"
    );
    let hash = Argon2::default()
        .hash_password(pass.as_bytes(), &SaltString::generate(&mut OsRng))
        .map_err(|_| anyhow::anyhow!("密码设置失败"))?
        .to_string();
    db.execute("INSERT INTO admin VALUES (1,?)", [hash])?;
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

struct Store {
    db: Connection,
    batch: Option<(String, i64, Vec<import::Quote>)>,
}
type Job = Box<dyn FnOnce(&mut Store) + Send>;
#[derive(Default)]
struct Auth {
    sessions: Vec<(String, String, i64)>,
    attempts: Vec<i64>,
}
#[derive(Clone)]
struct App {
    source: Arc<crate::steamdt::Source>,
    poll: Arc<Semaphore>,
    tx: mpsc::Sender<Job>,
    auth: Arc<Mutex<Auth>>,
    login: Arc<Semaphore>,
}
type Error = (StatusCode, String);
type Reply = std::result::Result<Json<Value>, Error>;
fn busy() -> Error {
    (StatusCode::SERVICE_UNAVAILABLE, "服务繁忙，请重试".into())
}
impl App {
    async fn run(&self, f: impl FnOnce(&mut Store) -> Result<Value> + Send + 'static) -> Reply {
        let (tx, rx) = oneshot::channel();
        self.tx
            .try_send(Box::new(move |s| {
                let _ = tx.send(f(s));
            }))
            .map_err(|_| busy())?;
        rx.await.map_err(|_| busy())?.map(Json).map_err(|e| {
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
fn cookie(headers: &HeaderMap) -> &str {
    headers
        .get(header::COOKIE)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("")
        .split(';')
        .find_map(|p| p.trim().strip_prefix("__Host-radar="))
        .unwrap_or("")
}
async fn guard(State(app): State<App>, req: Request, next: Next) -> Response {
    {
        let a = app.auth.lock().unwrap();
        let Some((_, csrf, _)) = a
            .sessions
            .iter()
            .find(|(id, _, until)| id == cookie(req.headers()) && *until > now())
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
    let id = token();
    let mut a = app.auth.lock().unwrap();
    a.attempts.clear();
    a.sessions.retain(|(_, _, t)| *t > now());
    if a.sessions.len() >= 8 {
        a.sessions.remove(0);
    }
    a.sessions.push((id.clone(), token(), now() + 43200));
    Ok((
        [(
            header::SET_COOKIE,
            format!("__Host-radar={id}; Path=/; HttpOnly; Secure; SameSite=Strict; Max-Age=43200"),
        )],
        Json(json!(true)),
    )
        .into_response())
}
async fn dashboard(State(app): State<App>, headers: HeaderMap) -> Reply {
    let csrf = app
        .auth
        .lock()
        .unwrap()
        .sessions
        .iter()
        .find(|(id, _, _)| id == cookie(&headers))
        .map(|(_, c, _)| c.clone());
    let src = app.source.clone();
    app.run(move |s| {
        let mut value = panel::dashboard(&s.db, now())?;
        value["revision"] = json!(s.db.total_changes());
        value["csrf"] = json!(csrf);
        value["source"] = crate::monitor::status(&s.db, &src, now())?;
        Ok(value)
    })
    .await
}
async fn preview(State(app): State<App>, body: Bytes) -> Reply {
    app.run(move |s| {
        let (_, rows) = import::batch(&body)?;
        let added = db::apply(&mut s.db, &rows, now(), false)?;
        let id = token();
        let result =
            json!({"id":id,"added":added,"count":rows.len(),"rows":&rows[..rows.len().min(10)]});
        s.batch = Some((id, now() + 600, rows));
        Ok(result)
    })
    .await
}
async fn confirm(State(app): State<App>, Json(v): Json<Value>) -> Reply {
    app.run(move |s| {
        let (id, until, rows) = s.batch.as_ref().context("请重新预览")?;
        ensure!(v["id"] == *id && now() < *until, "预览已失效，请重新上传");
        Ok(json!({"added":db::apply(&mut s.db,rows,now(),true)?}))
    })
    .await
}
#[derive(serde::Deserialize)]
struct Range {
    days: Option<i64>,
}
async fn history(State(a): State<App>, Path(id): Path<i64>, Query(q): Query<Range>) -> Reply {
    a.run(move |s| panel::history(&s.db, id, q.days.unwrap_or(30), now()))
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

async fn serve() -> Result<()> {
    let db = open()?;
    let source = Arc::new(crate::steamdt::Source::new()?);
    db.execute("DELETE FROM live_items", [])?;
    if source.configured() {
        crate::monitor::setup(&db)?;
        crate::review::initialize(&db, now(), source.interval)?;
    }
    crate::notify::sync(&db, &crate::channels::Config::load(), true)?;
    let (tx, mut rx) = mpsc::channel::<Job>(32);
    let worker = std::thread::spawn(move || {
        let mut store = Store { db, batch: None };
        while let Some(job) = rx.blocking_recv() {
            job(&mut store)
        }
    });
    let app = App {
        source,
        poll: Arc::new(Semaphore::new(1)),
        tx,
        auth: Default::default(),
        login: Arc::new(Semaphore::new(1)),
    };
    let scheduler = app.source.configured().then(|| {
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
    });
    let transport = crate::channels::Transport::new()?;
    let delivery_task = tokio::spawn(deliveries(app.clone(), transport));
    let maintain_task = tokio::spawn(maintenance(app.clone()));
    let api = Router::new()
        .route("/analytics", get(analytics))
        .route("/lots/{id}/cost", patch(correction))
        .route("/notifications/qq-official/status", get(notify_status))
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
        .route("/import/confirm", post(confirm))
        .route(
            "/import/preview",
            post(preview).layer(DefaultBodyLimit::max(1024 * 1024)),
        )
        .route("/lots", post(buy))
        .route("/lots/{id}/sales", post(sell))
        .route("/sales/{id}", patch(update))
        .route("/watchlist", put(settings))
        .route("/settings", put(settings))
        .route(
            "/logout",
            post(|State(app): State<App>, h: HeaderMap| async move {
                app.auth
                    .lock()
                    .unwrap()
                    .sessions
                    .retain(|(id, _, _)| id != cookie(&h));
                (
                    [(
                        header::SET_COOKIE,
                        "__Host-radar=; Secure; HttpOnly; SameSite=Strict; Path=/; Max-Age=0",
                    )],
                    Json(json!(true)),
                )
            }),
        )
        .route_layer(middleware::from_fn_with_state(app.clone(), guard));
    let router = Router::new()
        .nest("/api", api)
        .route("/api/login", post(login))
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
        .with_state(app);
    let addr = env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".into());
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, router)
        .with_graceful_shutdown(async {
            #[cfg(unix)]
            {
                let mut term =
                    tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                        .unwrap();
                tokio::select! {_=term.recv()=>{},_=tokio::signal::ctrl_c()=>{}}
            }
            #[cfg(not(unix))]
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    if let Some(task) = scheduler {
        task.abort();
        let _ = task.await;
    }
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
    app.run(move |s| {
        let mut snapshot = panel::dashboard(&s.db, now())?;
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
    let src = app.source.clone();
    let reservation = app
        .run(move |s| crate::monitor::reserve(&mut s.db, now(), manual, &src))
        .await?
        .0;
    if reservation.is_null() {
        return Ok(Json(Value::Null));
    }
    let id = reservation["id"].as_i64().ok_or_else(busy)?;
    let names: Vec<String> =
        serde_json::from_value(reservation["names"].clone()).map_err(|_| busy())?;
    let start = std::time::Instant::now();
    let src = app.source.clone();
    let result = src.fetch(&names).await;
    let elapsed = start.elapsed().as_millis() as i64;
    // Once a request has been made, wait for queue capacity to persist its outcome.
    let (tx, rx) = oneshot::channel();
    app.tx
        .send(Box::new(move |s| {
            let _ = tx.send(crate::monitor::finish(
                &mut s.db,
                id,
                result,
                now(),
                elapsed,
                &src,
            ));
        }))
        .await
        .map_err(|_| busy())?;
    rx.await.map_err(|_| busy())?.map(Json).map_err(|_| busy())
}
async fn manual_poll(State(app): State<App>) -> Reply {
    tokio::spawn(collect(app, true)).await.map_err(|_| busy())?
}
async fn sources(State(app): State<App>) -> Reply {
    let src = app.source.clone();
    app.run(move |s| crate::monitor::status(&s.db, &src, now()))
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
async fn notify_status(State(app): State<App>) -> Reply {
    app.run(|s| {
        let cfg = crate::channels::Config::load();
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
        let cfg = crate::channels::Config::load();
        crate::notify::sync(&s.db, &cfg, false)?;
        crate::notify::action(&mut s.db, &action, &v, now())
    })
    .await
}
async fn deliveries(app: App, transport: crate::channels::Transport) {
    let mut last = 0;
    loop {
        let cfg = Arc::new(
            tokio::task::spawn_blocking(crate::channels::Config::load)
                .await
                .unwrap_or_default(),
        );
        let registry = cfg.clone();
        let scan = now() - last >= 30;
        let claimed = app
            .run(move |s| {
                let tx = s.db.transaction()?;
                crate::notify::sync(&tx, &registry, false)?;
                if scan {
                    crate::notify::generate(&tx, now())?;
                }
                tx.commit()?;
                crate::notify::claim(&mut s.db, now())
            })
            .await;
        if let Ok(Json(task)) = claimed {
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
