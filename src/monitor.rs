use crate::{
    import::Quote,
    panel,
    steamdt::{ITEMS, Outcome, Source, fen},
};
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::env;

pub fn setup(db: &Connection) -> Result<()> {
    for (name, category) in ITEMS {
        db.execute(
            "INSERT OR IGNORE INTO items(market_hash_name,category) VALUES (?,?)",
            [name, category],
        )?;
    }
    db.execute(
        "UPDATE poll_runs SET result='服务中断',finished=started WHERE finished IS NULL",
        [],
    )?;
    Ok(())
}

pub fn reserve(db: &mut Connection, now: i64, manual: bool, src: &Source) -> Result<Value> {
    ensure!(src.configured(), "未配置 SteamDT 密钥");
    if db.query_row(
        "SELECT EXISTS(SELECT 1 FROM service_state WHERE key='low_space' AND value='yes')",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        ensure!(!manual, "备份空间不足，行情写入已暂停");
        return Ok(Value::Null);
    }
    let tx = db.transaction()?;
    let (next, allowed, paused): (i64, i64, String) = tx.query_row(
        "SELECT next_at,allowed_at,paused FROM poll_control",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    if !manual && (now < next || !paused.is_empty()) {
        return Ok(Value::Null);
    }
    ensure!(now >= allowed, "请在 {} 秒后重试", allowed - now);
    let mut names = vec![];
    for (name, _) in ITEMS {
        let enabled:bool=tx.query_row("SELECT COALESCE(enabled,1) FROM items LEFT JOIN watch ON id=item WHERE market_hash_name=?",[name],|r|r.get(0))?;
        if enabled {
            names.push(name)
        }
    }
    if names.is_empty() {
        ensure!(!manual, "验证商品已全部暂停");
        return Ok(Value::Null);
    }
    tx.execute(
        "UPDATE poll_control SET allowed_at=?1,next_at=?1",
        [now + src.floor],
    )?;
    tx.execute(
        "INSERT INTO poll_runs(started,result,expected,manual) VALUES (?,'采集中',?,?)",
        params![now, names.len(), manual],
    )?;
    let id = tx.last_insert_rowid();
    tx.commit()?;
    Ok(json!({"id":id,"names":names}))
}
pub fn rules() -> [Option<i64>; 2] {
    // Only operator-verified CNY buyer prices and known per-item fees are eligible.
    ["BUFF", "UU"].map(|p| {
        if env::var("STEAMDT_VERIFIED_CNY").as_deref() != Ok("1") {
            return None;
        }
        env::var(format!("STEAMDT_{p}_FEE_FEN"))
            .ok()?
            .parse::<i64>()
            .ok()
            .filter(|n| (0..=100000).contains(n))
    })
}
fn record(
    db: &Connection,
    samples: &[Value],
    now: i64,
    fees: [Option<i64>; 2],
) -> Result<(i64, i64)> {
    db.execute("DELETE FROM live_items", [])?;
    let mut fresh = 0;
    let mut priced = 0;
    for (name, category) in ITEMS {
        let Some((id,target))=db.query_row("SELECT id,COALESCE(target,7000) FROM items LEFT JOIN watch ON item=id WHERE market_hash_name=? AND COALESCE(enabled,1)=1",[name],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).optional()? else{continue};
        let mut rows = Vec::new();
        for q in samples.iter().filter(|q| q["name"] == name) {
            let Some(at) = q["at"].as_i64().filter(|a| (0..=1800).contains(&(now - a))) else {
                continue;
            };
            let platform = q["platform"].as_str().unwrap_or("");
            let fee = match platform {
                "BUFF" => fees[0],
                "UU" => fees[1],
                "STEAM" => None,
                _ => continue,
            };
            rows.push(Quote {
                name: name.into(),
                category: category.into(),
                platform: platform.into(),
                at,
                fee,
                net: None,
                ask: fen(&q["ask"]),
                bid: fen(&q["bid"]),
            });
        }
        if let Some(s) = rows
            .iter()
            .find(|q| q.platform == "STEAM" && q.bid.is_some())
        {
            if rows
                .iter()
                .any(|q| q.platform != "STEAM" && q.ask.is_some() && q.at.abs_diff(s.at) <= 900)
            {
                fresh += 1;
            }
            if fees.iter().any(Option::is_some) {
                rows.retain(|q| q.platform == "STEAM" || q.fee.is_some() && q.ask.is_some());
                let mut conflict = false;
                for q in &rows {
                    let changed=db.execute("INSERT OR IGNORE INTO quotes(item_id,platform,source,source_at,fetched_at,currency,ask_fen,bid_fen,buy_fee_fen) VALUES (?,?,'steamdt',?,?,'CNY',?,?,?)",params![id,q.platform,q.at,now,q.ask,q.bid,q.fee])?;
                    if changed == 0 {
                        let same:bool=db.query_row("SELECT ask_fen IS ? AND bid_fen IS ? AND buy_fee_fen IS ? FROM quotes WHERE item_id=? AND platform=? AND source='steamdt' AND source_at=?",params![q.ask,q.bid,q.fee,id,q.platform,q.at],|r|r.get(0))?;
                        conflict |= !same;
                    }
                    let other:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM quotes WHERE item_id=? AND platform=? AND source='csv' AND source_at=? AND (ask_fen IS NOT ? OR bid_fen IS NOT ?))",params![id,q.platform,q.at,q.ask,q.bid],|r|r.get(0))?;
                    conflict |= other;
                }
                if !conflict {
                    db.execute(
                        "INSERT INTO live_items VALUES (?,?)",
                        params![id, serde_json::to_string(&rows)?],
                    )?;
                    let offer = panel::offers(db, &rows, now, target)?;
                    let mut snapshot = offer["choices"][0].clone();
                    if !snapshot.is_null() {
                        if let Some(b) = rows.iter().find(|q| snapshot["platform"] == q.platform) {
                            snapshot["ask"] = json!(b.ask);
                            snapshot["fee"] = json!(b.fee);
                        }
                        snapshot["bid"] = json!(
                            rows.iter()
                                .find(|q| q.platform == "STEAM")
                                .and_then(|q| q.bid)
                        );
                        snapshot["checked"] = offer["checked"].clone();
                    }
                    let best = &snapshot;
                    if !best.is_null() {
                        priced += 1
                    }
                    if best["hit"] == true && offer["wide"] == false {
                        let steam = rows.iter().find(|q| q.platform == "STEAM").unwrap();
                        streak(db, id, now, target, steam.at, best)?;
                        continue;
                    }
                }
            }
        }
        db.execute("DELETE FROM streaks WHERE item=?", [id])?;
    }
    Ok((fresh, priced))
}
fn streak(db: &Connection, id: i64, now: i64, target: i64, steam: i64, best: &Value) -> Result<()> {
    let platform = best["platform"].as_str().unwrap();
    let buy = best["at"].as_i64().unwrap();
    let old = db
        .query_row(
            "SELECT buy_at,steam_at,seen FROM streaks WHERE item=? AND platform=? AND target=?",
            params![id, platform, target],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            },
        )
        .optional()?;
    if let Some((b, s, t)) = old {
        if buy <= b && steam <= s {
            return Ok(());
        }
        if buy >= b && steam >= s && now - t <= 2100 {
            db.execute("INSERT INTO alerts(item,at,snapshot) SELECT ?1,?2,?3 WHERE NOT EXISTS (SELECT 1 FROM alerts WHERE item=?1 AND at>?2-43200)",params![id,now,json!({"best":best,"steamAt":steam,"target":target,"version":1,"source":"steamdt"}).to_string()])?;
        }
    }
    db.execute(
        "INSERT OR REPLACE INTO streaks VALUES (?,?,?,?,?,?)",
        params![id, platform, buy, steam, now, target],
    )?;
    Ok(())
}
pub fn finish(
    db: &mut Connection,
    id: i64,
    result: Outcome,
    now: i64,
    latency: i64,
    src: &Source,
) -> Result<Value> {
    let tx = db.transaction()?;
    let failures = tx.query_row("SELECT failures FROM poll_control", [], |r| {
        r.get::<_, i64>(0)
    })?;
    let mut paused = "";
    let mut delay = src.floor;
    let mut samples = vec![];
    let mut fresh = 0;
    let mut priced = 0;
    let mut count = failures + 1;
    let message = match result {
        Outcome::Auth => {
            paused = "授权失败，请检查密钥或账户权限后手动重试";
            "授权失败"
        }
        Outcome::Rate(wait) => {
            delay = delay.max(wait);
            "接口限流"
        }
        Outcome::Failure(msg) => {
            delay = delay.max(60 << failures.min(2));
            msg
        }
        Outcome::Data(data) => {
            samples = data;
            (fresh, priced) = record(&tx, &samples, now, src.fees)?;
            count = 0;
            "采集成功"
        }
    };
    if count != 0 {
        tx.execute("DELETE FROM streaks", [])?;
    }
    let (start, expected, manual): (i64, i64, bool) = tx.query_row(
        "SELECT started,expected,manual FROM poll_runs WHERE id=?",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    if !manual {
        crate::review::coverage_sample(&tx, start, now, &samples, false)?;
    }
    crate::review::settle(&tx, now)?;
    let next = if count == 0 {
        (start + src.interval).max(now + delay)
    } else {
        now + delay
    };
    let memory = |file: &str| {
        std::fs::read_to_string(file)
            .ok()?
            .trim()
            .parse::<i64>()
            .ok()
    };
    let count_field = |field: &str, steam: Option<bool>| {
        samples
            .iter()
            .filter(|q| {
                steam.is_none_or(|b| (q["platform"] == "STEAM") == b) && !q[field].is_null()
            })
            .count() as i64
    };
    tx.execute(
        "INSERT INTO poll_health VALUES (?,?,?,?,?,?)",
        params![
            id,
            memory("/sys/fs/cgroup/memory.current"),
            memory("/sys/fs/cgroup/memory.peak"),
            expected - count_field("bid", Some(true)),
            2 * expected - count_field("ask", Some(false)),
            3 * expected - count_field("at", None)
        ],
    )?;
    tx.execute(
        "UPDATE poll_runs SET finished=?,result=?,samples=?,fresh=?,priced=?,latency=? WHERE id=?",
        params![
            now,
            message,
            serde_json::to_string(&samples)?,
            fresh,
            priced,
            latency,
            id
        ],
    )?;
    tx.execute(
        "UPDATE poll_control SET next_at=?,allowed_at=?,failures=?,paused=?",
        params![next, now + delay, count, paused],
    )?;

    tx.commit()?;
    Ok(json!({"result":message,"next":next}))
}
pub fn status(db: &Connection, src: &Source, now: i64) -> Result<Value> {
    let mut status=db.query_row("SELECT next_at,allowed_at,failures,paused FROM poll_control",[],|r|Ok(json!({"next":r.get::<_,i64>(0)?,"allowed":r.get::<_,i64>(1)?,"failures":r.get::<_,i64>(2)?,"paused":r.get::<_,String>(3)?})))?;
    if db.query_row(
        "SELECT EXISTS(SELECT 1 FROM service_state WHERE key='low_space' AND value='yes')",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        status["paused"] = json!("备份空间不足，自动行情暂停");
    }
    if !src.automatic && status["paused"] == "" {
        status["paused"] = json!("自动采集已关闭，可手动采集");
    }
    status["configured"] = json!(src.configured());
    status["fees"] = json!(src.fees);
    status["interval"] = json!(src.interval);
    let total=db.query_row("SELECT count(*),count(CASE WHEN result='采集成功' THEN 1 END),COALESCE(sum(expected),0),COALESCE(sum(fresh),0),COALESCE(sum(priced),0) FROM poll_runs WHERE started>=? AND finished IS NOT NULL",[now-86400],|r|Ok(json!({"runs":r.get::<_,i64>(0)?,"ok":r.get::<_,i64>(1)?,"expected":r.get::<_,i64>(2)?,"fresh":r.get::<_,i64>(3)?,"priced":r.get::<_,i64>(4)?})))?;
    status["day"] = total;
    status["health"]=db.query_row("SELECT max(memory),max(peak),sum(missing_bid),sum(missing_ask),sum(missing_time) FROM poll_health JOIN poll_runs ON id=run WHERE started>=? AND result='采集成功'",[now-86400],|r|Ok(json!({"memory":r.get::<_,Option<i64>>(0)?,"peak":r.get::<_,Option<i64>>(1)?,"missingBid":r.get::<_,Option<i64>>(2)?,"missingAsk":r.get::<_,Option<i64>>(3)?,"missingTime":r.get::<_,Option<i64>>(4)?})))?;
    status["active"]=json!(ITEMS.iter().filter_map(|(n,_)|db.query_row("SELECT market_hash_name FROM items LEFT JOIN watch ON item=id WHERE market_hash_name=? AND COALESCE(enabled,1)=1",[n],|r|r.get::<_,String>(0)).ok()).collect::<Vec<_>>());

    if let Some((time,samples,run))=db.query_row("SELECT finished,samples,id FROM poll_runs WHERE result='采集成功' ORDER BY id DESC LIMIT 1",[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?))).optional()?{
 status["run"]=json!(run);
 status["last"]=json!(time);
 status["samples"]=serde_json::from_str(&samples)?;
 }
    let mut stmt=db.prepare("SELECT started,result,latency,manual,fresh,priced,expected FROM poll_runs ORDER BY id DESC LIMIT 12")?;
    status["runs"]=json!(stmt.query_map([],|r|Ok(json!({"at":r.get::<_,i64>(0)?,"result":r.get::<_,String>(1)?,"ms":r.get::<_,i64>(2)?,"manual":r.get::<_,bool>(3)?,"fresh":r.get::<_,i64>(4)?,"priced":r.get::<_,i64>(5)?,"expected":r.get::<_,i64>(6)?})))?.collect::<rusqlite::Result<Vec<_>>>()?);
    let mut stmt=db.prepare("SELECT market_hash_name,at,snapshot FROM alerts JOIN items ON item=items.id ORDER BY alerts.id DESC LIMIT 12")?;
    let mut alerts = vec![];
    let mut rs = stmt.query([])?;
    while let Some(r) = rs.next()? {
        let snapshot: Value = serde_json::from_str(&r.get::<_, String>(2)?)?;
        alerts.push(
            json!({"name":r.get::<_,String>(0)?,"at":r.get::<_,i64>(1)?,"snapshot":snapshot}),
        );
    }
    status["alerts"] = json!(alerts);
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    fn init() -> Result<Connection> {
        let db = Connection::open_in_memory()?;
        db::init(&db)?;
        setup(&db)?;
        Ok(db)
    }
    const T: i64 = 1797577200;
    fn sample(t: i64) -> Vec<Value> {
        vec![
            json!({"platform":"BUFF","name":ITEMS[0].0,"ask":"1.08","at":t}),
            json!({"platform":"STEAM","name":ITEMS[0].0,"ask":"1.88","bid":"1.84","at":t}),
        ]
    }
    #[test]
    fn gating_and_duplicate_timestamps() -> Result<()> {
        let db = init()?;
        panel::settings(&db, &json!({"bid":184,"net":160}), T)?;
        assert_eq!(record(&db, &sample(T), T, [None, None])?, (1, 0));
        assert_eq!(record(&db, &sample(T), T, [Some(0), None])?, (1, 1));
        assert_eq!(record(&db, &sample(T), T + 900, [Some(0), None])?, (1, 1));
        let count = || db.query_row("SELECT count(*) FROM alerts", [], |r| r.get::<_, i64>(0));
        assert_eq!(count()?, 0);
        record(&db, &sample(T + 1800), T + 1800, [Some(0), None])?;
        assert_eq!(count()?, 1);
        setup(&db)?;
        record(&db, &sample(T + 2700), T + 2700, [Some(0), None])?;
        assert_eq!(count()?, 1);
        assert_eq!(
            panel::dashboard(&db, T + 2700)?["items"][0]["choices"][0]["ratio"],
            "6.75"
        );
        assert_eq!(panel::history(&db, 1, 7, T + 2700)?["valid"], 3);
        assert_eq!(record(&db, &sample(T), T + 2700, [Some(0), None])?, (0, 0));
        Ok(())
    }
    #[test]
    fn persistent_throttle_pause_and_recovery() -> Result<()> {
        let mut db = init()?;
        let src = crate::steamdt::fake();
        let job = reserve(&mut db, T, false, &src)?;
        assert!(reserve(&mut db, T, true, &src).is_err());
        finish(
            &mut db,
            job["id"].as_i64().unwrap(),
            Outcome::Rate(120),
            T,
            2,
            &src,
        )?;
        setup(&db)?;
        assert!(reserve(&mut db, T + 119, true, &src).is_err());
        let job = reserve(&mut db, T + 120, true, &src)?;
        finish(
            &mut db,
            job["id"].as_i64().unwrap(),
            Outcome::Auth,
            T + 120,
            2,
            &src,
        )?;
        assert!(reserve(&mut db, T + 900, false, &src)?.is_null());
        let job = reserve(&mut db, T + 900, true, &src)?;
        finish(
            &mut db,
            job["id"].as_i64().unwrap(),
            Outcome::Data(sample(T + 900)),
            T + 900,
            2,
            &src,
        )?;
        let s = status(&db, &src, T + 900)?;
        assert_eq!(s["paused"], "");
        assert_eq!(s["day"]["ok"], 1);
        assert_eq!(s["next"], T + 1800);
        Ok(())
    }
    #[test]
    fn network_backoff() -> Result<()> {
        let mut db = init()?;
        let src = crate::steamdt::fake();
        let mut t = T;
        for wait in [60, 120, 240, 240] {
            let job = reserve(&mut db, t, false, &src)?;
            let result = finish(
                &mut db,
                job["id"].as_i64().unwrap(),
                Outcome::Failure("网络错误"),
                t,
                1,
                &src,
            )?;
            t += wait;
            assert_eq!(result["next"], t);
        }
        assert_eq!(status(&db, &src, t)?["failures"], 4);
        Ok(())
    }
}
