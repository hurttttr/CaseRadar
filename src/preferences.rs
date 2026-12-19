use crate::{
    channels::{Channel, Config},
    steamdt::Source,
};
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};

fn read(db: &Connection, key: &str) -> Result<Option<Value>> {
    let raw: Option<String> = db
        .query_row("SELECT value FROM service_state WHERE key=?", [key], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(raw.map(|s| serde_json::from_str(&s)).transpose()?)
}
fn write(db: &Connection, key: &str, v: &Value) -> Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO service_state VALUES (?,?)",
        [key, &v.to_string()],
    )?;
    Ok(())
}

pub fn source(db: &Connection) -> Result<Source> {
    let mut src = Source::new()?;
    if let Some(v) = read(db, "web_source")? {
        if let Some(k) = v["key"].as_str() {
            src.replace_key(k)?;
        }
        src.automatic = v["automatic"] != false;
        let minutes = v["minutes"].as_i64().unwrap_or_default();
        src.floor = v["floor"].as_i64().unwrap_or_default();
        ensure!(
            (1..=1440).contains(&minutes) && (60..=86400).contains(&src.floor),
            "采集周期应为 1 至 1440 分钟，最小间隔应为 60 至 86400 秒"
        );
        src.interval = (minutes * 60).max(src.floor);
        src.verified = v["verified"] == true;
        let mut fees: Vec<Option<i64>> = serde_json::from_value(v["fees"].clone())?;
        if fees.len() == 2 {
            // Legacy panels shipped with two unset fee fields.
            if fees == [None, None] {
                src.verified = false;
                fees.fill(Some(0));
            }
            fees.push(Some(0));
        }
        src.fees = fees
            .try_into()
            .map_err(|_| anyhow::anyhow!("需配置三个平台的买入费用"))?;
        ensure!(
            src.fees.iter().flatten().all(|f| (0..=100000).contains(f)),
            "手续费应为 0 至 100000 分"
        );
        ensure!(
            src.fees.iter().all(|v| v.is_none_or(|n| n == 0))
                || v["verified"] == true
                || src.fees == crate::monitor::rules(),
            "请先确认人民币报价和手续费"
        );
    }
    Ok(src)
}
pub fn summary(db: &Connection, src: &Source) -> Result<Value> {
    let v = read(db, "web_source")?.unwrap_or_default();
    Ok(
        json!({"automatic":src.automatic,"webKey":v["key"].is_string(),"configured":src.configured(),
        "minutes":v["minutes"].as_i64().unwrap_or((src.interval+59)/60),"floor":src.floor,"fees":src.fees,"verified":src.verified,
        "channels":rows(db)?.iter().map(|c|json!({"id":c["id"],"kind":c["kind"]})).collect::<Vec<_>>() }),
    )
}
pub fn onboarding(db: &Connection) -> Result<Option<String>> {
    Ok(db
        .query_row(
            "SELECT value FROM service_state WHERE key='onboarding'",
            [],
            |r| r.get(0),
        )
        .optional()?)
}
pub fn save(db: &mut Connection, previous: &Source, mut v: Value, now: i64) -> Result<Source> {
    let tx = db.transaction()?;
    ensure!(v.is_object(), "配置格式无效");
    if v["onboarding"] == true {
        ensure!(
            onboarding(&tx)?.as_deref() == Some("source"),
            "引导进度已变化，请刷新"
        );
        let defaults = summary(&tx, previous)?;
        v = json!({"key":v["key"],"automatic":v["automatic"],"minutes":v["minutes"],"floor":defaults["floor"],"fees":previous.fees,"verified":previous.verified});
        ensure!(
            v["automatic"].is_boolean() && v["key"].is_string(),
            "请确认采集设置"
        );
        ensure!(
            v["automatic"] != true || previous.configured() || v["key"] != "",
            "开启自动采集前请填写 SteamDT 密钥"
        );
        tx.execute(
            "UPDATE service_state SET value='channels' WHERE key='onboarding'",
            [],
        )?;
    }
    if v["reset"] == true {
        tx.execute("DELETE FROM service_state WHERE key='web_source'", [])?;
    } else {
        if v["key"] == "" {
            v["key"] = read(&tx, "web_source")?.unwrap_or_default()["key"].take();
        }
        ensure!(v["key"].is_null() || v["key"].is_string(), "密钥格式无效");
        write(&tx, "web_source", &v)?;
    }
    let src = source(&tx)?;
    if src.fees != previous.fees || src.verified != previous.verified || !src.configured() {
        tx.execute("DELETE FROM live_items", [])?;
        tx.execute("DELETE FROM streaks", [])?;
    }
    if src.configured() {
        crate::monitor::setup(&tx)?;
        crate::review::initialize(&tx, now, src.interval)?;
    }
    // Preserve provider backoff and the minimum time between requests.
    tx.execute("UPDATE poll_control SET allowed_at=max(allowed_at,coalesce((SELECT max(finished) FROM poll_runs)+?,0))",[src.floor])?;
    tx.execute("UPDATE poll_control SET next_at=max(allowed_at,CASE WHEN failures=0 THEN coalesce((SELECT max(started) FROM poll_runs)+?,0) ELSE next_at END)",[src.interval])?;
    tx.commit()?;
    Ok(src)
}
fn rows(db: &Connection) -> Result<Vec<Value>> {
    Ok(serde_json::from_value(
        read(db, "web_channels")?.unwrap_or(json!([])),
    )?)
}
pub fn channels(db: &Connection) -> Result<Config> {
    let mut cfg = Config::load();
    for row in rows(db)? {
        let c = Channel::from_web(&row)?;
        if cfg.get(&c.id).is_some() {
            cfg.error = Some("渠道编号冲突，优先使用文件配置".into());
        } else {
            cfg.channels.push(c);
        }
    }
    Ok(cfg)
}
pub fn channel(db: &mut Connection, mut v: Value) -> Result<Value> {
    let tx = db.transaction()?;
    let mut list = rows(&tx)?;
    let old = list.len();
    list.retain(|r| r["id"] != v["id"]);
    if v["remove"] == true {
        ensure!(old != list.len(), "找不到网页渠道");
    } else {
        ensure!(v.is_object(), "渠道格式无效");
        ensure!(
            (old != list.len()) == (v["replace"] == true),
            "渠道编号重复或已删除，请刷新"
        );
        v["enabled"] = json!(true);
        let c = Channel::from_web(&v)?;
        let files = Config::load();
        ensure!(files.get(&c.id).is_none(), "编号已被配置文件使用");
        ensure!(list.len() + files.channels.len() < 24, "最多配置 24 个渠道");
        list.push(v);
    }
    write(&tx, "web_channels", &json!(list))?;
    crate::notify::sync(&tx, &channels(&tx)?, false)?;
    tx.commit()?;
    Ok(json!(true))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn persist_mask_and_restore() -> Result<()> {
        let mut db = Connection::open_in_memory()?;
        crate::db::init(&db)?;
        let initial = source(&db)?;
        let mut v = json!({"key":"private-test-token","minutes":2,"floor":180,"fees":[0,null],"verified":true,"automatic":false});
        let saved = save(&mut db, &initial, v.clone(), 1800000000)?;
        assert!(saved.configured() && !saved.automatic);
        assert_eq!(saved.interval, 180);
        assert_eq!(source(&db)?.fees, [Some(0), None, Some(0)]);
        v["key"] = json!("");
        v["minutes"] = json!(4);
        let changed = save(&mut db, &saved, v.clone(), 1800000001)?;
        assert_eq!(changed.interval, 240);
        let public = summary(&db, &changed)?;
        assert_eq!(public["webKey"], true);
        assert!(!public.to_string().contains("private-test-token"));
        v["fees"] = json!([1, null, 0]);
        v["verified"] = json!(false);
        assert!(save(&mut db, &changed, v.clone(), 1800000002).is_err());
        v["verified"] = json!(true);
        v["floor"] = json!(59);
        assert!(save(&mut db, &changed, v, 1800000002).is_err());
        assert_eq!(summary(&db, &source(&db)?)?, public);
        let reset = save(&mut db, &changed, json!({"reset":true}), 1800000003)?;
        assert_eq!(reset.configured(), initial.configured());
        assert_eq!(reset.interval, initial.interval);
        Ok(())
    }
    #[test]
    fn web_channels_are_write_only_and_cannot_read_files() -> Result<()> {
        let mut db = Connection::open_in_memory()?;
        crate::db::init(&db)?;
        let spec = json!({"id":"web-test","kind":"webhook","data":{"url":"https://example.invalid/private-token"}});
        channel(&mut db, spec.clone())?;
        assert!(channel(&mut db, spec).is_err());
        assert!(
            channel(
                &mut db,
                json!({"id":"web-test","replace":true,"kind":"bark","url_file":"file","data":{}})
            )
            .is_err()
        );
        assert_eq!(channels(&db)?.get("web-test").unwrap().kind, "webhook");
        assert!(
            !summary(&db, &source(&db)?)?
                .to_string()
                .contains("private-token")
        );
        channel(&mut db, json!({"id":"web-test","remove":true}))?;
        assert!(channels(&db)?.get("web-test").is_none());
        Ok(())
    }
}
