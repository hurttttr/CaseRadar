use crate::{ledger, pricing, review, steamdt};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

const WINDOW: i64 = 48 * 3600;

// Raw feed prices are candidates in yuan, never confirmed currency or seller proceeds.
fn compare(sample: &Value, key: &str, amount: i64, observed: i64, now: i64) -> &'static str {
    if sample.is_null() {
        return "平台缺失";
    }
    let Some(value) = steamdt::fen(&sample[key]) else {
        return if key == "bid" {
            "缺 Steam 求购或精度异常"
        } else {
            "缺买入价或精度异常"
        };
    };
    let Some(at) = sample["at"].as_i64() else {
        return "缺来源时间";
    };
    if !(0..=1800).contains(&(now - at)) || observed.abs_diff(at) > 900 {
        return "来源过期或不同步";
    }
    if value != amount {
        return "原价不一致";
    }
    "一致"
}

pub fn record(db: &Connection, v: &Value, now: i64) -> Result<Value> {
    let id = ledger::num(v, "item")?;
    let platform = v["platform"].as_str().context("请选择买入平台")?;
    ensure!(matches!(platform, "BUFF" | "UU"), "平台无效");
    ensure!(
        v["confirmed"] == true && v["currency"] == "CNY",
        "请核实人民币、买方支付与卖方单件净到"
    );
    let (name,target):(String,i64)=db.query_row("SELECT market_hash_name,coalesce(target,7000) FROM items LEFT JOIN watch ON item=id WHERE id=?",[id],|r|Ok((r.get(0)?,r.get(1)?))).optional()?.context("商品无效")?;
    ensure!(
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM tracking WHERE item=?)",
            [id],
            |r| r.get::<_, bool>(0)
        )?,
        "仅支持验证商品"
    );
    let buy = ledger::amount(v, "buyAt")?;
    let steam = ledger::amount(v, "steamAt")?;
    ensure!(
        [buy, steam].iter().all(|t| (0..=1800).contains(&(now - t))),
        "请使用最近 30 分钟内的真实核对时间，不能晚于当前时间"
    );
    ensure!(buy.abs_diff(steam) <= 900, "两次核对间隔超过 15 分钟");
    let ask = ledger::amount(v, "ask")?;
    let fee = ledger::num(v, "fee")?;
    ensure!(
        (0..=1_000_000_000_000).contains(&fee),
        "买费必须明确，免费时填 0"
    );
    let bid = ledger::amount(v, "bid")?;
    let net = ledger::amount(v, "net")?;
    ensure!(net <= bid, "卖方净到不能超过买方支付");
    let run = ledger::num(v, "run")?;
    let (sampled,raw):(i64,String)=db.query_row("SELECT finished,samples FROM poll_runs WHERE id=? AND result='采集成功' AND finished<=?",params![run,now],|r|Ok((r.get(0)?,r.get(1)?))).optional()?.context("原始采样不存在，请刷新")?;
    let samples: Vec<Value> = serde_json::from_str(&raw)?;
    let find = |p: &str| {
        samples
            .iter()
            .find(|s| s["name"] == name && s["platform"] == p)
            .cloned()
            .unwrap_or_default()
    };
    let b = find(platform);
    let s = find("STEAM");
    ensure!(!b.is_null() || !s.is_null(), "该轮未采集此商品，请刷新");
    let bm = compare(&b, "ask", ask, buy, now);
    let sm = compare(&s, "bid", bid, steam, now);
    let synced =
        matches!((b["at"].as_i64(),s["at"].as_i64()),(Some(a),Some(z)) if a.abs_diff(z)<=900);
    let cost = i128::from(ask + fee);
    let n = i128::from(net);
    let snapshot = json!({"item":id,"platform":platform,"checked":now,"buyAt":buy,"steamAt":steam,
 "run":run,"sampled":sampled,"rawBuy":b,"rawSteam":s,"buyResult":bm,"steamResult":sm,"synced":synced,
 "ask":ask,"fee":fee,"bid":bid,"net":net,"cost":cost as i64,"target":target,"ratio":pricing::discount(cost,n,100),
 "ceiling":(n*i128::from(target)/10000) as i64,"hit":cost*10000<=n*i128::from(target)});
    let count=db.execute("INSERT INTO price_checks(item,platform,checked,buy_at,steam_at,run,sampled,buy_match,steam_match,snapshot) VALUES(?,?,?,?,?,?,?,?,?,?) ON CONFLICT(item,platform,buy_at,steam_at) DO NOTHING",params![id,platform,now,buy,steam,run,sampled,bm=="一致",sm=="一致",snapshot.to_string()])?;
    ensure!(count == 1, "同一商品、平台与核对时间已记录，请勿重复提交");
    Ok(snapshot)
}

pub fn report(db: &Connection, now: i64) -> Result<Value> {
    let start: Option<i64> = db.query_row(
        "SELECT min(started) FROM poll_runs WHERE manual=0",
        [],
        |r| r.get(0),
    )?;
    let from = start.unwrap_or(now).max(now - WINDOW + 1);
    let mut rows = review::coverage_range(db, from, now + 1)?;
    let mut stats = db.prepare(
        "SELECT buy_match,steam_match,json_extract(snapshot,'$.rawBuy.at'),
     json_extract(snapshot,'$.rawSteam.at'),json_extract(snapshot,'$.synced'),buy_at,steam_at
     FROM price_checks WHERE item=? AND platform=? AND checked BETWEEN ? AND ? ORDER BY id",
    )?;
    let mut live_stmt = db.prepare(
        "SELECT count(*),
                count(CASE WHEN (CASE ?2 WHEN 'BUFF' THEN buff WHEN 'UU' THEN uu WHEN 'C5' THEN c5 END) IS NOT NULL AND net IS NOT NULL THEN 1 END),
                max(at)
         FROM market_samples
         WHERE item=?1 AND at BETWEEN ?3 AND ?4",
    )?;
    for row in rows.as_array_mut().unwrap() {
        use std::collections::BTreeSet;
        let item_id = row["item"].as_i64();
        let plat = row["platform"].as_str().unwrap_or("");
        let (l_total, l_paired, l_last): (i64, i64, Option<i64>) = live_stmt
            .query_row(params![item_id, plat, from, now], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?;
        row["live"] = json!({"total": l_total, "paired": l_paired, "lastAt": l_last});
        let mut samples = stats.query(params![
            item_id,
            row["platform"].as_str(),
            from,
            now
        ])?;
        let (mut buys, mut steam) = (BTreeSet::new(), BTreeSet::new());
        let mut last = (0, 0, 0, 0);
        let (mut total, mut both) = (0, 0);
        while let Some(r) = samples.next()? {
            total += 1;
            let b = if r.get::<_, bool>(0)? {
                r.get::<_, Option<i64>>(2)?
            } else {
                None
            };
            let s = if r.get::<_, bool>(1)? {
                r.get::<_, Option<i64>>(3)?
            } else {
                None
            };
            buys.extend(b);
            steam.extend(s);
            // A paired confirmation requires two new source times and two new manual observations.
            if let (Some(b), Some(s)) = (b, s) {
                let a: i64 = r.get(5)?;
                let z: i64 = r.get(6)?;
                if r.get::<_, bool>(4)? && b > last.0 && s > last.1 && a > last.2 && z > last.3 {
                    both += 1;
                    last = (b, s, a, z);
                }
            }
        }
        row["checks"] = json!({"total":total,"buy":buys.len(),"steam":steam.len(),"both":both});
    }
    let mut stmt = db.prepare("SELECT snapshot FROM price_checks ORDER BY id DESC LIMIT 100")?;
    let mut history = Vec::<Value>::new();
    let mut cur = stmt.query([])?;
    while let Some(r) = cur.next()? {
        history.push(serde_json::from_str(&r.get::<_, String>(0)?)?);
    }
    let steam_direct_items: i64 = db.query_row(
        "SELECT count(DISTINCT item) FROM market_samples WHERE at BETWEEN ?1 AND ?2 AND cost IS NOT NULL AND net IS NOT NULL",
        params![from, now],
        |r| r.get(0),
    )?;
    Ok(json!({"from":from,"now":now,"elapsed":start.map(|t|now-t),"steamDirectItems":steam_direct_items,"rows":rows,"history":history}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db, monitor};
    const T: i64 = 1797577200;
    fn fixture(bid: i64) -> Result<(Connection, Value)> {
        let db = Connection::open_in_memory()?;
        db::init(&db)?;
        monitor::setup(&db)?;
        let name = steamdt::ITEMS[0].0;
        let raw = json!([{"name":name,"platform":"BUFF","ask":"1.12","at":T},{"name":name,"platform":"STEAM","bid":bid,"at":T}]);
        db.execute("INSERT INTO poll_runs(started,finished,result,samples,expected) VALUES(?1,?1,'采集成功',?2,2)",params![T,raw.to_string()])?;
        review::initialize(&db, T, 900)?;
        Ok((
            db,
            json!({"item":1,"platform":"BUFF","confirmed":true,"currency":"CNY","buyAt":T,"steamAt":T,"ask":112,"fee":0,"bid":200,"net":160,"run":1}),
        ))
    }
    #[test]
    fn missing_bid_remains_manual() -> Result<()> {
        let (db, v) = fixture(0)?;
        let r = record(&db, &v, T)?;
        assert_eq!(r["ratio"], "7.00");
        assert_eq!(r["hit"], true);
        assert_eq!(r["ceiling"], 112);
        assert_eq!(r["buyResult"], "一致");
        assert_ne!(r["steamResult"], "一致");
        assert!(record(&db, &v, T).is_err());
        for table in [
            "quotes",
            "live_items",
            "fees",
            "trend_points",
            "alerts",
            "lots",
        ] {
            assert_eq!(
                db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                    .get::<_, i64>(0))?,
                0
            );
        }
        let summary = report(&db, T)?;
        assert_eq!(summary["rows"][0]["checks"]["both"], 0);
        assert_eq!(summary["rows"][0]["priced"], 0);
        Ok(())
    }
    #[test]
    fn distinct_prices_and_times() -> Result<()> {
        let (db, mut v) = fixture(2)?;
        record(&db, &v, T)?;
        v["buyAt"] = json!(T + 60);
        record(&db, &v, T + 60)?;
        let summary = report(&db, T + 60)?;
        assert_eq!(summary["rows"][0]["checks"]["total"], 2);
        assert_eq!(summary["rows"][0]["checks"]["both"], 1);
        v["buyAt"] = json!(T + 120);
        v["ask"] = json!(113);
        let mismatch = record(&db, &v, T + 120)?;
        assert_eq!(mismatch["hit"], false);
        assert_eq!(mismatch["buyResult"], "原价不一致");
        assert_eq!(
            report(&db, T + WINDOW + 121)?["rows"][0]["checks"]["total"],
            0
        );
        Ok(())
    }
    #[test]
    fn three_independent_checks() -> Result<()> {
        let (db, mut v) = fixture(2)?;
        for (k, (b, s)) in [
            (0, 0),
            (100, 0),
            (200, 0),
            (200, 200),
            (200, 300),
            (400, 400),
        ]
        .into_iter()
        .enumerate()
        {
            let t = T + k as i64 * 100;
            let name = steamdt::ITEMS[0].0;
            let raw = json!([{"name":name,"platform":"BUFF","ask":"1.12","at":T+b},{"name":name,"platform":"STEAM","bid":2,"at":T+s}]);
            db.execute("INSERT INTO poll_runs(started,finished,result,samples,expected) VALUES(?1,?1,'采集成功',?2,2)",params![t,raw.to_string()])?;
            v["run"] = json!(db.last_insert_rowid());
            v["buyAt"] = json!(t);
            v["steamAt"] = json!(t);
            record(&db, &v, t)?;
            let stats = report(&db, t)?;
            assert_eq!(stats["rows"][0]["checks"]["both"], [1, 1, 1, 2, 2, 3][k]);
        }
        Ok(())
    }
    #[test]
    fn rejects_unverified_or_stale() -> Result<()> {
        let (db, v) = fixture(2)?;
        for (key, value) in [
            ("fee", Value::Null),
            ("fee", json!(-1)),
            ("net", json!(201)),
            ("bid", json!(0)),
            ("currency", json!("USD")),
            ("confirmed", json!(false)),
            ("buyAt", json!(T - 901)),
            ("steamAt", json!(T + 1)),
            ("item", json!(2)),
            ("run", json!(9)),
        ] {
            let mut bad = v.clone();
            bad[key] = value;
            assert!(record(&db, &bad, T).is_err(), "{key}");
        }
        assert!(record(&db, &v, T + 1801).is_err());
        Ok(())
    }
}
