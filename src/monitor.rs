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
    let transaction = if db.is_autocommit() {
        Some(db.unchecked_transaction()?)
    } else {
        None
    };
    if !db.query_row(
        "SELECT EXISTS(SELECT 1 FROM service_state WHERE key='tracking_v9')",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        for (name, category) in ITEMS {
            db.execute("INSERT INTO items(market_hash_name,category) VALUES (?,?) ON CONFLICT(market_hash_name) DO NOTHING",[name,category])?;
            db.execute("INSERT OR IGNORE INTO tracking_events SELECT id,0,'fast' FROM items WHERE market_hash_name=? AND NOT EXISTS(SELECT 1 FROM tracking_events WHERE item=items.id)",[name])?;
            db.execute("INSERT OR IGNORE INTO tracking(item,mode,last_run) SELECT id,'fast',(SELECT max(id) FROM poll_runs WHERE result='采集成功') FROM items WHERE market_hash_name=?",[name])?;
        }
        db.execute("INSERT INTO service_state VALUES('tracking_v9','1')", [])?;
    }
    if let Some(tx) = transaction {
        tx.commit()?;
    }
    // On watchlist expansion, collect the new items after the existing provider cooldown.
    db.execute("UPDATE poll_control SET next_at=min(next_at,allowed_at) WHERE failures=0 AND paused='' AND (SELECT expected FROM poll_runs ORDER BY id DESC LIMIT 1)<(SELECT count(*) FROM items LEFT JOIN watch ON item=id WHERE coalesce(enabled,1)=1) AND NOT EXISTS(SELECT 1 FROM service_state WHERE key='market_v8')",[])?;
    db.execute(
        "INSERT OR IGNORE INTO service_state VALUES('market_v8','1')",
        [],
    )?;
    db.execute(
        "UPDATE poll_runs SET result='服务中断',finished=started WHERE finished IS NULL",
        [],
    )?;
    Ok(())
}

// Shanghai civil days. Unix day zero was a Thursday.
pub fn rebalance(db: &mut Connection, now: i64) -> Result<()> {
    const DAY: i64 = 86400;
    let today = (now + 28800) / DAY;
    let monday = today - (today + 3).rem_euclid(7);
    let tx = db.transaction()?;
    if tx.query_row("SELECT EXISTS(SELECT 1 FROM service_state WHERE (key='tracking_week' AND cast(value AS INTEGER)>=?) OR (key='low_space' AND value='yes'))",[monday],|r|r.get::<_,bool>(0))? {
        return Ok(())
    }
    let active=tx.prepare("SELECT t.item,t.mode,t.adaptive FROM tracking t LEFT JOIN watch w ON w.item=t.item WHERE coalesce(w.enabled,1)=1")?
      .query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,bool>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let mut fast = active.iter().filter(|(_, m, _)| m == "fast").count();
    let mut promote = Vec::new();
    let mut changes = Vec::new();
    for (id, mode, adaptive) in active {
        if !adaptive {
            continue;
        }
        let week = |end: i64| -> Result<Option<(i64, usize)>> {
            let mut stmt=tx.prepare("SELECT d.sold,EXISTS(SELECT 1 FROM market_samples s WHERE s.item=d.item AND s.at>=d.day*86400-28800 AND s.at<(d.day+1)*86400-28800 AND s.cost IS NOT NULL AND s.net IS NOT NULL) FROM market_days d WHERE d.item=? AND d.day>=? AND d.day<? AND d.sold IS NOT NULL ORDER BY d.sold")?;
            let rows = stmt
                .query_map(params![id, end - 7, end], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, bool>(1)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let n = rows.len();
            if n < 5 {
                return Ok(None);
            }
            // Twice the median keeps half-unit values exact.
            Ok(Some((
                rows[(n - 1) / 2].0 + rows[n / 2].0,
                rows.iter().filter(|r| r.1).count(),
            )))
        };
        let Some((volume, paired)) = week(monday)? else {
            continue;
        };
        if mode == "daily" && volume >= 1500 && paired >= 5 {
            promote.push((std::cmp::Reverse(volume), id));
        } else if mode == "fast" && volume < 600 && week(monday - 7)?.is_some_and(|(v, _)| v < 600)
        {
            changes.push((id, "daily"));
            fast -= 1;
        }
    }
    promote.sort_unstable();
    changes.extend(
        promote
            .into_iter()
            .take(50usize.saturating_sub(fast))
            .map(|(_, id)| (id, "fast")),
    );
    for (id, mode) in changes {
        tx.execute(
            "UPDATE tracking SET mode=?,due=0,bid_at=0 WHERE item=?",
            params![mode, id],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO tracking_events VALUES(?,?,?)",
            params![id, now, mode],
        )?;
        tx.execute("DELETE FROM streaks WHERE item=?", [id])?;
        tx.execute("UPDATE poll_control SET next_at=min(next_at,allowed_at) WHERE failures=0 AND paused=''",[])?;
    }
    tx.execute(
        "INSERT OR REPLACE INTO service_state VALUES('tracking_week',?)",
        [monday.to_string()],
    )?;
    tx.commit()?;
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
    let batch=tx.prepare("SELECT i.id,i.market_hash_name FROM tracking t JOIN items i ON i.id=t.item LEFT JOIN watch w ON w.item=t.item WHERE coalesce(w.enabled,1)=1 AND (t.due<=?1 OR ?2) ORDER BY (t.mode='fast') DESC,t.due,i.id LIMIT 36")?
        .query_map(params![now,manual],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let names: Vec<_> = batch.iter().map(|(_, n)| n).collect();
    if names.is_empty() {
        ensure!(!manual, "没有启用自动采集的商品");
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
    for (item, _) in &batch {
        tx.execute("INSERT INTO poll_members VALUES(?,?)", params![id, item])?;
    }
    tx.commit()?;
    Ok(json!({"id":id,"names":names}))
}
pub fn rules() -> [Option<i64>; 3] {
    ["BUFF", "UU", "C5"].map(|p| match env::var(format!("STEAMDT_{p}_FEE_FEN")) {
        Ok(v) => v.parse::<i64>().ok().filter(|n| (0..=100000).contains(n)),
        Err(_) => Some(0),
    })
}
fn record(
    db: &Connection,
    samples: &[Value],
    now: i64,
    fees: [Option<i64>; 2],
) -> Result<(i64, i64)> {
    let mut fresh = 0;
    let mut priced = 0;
    let mut stmt=db.prepare("SELECT i.id,i.market_hash_name,i.category,coalesce(w.target,7000),t.mode FROM tracking t JOIN items i ON i.id=t.item LEFT JOIN watch w ON w.item=t.item WHERE coalesce(w.enabled,1)=1")?;
    let mut items = stmt.query([])?;
    while let Some(item) = items.next()? {
        let name = item.get::<_, String>(1)?;
        if !samples.iter().any(|q| q["name"] == name) {
            continue;
        }
        let id = item.get::<_, i64>(0)?;
        let category = item.get::<_, String>(2)?;
        let target = item.get::<_, i64>(3)?;
        let fast = item.get::<_, String>(4)? == "fast";
        db.execute("DELETE FROM live_items WHERE item=?", [id])?;
        let mut rows = Vec::new();
        for q in samples.iter().filter(|q| q["name"] == name) {
            let platform = q["platform"].as_str().unwrap_or("");
            if matches!(platform, "BUFF" | "UU" | "C5" | "STEAM") {
                let depth_at = q["at"].as_i64().unwrap_or(now);
                let sc = q["sellCount"].as_i64();
                let bc = q["biddingCount"].as_i64();
                crate::strategy::save_depth(db, id, platform, depth_at, sc, bc)?;
            }
            let Some(at) = q["at"].as_i64().filter(|a| (0..=1800).contains(&(now - a))) else {
                continue;
            };
            let fee = match platform {
                "BUFF" => fees[0],
                "UU" => fees[1],
                "STEAM" => None,
                _ => continue,
            };
            rows.push(Quote {
                name: name.clone(),
                category: category.clone(),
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
                    if fast && best["hit"] == true && offer["wide"] == false {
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
            (fresh, priced) = record(
                &tx,
                &samples,
                now,
                if src.verified {
                    [src.fees[0], src.fees[1]]
                } else {
                    [None; 2]
                },
            )?;
            count = 0;
            "采集成功"
        }
    };
    if count != 0 {
        tx.execute(
            "DELETE FROM streaks WHERE item IN (SELECT item FROM poll_members WHERE run=?)",
            [id],
        )?;
    }
    let (start, expected, manual): (i64, i64, bool) = tx.query_row(
        "SELECT started,expected,manual FROM poll_runs WHERE id=?",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let raw = serde_json::to_string(&samples)?;
    if count == 0 {
        tx.execute("UPDATE tracking SET due=CASE mode WHEN 'daily' THEN ((?1+28800)/86400+1)*86400-28800 ELSE ?1+?2 END,last_run=?3 WHERE item IN (SELECT item FROM poll_members WHERE run=?3)",params![start,src.interval,id])?;
        // Retry omitted daily items later without refetching their successful neighbours.
        tx.execute("UPDATE tracking SET due=min(due,?1+3600) WHERE mode='daily' AND last_run=?2 AND item NOT IN (SELECT i.id FROM items i JOIN json_each(?3) j ON i.market_hash_name=json_extract(j.value,'$.name'))",params![now,id,raw])?;
        for table in ["live_items", "streaks"] {
            tx.execute(&format!("DELETE FROM {table} WHERE item IN (SELECT item FROM poll_members WHERE run=?1) AND item NOT IN (SELECT i.id FROM items i JOIN json_each(?2) j ON i.market_hash_name=json_extract(j.value,'$.name'))"),params![id,raw])?;
        }
    } else if paused.is_empty() {
        // Rotate failed batches behind other overdue items without bypassing provider backoff.
        tx.execute(
            "UPDATE tracking SET due=? WHERE item IN (SELECT item FROM poll_members WHERE run=?)",
            params![now + delay, id],
        )?;
    }
    if !manual {
        crate::review::coverage_sample(&tx, start, now, &samples, false)?;
    }
    crate::review::settle(&tx, now)?;
    let due:Option<i64>=tx.query_row("SELECT min(t.due) FROM tracking t LEFT JOIN watch w ON w.item=t.item WHERE coalesce(w.enabled,1)=1",[],|r|r.get(0))?;
    let next = due.unwrap_or(start + src.interval).max(now + delay);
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
            3 * expected - count_field("ask", Some(false)),
            4 * expected - count_field("at", None)
        ],
    )?;
    tx.execute(
        "UPDATE poll_runs SET finished=?,result=?,samples=?,fresh=?,priced=?,latency=? WHERE id=?",
        params![now, message, raw, fresh, priced, latency, id],
    )?;
    tx.execute(
        "UPDATE poll_control SET next_at=?,allowed_at=?,failures=?,paused=?",
        params![next, now + delay, count, paused],
    )?;

    tx.commit()?;
    Ok(json!({"result":message,"next":next}))
}
pub fn latest(db: &Connection) -> Result<Vec<Value>> {
    let mut stmt=db.prepare("SELECT p.id,p.finished,j.value FROM poll_runs p JOIN json_each(p.samples) j JOIN items i ON i.market_hash_name=json_extract(j.value,'$.name') JOIN tracking t ON t.item=i.id AND t.last_run=p.id WHERE p.id IN (SELECT DISTINCT last_run FROM tracking)")?;
    let mut rows = stmt.query([])?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let mut sample: Value = serde_json::from_str(&r.get::<_, String>(2)?)?;
        sample["run"] = json!(r.get::<_, i64>(0)?);
        sample["sampled"] = json!(r.get::<_, i64>(1)?);
        out.push(sample);
    }
    Ok(out)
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
    let mut total=db.query_row("SELECT count(*),count(CASE WHEN result='采集成功' THEN 1 END),COALESCE(sum(expected),0),COALESCE(sum(fresh),0),COALESCE(sum(priced),0) FROM poll_runs WHERE started>=? AND finished IS NOT NULL",[now-86400],|r|Ok(json!({"runs":r.get::<_,i64>(0)?,"ok":r.get::<_,i64>(1)?,"expected":r.get::<_,i64>(2)?,"fresh":r.get::<_,i64>(3)?,"priced":r.get::<_,i64>(4)?})))?;
    let (c_total, c_paired, c_items): (i64, i64, i64) = db.query_row(
        "SELECT count(*), count(CASE WHEN cost IS NOT NULL AND net IS NOT NULL THEN 1 END), count(DISTINCT CASE WHEN cost IS NOT NULL AND net IS NOT NULL THEN item END) FROM market_samples WHERE at>=?",
        [now - 86400],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    total["combinedTotal"] = json!(c_total);
    total["combinedPaired"] = json!(c_paired);
    total["combinedItems"] = json!(c_items);
    status["day"] = total;
    status["health"]=db.query_row("SELECT max(memory),max(peak),sum(missing_bid),sum(missing_ask),sum(missing_time) FROM poll_health JOIN poll_runs ON id=run WHERE started>=? AND result='采集成功'",[now-86400],|r|Ok(json!({"memory":r.get::<_,Option<i64>>(0)?,"peak":r.get::<_,Option<i64>>(1)?,"missingBid":r.get::<_,Option<i64>>(2)?,"missingAsk":r.get::<_,Option<i64>>(3)?,"missingTime":r.get::<_,Option<i64>>(4)?})))?;
    status["active"]=json!(db.prepare("SELECT market_hash_name FROM items i JOIN tracking t ON t.item=i.id LEFT JOIN watch w ON w.item=i.id WHERE coalesce(w.enabled,1)=1 ORDER BY i.id")?.query_map([],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?);
    if let Some((time, run)) = db
        .query_row(
            "SELECT finished,id FROM poll_runs WHERE result='采集成功' ORDER BY id DESC LIMIT 1",
            [],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
        )
        .optional()?
    {
        status["run"] = json!(run);
        status["last"] = json!(time);
        status["samples"] = json!(latest(db)?);
    }
    let mut stmt=db.prepare("SELECT id,started,result,latency,manual,fresh,priced,expected,
        (SELECT count(DISTINCT json_extract(j.value,'$.name')) FROM json_each(poll_runs.samples) j WHERE json_extract(j.value,'$.platform') IN ('BUFF','UU','C5') AND json_extract(j.value,'$.ask') IS NOT NULL),
        (SELECT count(DISTINCT item) FROM market_samples m WHERE m.run=poll_runs.id AND m.cost IS NOT NULL AND m.net IS NOT NULL)
        FROM poll_runs ORDER BY id DESC LIMIT 12")?;
    status["runs"]=json!(stmt.query_map([],|r|Ok(json!({"at":r.get::<_,i64>(1)?,"result":r.get::<_,String>(2)?,"ms":r.get::<_,i64>(3)?,"manual":r.get::<_,bool>(4)?,"fresh":r.get::<_,i64>(5)?,"priced":r.get::<_,i64>(6)?,"expected":r.get::<_,i64>(7)?,"buyHit":r.get::<_,i64>(8)?,"paired":r.get::<_,i64>(9)?})))?.collect::<rusqlite::Result<Vec<_>>>()?);
    let mut stmt=db.prepare("SELECT market_hash_name,a.at,a.snapshot,a.id,EXISTS(SELECT 1 FROM alert_reads r WHERE r.alert=a.id) FROM alerts a JOIN items i ON a.item=i.id ORDER BY a.id DESC LIMIT 50")?;
    let mut alerts = vec![];
    let mut rs = stmt.query([])?;
    while let Some(r) = rs.next()? {
        let snapshot: Value = serde_json::from_str(&r.get::<_, String>(2)?)?;
        let active = snapshot["best"]["expires"].as_i64().is_some_and(|e| e >= now);
        alerts.push(
            json!({"id":r.get::<_,i64>(3)?,"name":r.get::<_,String>(0)?,"at":r.get::<_,i64>(1)?,"read":r.get::<_,bool>(4)?,"active":active,"snapshot":snapshot}),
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
    fn batches_preserve_prices_sources_and_schedule() -> Result<()> {
        let mut db = init()?;
        let mut src = crate::steamdt::fake();
        src.verified = true;
        src.fees = [Some(0); 3];
        panel::settings(&db, &json!({"bid":184,"net":160}), T)?;
        let name = "Sealed Genesis Terminal";
        panel::settings(&db, &json!({"name":name,"category":"terminal"}), T)?;
        let first = reserve(&mut db, T, false, &src)?;
        assert_eq!(first["names"].as_array().unwrap().len(), 36);
        let outcome = finish(&mut db, 1, Outcome::Data(sample(T)), T, 0, &src)?;
        assert_eq!(outcome["next"], T + 60);
        let second = reserve(&mut db, T + 60, false, &src)?;
        assert_eq!(second["names"], json!([name]));
        let mut data = sample(T + 60);
        for q in &mut data {
            q["name"] = json!(name);
        }
        finish(&mut db, 2, Outcome::Data(data), T + 60, 0, &src)?;
        let snap = latest(&db)?;
        assert_eq!(snap.len(), 4);
        assert!(
            snap.iter()
                .all(|q| q["run"] == if q["name"] == name { 2 } else { 1 })
        );
        let dashboard = panel::dashboard(&db, T + 60)?;
        for idx in [0, 36] {
            assert_eq!(dashboard["items"][idx]["choices"][0]["ratio"], "6.75");
        }
        assert_eq!(
            db.query_row("SELECT count(*) FROM streaks", [], |r| r.get::<_, i64>(0))?,
            1
        );
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM coverage_slots WHERE item=1",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            2
        );
        let job = reserve(&mut db, T + 900, false, &src)?;
        assert!(!job["names"].as_array().unwrap().contains(&json!(name)));
        finish(&mut db, 3, Outcome::Rate(120), T + 900, 0, &src)?;
        assert_eq!(latest(&db)?.len(), 4);
        assert!(
            panel::dashboard(&db, T + 2000)?["items"][36]["choices"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        panel::settings(
            &db,
            &json!({"item":37,"mode":"local","target":7000,"enabled":true}),
            T + 2001,
        )?;
        setup(&db)?;
        assert_eq!(latest(&db)?.len(), 2);
        Ok(())
    }

    #[test]
    fn only_adaptive_items_change_on_complete_weeks() -> Result<()> {
        let mut db = init()?;
        let monday = 20003;
        assert_eq!((monday + 3) % 7, 0);
        let t = monday * 86400 - 28800;
        for id in [1, 2, 3, 4] {
            let mode = if id == 1 { "daily" } else { "fast" };
            for m in [mode, "auto"] {
                panel::settings(
                    &db,
                    &json!({"item":id,"mode":m,"target":7000,"enabled":true}),
                    t - 15 * 86400,
                )?;
            }
        }
        for d in 1..=14 {
            let at = t - d * 86400;
            for id in [1, 2, 3, 4, 5] {
                if id == 3 && d <= 3 {
                    continue;
                }
                let n = if id == 1 {
                    750
                } else if id == 4 {
                    300
                } else {
                    299
                };
                crate::live::snapshot(&db, id, at, Some(n), None)?;
            }
            db.execute("INSERT INTO market_samples(item,at,steam_at,run,currency,cost,net,ratio,platform) VALUES(1,?1,?1,0,'CNY',50,100,'5.00','BUFF')",[at])?;
        }
        rebalance(&mut db, t)?;
        rebalance(&mut db, t + 86400)?;
        let modes = db
            .prepare("SELECT mode FROM tracking WHERE item<=5 ORDER BY item")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        assert_eq!(modes, ["fast", "daily", "fast", "fast", "fast"]);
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
