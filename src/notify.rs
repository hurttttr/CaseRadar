use crate::analytics::{boundary, summary};
use crate::channels::{Config, KINDS, Outcome, QQ_WARNING};
use anyhow::{Context, Result, ensure};
use chrono::{Datelike, Timelike};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
pub fn sync(db: &Connection, cfg: &Config, boot: bool) -> Result<()> {
    let mut stmt = db.prepare("SELECT id,fp FROM channels")?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, fp) in rows {
        if cfg.get(&id).is_none_or(|c| c.fingerprint != fp) {
            cancel(db, &id)?;
            db.execute("DELETE FROM channels WHERE id=?", [id])?;
        }
    }
    for c in &cfg.channels {
        db.execute("INSERT INTO channels(id,fp,kind,mask,shared,allowed) VALUES (?,?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET allowed=excluded.allowed,active=active AND excluded.allowed WHERE allowed<>excluded.allowed",params![c.id,c.fingerprint,c.kind,c.mask(),c.group,c.enabled])?;
        if !c.enabled {
            db.execute("UPDATE deliveries SET state='已取消' WHERE channel=? AND state='等待' AND event NOT LIKE 'test:%'",[&c.id])?;
        }
    }
    if boot {
        db.execute(
            "UPDATE deliveries SET state='状态未知' WHERE state='发送中'",
            [],
        )?;
    }
    Ok(())
}
fn cancel(db: &Connection, id: &str) -> Result<()> {
    db.execute(
        "UPDATE deliveries SET state='已取消' WHERE channel=? AND state IN ('等待','发送中')",
        [id],
    )?;
    Ok(())
}
pub fn status(db: &Connection, cfg: &Config) -> Result<Value> {
    let mut stmt=db.prepare("SELECT id,kind,mask,allowed,verified,active,state,tested,last_ok,events,priority,quiet_start,quiet_end,shared FROM channels ORDER BY priority,id")?;
    let mut channels = vec![];
    let mut rs = stmt.query([])?;
    while let Some(r) = rs.next()? {
        let events: Value = serde_json::from_str(&r.get::<_, String>(9)?)?;
        channels.push(json!({"id":r.get::<_,String>(0)?,"kind":r.get::<_,String>(1)?,"mask":r.get::<_,String>(2)?,
 "allowed":r.get::<_,bool>(3)?,"verified":r.get::<_,bool>(4)?,"active":r.get::<_,bool>(5)?,"state":r.get::<_,String>(6)?,"tested":r.get::<_,i64>(7)?,"last":r.get::<_,i64>(8)?,"events":events,"priority":r.get::<_,i64>(10)?,"start":r.get::<_,i64>(11)?,"end":r.get::<_,i64>(12)?,"group":r.get::<_,bool>(13)?}));
    }
    let mut logs=db.prepare("SELECT e.at,e.kind,e.title,e.body,d.channel,d.state,d.next,d.attempts FROM notify_events e LEFT JOIN deliveries d ON e.id=d.event ORDER BY e.at DESC,d.rank LIMIT 60")?;
    let recent=logs.query_map([],|r|Ok(json!({"at":r.get::<_,i64>(0)?,"kind":r.get::<_,String>(1)?,"title":r.get::<_,String>(2)?,"text":r.get::<_,String>(3)?,"channel":r.get::<_,Option<String>>(4)?,"state":r.get::<_,Option<String>>(5)?,"next":r.get::<_,Option<i64>>(6)?,"attempts":r.get::<_,Option<i64>>(7)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(
        json!({"channels":channels,"logs":recent,"warning":QQ_WARNING,"error":cfg.error,"policy":state(db,"policy")?}),
    )
}
fn state(db: &Connection, key: &str) -> Result<String> {
    Ok(
        db.query_row("SELECT value FROM service_state WHERE key=?", [key], |r| {
            r.get(0)
        })?,
    )
}
pub fn action(db: &mut Connection, action: &str, v: &Value, now: i64) -> Result<Value> {
    let tx = db.transaction()?;
    let id = v["id"].as_str().context("请选择登记的渠道")?;
    let (mask, shared, allowed, verified, st, tested, fp): (
        String,
        bool,
        bool,
        bool,
        String,
        i64,
        String,
    ) = tx
        .query_row(
            "SELECT mask,shared,allowed,verified,state,tested,fp FROM channels WHERE id=?",
            [id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            },
        )
        .optional()?
        .context("渠道未配置")?;
    ensure!(v["mask"] == mask, "收件目标已变更，请刷新");
    match action {
        "test" => {
            ensure!(now - tested >= 60, "每个渠道每分钟仅允许一次测试");
            cancel(&tx, id)?;
            let key = format!("test:{id}:{now}");
            tx.execute("INSERT INTO notify_events VALUES (?,'test',?,'CaseRadar 通知测试','这是一条手动测试消息。收到后请回到面板确认。',NULL,?,'fallback')",params![key,now,now+120])?;
            tx.execute("INSERT INTO deliveries(event,channel,fp,rank,state,next,updated) VALUES (?,?,?,0,'等待',?,?)",params![key,id,fp,now,now])?;
            tx.execute(
                "UPDATE channels SET state='等待测试',verified=0,active=0,tested=? WHERE id=?",
                params![now, id],
            )?;
        }
        "confirm" => {
            ensure!(
                st == "平台已接受" && v["tested"] == tested && now - tested <= 86400,
                "请先发送并确认近期测试消息"
            );
            tx.execute(
                "UPDATE channels SET verified=1,state='本人已确认' WHERE id=?",
                [id],
            )?;
        }
        "revoke" => {
            cancel(&tx, id)?;
            tx.execute(
                "UPDATE channels SET verified=0,active=0,state='待测试' WHERE id=?",
                [id],
            )?;
        }
        "routes" => {
            let events = v["events"].as_array().context("缺少订阅列表")?;
            for k in events {
                let k = k.as_str().unwrap_or("");
                ensure!(
                    KINDS.contains(&k) && (!shared || matches!(k, "deal" | "priority")),
                    "群组仅允许折扣提醒"
                );
            }
            let active = v["active"].as_bool().context("请选择开关")?;
            ensure!(
                !active || (allowed && verified && !events.is_empty()),
                "需在文件启用、本人确认并选择订阅"
            );
            let int = |k: &str, max| {
                v[k].as_i64()
                    .filter(|n| (0..=max).contains(n))
                    .context("顺序或静默时间无效")
            };
            let policy = v["policy"].as_str().unwrap_or("");
            ensure!(matches!(policy, "fallback" | "all"), "投递模式无效");
            tx.execute(
                "UPDATE service_state SET value=? WHERE key='policy'",
                [policy],
            )?;
            cancel(&tx, id)?;
            tx.execute("UPDATE channels SET active=?,events=?,priority=?,quiet_start=?,quiet_end=? WHERE id=?",params![active,v["events"].to_string(),int("priority",999)?,int("start",23)?,int("end",23)?,id])?;
        }
        _ => anyhow::bail!("无效操作"),
    }
    tx.commit()?;
    Ok(json!(true))
}
pub fn event(
    db: &Connection,
    key: &str,
    kind: &str,
    now: i64,
    title: &str,
    body: &str,
    reference: Option<i64>,
) -> Result<()> {
    let policy = state(db, "policy")?;
    let expiry = now
        + if matches!(kind, "deal" | "priority") {
            1800
        } else {
            86400
        };
    if db.execute(
        "INSERT OR IGNORE INTO notify_events VALUES (?,?,?,?,?,?,?,?)",
        params![key, kind, now, title, body, reference, expiry, policy],
    )? == 0
    {
        return Ok(());
    }
    db.execute(
        "INSERT INTO deliveries(event,channel,fp,rank,state,next,updated)
 SELECT ?1,id,fp,row_number() OVER (ORDER BY priority,id),'等待',?2,?2 FROM channels
 WHERE allowed AND active AND verified AND EXISTS(SELECT 1 FROM json_each(events) WHERE value=?3)
 AND (NOT shared OR ?3 IN ('deal','priority'))",
        params![key, now, kind],
    )?;
    Ok(())
}

pub fn generate(db: &Connection, now: i64) -> Result<()> {
    let mut deals=db.prepare("SELECT a.id,a.at,i.market_hash_name,a.snapshot FROM alerts a JOIN items i ON a.item=i.id WHERE at>? AND NOT EXISTS(SELECT 1 FROM notify_members WHERE alert=a.id) ORDER BY a.at,a.id")?;
    let mut rs = deals.query([now - 1800])?;
    while let Some(r) = rs.next()? {
        let id: i64 = r.get(0)?;
        let snap: Value = serde_json::from_str(&r.get::<_, String>(3)?)?;
        let best = &snap["best"];
        let target = snap["target"].as_i64().unwrap_or(7000);
        let eff_bp = snap["effectiveRatioBp"].as_i64().unwrap_or_else(|| {
            let c = best["cost"].as_i64().unwrap_or(0);
            let n = best["net"].as_i64().unwrap_or(1);
            crate::strategy::ratio_bp(c, n).unwrap_or(10000)
        });
        let priority = eff_bp <= target.saturating_sub(200);
        let time = best["at"]
            .as_i64()
            .unwrap_or(now)
            .min(snap["steamAt"].as_i64().unwrap_or(now));
        let fc_suffix = best["forecastRatio"]
            .as_str()
            .map(|r| format!("（7日预测 {r} 折）"))
            .unwrap_or_default();
        let qty_suffix = snap["sizing"]["qty"]
            .as_i64()
            .map(|q| format!(" · 凑额约 {q} 件"))
            .unwrap_or_default();
        let body = format!(
            "{} · {} 折{}{} · {} · 单件估算，请手动核价",
            r.get::<_, String>(2)?,
            best["ratio"].as_str().unwrap_or("—"),
            fc_suffix,
            qty_suffix,
            crate::pricing::local(time)
        );
        let direct = snap["source"] == "steam-direct";
        let body = if direct {
            format!(
                "{} · {} · 买入 ¥{:.2} · 预计净到 ¥{:.2}\n{}",
                body,
                best["platform"].as_str().unwrap_or(""),
                best["cost"].as_i64().unwrap_or_default() as f64 / 100.,
                best["net"].as_i64().unwrap_or_default() as f64 / 100.,
                best["url"].as_str().unwrap_or("")
            )
        } else {
            body
        };
        let at: i64 = r.get(1)?;
        let existing = if priority {
            None
        } else {
            db.query_row("SELECT id FROM notify_events WHERE kind='deal' AND title='折扣达标' AND at<=?1 AND at>?1-300 AND NOT EXISTS(SELECT 1 FROM deliveries WHERE event=notify_events.id AND attempts>0) ORDER BY at DESC LIMIT 1",[at],|r|r.get::<_,String>(0)).optional()?
        };
        let key = existing.unwrap_or_else(|| format!("alert:{id}"));
        event(
            db,
            &key,
            if priority { "priority" } else { "deal" },
            at,
            if priority {
                "优质达标"
            } else {
                "折扣达标"
            },
            &body,
            Some(id),
        )?;
        db.execute(
            "INSERT INTO notify_members VALUES(?,?,?)",
            params![id, key, body],
        )?;
        if !priority {
            db.execute("UPDATE deliveries SET next=(SELECT at+300 FROM notify_events WHERE id=?1) WHERE event=?1 AND attempts=0",[&key])?;
            db.execute("UPDATE notify_events SET body=(SELECT group_concat(line,char(10)) FROM notify_members WHERE event=?1) WHERE id=?1",[&key])?;
        }
    }
    let mut due=db.prepare("SELECT l.id,l.available,i.market_hash_name FROM lots l JOIN items i ON i.id=l.item WHERE available<=? AND qty>COALESCE((SELECT SUM(qty) FROM sales WHERE lot=l.id AND state!='cancelled'),0) AND NOT EXISTS(SELECT 1 FROM notify_events WHERE id='due:'||l.id||':'||l.available)")?;
    let mut rs = due.query([now])?;
    while let Some(r) = rs.next()? {
        let id: i64 = r.get(0)?;
        event(
            db,
            &format!("due:{id}:{}", r.get::<_, i64>(1)?),
            "due",
            now,
            "库存到期",
            &format!(
                "{} · 批次 #{id} 请前往库存核对可售数量",
                r.get::<_, String>(2)?
            ),
            Some(id),
        )?;
    }
    let (failed, healthy): (bool, bool) = db.query_row(
        "SELECT failures>=3 OR paused!='',failures=0 AND paused='' FROM poll_control",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let prev = state(db, "incident")?;
    if failed && prev == "ok" || healthy && prev != "ok" {
        event(
            db,
            &format!("source:{now}:{failed}"),
            "fault",
            now,
            "行情源状态",
            if failed {
                "采集持续异常，请检查行情源"
            } else {
                "行情采集已恢复"
            },
            None,
        )?;
        db.execute(
            "UPDATE service_state SET value=? WHERE key='incident'",
            [if failed { "failed" } else { "ok" }],
        )?;
    }
    let date = chrono::DateTime::from_timestamp(now + 28800, 0).unwrap();
    if date.hour() >= 9 {
        for (kind, enabled, title) in [
            ("weekly", date.weekday() == chrono::Weekday::Mon, "上周报告"),
            ("monthly", date.day() == 1, "上月报告"),
        ] {
            if !enabled {
                continue;
            }
            let end = boundary(now);
            let key = format!("{kind}:{end}");
            if db.query_row(
                "SELECT EXISTS(SELECT 1 FROM notify_events WHERE id=?)",
                [&key],
                |r| r.get::<_, bool>(0),
            )? {
                continue;
            }
            let start = if kind == "weekly" {
                end - 7 * 86400
            } else {
                end - i64::from((date - chrono::Duration::days(1)).day()) * 86400
            };
            event(db, &key, kind, now, title, &summary(db, start, end)?, None)?;
        }
    }
    Ok(())
}

fn silent(now: i64, start: i64, end: i64) -> i64 {
    let today = boundary(now);
    let h = (now - today) / 3600;
    if start < end && h >= start && h < end || start > end && h < end {
        today + end * 3600
    } else if start > end && h >= start {
        today + 86400 + end * 3600
    } else {
        now
    }
}
fn valid(db: &Connection, kind: &str, id: Option<i64>, now: i64) -> Result<bool> {
    match kind{
 "due"=>Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM lots WHERE id=? AND available<=? AND qty>COALESCE((SELECT sum(qty) FROM sales WHERE lot=lots.id AND state!='cancelled'),0))",params![id,now],|r|r.get(0))?),
 "deal"|"priority"=>{
 let direct:Option<bool>=db.query_row("SELECT EXISTS(SELECT 1 FROM market_samples m LEFT JOIN watch w ON w.item=m.item WHERE m.item=a.item AND coalesce(w.enabled,1)=1 AND m.at=(SELECT max(at) FROM market_samples WHERE item=a.item) AND m.expires>=?2 AND m.cost*10000<=m.net*coalesce(json_extract(a.snapshot,'$.target'),7000) AND m.platform=json_extract(a.snapshot,'$.best.platform') AND m.cost=json_extract(a.snapshot,'$.best.cost') AND m.net=json_extract(a.snapshot,'$.best.net')) FROM alerts a WHERE a.id=?1 AND json_extract(a.snapshot,'$.source')='steam-direct'",params![id,now],|r|r.get(0)).optional()?;
 if let Some(active)=direct{return Ok(active)}
 let row:Option<(String,String,i64)>=db.query_row("SELECT a.snapshot,l.quotes_json,coalesce(w.target,7000) FROM alerts a JOIN live_items l ON l.item=a.item LEFT JOIN watch w ON w.item=a.item WHERE a.id=? AND COALESCE(w.enabled,1)",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
 let Some((snapshot,quotes,target))=row else{return Ok(false)};
 let snap:Value=serde_json::from_str(&snapshot)?;
 let qs:Vec<crate::import::Quote>=serde_json::from_str(&quotes)?;
 let offer=crate::panel::offers(db,&qs,now,target)?;
 let current=&offer["choices"][0];
 Ok(current["hit"]==true&&offer["wide"]==false&&current["platform"]==snap["best"]["platform"]&&current["cost"]==snap["best"]["cost"]&&current["net"]==snap["best"]["net"]&&snap["target"]==target)
 }
 _=>Ok(true)
 }
}
pub fn claim(db: &mut Connection, now: i64) -> Result<Value> {
    let tx = db.transaction()?;
    tx.execute("UPDATE deliveries SET state='已过期' WHERE state='等待' AND event IN (SELECT id FROM notify_events WHERE expires<=?)",[now])?;
    let mut task = Value::Null;
    {
        let mut stmt=tx.prepare("SELECT e.id,d.channel,d.fp,e.kind,e.at,e.title,e.body,e.ref,c.quiet_start,c.quiet_end,
 EXISTS(SELECT 1 FROM deliveries prev WHERE prev.event=e.id AND prev.state='状态未知')
 FROM deliveries d JOIN notify_events e ON d.event=e.id JOIN channels c ON c.id=d.channel AND c.fp=d.fp
 WHERE d.state='等待' AND d.next<=? AND (e.kind='test' OR c.active AND c.allowed AND c.verified)
 AND (e.policy='all' OR NOT EXISTS(SELECT 1 FROM deliveries p WHERE p.event=e.id AND p.rank<d.rank AND p.state IN ('等待','发送中','已接受')))
 ORDER BY e.kind='test' DESC,d.next,d.rank LIMIT 1")?;
        let mut rows = stmt.query([now])?;
        if let Some(r) = rows.next()? {
            let key: String = r.get(0)?;
            let channel: String = r.get(1)?;
            let kind: String = r.get(3)?;
            let next = if kind == "test" {
                now
            } else {
                silent(now, r.get(8)?, r.get(9)?)
            };
            let mut text: String = r.get(6)?;
            let eligible = if next <= now && matches!(kind.as_str(), "deal" | "priority") {
                let mut member = tx.prepare(
                    "SELECT alert,line FROM notify_members WHERE event=? ORDER BY alert",
                )?;
                let mut lines = vec![];
                let mut members = member.query([&key])?;
                while let Some(m) = members.next()? {
                    if valid(&tx, &kind, Some(m.get(0)?), now)? {
                        lines.push(m.get::<_, String>(1)?)
                    }
                }
                text = lines.join("\n");
                !lines.is_empty()
            } else {
                valid(&tx, &kind, r.get(7)?, now)?
            };
            if next > now {
                tx.execute(
                    "UPDATE deliveries SET next=? WHERE event=? AND channel=?",
                    params![next, key, channel],
                )?;
            } else if !eligible {
                tx.execute(
                    "UPDATE deliveries SET state='已失效' WHERE event=? AND state='等待'",
                    [key],
                )?;
            } else {
                tx.execute("UPDATE deliveries SET state='发送中',attempts=attempts+1,updated=? WHERE event=? AND channel=?",params![now,key,channel])?;
                let prefix = if r.get::<_, bool>(10)? {
                    "前次状态未知，可能重复。"
                } else {
                    ""
                };

                task = json!({"id":channel,"fp":r.get::<_,String>(2)?,"payload":{"event_id":key,"kind":kind,"occurred_at":r.get::<_,i64>(4)?,"title":r.get::<_,String>(5)?,"text":format!("{prefix}{}",text.chars().take(450).collect::<String>())}});
            }
        }
    }
    tx.commit()?;
    Ok(task)
}
pub fn complete(db: &mut Connection, task: &Value, o: Outcome, now: i64) -> Result<()> {
    let tx = db.transaction()?;
    let key = task["payload"]["event_id"].as_str().unwrap();
    let id = task["id"].as_str().unwrap();
    let fp = task["fp"].as_str().unwrap();
    let test = task["payload"]["kind"] == "test";
    let Some(n)=tx.query_row("SELECT attempts FROM deliveries WHERE event=? AND channel=? AND fp=? AND state='发送中'",params![key,id,fp],|r|r.get::<_,i64>(0)).optional()? else{return Ok(())};
    let mut next = now;
    let mut receipt = String::new();
    let state = match o {
        Outcome::Accepted(mid) => {
            receipt = mid;
            tx.execute("UPDATE channels SET last_ok=?,state=CASE WHEN ? THEN '平台已接受' ELSE state END WHERE id=? AND fp=?",params![now,test,id,fp])?;
            tx.execute("UPDATE deliveries SET state='无需备用' WHERE event=? AND state='等待' AND EXISTS(SELECT 1 FROM notify_events WHERE id=? AND policy='fallback')",params![key,key])?;
            "已接受"
        }
        Outcome::Retry(delay) if n < 3 && !test => {
            next = now
                + if delay > 0 {
                    delay.min(31536000) as i64
                } else if n == 1 {
                    30
                } else {
                    120
                };
            "等待"
        }
        Outcome::Retry(_) => "限流或网络失败",
        Outcome::Unknown => "状态未知",
        Outcome::Refused | Outcome::Expired => {
            tx.execute(
                "UPDATE channels SET state='投递受限',verified=0,active=0 WHERE id=? AND fp=?",
                params![id, fp],
            )?;
            tx.execute(
                "UPDATE deliveries SET state='已取消' WHERE channel=? AND state='等待'",
                [id],
            )?;
            "明确拒绝"
        }
    };
    if test && state != "已接受" && state != "明确拒绝" {
        tx.execute("UPDATE channels SET state=? WHERE id=?", params![state, id])?;
    }
    tx.execute(
        "UPDATE deliveries SET state=?,next=?,updated=?,receipt=? WHERE event=? AND channel=?",
        params![state, next, now, receipt, key, id],
    )?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{channels::Channel, db};
    const T: i64 = 1767225600 + 3600;
    fn fixture() -> Result<(Connection, Config)> {
        let db = Connection::open_in_memory()?;
        db::init(&db)?;
        let cfg = Config {
            channels: ["a", "b"]
                .iter()
                .map(|s| Channel {
                    id: s.to_string(),
                    kind: "onebot".into(),
                    enabled: true,
                    group: false,
                    fingerprint: format!("{s}123456789"),
                    data: Value::Null,
                })
                .collect(),
            error: None,
        };
        sync(&db, &cfg, true)?;
        Ok((db, cfg))
    }
    fn enable(db: &Connection) -> Result<()> {
        db.execute(
            "UPDATE channels SET verified=1,active=1,events='[\"monthly\",\"fault\",\"due\"]'",
            [],
        )?;
        Ok(())
    }
    #[test]
    fn test_gate_and_replacement() -> Result<()> {
        let (mut db, mut cfg) = fixture()?;
        assert!(claim(&mut db, T)?.is_null());
        let v = json!({"id":"a","mask":cfg.channels[0].mask(),"tested":T});
        assert!(action(&mut db, "confirm", &v, T).is_err());
        action(&mut db, "test", &v, T)?;
        assert!(action(&mut db, "test", &v, T).is_err());
        let job = claim(&mut db, T)?;
        assert_eq!(job["id"], "a");
        complete(&mut db, &job, Outcome::Accepted("test".into()), T)?;
        action(&mut db, "confirm", &v, T)?;
        assert_eq!(status(&db, &cfg)?["channels"][0]["active"], false);
        enable(&db)?;
        event(&db, "one", "fault", T, "test", "x", None)?;
        cfg.channels[0].fingerprint = "changed123".into();
        sync(&db, &cfg, false)?;
        assert_eq!(status(&db, &cfg)?["channels"][0]["verified"], false);
        assert_eq!(claim(&mut db, T)?["id"], "b");
        assert!(action(&mut db, "test", &v, T + 100).is_err());
        Ok(())
    }
    #[test]
    fn fallback_and_monthly_once() -> Result<()> {
        let (mut db, cfg) = fixture()?;
        enable(&db)?;
        generate(&db, T)?;
        let job = claim(&mut db, T)?;
        assert_eq!(job["payload"]["kind"], "monthly");
        assert_eq!(job["id"], "a");
        complete(&mut db, &job, Outcome::Refused, T)?;
        let second = claim(&mut db, T)?;
        assert_eq!(second["id"], "b");
        complete(&mut db, &second, Outcome::Accepted("123".into()), T)?;
        sync(&db, &cfg, true)?;
        generate(&db, T + 1)?;
        assert!(claim(&mut db, T + 1)?.is_null());
        db.execute("UPDATE channels SET shared=1 WHERE id='b'", [])?;
        let v = json!({"id":"b","mask":cfg.channels[1].mask(),"events":["monthly"],"active":true,"priority":3,"policy":"fallback","start":23,"end":8});
        assert!(action(&mut db, "routes", &v, T).is_err());
        Ok(())
    }
    #[test]
    fn retries_quiet_and_unknown() -> Result<()> {
        let (mut db, _) = fixture()?;
        enable(&db)?;
        assert_eq!(
            silent(boundary(T) + 23 * 3600, 23, 8),
            boundary(T) + 32 * 3600
        );
        event(&db, "x", "fault", T, "T", "M", None)?;
        let job = claim(&mut db, T)?;
        complete(&mut db, &job, Outcome::Retry(0), T)?;
        assert!(claim(&mut db, T + 29)?.is_null());
        let second = claim(&mut db, T + 30)?;
        assert_eq!(second["id"], "a");
        complete(&mut db, &second, Outcome::Unknown, T + 30)?;
        let third = claim(&mut db, T + 30)?;
        assert_eq!(third["id"], "b");
        assert!(
            third["payload"]["text"]
                .as_str()
                .unwrap()
                .contains("可能重复")
        );
        Ok(())
    }
}

#[cfg(test)]
mod extra_tests {
    use super::*;
    #[test]
    fn merge_and_revalidate() -> Result<()> {
        let mut db = Connection::open_in_memory()?;
        crate::db::init(&db)?;
        let t = 1767315600;
        db.execute("INSERT INTO channels(id,kind,mask,fp,shared,allowed,active,verified,events) VALUES('a','onebot','group','fingerprint',1,1,1,1,'[\"deal\"]')",[])?;
        for id in [1, 2] {
            db.execute(
                "INSERT INTO items VALUES(?,?,'case')",
                params![id, format!("case{id}")],
            )?;
            let quotes = json!([{"name":"x","category":"case","platform":"STEAM","at":t,"bid":184,"ask":188,"fee":null,"net":160},{"name":"x","category":"case","platform":"BUFF","at":t,"ask":111,"bid":null,"fee":0,"net":null}]);
            db.execute(
                "INSERT INTO live_items VALUES(?,?)",
                params![id, quotes.to_string()],
            )?;
            let snapshot = json!({"target":7000,"steamAt":t,"best":{"platform":"BUFF","cost":111,"net":160,"ratio":"6.94","at":t}});
            db.execute(
                "INSERT INTO alerts(item,at,snapshot) VALUES(?,?,?)",
                params![id, t, snapshot.to_string()],
            )?;
        }
        generate(&db, t)?;
        assert!(claim(&mut db, t + 299)?.is_null());
        db.execute("DELETE FROM live_items WHERE item=1", [])?;
        let job = claim(&mut db, t + 300)?;
        let text = job["payload"]["text"].as_str().unwrap();
        assert!(!text.contains("case1") && text.contains("case2") && !text.contains("111"));
        complete(&mut db, &job, Outcome::Accepted("1".into()), t + 300)?;
        assert!(claim(&mut db, t + 301)?.is_null());
        Ok(())
    }
    #[test]
    fn expired_overnight_does_not_send() -> Result<()> {
        let mut db = Connection::open_in_memory()?;
        crate::db::init(&db)?;
        db.execute("INSERT INTO channels(id,kind,mask,fp,shared,allowed,active,verified,events) VALUES('a','onebot','group','fingerprint',1,1,1,1,'[\"priority\"]')",[])?;
        let t = boundary(1767315600) + 23 * 3600;
        event(&db, "old", "priority", t, "test", "old", Some(1))?;
        assert!(claim(&mut db, t)?.is_null());
        assert!(claim(&mut db, t + 9 * 3600)?.is_null());
        assert_eq!(
            db.query_row("SELECT state FROM deliveries", [], |r| r
                .get::<_, String>(0))?,
            "已过期"
        );
        Ok(())
    }
}
