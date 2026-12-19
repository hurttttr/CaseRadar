use crate::web::{App, Error, Reply};
use anyhow::{Context, Result, ensure};
use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use ring::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

const CAPTURED_KEY: &str = "qq_captured_openids";

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn from_hex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if s.is_empty() || s.len() % 2 != 0 {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

/// Official QQ Bot Ed25519 seed derivation: repeat secret until >= 32 bytes, then truncate to 32.
fn keypair(secret: &str) -> Result<Ed25519KeyPair> {
    let raw = secret.as_bytes();
    ensure!(!raw.is_empty(), "BotSecret 不能为空");
    let mut buf = Vec::with_capacity(32);
    while buf.len() < 32 {
        buf.extend_from_slice(raw);
    }
    let mut seed = [0u8; 32];
    seed.copy_from_slice(&buf[..32]);
    Ed25519KeyPair::from_seed_unchecked(&seed).map_err(|_| anyhow::anyhow!("无法初始化 Ed25519 密钥"))
}

pub fn sign_validation(secret: &str, event_ts: &str, plain_token: &str) -> Result<String> {
    let kp = keypair(secret)?;
    let msg = format!("{event_ts}{plain_token}");
    Ok(to_hex(kp.sign(msg.as_bytes()).as_ref()))
}

pub fn verify_signature(secret: &str, timestamp: &str, body: &[u8], sig_hex: &str) -> bool {
    if timestamp.is_empty() || sig_hex.is_empty() {
        return false;
    }
    let Ok(kp) = keypair(secret) else {
        return false;
    };
    let Some(sig) = from_hex(sig_hex) else {
        return false;
    };
    let mut msg = Vec::with_capacity(timestamp.len() + body.len());
    msg.extend_from_slice(timestamp.as_bytes());
    msg.extend_from_slice(body);
    let pk = UnparsedPublicKey::new(&ED25519, kp.public_key().as_ref());
    pk.verify(&msg, &sig).is_ok()
}

pub fn extract_event(payload: &Value) -> Option<(String, String, String)> {
    let event_type = payload["t"].as_str().unwrap_or("").trim();
    let d = &payload["d"];
    let (kind, openid) = match event_type {
        "C2C_MESSAGE_CREATE" => (
            "users",
            d["author"]["user_openid"]
                .as_str()
                .or_else(|| d["openid"].as_str()),
        ),
        "GROUP_AT_MESSAGE_CREATE" | "GROUP_MSG_RECEIVE" | "GROUP_ADD_ROBOT" => {
            ("groups", d["group_openid"].as_str())
        }
        "FRIEND_ADD" | "C2C_MSG_RECEIVE" => (
            "users",
            d["openid"]
                .as_str()
                .or_else(|| d["author"]["user_openid"].as_str()),
        ),
        _ => return None,
    };
    let id = openid?.trim();
    if id.is_empty() || id.len() > 128 {
        return None;
    }
    Some((kind.to_owned(), id.to_owned(), event_type.to_owned()))
}

pub fn list_captured(db: &Connection) -> Result<Vec<Value>> {
    let raw: Option<String> = db
        .query_row(
            "SELECT value FROM service_state WHERE key=?",
            [CAPTURED_KEY],
            |r| r.get(0),
        )
        .optional()?;
    Ok(raw
        .map(|s| serde_json::from_str(&s))
        .transpose()?
        .unwrap_or_default())
}

pub fn record_captured(
    db: &Connection,
    channel_id: &str,
    kind: &str,
    openid: &str,
    event_type: &str,
    at: i64,
) -> Result<()> {
    let mut list = list_captured(db)?;
    list.retain(|r| !(r["channelId"] == channel_id && r["kind"] == kind && r["openid"] == openid));
    list.insert(
        0,
        json!({
            "channelId": channel_id,
            "kind": kind,
            "openid": openid,
            "event": event_type,
            "at": at,
        }),
    );
    list.truncate(30);
    db.execute(
        "INSERT OR REPLACE INTO service_state VALUES (?,?)",
        [CAPTURED_KEY, &serde_json::to_string(&list)?],
    )?;
    Ok(())
}

pub fn clear_captured(db: &Connection) -> Result<()> {
    db.execute("DELETE FROM service_state WHERE key=?", [CAPTURED_KEY])?;
    Ok(())
}

pub fn bind_openid(db: &mut Connection, v: &Value) -> Result<Value> {
    let channel_id = v["channelId"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .context("缺少渠道编号")?;
    let openid = v["openid"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 128)
        .context("缺少 openid")?;
    let target_type = v["kind"].as_str().unwrap_or("users");
    ensure!(matches!(target_type, "users" | "groups"), "目标类型无效");

    let tx = db.transaction()?;
    let raw: Option<String> = tx
        .query_row(
            "SELECT value FROM service_state WHERE key='web_channels'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let mut list: Vec<Value> = raw
        .map(|s| serde_json::from_str(&s))
        .transpose()?
        .unwrap_or_default();
    let row = list
        .iter_mut()
        .find(|c| c["id"] == channel_id && c["kind"] == "qq_official")
        .context("未找到对应的网页 QQ 官方机器人渠道")?;
    row["target_type"] = json!(target_type);
    row["data"]["target"] = json!(openid);
    let _ = crate::channels::Channel::from_web(row)?;
    tx.execute(
        "INSERT OR REPLACE INTO service_state VALUES ('web_channels',?)",
        [serde_json::to_string(&list)?],
    )?;
    crate::notify::sync(&tx, &crate::preferences::channels(&tx)?, false)?;
    tx.commit()?;
    Ok(json!(true))
}

pub async fn health() -> impl IntoResponse {
    Json(json!({"ok": true, "service": "caseradar-qq-webhook"}))
}

pub async fn receive(
    State(app): State<App>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> std::result::Result<Response, Error> {
    let channel_id = id.clone();
    let secret = app
        .execute(move |s| {
            let cfg = crate::preferences::channels(&s.db)?;
            let Some(c) = cfg.get(&channel_id).filter(|c| c.kind == "qq_official") else {
                return Ok(None);
            };
            Ok(c.data["secret"].as_str().map(str::to_owned))
        })
        .await?
        .ok_or_else(|| (StatusCode::NOT_FOUND, "未找到 QQ 官方机器人渠道".into()))?;

    let payload: Value = serde_json::from_slice(&body)
        .map_err(|_| (StatusCode::BAD_REQUEST, "请求体不是有效 JSON".into()))?;

    // Official callback URL validation (op: 13)
    if payload["op"].as_u64() == Some(13) {
        let plain_token = payload["d"]["plain_token"].as_str().unwrap_or("");
        let event_ts = payload["d"]["event_ts"].as_str().unwrap_or("");
        let signature = sign_validation(&secret, event_ts, plain_token)
            .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "签名失败".into()))?;
        return Ok(Json(json!({
            "plain_token": plain_token,
            "signature": signature,
        }))
        .into_response());
    }

    // All non-validation callbacks MUST pass Ed25519 signature verification.
    let sig_hex = headers
        .get("x-signature-ed25519")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let ts = headers
        .get("x-signature-timestamp")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !verify_signature(&secret, ts, &body, sig_hex) {
        return Err((StatusCode::UNAUTHORIZED, "签名校验失败".into()));
    }

    if let Some((kind, openid, event_type)) = extract_event(&payload) {
        let cid = id.clone();
        let _ = app
            .execute(move |s| {
                record_captured(&s.db, &cid, &kind, &openid, &event_type, now())
            })
            .await;
    }

    Ok(Json(json!({"op": 12})).into_response())
}

pub async fn get_captured(State(app): State<App>) -> Reply {
    app.run(|s| Ok(json!({"items": list_captured(&s.db)?}))).await
}

pub async fn bind(State(app): State<App>, Json(v): Json<Value>) -> Reply {
    app.run(move |s| bind_openid(&mut s.db, &v)).await
}

pub async fn clear(State(app): State<App>) -> Reply {
    app.run(|s| {
        clear_captured(&s.db)?;
        Ok(json!(true))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ed25519_validation_and_event_verify_roundtrip() -> Result<()> {
        let secret = "short_secret";
        let sig = sign_validation(secret, "1725442341", "Arq0D5A61EgUu4OxUvOp")?;
        assert_eq!(sig.len(), 128);
        assert!(verify_signature(
            secret,
            "1725442341",
            b"Arq0D5A61EgUu4OxUvOp",
            &sig
        ));
        assert!(!verify_signature(secret, "1725442341", b"tampered", &sig));
        assert!(!verify_signature("other", "1725442341", b"Arq0D5A61EgUu4OxUvOp", &sig));
        Ok(())
    }

    #[test]
    fn extracts_c2c_and_group_events() {
        let c2c = json!({"t":"C2C_MESSAGE_CREATE","d":{"author":{"user_openid":"USER_OPENID_1"}}});
        assert_eq!(
            extract_event(&c2c),
            Some(("users".into(), "USER_OPENID_1".into(), "C2C_MESSAGE_CREATE".into()))
        );
        let grp = json!({"t":"GROUP_AT_MESSAGE_CREATE","d":{"group_openid":"GROUP_OPENID_9"}});
        assert_eq!(
            extract_event(&grp),
            Some(("groups".into(), "GROUP_OPENID_9".into(), "GROUP_AT_MESSAGE_CREATE".into()))
        );
        let unknown = json!({"t":"READY","d":{}});
        assert_eq!(extract_event(&unknown), None);
    }

    #[test]
    fn records_and_deduplicates_captured_openids() -> Result<()> {
        let db = Connection::open_in_memory()?;
        crate::db::init(&db)?;
        record_captured(&db, "qq1", "users", "u1", "C2C_MESSAGE_CREATE", 100)?;
        record_captured(&db, "qq1", "groups", "g1", "GROUP_AT_MESSAGE_CREATE", 101)?;
        record_captured(&db, "qq1", "users", "u1", "FRIEND_ADD", 102)?;
        let list = list_captured(&db)?;
        assert_eq!(list.len(), 2);
        assert_eq!(list[0]["openid"], "u1");
        assert_eq!(list[0]["event"], "FRIEND_ADD");
        clear_captured(&db)?;
        assert!(list_captured(&db)?.is_empty());
        Ok(())
    }
}
