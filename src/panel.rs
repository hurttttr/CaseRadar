use crate::{db, import::Quote, ledger, pricing};
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub fn settings(db: &Connection, v: &Value, now: i64) -> Result<Value> {
    let tx = db.unchecked_transaction()?;
    let db = &*tx;
    if let Some(name) = v["name"].as_str() {
        let name = name.trim();
        let category = v["category"].as_str().unwrap_or_default();
        ensure!(
            !name.is_empty() && name.len() <= 512 && !name.chars().any(char::is_control),
            "无效商品名"
        );
        ensure!(crate::import::valid_category(category), "未知品类");
        ensure!(db.execute("INSERT INTO items(market_hash_name,category) VALUES(?,?) ON CONFLICT(market_hash_name) DO NOTHING",[name,category])?==1,"商品已存在，请在观察池修改设置");
        let id = db.last_insert_rowid();
        track(db, id, v["mode"].as_str().unwrap_or("daily"), now)?;
    } else if v["bid"].is_number() {
        let bid = ledger::amount(v, "bid")?;
        let net = ledger::amount(v, "net")?;
        ensure!(net <= bid, "净额超过买方支付价");
        db.execute(
            "INSERT OR REPLACE INTO fees VALUES (?,?,?,1)",
            params![bid, net, now],
        )?;
    } else {
        let id = ledger::num(v, "item")?;
        if let Some(mode) = v["mode"].as_str() {
            track(db, id, mode, now)?;
        }
        let target = ledger::num(v, "target")?;
        ensure!((1..=10000).contains(&target), "目标须在 0.01 到 10 折之间");
        db.execute(
            "INSERT OR REPLACE INTO watch VALUES (?,?,?)",
            params![
                ledger::num(v, "item")?,
                v["enabled"]
                    .as_bool()
                    .ok_or_else(|| anyhow::anyhow!("缺少启用状态"))?,
                target
            ],
        )?;
        db.execute(
            "INSERT OR REPLACE INTO watch_events VALUES (?,?,?)",
            params![
                ledger::num(v, "item")?,
                now,
                v["enabled"].as_bool().unwrap()
            ],
        )?;
        db.execute(
            "DELETE FROM streaks WHERE item=?",
            [ledger::num(v, "item")?],
        )?;
    }
    if !v["bid"].is_number() {
        db.execute("UPDATE poll_control SET next_at=min(next_at,allowed_at) WHERE failures=0 AND paused=''",[])?;
    }
    tx.commit()?;
    Ok(json!(true))
}

fn track(db: &Connection, id: i64, mode: &str, now: i64) -> Result<()> {
    ensure!(
        matches!(mode, "fast" | "daily" | "local" | "auto"),
        "无效采集频率"
    );
    if mode == "local" {
        db.execute("DELETE FROM tracking WHERE item=?", [id])?;
        db.execute("DELETE FROM live_items WHERE item=?", [id])?;
    } else {
        if mode == "auto" {
            db.execute("INSERT INTO tracking(item,mode,added,adaptive) VALUES(?,'daily',?,1) ON CONFLICT(item) DO UPDATE SET adaptive=1",params![id,now])?;
        } else {
            db.execute("INSERT INTO tracking(item,mode,added) VALUES(?,?,?) ON CONFLICT(item) DO UPDATE SET mode=excluded.mode,adaptive=0,due=0,bid_at=0 WHERE mode<>excluded.mode OR adaptive=1",params![id,mode,now])?;
        }
    }
    db.execute("INSERT OR REPLACE INTO tracking_events VALUES(?1,?2,coalesce((SELECT mode FROM tracking WHERE item=?1),'local'))",params![id,now])?;
    Ok(())
}

pub fn offers(db: &Connection, rows: &[Quote], now: i64, target: i64) -> Result<Value> {
    let mut out = json!({"choices":[],"reason":"缺 Steam 报价"});
    let Some(s) = rows.iter().find(|q| q.platform == "STEAM") else {
        return Ok(out);
    };
    if now - s.at > 1800 {
        out["reason"] = json!("Steam 报价过期");
        return Ok(out);
    }
    let mut net = s.net;
    let mut fee_expiry = i64::MAX;
    if net.is_none() && s.bid.is_some() {
        let fee:Option<(i64,i64)>=db.query_row("SELECT net,checked FROM fees WHERE bid=? AND version=1 AND checked<=? AND checked>? ORDER BY checked DESC LIMIT 1",params![s.bid,now,now-2592000],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
        if let Some((n, t)) = fee {
            net = Some(n);
            fee_expiry = t + 2592000 - 1;
            out["checked"] = json!(t)
        }
    }
    let Some(net) = net else {
        out["reason"] = json!("Steam 待核费");
        return Ok(out);
    };
    let n = i128::from(net);
    out["net"] = json!(net);
    out["ceiling"] = json!((n * i128::from(target) / 10000) as i64);
    out["wide"] =
        json!(matches!((s.ask,s.bid),(Some(a),Some(b)) if i128::from(b)*10<i128::from(a)*9));
    let mut choices = vec![];
    let mut reasons = vec![];
    for b in rows.iter().filter(|q| q.platform != "STEAM") {
        match pricing::evaluate(s,b,now){
 Ok(c)=>choices.push(json!({"platform":b.platform,"at":b.at,"cost":c as i64,"net":net,"ratio":pricing::discount(c,n,100),"down5":pricing::discount(c,n,95),"down10":pricing::discount(c,n,90),"hit":c*10000<=i128::from(target)*n,"expires":(s.at.min(b.at)+1800).min(fee_expiry)})),
 Err(e)=>reasons.push(format!("{} {e}",b.platform))
 }
    }
    choices.sort_by_key(|c| c["cost"].as_i64());
    out["reason"] = if !choices.is_empty() {
        Value::Null
    } else if reasons.is_empty() {
        json!("缺买入报价")
    } else {
        json!(reasons.join("，"))
    };
    out["choices"] = json!(choices);
    Ok(out)
}

pub fn dashboard(db: &Connection, now: i64) -> Result<Value> {
    let mut stmt=db.prepare("SELECT id,market_hash_name,category,COALESCE(enabled,1),COALESCE(target,7000),coalesce(t.mode,'local'),coalesce(t.adaptive,0) FROM items LEFT JOIN watch w ON w.item=id LEFT JOIN tracking t ON t.item=id ORDER BY id")?;
    let mut items = vec![];
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let id: i64 = r.get(0)?;
        let target: i64 = r.get(4)?;
        let live: Option<String> = db
            .query_row(
                "SELECT quotes_json FROM live_items WHERE item=?",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        let qs: Vec<Quote> = if let Some(raw) = &live {
            serde_json::from_str(raw)?
        } else {
            db::latest(db, id, now)?
        };
        let mut item = offers(db, &qs, now, target)?;
        item["id"] = json!(id);
        item["source"] = json!(if live.is_some() { "SteamDT" } else { "CSV" });
        item["name"] = json!(r.get::<_, String>(1)?);
        item["category"] = json!(r.get::<_, String>(2)?);
        item["enabled"] = json!(r.get::<_, bool>(3)?);
        item["adaptive"] = json!(r.get::<_, bool>(6)?);
        item["mode"] = json!(r.get::<_, String>(5)?);
        item["target"] = json!(target);
        item["quotes"] = json!(qs);
        items.push(item);
    }
    let last: Option<i64> = db.query_row(
        "SELECT MAX(fetched_at) FROM quotes WHERE source='csv'",
        [],
        |r| r.get(0),
    )?;
    Ok(json!({"now":now,"last":last,"items":items,"lots":ledger::list(db)?}))
}

pub fn history(db: &Connection, id: i64, days: i64, now: i64) -> Result<Value> {
    ensure!(matches!(days, 7 | 30 | 90 | 365), "区间无效");
    let start = now - days * 86400;
    if let Some(auto) = crate::live::history(db, id, start, now)? {
        return Ok(auto);
    }
    let step = days * 86400 / 720;
    let mut stmt=db.prepare("SELECT platform,ask_fen,bid_fen,buy_fee_fen,net_bid_fen,source_at FROM quotes WHERE item_id=? AND source=CASE WHEN EXISTS(SELECT 1 FROM quotes WHERE item_id=?1 AND source='steamdt') THEN 'steamdt' ELSE 'csv' END AND source_at BETWEEN ? AND ? ORDER BY source_at")?;
    let mut rows = stmt.query(params![id, start - 1800, now])?;
    let mut latest: Vec<Quote> = vec![];
    let mut buckets = BTreeMap::new();
    let mut time = None;
    let mut valid = 0;
    let mut samples = 0;
    let mut segment = 0;
    let mut expires = 0;
    let mut continuity = [(0_i64, 0_i64); 2];
    let mut capture = |t: i64, qs: &[Quote]| -> Result<()> {
        if t < start {
            return Ok(());
        }
        samples += 1;
        let offer = offers(db, qs, t, 7000)?;
        if !offer["choices"][0].is_null() {
            valid += 1;
            let mut prices = json!({});
            for (j, p) in ["BUFF", "UU"].iter().enumerate() {
                let (until, part) = &mut continuity[j];
                if let Some(c) = offer["choices"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|c| c["platform"] == *p)
                {
                    if t > *until {
                        *part += 1;
                    }
                    *until = c["expires"].as_i64().unwrap_or(t);
                    prices[*p] = json!({"cost":c["cost"],"part":part});
                } else {
                    *until = 0;
                }
            }
            if t > expires {
                segment += 1
            }
            expires = offer["choices"][0]["expires"].as_i64().unwrap_or(t);
            let index = ((t - start) / step).min(719);
            buckets.insert(
                index,
                json!({"at":t,"index":index,"segment":segment,"prices":prices,"best":{"platform":offer["choices"][0]["platform"],"ratio":offer["choices"][0]["ratio"],"net":offer["net"],"cost":offer["choices"][0]["cost"]}}),
            );
        } else {
            expires = 0;
            for (until, _) in &mut continuity {
                *until = 0;
            }
        }
        Ok(())
    };
    while let Some(r) = rows.next()? {
        let at: i64 = r.get(5)?;
        if let Some(t) = time
            && t != at
        {
            capture(t, &latest)?
        }
        time = Some(at);
        let platform: String = r.get(0)?;
        latest.retain(|q| q.platform != platform);
        latest.push(Quote {
            name: String::new(),
            category: String::new(),
            platform,
            ask: r.get(1)?,
            bid: r.get(2)?,
            fee: r.get(3)?,
            net: r.get(4)?,
            at,
        });
    }
    if let Some(t) = time {
        capture(t, &latest)?
    }
    Ok(
        json!({"points":buckets.into_values().collect::<Vec<_>>(),"start":start,"end":now,"samples":samples,"valid":valid}),
    )
}
