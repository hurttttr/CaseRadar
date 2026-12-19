use crate::{ledger, pricing};
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::BTreeSet;
pub const DAY: i64 = 86400;
const DELAY: i64 = 7 * DAY;
const WINDOW: i64 = 3600;
fn midnight(t: i64) -> i64 {
    (t + 28800).div_euclid(DAY) * DAY - 28800
}

// Resolve only after the full observation window. An outcome, including a gap,
// cannot later be overwritten by a fee edit, a backfill, or quote retention.
pub fn settle(db: &Connection, now: i64) -> Result<()> {
    let mut signals = db.prepare(
        "SELECT a.id,a.item,a.at,COALESCE(json_extract(a.snapshot,'$.version'),1)
 FROM alerts a LEFT JOIN simulations s ON s.signal=a.id
 WHERE s.signal IS NULL AND a.at<=? ORDER BY a.at,a.id",
    )?;
    let mut rows = signals.query([now - DELAY - WINDOW])?;
    let mut first=db.prepare("SELECT q.source_at,q.fetched_at,q.bid_fen,COALESCE(q.net_bid_fen,f.net) AS payout,
 CASE WHEN q.net_bid_fen IS NULL THEN f.checked END
 FROM quotes q LEFT JOIN fees f ON f.bid=q.bid_fen AND f.version=?5 AND f.checked=(
 SELECT MAX(checked) FROM fees WHERE version=?5 AND bid=q.bid_fen AND checked<=?4 AND checked>q.fetched_at-2592000)
 WHERE q.item_id=?1 AND q.source='steamdt' AND q.platform='STEAM' AND q.currency='CNY'
 AND q.source_at>=?2 AND q.source_at<?3 AND q.fetched_at>=?2 AND q.fetched_at<?3
 AND q.source_at<=q.fetched_at AND q.fetched_at-q.source_at<=1800 AND payout>0
 ORDER BY q.fetched_at,q.source_at,q.rowid LIMIT 1")?;
    while let Some(s) = rows.next()? {
        let (id, item, at, version): (i64, i64, i64, i64) =
            (s.get(0)?, s.get(1)?, s.get(2)?, s.get(3)?);
        let start = at + DELAY;
        let mut result = first.query(params![item, start, start + WINDOW, at, version])?;
        if let Some(r) = result.next()? {
            db.execute("INSERT OR IGNORE INTO simulations(signal,resolved,source_at,fetched_at,bid,net,fee_checked) VALUES (?,?,?,?,?,?,?)",params![id,now,r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,Option<i64>>(2)?,r.get::<_,i64>(3)?,r.get::<_,Option<i64>>(4)?])?;
        } else {
            db.execute(
                "INSERT OR IGNORE INTO simulations(signal,resolved) VALUES (?,?)",
                [id, now],
            )?;
        }
    }
    Ok(())
}

pub fn check(db: &Connection, id: i64, v: &Value, now: i64) -> Result<Value> {
    let result = v["result"].as_str().unwrap_or("");
    ensure!(
        matches!(
            result,
            "已核价" | "价格已变" | "数量不足" | "已买入" | "跳过"
        ),
        "请选择核价结果"
    );
    let (qty, total) = if v["qty"].is_null() && v["total"].is_null() {
        (None, None)
    } else {
        (
            Some(ledger::amount(v, "qty")?),
            Some(ledger::amount(v, "total")?),
        )
    };
    let version = ledger::num(v, "version")?;
    let at = db
        .query_row("SELECT at FROM alerts WHERE id=?", [id], |r| {
            r.get::<_, i64>(0)
        })
        .optional()?;
    ensure!(at.is_some_and(|t| t <= now), "信号不存在");
    let changed = if version == 0 {
        db.execute(
            "INSERT OR IGNORE INTO signal_reviews VALUES (?,?,?,?,?,1)",
            params![id, now, result, qty, total],
        )?
    } else {
        db.execute("UPDATE signal_reviews SET checked=?,result=?,qty=?,total=?,version=version+1 WHERE signal=? AND version=?",params![now,result,qty,total,id,version])?
    };
    ensure!(changed == 1, "核价版本冲突，请刷新");
    Ok(json!({"version":version+1}))
}

fn hit(cost: i64, net: i64) -> bool {
    i128::from(cost) * 10 <= i128::from(net) * 7
}
fn ratio(cost: i64, net: i64) -> String {
    pricing::discount(cost.into(), net.into(), 100)
}
fn stats(values: &mut [(i64, i64)]) -> Value {
    values.sort_by(|&(a, b), &(c, d)| {
        (i128::from(a) * i128::from(d)).cmp(&(i128::from(c) * i128::from(b)))
    });
    let n = values.len();
    if n == 0 {
        return json!({"n":0,"hit":0,"median":null,"p90":null});
    }
    let (a, b) = values[(n - 1) / 2];
    let (c, d) = values[n / 2];
    let median = pricing::discount(
        i128::from(a) * i128::from(d) + i128::from(c) * i128::from(b),
        2 * i128::from(b) * i128::from(d),
        100,
    );
    let (p, q) = values[(9 * n).div_ceil(10) - 1];
    json!({"n":n,"hit":values.iter().filter(|(c,n)|hit(*c,*n)).count(),"median":median,"p90":ratio(p,q)})
}

pub fn range(db: &Connection, period: &str, now: i64) -> Result<(i64, i64)> {
    let first = db
        .query_row("SELECT at FROM review_start WHERE id=1", [], |r| {
            r.get::<_, i64>(0)
        })
        .optional()?;
    match period {
        "first" => {
            let start = first.unwrap_or(midnight(now));
            Ok((start, start + 30 * DAY))
        }
        "30" | "90" => {
            let end = midnight(now) + DAY;
            Ok((end - period.parse::<i64>()? * DAY, end))
        }
        _ => anyhow::bail!("请选择首期、30 天或 90 天"),
    }
}
pub fn report(db: &Connection, period: &str, now: i64) -> Result<Value> {
    settle(db, now)?;
    let (from, to) = range(db, period, now)?;
    let mut stmt=db.prepare("SELECT a.id,a.item,a.at,a.snapshot,i.market_hash_name,
 s.net,s.source_at,s.fetched_at,r.result,r.checked,r.qty,r.total,COALESCE(r.version,0),s.bid,s.fee_checked
 FROM alerts a JOIN items i ON a.item=i.id LEFT JOIN simulations s ON s.signal=a.id
 LEFT JOIN signal_reviews r ON r.signal=a.id WHERE a.at>=? AND a.at<? AND a.at<=?
 ORDER BY a.at,a.id")?;
    let mut rows = stmt.query(params![midnight(from), to, now])?;
    let mut seen = BTreeSet::new();
    let mut days = BTreeSet::new();
    let mut signals = Vec::new();
    let (mut before, mut after) = (vec![], vec![]);
    let (mut pending, mut missing, mut reviewed) = (0usize, 0usize, 0usize);
    while let Some(r) = rows.next()? {
        let (id, item, at): (i64, i64, i64) = (r.get(0)?, r.get(1)?, r.get(2)?);
        let snap: Value = serde_json::from_str(&r.get::<_, String>(3)?)?;
        let best = &snap["best"];
        let cost = ledger::amount(best, "cost")?;
        let net = ledger::amount(best, "net")?;
        let first = seen.insert((item, midnight(at)));
        if at < from {
            continue;
        }
        let due = at + DELAY;
        let payout: Option<i64> = r.get(5)?;
        let result: Option<String> = r.get(8)?;
        if result.is_some() {
            reviewed += 1
        }
        let state = if !first {
            "同日后续"
        } else {
            days.insert(midnight(at));
            before.push((cost, net));
            if now < due + WINDOW {
                pending += 1;
                if now < due { "未到期" } else { "采样中" }
            } else if let Some(n) = payout {
                after.push((cost, n));
                if hit(cost, n) {
                    "七折达标"
                } else {
                    "超七折"
                }
            } else {
                missing += 1;
                "缺测"
            }
        };
        signals.push(json!({"id":id,"item":item,"at":at,"name":r.get::<_,String>(4)?,"snapshot":snap,"due":due,"first":first,"state":state,
 "net":payout,"discount":payout.map(|n|ratio(cost,n)),"sourceAt":r.get::<_,Option<i64>>(6)?,"fetchedAt":r.get::<_,Option<i64>>(7)?,
 "result":result,"checked":r.get::<_,Option<i64>>(9)?,"qty":r.get::<_,Option<i64>>(10)?,"total":r.get::<_,Option<i64>>(11)?,"version":r.get::<_,i64>(12)?,"bid":r.get::<_,Option<i64>>(13)?,"feeAt":r.get::<_,Option<i64>>(14)?}));
    }
    signals.reverse();
    let mature = after.len() + missing;
    let enough = after.len() >= 20 && after.len() * 5 >= mature * 4;
    let lots = ledger::list(db)?;
    let closed: Vec<_> = lots
        .iter()
        .filter(|l| {
            l["closed"]
                .as_i64()
                .is_some_and(|t| t >= from && t < to && t <= now)
        })
        .collect();
    let sum = |key: &str| {
        closed
            .iter()
            .filter_map(|l| l[key].as_i64())
            .map(i128::from)
            .sum::<i128>()
    };
    let (cost, net) = (sum("cost"), sum("net"));
    let actual = json!({"n":closed.len(),"hit":closed.iter().filter(|l|hit(l["cost"].as_i64().unwrap(),l["net"].as_i64().unwrap())).count(),
 "ratio":(net>0).then(||pricing::discount(cost,net,100)),"cost":cost,"net":net});
    Ok(
        json!({"from":from,"to":to,"now":now,"completeAt":to+DELAY+WINDOW,"days":days.len(),"signals":signals,"reviewed":reviewed,"pending":pending,"missing":missing,"mature":mature,"enough":enough,"before":stats(&mut before),"after":stats(&mut after),"actual":actual}),
    )
}

pub fn coverage_sample(
    db: &Connection,
    started: i64,
    now: i64,
    samples: &[Value],
    historical: bool,
) -> Result<()> {
    let mut tracked=db.prepare("SELECT i.id,i.market_hash_name,coalesce(w.target,7000) FROM tracking t JOIN items i ON i.id=t.item LEFT JOIN watch w ON w.item=i.id WHERE coalesce(w.enabled,1)=1 AND t.added<=?1 AND (NOT EXISTS(SELECT 1 FROM poll_runs p JOIN poll_members m ON m.run=p.id WHERE p.started=?1) OR t.item IN (SELECT m.item FROM poll_runs p JOIN poll_members m ON m.run=p.id WHERE p.started=?1))")?;
    let mut active = tracked.query([started])?;
    while let Some(row) = active.next()? {
        let item = row.get::<_, i64>(0)?;
        let name = row.get::<_, String>(1)?;
        let target = row.get::<_, i64>(2)?;
        let mut offers = Value::Null;
        if !historical
            && !samples.is_empty()
            && let Some(raw) = db
                .query_row(
                    "SELECT quotes_json FROM live_items WHERE item=?",
                    [item],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
        {
            let quotes: Vec<crate::import::Quote> = serde_json::from_str(&raw)?;
            offers = crate::panel::offers(db, &quotes, now, target)?;
        }
        let find = |platform: &str| {
            samples
                .iter()
                .find(|q| q["name"] == name && q["platform"] == platform)
        };
        let steam = find("STEAM");
        for platform in ["BUFF", "UU"] {
            let buy = find(platform);
            let times = (
                buy.and_then(|q| q["at"].as_i64()),
                steam.and_then(|q| q["at"].as_i64()),
            );
            let reason = match times {
                _ if samples.is_empty() => "采集失败",
                _ if steam.is_none() || buy.is_none() => "平台缺失",
                _ if steam.and_then(|q| crate::steamdt::fen(&q["bid"])).is_none() => {
                    "缺 Steam 求购"
                }
                _ if buy.and_then(|q| crate::steamdt::fen(&q["ask"])).is_none() => "缺买入价",
                (Some(a), Some(b))
                    if !(0..=1800).contains(&(now - a)) || !(0..=1800).contains(&(now - b)) =>
                {
                    "时间异常或过期"
                }
                (Some(a), Some(b)) if a.abs_diff(b) > 900 => "两侧不同步",
                (Some(_), Some(_)) => "",
                _ => "缺来源时间",
            };
            let choice = offers["choices"]
                .as_array()
                .and_then(|cs| cs.iter().find(|c| c["platform"] == platform));
            let paired = reason.is_empty();
            let priced = paired && choice.is_some();
            let why = if paired && !priced {
                if historical {
                    "历史核费未知"
                } else {
                    "单位或净额未核实"
                }
            } else {
                reason
            };
            if priced && let Some(c) = choice {
                db.execute(
                    "INSERT OR IGNORE INTO trend_points VALUES (?,?,?,?,?)",
                    params![
                        item,
                        platform,
                        started,
                        c["cost"].as_i64(),
                        c["net"].as_i64()
                    ],
                )?;
            }
            db.execute(
                "INSERT OR IGNORE INTO coverage_slots VALUES (?,?,?,?,?,?,?)",
                params![
                    item,
                    platform,
                    started,
                    paired,
                    priced,
                    priced && choice.is_some_and(|q| q["hit"] == true),
                    why
                ],
            )?;
        }
    }
    Ok(())
}

pub fn initialize(db: &Connection, now: i64, interval: i64) -> Result<()> {
    let start = db
        .query_row("SELECT at FROM review_start", [], |r| r.get::<_, i64>(0))
        .optional()?
        .unwrap_or(now);
    let last = db
        .query_row(
            "SELECT seconds FROM review_cadence ORDER BY at DESC LIMIT 1",
            [],
            |r| r.get::<_, i64>(0),
        )
        .optional()?;
    if last.is_none() {
        let mut stmt=db.prepare("SELECT started,finished,samples FROM poll_runs WHERE manual=0 AND finished IS NOT NULL ORDER BY started")?;
        let mut rs = stmt.query([])?;
        while let Some(r) = rs.next()? {
            let samples: Vec<Value> = serde_json::from_str(&r.get::<_, String>(2)?)?;
            coverage_sample(db, r.get(0)?, r.get(1)?, &samples, true)?;
        }
    }
    if last != Some(interval) {
        db.execute(
            "INSERT OR REPLACE INTO review_cadence VALUES (?,?)",
            params![if last.is_none() { start } else { now }, interval],
        )?;
    }
    settle(db, now)
}

pub fn coverage(db: &Connection, period: &str, now: i64) -> Result<Value> {
    let (from, to) = range(db, period, now)?;
    coverage_range(db, from, to.min(now + 1))
}
pub fn coverage_range(db: &Connection, from: i64, end: i64) -> Result<Value> {
    let mut results = vec![];
    let Some(anchor) = db
        .query_row("SELECT at FROM review_start", [], |r| r.get::<_, i64>(0))
        .optional()?
    else {
        return Ok(json!([]));
    };
    let mut stmt = db.prepare("SELECT at,seconds FROM review_cadence WHERE at<? ORDER BY at")?;
    let mut cadence = stmt
        .query_map([end], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    cadence.push((end, 0));
    let mut tracked=db.prepare("SELECT i.id,i.market_hash_name FROM items i WHERE EXISTS(SELECT 1 FROM tracking t WHERE t.item=i.id) OR EXISTS(SELECT 1 FROM tracking_events e WHERE e.item=i.id) ORDER BY i.id")?;
    let mut active = tracked.query([])?;
    while let Some(row) = active.next()? {
        let item = row.get::<_, i64>(0)?;
        let name = row.get::<_, String>(1)?;
        let modes = db
            .prepare("SELECT at,mode FROM tracking_events WHERE item=? ORDER BY at")?
            .query_map([item], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let initial = if modes.is_empty() { "fast" } else { "local" };
        let mut daily_dates = BTreeSet::new();
        let mut events =
            db.prepare("SELECT at,enabled FROM watch_events WHERE item=? ORDER BY at")?;
        let events = events
            .query_map([item], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, bool>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut expected = 0;
        for segment in cadence.windows(2) {
            let (t, step) = segment[0];
            let base = t.max(anchor);
            let mut slot = base + ((from - base).max(0) + step - 1) / step * step;
            while slot < segment[1].0 {
                if events
                    .iter()
                    .rev()
                    .find(|(at, _)| *at <= slot)
                    .is_none_or(|e| e.1)
                {
                    let mode = modes
                        .iter()
                        .rev()
                        .find(|e| e.0 <= slot)
                        .map(|e| e.1.as_str())
                        .unwrap_or(initial);
                    if mode == "fast" || (mode == "daily" && daily_dates.insert(midnight(slot))) {
                        expected += 1
                    }
                }
                slot += step;
            }
        }
        for platform in ["BUFF", "UU"] {
            let (attempts,paired,priced,hits):(i64,i64,i64,i64)=db.query_row("SELECT count(*),coalesce(sum(paired),0),coalesce(sum(priced),0),coalesce(sum(hit),0) FROM coverage_slots WHERE item=? AND platform=? AND at>=? AND at<?",params![item,platform,from,end],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
            let mut reasons=db.prepare("SELECT reason,count(*) FROM coverage_slots WHERE item=? AND platform=? AND at>=? AND at<? AND reason<>'' GROUP BY reason ORDER BY count(*) DESC")?;
            let reasons = reasons
                .query_map(params![item, platform, from, end], |r| {
                    Ok(json!({"label":r.get::<_,String>(0)?,"n":r.get::<_,i64>(1)?}))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let (signals,checked):(i64,i64)=db.query_row("SELECT count(*),count(r.signal) FROM alerts a LEFT JOIN signal_reviews r ON a.id=r.signal WHERE item=? AND json_extract(snapshot,'$.best.platform')=? AND at>=? AND at<?",params![item,platform,from,end],|r|Ok((r.get(0)?,r.get(1)?)))?;
            let denominator = attempts.max(expected);
            results.push(json!({"item":item,"name":name,"platform":platform,"expected":denominator,"attempts":attempts,"paired":paired,"priced":priced,"hits":hits,"signals":signals,"checked":checked,"reasons":reasons,"sufficient":denominator>0&&paired*10>=denominator*9&&priced*10>=paired*9}));
        }
    }
    Ok(json!(results))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    const T: i64 = 1767225600;
    fn fixture() -> Result<Connection> {
        let db = Connection::open_in_memory()?;
        db::init(&db)?;
        db.execute_batch(include_str!("../tests/fixtures/review.sql"))?;
        crate::monitor::setup(&db)?;
        Ok(db)
    }
    #[test]
    fn historical_month_and_frozen_results() -> Result<()> {
        let db = fixture()?;
        let t = T + 38 * DAY;
        let r = report(&db, "first", t)?;
        assert_eq!(r["signals"].as_array().unwrap().len(), 31);
        assert_eq!(r["days"], 30);
        assert_eq!(r["before"]["n"], 30);
        assert_eq!(r["mature"], 30);
        assert_eq!(r["pending"], 0);
        assert_eq!(r["missing"], 6);
        assert_eq!(r["enough"], true);
        assert_eq!(
            r["after"],
            json!({"n":24,"hit":12,"median":"7.13","p90":"7.50"})
        );
        assert_eq!(r["actual"]["n"], 0);
        db.execute("DELETE FROM quotes", [])?;
        assert_eq!(r, report(&db, "first", t)?);
        assert_eq!(report(&db, "30", t)?["days"], 21); // Days 9 through 29. Today is included.
        Ok(())
    }
    #[test]
    fn end_exclusive_and_no_backfill() -> Result<()> {
        let db = fixture()?;
        db.execute("DELETE FROM alerts WHERE id<>1", [])?;
        db.execute("DELETE FROM quotes", [])?;
        let start = T + DELAY;
        let q = |source: i64, fetch: i64, bid: i64| {
            db.execute("INSERT INTO quotes(item_id,platform,source,currency,source_at,fetched_at,bid_fen) VALUES (1,'STEAM','steamdt','CNY',?,?,?)",params![source,fetch,bid])
        };
        db.execute("INSERT INTO fees VALUES (184,160,?,1)", [T + 1])?;
        db.execute("INSERT INTO fees VALUES (190,164,?,1)", [T])?;
        q(start - 1, start + 1, 190)?;
        q(start, start + 2, 184)?;
        q(start + 3599, start + 3600, 190)?;
        q(start + 3600, start + 3605, 190)?;
        let r = report(&db, "first", start + 3599)?;
        assert_eq!(r["pending"], 1);
        assert_eq!(r["mature"], 0);
        assert_eq!(r["signals"][0]["state"], "采样中");
        let r = report(&db, "first", start + 3600)?;
        assert_eq!(r["missing"], 1);
        assert_eq!(r["after"]["n"], 0);
        assert!(r["after"]["p90"].is_null());
        q(start + 10, start + 11, 190)?;
        assert_eq!(report(&db, "first", start + 7200)?["missing"], 1);
        Ok(())
    }
    #[test]
    fn prior_fee_and_fixed_target() -> Result<()> {
        let db = fixture()?;
        db.execute("INSERT INTO fees VALUES(171,156,?,1)", [T - 1])?;
        db.execute("INSERT INTO fees VALUES(171,180,?,1)", [T + 100])?;
        db.execute("INSERT INTO quotes(item_id,platform,source,currency,source_at,fetched_at,bid_fen) VALUES (1,'STEAM','steamdt','CNY',?1,?1,171)",[T+DELAY])?;
        let r = report(&db, "first", T + DELAY + WINDOW)?;
        assert_eq!(r["after"]["median"], "6.92");
        assert_eq!(r["after"]["hit"], 1);
        assert_eq!(r["enough"], false);
        Ok(())
    }
    #[test]
    fn manual_review_is_separate_from_ledger() -> Result<()> {
        let mut db = fixture()?;
        let event = json!({"result":"已买入","version":0,"qty":10,"total":1080});
        check(&db, 1, &event, T + 60)?;
        assert!(check(&db, 1, &event, T + 61).is_err());
        let mut v = json!({"item":1,"platform":"UU","qty":10,"cost":1080,"received":T+600,"key":"sample-01","signal":1});
        assert!(ledger::record(&mut db, "buy", 0, &v, T + 700).is_err());
        assert!(ledger::list(&db)?.is_empty());
        v["platform"] = json!("BUFF");
        ledger::record(&mut db, "buy", 0, &v, T + 700)?;
        assert_eq!(ledger::list(&db)?[0]["signal"], 1);
        let r = report(&db, "first", T + 700)?;
        assert_eq!(r["reviewed"], 1);
        assert_eq!(r["actual"]["n"], 0);
        Ok(())
    }
    #[test]
    fn coverage_excludes_pauses_but_not_outages() -> Result<()> {
        let db = fixture()?;
        initialize(&db, T, 900)?;
        db.execute("INSERT INTO watch_events VALUES (1,?,0)", [T + 900])?;
        db.execute("INSERT INTO watch_events VALUES (1,?,1)", [T + 1800])?;
        let samples = vec![
            json!({"name":"Kilowatt Case","platform":"STEAM","bid":"1.84","at":T}),
            json!({"name":"Kilowatt Case","platform":"BUFF","ask":"1.08","at":T}),
        ];
        coverage_sample(&db, T, T, &samples, true)?;
        let c = coverage(&db, "first", T + 2701)?;
        assert_eq!(c[0]["expected"], 3);
        assert_eq!(c[0]["paired"], 1);
        assert_eq!(c[0]["attempts"], 1);
        assert_eq!(c[1]["paired"], 0);
        assert_eq!(c[0]["sufficient"], false);
        Ok(())
    }
}
