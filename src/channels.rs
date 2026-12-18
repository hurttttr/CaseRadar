use anyhow::{Context, Result, bail, ensure};
use lettre::{
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
    transport::smtp::authentication::Credentials,
};
use reqwest::{Client, Response, Url};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    env, fs,
    time::{Duration, Instant},
};

pub const KINDS: [&str; 6] = ["deal", "priority", "due", "fault", "weekly", "monthly"];
pub const QQ_WARNING: &str = "腾讯已公告停止主动推送。仅供核验出站权限，请设置其他可用渠道。";
#[derive(Clone)]
pub struct Channel {
    pub id: String,
    pub kind: String,
    pub fingerprint: String,
    pub group: bool,
    pub enabled: bool,
    pub(crate) data: Value,
}
#[derive(Default)]
pub struct Config {
    pub channels: Vec<Channel>,
    pub error: Option<String>,
}
fn read(path: &str) -> Result<Value> {
    let file = fs::read(path)?;
    ensure!(file.len() <= 65536, "文件过大");
    Ok(serde_json::from_slice(&file)?)
}
fn field<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= 4096 && !s.chars().any(char::is_control))
        .context("缺少配置字段")
}
fn safe(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
fn digest(v: &Value) -> String {
    format!("{:x}", Sha256::digest(v.to_string()))
}
fn resolve(v: &Value, targets: &Value) -> Result<String> {
    let t = field(v, "target_type")?;
    ensure!(matches!(t, "users" | "groups"), "目标类型错误");
    let list = targets[t].as_array().context("缺少目标列表")?;
    let mut aliases = HashSet::new();
    let mut ids = HashSet::new();
    for row in list {
        let id = field(row, "openid")?;
        ensure!(safe(id) && ids.insert(id), "目标重复或无效");
        if !row["alias"].is_null() {
            ensure!(aliases.insert(field(row, "alias")?), "目标别名重复")
        }
    }
    let row = match field(v, "selector")? {
        "single" => {
            ensure!(
                list.len() == 1 && v["target_alias"].is_null(),
                "single 需要唯一目标且不填别名"
            );
            &list[0]
        }
        "alias" => {
            let alias = field(v, "target_alias")?;
            list.iter()
                .find(|r| r["alias"] == alias)
                .context("找不到目标别名")?
        }
        _ => bail!("选择方式无效"),
    };
    Ok(field(row, "openid")?.into())
}
fn endpoint(s: &str, local: bool) -> Result<()> {
    let u = Url::parse(s)?;
    let private = match u
        .host_str()
        .unwrap_or("")
        .trim_matches(['[', ']'])
        .parse::<std::net::IpAddr>()
    {
        Ok(std::net::IpAddr::V4(ip)) => ip.is_private() || ip.is_loopback(),
        Ok(std::net::IpAddr::V6(ip)) => ip.is_loopback() || ip.is_unique_local(),
        _ => false,
    };
    ensure!(
        (u.scheme() == "https" || local && private && u.scheme() == "http")
            && u.username().is_empty()
            && u.password().is_none()
            && u.fragment().is_none(),
        "地址无效"
    );
    Ok(())
}
impl Channel {
    fn load(v: &Value) -> Result<Self> {
        let id = field(v, "id")?.to_owned();
        ensure!(safe(&id) && id.len() <= 48, "渠道编号无效");
        let kind = field(v, "kind")?.to_owned();
        let group = v["target_type"] == "groups";
        let data = match kind.as_str() {
            "qq_official" => {
                ensure!(
                    v["mode"].is_null() || v["mode"] == "send_only",
                    "仅支持出站模式"
                );
                let cred = read(field(v, "credentials_file")?)?;
                let app = field(&cred, "appid")?;
                ensure!(safe(app), "应用编号无效");
                let target = resolve(v, &read(field(v, "targets_file")?)?)?;
                json!({"app":app,"secret":field(&cred,"secret")?,"target":target})
            }
            "bark" => {
                let url = fs::read_to_string(
                    v["url_file"]
                        .as_str()
                        .map(String::from)
                        .or_else(|| env::var("BARK_URL_FILE").ok())
                        .context("缺少 Bark 地址文件")?,
                )?;
                endpoint(url.trim(), false)?;
                json!({"url":url.trim()})
            }
            "telegram" | "onebot" | "webhook" | "smtp" => read(field(v, "credentials_file")?)?,
            _ => bail!("未知渠道"),
        };
        Self::validated(v, id, kind, group, data)
    }
    pub fn from_web(v: &Value) -> Result<Self> {
        let id = field(v, "id")?;
        ensure!(
            safe(id) && id.len() <= 48,
            "渠道编号请用 1 至 48 位字母、数字、下划线或短横线"
        );
        let kind = field(v, "kind")?;
        ensure!(
            matches!(kind, "bark" | "webhook" | "onebot" | "telegram" | "smtp"),
            "不支持此渠道"
        );
        ensure!(v["data"].is_object(), "缺少渠道参数");
        Self::validated(
            v,
            id.into(),
            kind.into(),
            v["target_type"] == "groups",
            v["data"].clone(),
        )
    }
    fn validated(
        v: &Value,
        id: String,
        kind: String,
        mut group: bool,
        mut data: Value,
    ) -> Result<Self> {
        match kind.as_str() {
            "bark" => endpoint(field(&data, "url")?, false)?,
            "onebot" => {
                endpoint(field(&data, "url")?, true)?;
                ensure!(
                    matches!(field(v, "target_type")?, "users" | "groups"),
                    "目标类型错误"
                );
                ensure!(data["target"].as_i64().is_some_and(|x| x > 0), "目标无效");
            }
            "telegram" => {
                let token = field(&data, "token")?;
                ensure!(
                    token
                        .split_once(':')
                        .is_some_and(|(a, b)| safe(a) && safe(b)),
                    "令牌无效"
                );
                let chat = data["chat_id"].as_i64().context("缺少会话编号")?;
                ensure!(chat != 0, "会话编号无效");
                group |= chat < 0;
            }
            "webhook" => endpoint(field(&data, "url")?, false)?,
            "smtp" => {
                for k in ["host", "username", "password", "from", "to"] {
                    field(&data, k)?;
                }
                ensure!(
                    data["port"]
                        .as_u64()
                        .is_some_and(|n| (1..65536).contains(&n)),
                    "端口无效"
                );
            }
            _ => {}
        }
        data["group"] = json!(group);
        let fingerprint = digest(&json!([kind, data]));
        Ok(Self {
            id,
            kind,
            fingerprint,
            group,
            enabled: v["enabled"] == true,
            data,
        })
    }
    pub fn mask(&self) -> String {
        format!(
            "{} · …{}",
            if self.group { "群组" } else { "个人" },
            &self.fingerprint[..8]
        )
    }
}
impl Config {
    pub fn load() -> Self {
        let Ok(path) = env::var("NOTIFY_CONFIG_FILE") else {
            return Self::default();
        };
        if !std::path::Path::new(&path).exists() {
            return Self::default();
        }
        let mut config = Self::default();
        let Ok(root) = read(&path) else {
            return Self {
                error: Some("通知配置文件不可读或不是有效 JSON".into()),
                ..Self::default()
            };
        };
        let Some(rows) = root["channels"].as_array() else {
            return Self {
                error: Some("缺少 channels 列表".into()),
                ..Self::default()
            };
        };
        let mut ids = HashSet::new();
        for v in rows {
            let id = v["id"].as_str().unwrap_or("");
            if !ids.insert(id) || ids.len() > 24 {
                return Self {
                    error: Some("渠道编号重复或超过 24 个".into()),
                    ..Self::default()
                };
            }
            match Channel::load(v) {
                Ok(c) => config.channels.push(c),
                Err(e) => {
                    let reason = e
                        .downcast_ref::<&str>()
                        .copied()
                        .unwrap_or("请检查凭据文件与目标格式");
                    config.error = Some(format!("第 {} 个渠道无效，{}", ids.len(), reason));
                }
            }
        }
        config
    }
    pub fn get(&self, id: &str) -> Option<&Channel> {
        self.channels.iter().find(|c| c.id == id)
    }
}
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Accepted(String),
    Refused,
    Retry(u64),
    Unknown,
    Expired,
}
pub struct Transport {
    client: Client,
    qq_host: String,
    tokens: tokio::sync::Mutex<HashMap<String, (String, Instant)>>,
}
fn classify(kind: &str, status: u16, v: &Value, retry: u64) -> Outcome {
    let code = v["code"]
        .as_i64()
        .or_else(|| v["code"].as_str()?.parse().ok());
    if status == 429 || v["error_code"] == 429 {
        return Outcome::Retry(
            retry
                .max(v["parameters"]["retry_after"].as_u64().unwrap_or(0))
                .max(1),
        );
    }
    if status >= 500 {
        return Outcome::Retry(0);
    }
    if kind == "qq_official" && (code == Some(11244) || status == 401) {
        return Outcome::Expired;
    }
    if !(200..300).contains(&status) {
        return Outcome::Refused;
    }
    let id = match kind {
        "onebot" if v["retcode"] == 0 && v["status"] == "ok" => &v["data"]["message_id"],
        "onebot" if v["retcode"].is_number() || v["status"] == "failed" => return Outcome::Refused,
        "qq_official" if code.is_some_and(|n| n != 0) => return Outcome::Refused,
        "qq_official" => &v["id"],
        "telegram" if v["ok"] == true => &v["result"]["message_id"],
        "telegram" if v["ok"] == false => return Outcome::Refused,
        "bark" if code == Some(200) => return Outcome::Accepted(String::new()),
        "bark" if code.is_some() => return Outcome::Refused,
        "webhook" => return Outcome::Accepted(String::new()),
        _ => return Outcome::Unknown,
    };
    match id
        .as_str()
        .map(str::to_owned)
        .or_else(|| id.as_i64().map(|n| n.to_string()))
    {
        Some(s) if !s.is_empty() => Outcome::Accepted(s.chars().take(128).collect()),
        _ => Outcome::Unknown,
    }
}
async fn response(mut r: Response) -> (u16, Value, u64) {
    let status = r.status().as_u16();
    let retry = r
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| {
            s.parse().ok().or_else(|| {
                Some(
                    httpdate::parse_http_date(s)
                        .ok()?
                        .duration_since(std::time::SystemTime::now())
                        .ok()?
                        .as_secs()
                        + 1,
                )
            })
        })
        .unwrap_or(60);
    let mut buf = Vec::new();
    loop {
        match r.chunk().await {
            Ok(Some(chunk)) if buf.len() + chunk.len() <= 2097152 => buf.extend_from_slice(&chunk),
            Ok(None) => break,
            _ => return (status, Value::Null, retry),
        }
    }
    (
        status,
        serde_json::from_slice(&buf).unwrap_or(Value::Null),
        retry,
    )
}
impl Transport {
    pub fn new() -> Result<Self> {
        Ok(Self {
            client: Client::builder()
                .timeout(Duration::from_secs(10))
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            qq_host: "https://api.bot.qq.com".into(),
            tokens: Default::default(),
        })
    }
    async fn token(&self, c: &Channel, force: bool) -> std::result::Result<String, Outcome> {
        let d = &c.data;
        let key = digest(&json!([d["app"], d["secret"]]));
        let mut cache = self.tokens.lock().await;
        cache.retain(|_, (_, until)| *until > Instant::now());
        if !force && let Some((t, _)) = cache.get(&key) {
            return Ok(t.clone());
        }
        cache.remove(&key);
        let r = self
            .client
            .post(format!("{}/app/getAppAccessToken", self.qq_host))
            .json(&json!({"appId":d["app"],"clientSecret":d["secret"]}))
            .send()
            .await
            .map_err(|_| Outcome::Retry(0))?;
        let (status, v, wait) = response(r).await;
        if status == 429 {
            return Err(Outcome::Retry(wait));
        }
        if status >= 500 {
            return Err(Outcome::Retry(0));
        }
        if status != 200 {
            return Err(Outcome::Refused);
        }
        let token = field(&v, "access_token")
            .map_err(|_| Outcome::Refused)?
            .to_string();
        let seconds = v["expires_in"]
            .as_u64()
            .or_else(|| v["expires_in"].as_str()?.parse().ok())
            .unwrap_or(0)
            .min(86400);
        if seconds > 0 {
            cache.insert(
                key,
                (
                    token.clone(),
                    Instant::now()
                        + Duration::from_secs(seconds - seconds.min(300).min(seconds / 2)),
                ),
            );
        }
        Ok(token)
    }
    pub async fn send(&self, c: &Channel, event: &Value) -> Outcome {
        let d = &c.data;
        let text = event["text"].as_str().unwrap_or("");
        let title = event["title"].as_str().unwrap_or("");
        let body = format!("{title}\n{text}");
        let url = d["url"].as_str().unwrap_or("");
        for force in [false, true] {
            let req = match c.kind.as_str() {
                "qq_official" => {
                    let token = match self.token(c, force).await {
                        Ok(t) => t,
                        Err(o) => return o,
                    };
                    let target = d["target"].as_str().unwrap();
                    let typ = if c.group { "groups" } else { "users" };
                    self.client
                        .post(format!("{}/v2/{typ}/{target}/messages", self.qq_host))
                        .header("Authorization", format!("QQBot {token}"))
                        .header("X-Union-Appid", d["app"].as_str().unwrap())
                        .json(&json!({"msg_type":0,"content":body}))
                }
                "onebot" => {
                    let (action, k) = if c.group {
                        ("send_group_msg", "group_id")
                    } else {
                        ("send_private_msg", "user_id")
                    };
                    let mut req = self
                        .client
                        .post(format!("{}/{action}", url.trim_end_matches('/')));
                    if let Some(token) = d["token"].as_str() {
                        req = req.bearer_auth(token)
                    }
                    req.json(&json!({(k):d["target"],"message":body,"auto_escape":true}))
                }
                "bark" => self
                    .client
                    .post(url)
                    .json(&json!({"title":title,"body":text})),
                "telegram" => self
                    .client
                    .post(format!(
                        "https://api.telegram.org/bot{}/sendMessage",
                        d["token"].as_str().unwrap()
                    ))
                    .json(&json!({"chat_id":d["chat_id"],"text":body})),
                "webhook" => self.client.post(url).json(event),
                "smtp" => {
                    return tokio::time::timeout(Duration::from_secs(15), smtp(d, title, &body))
                        .await
                        .unwrap_or(Outcome::Unknown);
                }
                _ => return Outcome::Refused,
            };
            let r = match req.send().await {
                Ok(r) => r,
                Err(e) if e.is_connect() => return Outcome::Retry(0),
                Err(_) => return Outcome::Unknown,
            };
            let (status, v, wait) = response(r).await;
            let o = classify(&c.kind, status, &v, wait);
            if o != Outcome::Expired {
                return o;
            }
        }
        Outcome::Refused
    }
}
async fn smtp(v: &Value, title: &str, body: &str) -> Outcome {
    let val = |k: &str| v[k].as_str().unwrap_or("");
    let (Ok(from), Ok(to)) = (val("from").parse(), val("to").parse()) else {
        return Outcome::Refused;
    };
    let Ok(message) = Message::builder()
        .from(from)
        .to(to)
        .subject(title)
        .body(body.to_owned())
    else {
        return Outcome::Refused;
    };
    let Ok(builder) = AsyncSmtpTransport::<Tokio1Executor>::relay(val("host")) else {
        return Outcome::Refused;
    };
    let mailer = builder
        .port(v["port"].as_u64().unwrap() as u16)
        .credentials(Credentials::new(
            val("username").into(),
            val("password").into(),
        ))
        .build();
    match mailer.send(message).await {
        Ok(_) => Outcome::Accepted(String::new()),
        Err(e) if e.is_permanent() => Outcome::Refused,
        Err(e) if e.is_transient() => Outcome::Retry(0),
        Err(_) => Outcome::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unique_target_only() {
        let spec = json!({"target_type":"users","selector":"alias","target_alias":"a"});
        let targets =
            json!({"users":[{"alias":"a","openid":"user1"},{"alias":"a","openid":"user2"}]});
        assert!(resolve(&spec, &targets).is_err());
        assert!(resolve(&spec, &json!({"users":[]})).is_err());
        assert!(
            resolve(
                &json!({"selector":"single","target_type":"users"}),
                &json!({"users":[{"openid":"x"},{"openid":"y"}]})
            )
            .is_err()
        );
        assert_eq!(
            resolve(&spec, &json!({"users":[{"openid":"user1","alias":"a"}]})).unwrap(),
            "user1"
        );
    }
    #[test]
    fn business_codes() {
        assert_eq!(
            classify("onebot", 200, &json!({"retcode":12,"status":"failed"}), 0),
            Outcome::Refused
        );
        assert_eq!(
            classify(
                "onebot",
                200,
                &json!({"retcode":0,"status":"ok","data":{"message_id":98}}),
                0
            ),
            Outcome::Accepted("98".into())
        );
        assert_eq!(
            classify("telegram", 200, &json!({"ok":false}), 0),
            Outcome::Refused
        );
        assert_eq!(
            classify("qq_official", 200, &json!({}), 0),
            Outcome::Unknown
        );
        assert_eq!(
            classify("webhook", 429, &Value::Null, 130),
            Outcome::Retry(130)
        );
        assert!(endpoint("http://example.org", true).is_err());
    }
    #[tokio::test(flavor = "current_thread")]
    async fn local_qq_and_onebot() -> Result<()> {
        use axum::{Json, Router, routing::post};
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        let tokens = Arc::new(AtomicUsize::new(0));
        let calls = tokens.clone();
        let app = Router::new()
            .route(
                "/app/getAppAccessToken",
                post(move |Json(v): Json<Value>| async move {
                    assert_eq!(v["appId"], "app");
                    let n = calls.fetch_add(1, Ordering::SeqCst);
                    Json(json!({"access_token":format!("token{n}"),"expires_in":"3600"}))
                }),
            )
            .route(
                "/v2/users/u/messages",
                post(
                    |h: axum::http::HeaderMap, Json(v): Json<Value>| async move {
                        assert_eq!(v["msg_type"], 0);
                        assert!(v.get("msg_id").is_none());
                        Json(if h["authorization"] == "QQBot token0" {
                            json!({"code":11244})
                        } else {
                            json!({"id":"accepted"})
                        })
                    },
                ),
            )
            .route(
                "/send_group_msg",
                post(|Json(v): Json<Value>| async move {
                    assert_eq!(v["group_id"], 1234);
                    assert_eq!(v["auto_escape"], true);
                    Json(json!({"status":"failed","retcode":1}))
                }),
            );
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let url = format!("http://{}", socket.local_addr()?);
        let task = tokio::spawn(async move { axum::serve(socket, app).await.unwrap() });
        let mut transport = Transport::new()?;
        transport.qq_host = url.clone();
        let mut channel = Channel {
            id: "test".into(),
            kind: "qq_official".into(),
            group: false,
            enabled: false,
            fingerprint: "test".into(),
            data: json!({"app":"app","secret":"test","target":"u"}),
        };
        let body = json!({"title":"test","text":"[CQ:at,qq=all]"});
        for _ in 0..2 {
            assert_eq!(
                transport.send(&channel, &body).await,
                Outcome::Accepted("accepted".into())
            )
        }
        assert_eq!(tokens.load(Ordering::SeqCst), 2);
        channel.kind = "onebot".into();
        channel.data = json!({"target":1234,"url":url});
        channel.group = true;
        assert_eq!(transport.send(&channel, &body).await, Outcome::Refused);
        task.abort();
        Ok(())
    }
}
