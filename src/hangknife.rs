use anyhow::Result;
use chrono::DateTime;
use reqwest::{Client, header};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashMap, time::Duration};

pub const API_URL: &str = "https://www.hangknife.com/api/steam/queryItemList/v2";
pub const ITEM_PAGE_URL: &str = "https://www.hangknife.com/#/ItemPage?marketHashName=";
pub const STEAM_LISTING_URL: &str = "https://steamcommunity.com/market/listings/730/";
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
const BATCH_SIZE: usize = 45;

/// Percent-encode a string for use as a URL query parameter or path segment (RFC 3986 unreserved).
pub fn encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push('%');
                const HEX: &[u8; 16] = b"0123456789ABCDEF";
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 0x0f) as usize] as char);
            }
        }
    }
    out
}

/// Direct item detail link on hangknife.com (skips homepage search).
pub fn item_url(market_hash_name: &str) -> String {
    format!("{ITEM_PAGE_URL}{}", encode_component(market_hash_name))
}

/// Direct Steam Community Market listing link.
pub fn steam_item_url(market_hash_name: &str) -> String {
    format!("{STEAM_LISTING_URL}{}", encode_component(market_hash_name))
}

/// Parse an RFC 3339 timestamp string (e.g. "2026-12-22T02:51:31.000+00:00") into Unix seconds.
pub fn parse_iso_ts(v: &Value) -> Option<i64> {
    if let Some(s) = v.as_str() {
        let trimmed = s.trim();
        if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
            let ts = dt.timestamp();
            return (1_000_000_000..=9_999_999_999).contains(&ts).then_some(ts);
        }
    }
    crate::steamdt::seconds(v)
}

/// Convert a positive CNY yuan JSON value (float/int/string) to integer fen.
/// Guards against IEEE-754 rounding artifacts like 0.29 * 100 = 28.999999999999996.
pub fn yuan_to_fen(v: &Value) -> Option<i64> {
    let n = match v {
        Value::Number(num) => num.as_f64()?,
        Value::String(s) => s.trim().parse::<f64>().ok()?,
        _ => return None,
    };
    if !n.is_finite() || n <= 0.0 || n > 1_000_000.0 {
        return None;
    }
    let fen = (n * 100.0).round() as i64;
    (fen > 0).then_some(fen)
}

fn clean_id(v: &Value) -> Option<String> {
    let s = match v {
        Value::String(s) => s.trim().to_owned(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    (!s.is_empty() && s.len() <= 24 && s != "0" && s.bytes().all(|b| b.is_ascii_digit()))
        .then_some(s)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HangknifeItem {
    pub name: String,
    pub cn_name: Option<String>,
    pub updated_at: i64,
    pub steam_at: Option<i64>,
    pub buff_ask: Option<i64>,
    pub buff_bid: Option<i64>,
    pub buff_id: Option<String>,
    pub uu_ask: Option<i64>,
    pub uu_bid: Option<i64>,
    pub uu_id: Option<String>,
    pub c5_ask: Option<i64>,
    pub c5_bid: Option<i64>,
    pub c5_id: Option<String>,
    pub steam_ask: Option<i64>,
    pub steam_bid: Option<i64>,
    pub steam_volume: Option<i64>,
    pub steam_name_id: Option<String>,
    pub fetched_at: i64,
}

impl HangknifeItem {
    pub fn platform_ask(&self, platform: &str) -> Option<(i64, i64)> {
        let ask = match platform {
            "BUFF" => self.buff_ask,
            "UU" => self.uu_ask,
            "C5" => self.c5_ask,
            _ => None,
        }?;
        Some((ask, self.updated_at))
    }

    pub fn platform_id(&self, platform: &str) -> Option<&str> {
        match platform {
            "BUFF" => self.buff_id.as_deref(),
            "UU" => self.uu_id.as_deref(),
            "C5" => self.c5_id.as_deref(),
            _ => None,
        }
    }

    pub fn steam_bid_with_time(&self) -> Option<(i64, i64)> {
        let bid = self.steam_bid?;
        let at = self.steam_at.unwrap_or(self.updated_at);
        Some((bid, at))
    }

    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "cnName": self.cn_name,
            "updatedAt": self.updated_at,
            "steamAt": self.steam_at,
            "buffAsk": self.buff_ask,
            "buffBid": self.buff_bid,
            "buffId": self.buff_id,
            "uuAsk": self.uu_ask,
            "uuBid": self.uu_bid,
            "uuId": self.uu_id,
            "c5Ask": self.c5_ask,
            "c5Bid": self.c5_bid,
            "c5Id": self.c5_id,
            "steamAsk": self.steam_ask,
            "steamBid": self.steam_bid,
            "steamVolume": self.steam_volume,
            "steamNameId": self.steam_name_id,
            "fetchedAt": self.fetched_at,
            "url": item_url(&self.name),
        })
    }
}

pub fn parse_row(row: &Value, fetched_at: i64) -> Option<HangknifeItem> {
    let name = row["engName"].as_str()?.trim();
    if name.is_empty() {
        return None;
    }
    let updated_at = parse_iso_ts(&row["updateTime"])
        .or_else(|| parse_iso_ts(&row["steamUpdateDate"]))
        .unwrap_or(fetched_at);
    let steam_at = parse_iso_ts(&row["steamUpdateDate"]).or(Some(updated_at));
    let steam_volume = row["steamLatestTradeCount"]
        .as_i64()
        .filter(|n| (0..=1_000_000_000).contains(n));
    let steam_name_id = clean_id(&row["nameId"]);
    Some(HangknifeItem {
        name: name.to_owned(),
        cn_name: row["cnName"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        updated_at,
        steam_at,
        buff_ask: yuan_to_fen(&row["buffPrice"]),
        buff_bid: yuan_to_fen(&row["buffBuyerPrice"]),
        buff_id: clean_id(&row["buffId"]),
        uu_ask: yuan_to_fen(&row["uuPrice"]),
        uu_bid: yuan_to_fen(&row["uuBuyerPrice"]),
        uu_id: clean_id(&row["uupinId"]),
        c5_ask: yuan_to_fen(&row["c5Price"]),
        c5_bid: yuan_to_fen(&row["c5BuyerPrice"]),
        c5_id: clean_id(&row["c5Id"]),
        steam_ask: yuan_to_fen(&row["steamSellerPrice"]),
        steam_bid: yuan_to_fen(&row["steamBuyerPrice"]),
        steam_volume,
        steam_name_id,
        fetched_at,
    })
}

pub fn parse_response(v: &Value, fetched_at: i64) -> Result<Vec<HangknifeItem>, &'static str> {
    let rows = v["rows"].as_array().ok_or("挂刀网响应缺少 rows 字段")?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        if let Some(item) = parse_row(row, fetched_at) {
            out.push(item);
        }
    }
    Ok(out)
}

#[derive(Clone)]
pub struct HangknifeClient {
    client: Client,
}

impl HangknifeClient {
    pub fn new() -> Result<Self> {
        let client = Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(12))
            .user_agent("CaseRadar/0.5")
            .build()?;
        Ok(Self { client })
    }

    pub async fn fetch_batch(
        &self,
        names: &[String],
        fetched_at: i64,
    ) -> Result<Vec<HangknifeItem>, &'static str> {
        if names.is_empty() {
            return Ok(Vec::new());
        }
        let mut results = Vec::with_capacity(names.len());
        let mut last_err = None;
        for chunk in names.chunks(BATCH_SIZE) {
            let body = json!({
                "game": "csgo",
                "engNames": chunk,
                "limit": chunk.len().max(10),
                "offset": 1,
                "platform": ["BUFF", "UUPIN", "C5Game", "Steam"],
            });
            let mut resp = match self
                .client
                .post(API_URL)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::ACCEPT, "application/json")
                .json(&body)
                .send()
                .await
            {
                Ok(r) => r,
                Err(e) => {
                    last_err = Some(if e.is_timeout() {
                        "挂刀网请求超时"
                    } else if e.is_connect() {
                        "挂刀网连接失败"
                    } else {
                        "挂刀网网络错误"
                    });
                    continue;
                }
            };
            if !resp.status().is_success() {
                last_err = Some(match resp.status().as_u16() {
                    429 => "挂刀网限流，请稍后再试",
                    403 => "挂刀网拒绝访问",
                    _ => "挂刀网 HTTP 异常",
                });
                continue;
            }
            let mut bytes = Vec::new();
            let mut read_err = false;
            loop {
                match resp.chunk().await {
                    Ok(Some(c)) if bytes.len() + c.len() <= MAX_BODY_BYTES => {
                        bytes.extend_from_slice(&c);
                    }
                    Ok(Some(_)) => {
                        last_err = Some("挂刀网响应过大");
                        read_err = true;
                        break;
                    }
                    Err(_) => {
                        last_err = Some("挂刀网响应中断");
                        read_err = true;
                        break;
                    }
                    Ok(None) => break,
                }
            }
            if read_err {
                continue;
            }
            let parsed: Value = match serde_json::from_slice(&bytes) {
                Ok(v) => v,
                Err(_) => {
                    last_err = Some("挂刀网 JSON 格式异常");
                    continue;
                }
            };
            match parse_response(&parsed, fetched_at) {
                Ok(mut rows) => results.append(&mut rows),
                Err(e) => last_err = Some(e),
            }
        }
        if results.is_empty()
            && let Some(err) = last_err
        {
            return Err(err);
        }
        Ok(results)
    }

    pub async fn fetch_one(
        &self,
        name: &str,
        fetched_at: i64,
    ) -> Result<HangknifeItem, &'static str> {
        let mut items = self.fetch_batch(&[name.to_owned()], fetched_at).await?;
        let idx = items
            .iter()
            .position(|i| i.name == name)
            .ok_or("挂刀网未收录该商品")?;
        Ok(items.swap_remove(idx))
    }
}

#[derive(Default, Clone)]
pub struct HangknifeCache {
    pub items: HashMap<String, HangknifeItem>,
    pub last_ok: Option<i64>,
    pub last_attempt: Option<i64>,
    pub last_error: Option<String>,
    pub enabled: bool,
}

impl HangknifeCache {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            ..Default::default()
        }
    }

    pub fn upsert(&mut self, rows: Vec<HangknifeItem>, now: i64) {
        for item in rows {
            self.items.insert(item.name.clone(), item);
        }
        self.last_ok = Some(now);
        self.last_attempt = Some(now);
        self.last_error = None;
    }

    pub fn upsert_one(&mut self, item: HangknifeItem) {
        self.items.insert(item.name.clone(), item);
    }

    pub fn fail(&mut self, err: &str, now: i64) {
        self.last_attempt = Some(now);
        self.last_error = Some(err.to_owned());
    }

    pub fn get(&self, name: &str) -> Option<&HangknifeItem> {
        self.items.get(name)
    }

    pub fn summary(&self) -> Value {
        let total = self.items.len();
        let with_bid = self.items.values().filter(|i| i.steam_bid.is_some()).count();
        let with_buff = self.items.values().filter(|i| i.buff_ask.is_some()).count();
        let with_uu = self.items.values().filter(|i| i.uu_ask.is_some()).count();
        let with_c5 = self.items.values().filter(|i| i.c5_ask.is_some()).count();
        let latest_steam_at = self
            .items
            .values()
            .filter_map(|i| i.steam_at)
            .max();
        json!({
            "enabled": self.enabled,
            "count": total,
            "withSteamBid": with_bid,
            "withBuff": with_buff,
            "withUu": with_uu,
            "withC5": with_c5,
            "lastOk": self.last_ok,
            "lastAttempt": self.last_attempt,
            "latestSteamAt": latest_steam_at,
            "error": self.last_error,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_direct_links() {
        assert_eq!(
            item_url("Dreams & Nightmares Case"),
            "https://www.hangknife.com/#/ItemPage?marketHashName=Dreams%20%26%20Nightmares%20Case"
        );
        assert_eq!(
            item_url("AK-47 | Wintergreen (Field-Tested)"),
            "https://www.hangknife.com/#/ItemPage?marketHashName=AK-47%20%7C%20Wintergreen%20%28Field-Tested%29"
        );
        assert_eq!(
            steam_item_url("Kilowatt Case"),
            "https://steamcommunity.com/market/listings/730/Kilowatt%20Case"
        );
    }

    #[test]
    fn parses_live_shape_and_float_edge_cases() {
        let sample = json!({
            "total": 2,
            "rows": [
                {
                    "engName": "Dreams & Nightmares Case",
                    "cnName": "梦魇武器箱",
                    "buffPrice": 4.16,
                    "buffBuyerPrice": 4.1,
                    "buffId": "886606",
                    "uuPrice": 5.21,
                    "uuBuyerPrice": null,
                    "uupinId": "101422",
                    "c5Price": 4.36,
                    "c5BuyerPrice": null,
                    "c5Id": "958462059753508864",
                    "steamSellerPrice": 5.44,
                    "steamBuyerPrice": 5.1,
                    "steamLatestTradeCount": 149276,
                    "steamUpdateDate": "2026-12-22T02:25:25.000+00:00",
                    "updateTime": "2026-12-22T02:51:31.000+00:00",
                    "nameId": 176288467
                },
                {
                    "engName": "Test Zero",
                    "buffPrice": 0,
                    "steamBuyerPrice": null,
                    "buffId": "bad?id",
                    "updateTime": "2026-12-22T02:51:31.000+00:00"
                }
            ]
        });
        let rows = parse_response(&sample, 1797908000).unwrap();
        assert_eq!(rows.len(), 2);
        let d = &rows[0];
        assert_eq!(d.buff_ask, Some(416));
        assert_eq!(d.buff_bid, Some(410));
        assert_eq!(d.buff_id.as_deref(), Some("886606"));
        assert_eq!(d.uu_ask, Some(521));
        assert_eq!(d.uu_id.as_deref(), Some("101422"));
        assert_eq!(d.c5_ask, Some(436));
        assert_eq!(d.c5_id.as_deref(), Some("958462059753508864"));
        assert_eq!(d.steam_ask, Some(544));
        assert_eq!(d.steam_bid, Some(510));
        assert_eq!(d.steam_volume, Some(149276));
        assert_eq!(d.steam_name_id.as_deref(), Some("176288467"));
        assert!(d.updated_at > d.steam_at.unwrap());
        assert_eq!(yuan_to_fen(&json!(0.29)), Some(29));
        assert_eq!(yuan_to_fen(&json!(0.0)), None);
        assert_eq!(yuan_to_fen(&json!(-1.0)), None);
        assert!(rows[1].buff_ask.is_none());
        assert!(rows[1].buff_id.is_none());
        assert!(rows[1].steam_bid.is_none());
    }
}
