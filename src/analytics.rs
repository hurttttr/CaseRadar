use crate::{ledger, pricing, review};
use anyhow::{Context, Result, ensure};
use chrono::NaiveDate;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
const DAY: i64 = 86400;
pub fn boundary(t: i64) -> i64 {
    (t + 28800).div_euclid(DAY) * DAY - 28800
}
fn date(t: i64) -> String {
    pricing::local(t)[..10].to_owned()
}
fn month(t: i64) -> String {
    date(t)[..7].to_owned()
}
fn median(v: &mut [f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    Some((v[(v.len() - 1) / 2] + v[v.len() / 2]) / 2.)
}
fn distribution(mut v: Vec<f64>) -> Value {
    let med = median(&mut v);
    json!({"min":v.first(),"median":med,"max":v.last()})
}
fn daily(db: &Connection, day: i64, item: i64, p: &str, expected: i64) -> Result<Value> {
    let mut stmt=db.prepare("SELECT a.cost,a.net,b.cost,a.at FROM trend_points a LEFT JOIN trend_points b ON a.at=b.at AND a.item=b.item AND b.platform=CASE a.platform WHEN 'BUFF' THEN 'UU' ELSE 'BUFF' END WHERE a.item=? AND a.platform=? AND a.at>=? AND a.at<?")?;
    let mut rows = stmt.query(params![item, p, day, day + DAY])?;
    let (mut costs, mut nets, mut ratios, mut diffs) = (vec![], vec![], vec![], vec![]);
    let mut wins = 0.;
    let mut hits = 0;
    let mut best = Value::Null;
    let mut lowest = f64::INFINITY;
    while let Some(r) = rows.next()? {
        let (cost, net, other): (i64, i64, Option<i64>) = (r.get(0)?, r.get(1)?, r.get(2)?);
        costs.push(cost as f64);
        nets.push(net as f64);
        ratios.push(10. * cost as f64 / net as f64);
        if i128::from(cost) * 10 <= i128::from(net) * 7 {
            hits += 1;
        }
        if *ratios.last().unwrap() < lowest {
            lowest = *ratios.last().unwrap();
            best = json!({"at":r.get::<_,i64>(3)?,"cost":cost,"net":net});
        }
        if let Some(other) = other {
            wins += if cost < other {
                1.
            } else if cost == other {
                0.5
            } else {
                0.
            };
            diffs.push(if p == "BUFF" {
                0.
            } else {
                (cost - other) as f64
            });
        }
    }
    let (attempts,paired,priced):(i64,i64,i64)=db.query_row("SELECT count(*),coalesce(sum(paired),0),coalesce(sum(priced),0) FROM coverage_slots WHERE item=? AND platform=? AND at>=? AND at<?",params![item,p,day,day+DAY],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
    Ok(
        json!({"day":date(day),"item":item,"platform":p,"version":1,"expected":expected.max(attempts),"attempts":attempts,"paired":paired,"priced":priced,"samples":ratios.len(),"seven":hits>0,"hits":hits,"best":best,"cost":distribution(costs),"net":distribution(nets),"ratio":distribution(ratios),"common":diffs.len(),"wins":wins,"diff":median(&mut diffs)}),
    )
}
fn aggregate(rows: &[Value]) -> Value {
    let sum = |key: &str| rows.iter().filter_map(|r| r[key].as_i64()).sum::<i64>();
    let mut medians = rows
        .iter()
        .filter_map(|r| r["ratio"]["median"].as_f64())
        .collect::<Vec<_>>();
    json!({"days":medians.len(),"seven":rows.iter().filter(|d|d["seven"]==true).count(),"expected":sum("expected"),"paired":sum("paired"),"priced":sum("priced"),"common":sum("common"),"wins":rows.iter().filter_map(|r|r["wins"].as_f64()).sum::<f64>(),"median":median(&mut medians)})
}
fn save_month(db: &Connection, day: i64, item: i64, p: &str) -> Result<()> {
    let m = month(day);
    let mut stmt = db.prepare(
        "SELECT values_json FROM daily_stats WHERE day>=? AND day<? AND item=? AND platform=?",
    )?;
    let mut rs = stmt.query(params![day - 31 * DAY, day + 32 * DAY, item, p])?;
    let mut values = vec![];
    while let Some(r) = rs.next()? {
        let v: Value = serde_json::from_str(&r.get::<_, String>(0)?)?;
        if v["day"].as_str().is_some_and(|d| d.starts_with(&m)) {
            values.push(v)
        }
    }
    ensure!(!values.is_empty(), "汇总缺失");
    db.execute(
        "INSERT OR REPLACE INTO monthly_stats VALUES(?,?,?,?)",
        params![m, item, p, aggregate(&values).to_string()],
    )?;
    Ok(())
}
pub fn archive(db: &mut Connection, now: i64) -> Result<bool> {
    let today = boundary(now);
    let tx = db.transaction()?;
    let next: Option<i64> = tx.query_row(
        "SELECT min(day) FROM changed_days WHERE day<?",
        [today],
        |r| r.get(0),
    )?;
    let checkpoint = tx
        .query_row(
            "SELECT CAST(value AS INTEGER) FROM service_state WHERE key='archived'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .optional()?;
    let first = tx
        .query_row("SELECT at FROM review_start", [], |r| r.get::<_, i64>(0))
        .optional()?;
    let sequential = checkpoint
        .map(|d| d + DAY)
        .or_else(|| first.map(boundary))
        .filter(|t| *t < today);
    if let Some(day) = next.into_iter().chain(sequential).min() {
        let coverage = review::coverage_range(&tx, day, day + DAY)?;
        for row in coverage.as_array().context("覆盖数据异常")? {
            let id = row["item"].as_i64().unwrap();
            let platform = row["platform"].as_str().unwrap();
            let expected = row["expected"].as_i64().unwrap();
            let v = daily(&tx, day, id, platform, expected)?;
            ensure!(
                v["samples"] == v["priced"] || v["samples"] == 0,
                "聚合核验失败"
            );
            let old=tx.query_row("SELECT json_extract(values_json,'$.samples') FROM daily_stats WHERE day=? AND item=? AND platform=?",params![day,id,platform],|r|r.get::<_,i64>(0)).optional()?;
            if old.is_none_or(|n| n <= v["samples"].as_i64().unwrap()) {
                tx.execute(
                    "INSERT OR REPLACE INTO daily_stats VALUES (?,?,?,?)",
                    params![day, id, platform, v.to_string()],
                )?;
                save_month(&tx, day, id, platform)?;
            }
        }
        tx.execute("DELETE FROM changed_days WHERE day=?", [day])?;
        if Some(day) == sequential {
            tx.execute(
                "INSERT OR REPLACE INTO service_state VALUES ('archived',?)",
                [day.to_string()],
            )?;
        }
        tx.commit()?;
        return Ok(true);
    }
    if tx.execute("DELETE FROM market_samples WHERE (item,at) IN (SELECT item,at FROM market_samples WHERE at<? LIMIT 1000)",[now-366*DAY])?==1000{
        tx.commit()?;
        return Ok(true)
    }
    review::settle(&tx, now)?;
    if let Some(mark) = checkpoint {
        let cutoff = (mark + DAY).min(today - 90 * DAY);
        for sql in [
            "DELETE FROM quotes WHERE rowid IN (SELECT rowid FROM quotes WHERE source='steamdt' AND fetched_at<? LIMIT 1000)",
            "DELETE FROM poll_runs WHERE id IN (SELECT id FROM poll_runs WHERE started<? LIMIT 1000)",
            "DELETE FROM trend_points WHERE rowid IN (SELECT rowid FROM trend_points WHERE at<? LIMIT 1000)",
        ] {
            if tx.execute(sql, [cutoff])? == 1000 {
                tx.commit()?;
                return Ok(true);
            }
        }
        let expire = today - 1827 * DAY;
        tx.execute("DELETE FROM daily_stats WHERE day<?", [expire])?;
        tx.execute("DELETE FROM coverage_slots WHERE at<? AND at>=coalesce((SELECT at+2592000 FROM review_start),0)", [cutoff])?;
    }
    tx.execute(
        "DELETE FROM deliveries WHERE updated<? AND state NOT IN ('等待','发送中')",
        [now - 30 * DAY],
    )?;
    // Compact old raw poll_runs JSON while keeping latest run per tracked item intact.
    tx.execute(
        "UPDATE poll_runs SET samples='[]' WHERE started<? AND samples<>'[]' AND id NOT IN (SELECT last_run FROM tracking WHERE last_run IS NOT NULL)",
        [now - 3 * DAY],
    )?;
    tx.execute("UPDATE notify_members SET line='' WHERE line<>'' AND event IN (SELECT id FROM notify_events WHERE at<?)",[now-30*DAY])?;
    tx.execute(
        "UPDATE notify_events SET body='' WHERE at<? AND body<>''",
        [now - 30 * DAY],
    )?;
    tx.execute(
        "INSERT OR REPLACE INTO service_state VALUES ('maintenance',?)",
        [today.to_string()],
    )?;
    tx.commit()?;
    Ok(false)
}
pub fn due(db: &Connection, now: i64) -> Result<bool> {
    let day = boundary(now);
    Ok(now - day >= 8100
        && !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM service_state WHERE key='maintenance' AND value=?)",
            [day.to_string()],
            |r| r.get::<_, bool>(0),
        )?)
}
#[derive(serde::Deserialize, Default)]
pub struct Query {
    pub from: Option<String>,
    pub to: Option<String>,
    pub item: Option<i64>,
    pub category: Option<String>,
    pub platform: Option<String>,
    pub mode: Option<String>,
}
fn timestamp(d: &str) -> Result<i64> {
    let day = NaiveDate::parse_from_str(d, "%Y-%m-%d")?;
    ensure!(
        (1970..=9998).contains(&chrono::Datelike::year(&day)),
        "日期范围无效"
    );
    Ok(day.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp() - 28800)
}
impl Query {
    fn accepts(&self, id: i64, cat: &str, p: &str) -> bool {
        self.item.is_none_or(|i| i == id)
            && self.category.as_deref().is_none_or(|c| c == cat)
            && self.platform.as_deref().is_none_or(|v| v == p)
    }
}
#[derive(Default)]
struct Month {
    spent: i64,
    paid: i64,
    cost: i64,
    net: i64,
    closed: usize,
    hits: usize,
    days: Vec<f64>,
    remaining: i64,
}
fn ledger_stats(db: &Connection, q: &Query, from: i64, to: i64) -> Result<Value> {
    let mut groups: BTreeMap<String, Month> = BTreeMap::new();
    let mut categories = db.prepare("SELECT category FROM items WHERE id=?")?;
    let mut remaining = 0i64;
    let mut pending = 0i64;
    for lot in ledger::list(db)? {
        let id = lot["item"].as_i64().unwrap();
        let cat: String = categories.query_row([id], |r| r.get(0))?;
        if !q.accepts(id, &cat, lot["platform"].as_str().unwrap()) {
            continue;
        }
        let received = lot["received"].as_i64().unwrap();
        if received >= to {
            continue;
        }
        let cost = lot["cost"].as_i64().unwrap();
        let qty = lot["qty"].as_i64().unwrap();
        let mut sold = 0;
        for sale in lot["sales"].as_array().unwrap() {
            if sale["sold"].as_i64().is_some_and(|t| t < to) {
                sold += sale["qty"].as_i64().unwrap();
                let net = sale["net"].as_i64().unwrap();
                if let Some(t) = sale["paid"].as_i64().filter(|t| *t < to) {
                    if t >= from {
                        groups.entry(month(t)).or_default().paid += net
                    }
                } else {
                    pending += net
                }
            }
        }
        let balance = cost - (i128::from(cost) * i128::from(sold) / i128::from(qty)) as i64;
        remaining += balance;
        if received >= from {
            let g = groups.entry(month(received)).or_default();
            g.spent += cost;
            g.remaining += balance
        }
        if let Some(t) = lot["closed"].as_i64().filter(|t| *t >= from && *t < to) {
            let g = groups.entry(month(t)).or_default();
            let net = lot["net"].as_i64().unwrap();
            g.closed += 1;
            g.cost += cost;
            g.net += net;
            g.hits += usize::from(cost * 10 <= net * 7);
            g.days.push((t - received) as f64 / 86400.);
        }
    }
    let cost = groups.values().map(|g| g.cost).sum::<i64>();
    let net = groups.values().map(|g| g.net).sum::<i64>();
    let n = groups.values().map(|g| g.closed).sum::<usize>();
    let hits = groups.values().map(|g| g.hits).sum::<usize>();
    let months=groups.into_iter().rev().map(|(m,mut g)|json!({"month":m,"spent":g.spent,"paid":g.paid,"closed":g.closed,"cost":g.cost,"net":g.net,"hits":g.hits,"remaining":g.remaining,"days":median(&mut g.days),"ratio":(g.net>0).then(||pricing::discount(g.cost.into(),g.net.into(),100))})).collect::<Vec<_>>();
    Ok(
        json!({"n":n,"hits":hits,"remaining":remaining,"pending":pending,"cost":cost,"net":net,"ratio":(net>0).then(||pricing::discount(cost.into(),net.into(),100)),"months":months}),
    )
}
pub fn summary(db: &Connection, from: i64, to: i64) -> Result<String> {
    let l = ledger_stats(db, &Query::default(), from, to)?;
    let signals: i64 = db.query_row(
        "SELECT count(*) FROM alerts WHERE at>=? AND at<?",
        params![from, to],
        |r| r.get(0),
    )?;
    let head = format!("{} 至 {}", date(from), date(to - 1));
    let (valid,mature):(i64,i64)=db.query_row("SELECT count(s.net),count(*) FROM simulations s JOIN alerts a ON a.id=s.signal WHERE a.at>=? AND a.at<? AND NOT EXISTS(SELECT 1 FROM alerts b WHERE b.item=a.item AND (b.at,b.id)<(a.at,a.id) AND (b.at+28800)/86400=(a.at+28800)/86400)",params![from,to],|r|Ok((r.get(0)?,r.get(1)?)))?;
    if l["months"].as_array().unwrap().is_empty() && signals == 0 {
        return Ok(format!("{head} · 无数据"));
    }
    Ok(format!(
        "{head} · 信号 {signals} 条 · 有效模拟 {valid}/{mature} · 结清 {} 批 · 综合折数 {} · 未售成本 {:.2} 元",
        l["n"],
        l["ratio"].as_str().unwrap_or("暂无"),
        l["remaining"].as_f64().unwrap() / 100.
    ))
}

pub fn report(db: &Connection, q: Query, now: i64) -> Result<Value> {
    let today = boundary(now);
    let from = match q.from.as_deref() {
        Some("all") => 0,
        Some(d) => timestamp(d)?,
        None => today - 29 * DAY,
    };
    let to =
        q.to.as_deref()
            .map(timestamp)
            .transpose()?
            .map(|d| d + DAY)
            .unwrap_or(today + DAY);
    ensure!(
        to > from && from <= today && to <= today + DAY,
        "请选择有效历史区间"
    );
    let ledger = ledger_stats(db, &q, from, to)?;
    let mut days = Vec::new();
    let mut months = vec![];
    let mut stmt = db.prepare("SELECT id,category FROM items ORDER BY id")?;
    let mut items = stmt.query([])?;
    let mut comparisons: Vec<i64> = vec![];
    let coverage = review::coverage_range(db, today, now + 1)?;
    let mut paired = 0i64;
    let mut expected = 0i64;
    let mut priced = 0i64;
    let mut wins = 0.;
    let mut common = 0i64;
    while let Some(r) = items.next()? {
        let id: i64 = r.get(0)?;
        let category: String = r.get(1)?;
        for p in ["BUFF", "UU"] {
            if !q.accepts(id, &category, p) {
                continue;
            }
            let mut groups: BTreeMap<String, Vec<Value>> = BTreeMap::new();
            let mut stmt=db.prepare("SELECT day,values_json FROM daily_stats WHERE item=? AND platform=? AND day>=? AND day<? ORDER BY day")?;
            let mut rs = stmt.query(params![id, p, from, to])?;
            while let Some(r) = rs.next()? {
                let v: Value = serde_json::from_str(&r.get::<_, String>(1)?)?;
                groups.entry(month(r.get(0)?)).or_default().push(v);
            }
            let mut raw=db.prepare("SELECT DISTINCT ((at+28800)/86400)*86400-28800 AS d FROM coverage_slots WHERE item=? AND platform=? AND at>=? AND at<? AND NOT EXISTS(SELECT 1 FROM daily_stats WHERE day=((at+28800)/86400)*86400-28800 AND item=?1 AND platform=?2)")?;
            let mut rs = raw.query(params![id, p, from, to])?;
            while let Some(r) = rs.next()? {
                let d: i64 = r.get(0)?;
                let exp = if d == today {
                    coverage
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|row| row["item"] == id && row["platform"] == p)
                        .and_then(|row| row["expected"].as_i64())
                        .unwrap_or(0)
                } else {
                    0
                };
                groups
                    .entry(month(d))
                    .or_default()
                    .push(daily(db, d, id, p, exp)?);
            }
            let mut push = |m: String, values: Value| {
                paired += values["paired"].as_i64().unwrap_or(0);
                expected += values["expected"].as_i64().unwrap_or(0);
                priced += values["priced"].as_i64().unwrap_or(0);
                if p == "UU" || q.platform.is_some() {
                    common += values["common"].as_i64().unwrap_or(0);
                    wins += values["wins"].as_f64().unwrap_or(0.);
                }
                months.push(json!({"month":m,"item":id,"platform":p,"stats":values}));
            };
            let mut old=db.prepare("SELECT month,values_json FROM monthly_stats WHERE item=? AND platform=? AND month>=? AND month<=?")?;
            let mut rs = old.query(params![id, p, month(from), month(to - 1)])?;
            while let Some(r) = rs.next()? {
                let m: String = r.get(0)?;
                if !groups.contains_key(&m) {
                    push(m, serde_json::from_str(&r.get::<_, String>(1)?)?)
                }
            }
            for (m, values) in groups {
                push(m, aggregate(&values));
                if to - from <= 366 * DAY {
                    days.extend(values)
                }
            }
            if p == "UU" || q.platform.is_some() {
                let mut pairs=db.prepare("SELECT a.cost-b.cost FROM trend_points a JOIN trend_points b ON a.at=b.at AND a.item=b.item AND b.platform='BUFF' WHERE a.item=? AND a.platform=? AND a.at>=? AND a.at<?")?;
                for n in pairs.query_map(params![id, p, from, to], |r| r.get::<_, i64>(0))? {
                    comparisons.push(n?)
                }
            }
        }
    }
    let mut differences = comparisons.iter().map(|&n| n as f64).collect::<Vec<_>>();
    let mut signals=db.prepare("SELECT a.item,i.category,a.at,a.snapshot,s.net FROM alerts a JOIN items i ON i.id=a.item LEFT JOIN simulations s ON s.signal=a.id WHERE a.at>=? AND a.at<? ORDER BY at,a.id")?;
    let mut rs = signals.query(params![from, to])?;
    let mut seen = BTreeSet::new();
    let (mut count, mut mature, mut valid, mut hits) = (0, 0, 0, 0);
    while let Some(r) = rs.next()? {
        let id: i64 = r.get(0)?;
        let at: i64 = r.get(2)?;
        if !seen.insert((id, boundary(at))) {
            continue;
        }
        let snap: Value = serde_json::from_str(&r.get::<_, String>(3)?)?;
        if !q.accepts(
            id,
            &r.get::<_, String>(1)?,
            snap["best"]["platform"].as_str().unwrap_or(""),
        ) {
            continue;
        }
        count += 1;
        if at + 7 * DAY + 3600 <= now {
            mature += 1;
            if let Some(n) = r.get::<_, Option<i64>>(4)? {
                valid += 1;
                hits += i32::from(
                    snap["best"]["cost"].as_i64().unwrap_or(i64::MAX) as i128 * 10 <= n as i128 * 7,
                )
            }
        }
    }
    let mode = q.mode.as_deref().unwrap_or("all");
    ensure!(
        matches!(mode, "all" | "actual" | "simulation" | "trend"),
        "模式无效"
    );
    let mut result = json!({"from":date(from),"to":date(to-1),"expected":expected,"paired":paired,"priced":priced,"ledger":ledger,"simulation":{"count":count,"mature":mature,"valid":valid,"hits":hits},"days":days,"months":months,"common":common,"wins":wins,"diff":if common as usize==differences.len(){median(&mut differences)}else{None}});
    if mode != "all" {
        for (k, keys) in [
            ("actual", vec!["ledger"]),
            ("simulation", vec!["simulation"]),
            ("trend", vec!["days", "months", "wins", "common", "diff"]),
        ] {
            if k != mode {
                for key in keys {
                    result.as_object_mut().unwrap().remove(key);
                }
            }
        }
    }
    Ok(result)
}

pub fn correct(db: &mut Connection, id: i64, v: &Value, now: i64) -> Result<Value> {
    let tx = db.transaction()?;
    let reason = v["reason"]
        .as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= 360)
        .context("请填写更正原因")?;
    let old = ledger::amount(v, "previous")?;
    let cost = ledger::amount(v, "cost")?;
    ensure!(old != cost, "金额未变化");
    ensure!(
        tx.execute(
            "UPDATE lots SET cost=? WHERE id=? AND cost=?",
            params![cost, id, old]
        )? == 1,
        "成本版本冲突，请刷新"
    );
    tx.execute(
        "INSERT INTO ledger_changes(lot,at,previous,updated,reason) VALUES(?,?,?,?,?)",
        params![id, now, old, cost, reason],
    )?;
    tx.commit()?;
    Ok(json!(true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    #[test]
    fn across_year_and_repeat() -> Result<()> {
        let mut db = Connection::open_in_memory()?;
        db::init(&db)?;
        crate::monitor::setup(&db)?;
        let start = timestamp("2025-12-31")?;
        db.execute("INSERT INTO review_start VALUES (1,?)", [start])?;
        db.execute("INSERT INTO review_cadence VALUES (?,900)", [start])?;
        for t in [start, start + DAY] {
            for p in ["BUFF", "UU"] {
                db.execute(
                    "INSERT INTO coverage_slots VALUES(1,?,?,1,1,1,'')",
                    params![p, t],
                )?;
                db.execute(
                    "INSERT INTO trend_points VALUES(1,?,?,108,160)",
                    params![p, t],
                )?;
            }
        }
        db.execute("INSERT INTO quotes(item_id,platform,source,source_at,fetched_at,currency,ask_fen) VALUES(1,'BUFF','steamdt',?1,?1,'CNY',108)",[start])?;
        let now = start + 94 * DAY;
        for _ in 0..2 {
            while archive(&mut db, now)? {}
        }
        let r = report(
            &db,
            Query {
                item: Some(1),
                from: Some("2025-12-31".into()),
                to: Some("2026-01-01".into()),
                ..Default::default()
            },
            now,
        )?;
        assert_eq!(r["days"][0]["hits"], 1);
        assert_eq!(r["days"][0]["best"]["cost"], 108);
        assert_eq!(r["common"], 2);
        assert_eq!(r["wins"], 1.0);
        assert_eq!(r["months"].as_array().unwrap().len(), 4);
        assert_eq!(r["days"][0]["ratio"]["median"], 6.75);
        assert_eq!(
            db.query_row("SELECT count(*) FROM quotes", [], |r| r.get::<_, i64>(0))?,
            0
        );
        Ok(())
    }
    #[test]
    fn cash_flow_weighting_and_audit() -> Result<()> {
        let mut db = Connection::open_in_memory()?;
        db::init(&db)?;
        crate::monitor::setup(&db)?;
        let t = timestamp("2026-01-10")?;
        let paid = timestamp("2026-02-10")?;
        for (i, c, n) in [(1, 7000, 10000), (2, 6000, 8000), (3, 2000, 0)] {
            db.execute(
                "INSERT INTO lots(item,platform,qty,cost,received) VALUES (1,'BUFF',1,?,?)",
                params![c, t],
            )?;
            if n > 0 {
                db.execute(
                    "INSERT INTO sales(lot,qty,state,net,sold,paid) VALUES(?,1,'paid',?,?3,?3)",
                    params![i, n, paid],
                )?;
            }
        }
        let q = Query {
            from: Some("all".into()),
            ..Default::default()
        };
        let a = report(&db, q, paid)?;
        assert_eq!(a["ledger"]["ratio"], "7.22");
        assert_eq!(a["ledger"]["hits"], 1);
        assert_eq!(a["ledger"]["remaining"], 2000);
        assert_eq!(a["ledger"]["months"][0]["paid"], 18000);
        let change = json!({"cost":6600,"previous":6000,"reason":"修正运费"});
        correct(&mut db, 2, &change, paid)?;
        assert!(correct(&mut db, 2, &change, paid).is_err());
        assert_eq!(ledger::list(&db)?[1]["changes"][0]["old"], 6000);
        Ok(())
    }
}
