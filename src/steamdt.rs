use anyhow::Result;
use reqwest::{Client, StatusCode, header};
use serde_json::{Value, json};
use std::{
    env, fs,
    time::{Duration, SystemTime},
};
pub const ITEMS: [(&str, &str); 36] = [
    ("Kilowatt Case", "case"),
    ("Paris 2023 Legends Sticker Capsule", "capsule"),
    ("Revolution Case", "case"),
    ("Recoil Case", "case"),
    ("Dreams & Nightmares Case", "case"),
    ("Snakebite Case", "case"),
    ("Fracture Case", "case"),
    ("Prisma 2 Case", "case"),
    ("Prisma Case", "case"),
    ("Clutch Case", "case"),
    ("Danger Zone Case", "case"),
    ("Horizon Case", "case"),
    ("CS20 Case", "case"),
    ("Gamma 2 Case", "case"),
    ("Spectrum 2 Case", "case"),
    ("Gallery Case", "case"),
    ("Paris 2023 Challengers Sticker Capsule", "capsule"),
    ("Paris 2023 Contenders Sticker Capsule", "capsule"),
    ("Antwerp 2022 Legends Sticker Capsule", "capsule"),
    ("Stockholm 2021 Legends Sticker Capsule", "capsule"),
    ("Fever Case", "case"),
    ("Budapest 2025 Contenders Sticker Capsule", "capsule"),
    ("Chroma 3 Case", "case"),
    ("Gamma Case", "case"),
    ("Budapest 2025 Legends Sticker Capsule", "capsule"),
    ("Operation Breakout Weapon Case", "case"),
    ("Chroma 2 Case", "case"),
    ("Spectrum Case", "case"),
    ("Revolver Case", "case"),
    ("Austin 2025 Legends Sticker Capsule", "capsule"),
    ("Budapest 2025 Challengers Sticker Capsule", "capsule"),
    ("Shadow Case", "case"),
    ("Glove Case", "case"),
    ("Operation Phoenix Weapon Case", "case"),
    ("Paris 2023 Contenders Autograph Capsule", "capsule"),
    ("Falchion Case", "case"),
];
pub const URL: &str = "https://open.steamdt.com/open/cs2/v1/price/batch";

#[derive(Clone)]
pub struct Source {
    pub automatic: bool,
    pub verified: bool,
    pub fees: [Option<i64>; 3],
    client: Client,
    key: Option<header::HeaderValue>,
    pub interval: i64,
    pub floor: i64,
}
pub enum Outcome {
    Data(Vec<Value>),
    Failure(&'static str),
    Rate(i64),
    Auth,
}
pub fn seconds(v: &Value) -> Option<i64> {
    let t = v.as_i64().or_else(|| v.as_str()?.parse().ok())?;
    match t {
        1_000_000_000..=9_999_999_999 => Some(t),
        1_000_000_000_000..=9_999_999_999_999 => Some(t / 1000),
        _ => None,
    }
}
fn decimal(v: &Value) -> Option<String> {
    let s = match v {
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        _ => return None,
    };
    let (a, b) = s.split_once('.').unwrap_or((&s, ""));
    if a.is_empty()
        || a.len() > 9
        || b.len() > 8
        || !a.bytes().chain(b.bytes()).all(|c| c.is_ascii_digit())
        || !s.bytes().any(|c| matches!(c, b'1'..=b'9'))
    {
        return None;
    }
    Some(s)
}
pub fn fen(v: &Value) -> Option<i64> {
    let s = decimal(v)?;
    let (a, b) = s.split_once('.').unwrap_or((&s, ""));
    let b = b.trim_end_matches('0');
    if b.len() > 2 {
        return None;
    }
    format!("{a}{b:0<2}").parse().ok()
}

fn parse(v: Value, names: &[String]) -> Outcome {
    if v["success"] != true {
        return match v["errorCode"].to_string().trim_matches('"') {
            "401" | "403" => Outcome::Auth,
            "429" => Outcome::Rate(60),
            _ => {
                let msg = ["errorMsg", "errorMessage", "message"]
                    .iter()
                    .filter_map(|k| v[*k].as_str())
                    .collect::<String>()
                    .to_lowercase();
                if [
                    "权限",
                    "授权",
                    "api_key",
                    "apikey",
                    "api key",
                    "token",
                    "unauthorized",
                ]
                .iter()
                .any(|w| msg.contains(w))
                {
                    Outcome::Auth
                } else if msg.contains("频繁") || msg.contains("限流") {
                    Outcome::Rate(60)
                } else {
                    Outcome::Failure("业务拒绝")
                }
            }
        };
    }
    let Some(data) = v["data"].as_array() else {
        return Outcome::Failure("缺失商品数据");
    };
    let mut samples = Vec::new();
    for name in names {
        let Some(list) = data
            .iter()
            .find(|i| i["marketHashName"] == *name)
            .and_then(|i| i["dataList"].as_array())
        else {
            continue;
        };
        for (raw, platform) in [
            ("BUFF", "BUFF"),
            ("YOUPIN", "UU"),
            ("STEAM", "STEAM"),
            ("C5", "C5"),
        ] {
            let mut matches = list.iter().filter(|p| p["platform"] == raw);
            let Some(q) = matches.next() else { continue };
            if matches.next().is_some() {
                continue;
            }
            let id = q["platformItemId"]
                .as_str()
                .filter(|s| s.len() <= 128)
                .map(str::to_owned)
                .or_else(|| q["platformItemId"].as_u64().map(|n| n.to_string()));
            let bid = &q["biddingPrice"];
            let state = if bid.is_null() {
                Some("未提供")
            } else if bid.as_f64() == Some(0.)
                || bid.as_str().is_some_and(|s| s.parse::<f64>() == Ok(0.))
            {
                Some("返回零价")
            } else if fen(bid).is_none() {
                Some("格式或精度异常")
            } else {
                None
            };
            samples.push(
                json!({"name":name,"platform":platform,"raw":raw,"platformItemId":id,
 "ask":decimal(&q["sellPrice"]),"bid":decimal(bid),"bidState":state,
 "sellCount":q["sellCount"].as_u64(),"biddingCount":q["biddingCount"].as_u64(),
 "at":seconds(&q["updateTime"])}),
            );
        }
    }
    if samples.is_empty() {
        Outcome::Failure("没有可识别的平台")
    } else {
        Outcome::Data(samples)
    }
}
fn retry_after(s: &str) -> i64 {
    s.parse::<u64>()
        .ok()
        .or_else(|| {
            Some(
                httpdate::parse_http_date(s)
                    .ok()?
                    .duration_since(SystemTime::now())
                    .ok()?
                    .as_secs()
                    + 1,
            )
        })
        .unwrap_or(60)
        .clamp(60, 31536000) as i64
}
impl Source {
    pub fn new() -> Result<Self> {
        let key = env::var("STEAMDT_KEY_FILE")
            .ok()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|s| {
                let s = s.trim();
                if s.is_empty() || s.len() > 512 || !s.bytes().all(|b| b.is_ascii_graphic()) {
                    return None;
                }
                let mut v = header::HeaderValue::from_str(&format!("Bearer {s}")).ok()?;
                v.set_sensitive(true);
                Some(v)
            });
        let client = Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .build()?;
        let config = |k, default| {
            env::var(k)
                .ok()
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(default)
        };
        let floor = config("STEAMDT_MIN_SECONDS", 60).clamp(60, 86400);
        Ok(Self {
            automatic: true,
            verified: env::var("STEAMDT_VERIFIED_CNY").as_deref() == Ok("1"),
            fees: crate::monitor::rules(),
            key,
            client,
            floor,
            interval: (config("POLL_MINUTES", 15).clamp(1, 1440) * 60).max(floor),
        })
    }
    pub fn replace_key(&mut self, key: &str) -> Result<()> {
        anyhow::ensure!(
            !key.is_empty() && key.len() <= 512 && key.bytes().all(|b| b.is_ascii_graphic()),
            "密钥格式无效"
        );
        let mut value = header::HeaderValue::from_str(&format!("Bearer {key}"))?;
        value.set_sensitive(true);
        self.key = Some(value);
        Ok(())
    }
    pub fn configured(&self) -> bool {
        self.key.is_some()
    }
    pub async fn fetch(&self, names: &[String]) -> Outcome {
        let Some(key) = &self.key else {
            return Outcome::Auth;
        };
        let res = self
            .client
            .post(URL)
            .header(header::AUTHORIZATION, key.clone())
            .json(&json!({"marketHashNames":names}))
            .send()
            .await;
        let mut res = match res {
            Ok(r) => r,
            Err(e) => {
                return Outcome::Failure(if e.is_timeout() {
                    "请求超时"
                } else if e.is_connect() {
                    "连接失败"
                } else {
                    "网络错误"
                });
            }
        };
        match res.status() {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => return Outcome::Auth,
            StatusCode::TOO_MANY_REQUESTS => {
                return Outcome::Rate(retry_after(
                    res.headers()
                        .get(header::RETRY_AFTER)
                        .and_then(|h| h.to_str().ok())
                        .unwrap_or(""),
                ));
            }
            code if !code.is_success() => return Outcome::Failure("HTTP 请求失败"),
            _ => {}
        }
        let mut bytes = vec![];
        loop {
            match res.chunk().await {
                Ok(Some(chunk)) if bytes.len() + chunk.len() <= 2 * 1024 * 1024 => {
                    bytes.extend_from_slice(&chunk)
                }
                Ok(Some(_)) => return Outcome::Failure("响应超过 2 MiB"),
                Err(_) => return Outcome::Failure("响应中断"),
                Ok(None) => break,
            }
        }
        match serde_json::from_slice(&bytes) {
            Ok(v) => parse(v, names),
            Err(_) => Outcome::Failure("响应格式异常"),
        }
    }
}

#[cfg(test)]
pub fn fake() -> Source {
    Source {
        client: Client::new(),
        key: Some(header::HeaderValue::from_static("test")),
        automatic: true,
        verified: false,
        fees: [None; 3],
        floor: 60,
        interval: 900,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn batch_mapping_and_missing_bid() {
        let names = vec![String::from("Kilowatt Case")];
        let data = json!({"success":true,"data":[{"marketHashName":names[0],"dataList":[
 {"platform":"YOUPIN","sellPrice":0.44,"updateTime":1797576949000i64},
 {"platform":"STEAM","biddingPrice":0,"updateTime":1797574176},
 {"platform":"C5","sellPrice":0.01}]}]});
        let Outcome::Data(rows) = parse(data, &names) else {
            panic!()
        };
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[2]["platform"], "C5");
        assert_eq!(rows[0]["platform"], "UU");
        assert_eq!(rows[0]["at"], 1797576949);
        assert_eq!(fen(&rows[0]["ask"]), Some(44));
        assert!(rows[1]["bid"].is_null());
        assert_eq!(rows[1]["bidState"], "返回零价");
        assert_eq!(rows[0]["bidState"], "未提供");
        assert_eq!(fen(&json!("1.999")), None);
        assert_eq!(fen(&json!("0.000")), None);
        assert_eq!(fen(&json!("1.2")), Some(120));
    }
    #[test]
    fn errors_and_retry() {
        assert!(matches!(
            parse(json!({"success":false,"errorCode":401}), &[]),
            Outcome::Auth
        ));
        assert!(matches!(
            parse(json!({"success":false,"message":"API_KEY 无权限"}), &[]),
            Outcome::Auth
        ));
        assert_eq!(retry_after("180"), 180);
        assert_eq!(retry_after(""), 60);
        assert_eq!(retry_after("2"), 60);
    }
}
