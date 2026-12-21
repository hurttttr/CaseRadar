use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub fn url(platform: &str, id: &str) -> Option<String> {
    if id.is_empty() || id.len() > 24 || !id.bytes().all(|c| c.is_ascii_digit()) || id == "0" {
        return None;
    }
    Some(match platform {
        "BUFF" => format!("https://buff.163.com/goods/{id}"),
        "UU" => format!("https://www.youpin898.com/market/goods-list?templateId={id}"),
        "C5" => format!("https://www.c5game.com/csgo/{id}/item/sell"),
        _ => return None,
    })
}

pub fn save(db: &Connection, item: &Value, run: i64, fx: &Value, t: i64) -> Result<()> {
    let direct = &item["direct"];
    let Some(steam_at) = direct["at"].as_i64() else {
        return Ok(());
    };
    let id = item["id"].as_i64().unwrap();
    let best = &item["choices"][0];
    let price = |p: &str| {
        item["choices"]
            .as_array()?
            .iter()
            .find(|v| v["platform"] == p)?["cost"]
            .as_i64()
    };
    let cost = best["cost"].as_i64();
    let net = direct["net"].as_i64();
    let changed = db.execute("INSERT OR IGNORE INTO market_samples(item,at,steam_at,run,currency,original,fx_micros,bid,net,buff,uu,c5,platform,cost,ratio,expires) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
        params![id,t,steam_at,run,direct["currency"].as_str(),direct["bid"].as_i64(),match direct["currency"].as_str(){Some("USD")=>fx["micros"].as_i64(),Some("JPY")=>fx["jpyMicros"].as_i64(),_=>None},direct["cny"].as_i64(),net,price("BUFF"),price("UU"),price("C5"),best["platform"].as_str(),cost,best["ratio"].as_str(),best["expires"].as_i64()])?;
    if item["mode"] == "daily" || changed == 0 {
        return Ok(());
    }
    let (Some(cost), Some(net)) = (cost, net) else {
        return Ok(());
    };
    if cost <= 0 || net <= 0 {
        return Ok(());
    }
    let target = item["target"].as_i64().unwrap_or(7000);
    let Some(cur_bp) = crate::strategy::ratio_bp(cost, net) else {
        return Ok(());
    };
    if cur_bp > target {
        return Ok(());
    }

    let cfg = crate::strategy::load(db)?;
    let fc = crate::strategy::forecast(db, id, t)?;
    let fc_net = fc["net"].as_i64().filter(|&x| x > 0);
    let eff_bp = if cfg.use_forecast_for_alerts {
        match fc_net {
            Some(fn_v) => crate::strategy::ratio_bp(cost, fn_v).unwrap_or(cur_bp),
            None => cur_bp,
        }
    } else {
        cur_bp
    };
    if eff_bp > target {
        return Ok(());
    }

    // Apply sizing & liquidity filter (unit price, target qty cap, sellCount, 24h volume).
    let plat = best["platform"].as_str().unwrap_or("");
    let sell_count: Option<i64> = db
        .query_row(
            "SELECT sell_count FROM market_depth WHERE item=? AND platform=?",
            params![id, plat],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let volume: Option<i64> = db
        .query_row(
            "SELECT sold FROM market_volume WHERE item=? AND at>=?",
            params![id, t - 86400],
            |r| r.get(0),
        )
        .optional()?;
    let eff_net = fc_net.unwrap_or(net);
    let sizing = crate::strategy::evaluate_sizing(&cfg, cost, eff_net, sell_count, volume);
    if sizing["alertEligible"] != true {
        return Ok(());
    }

    // Require N consecutive qualifying samples to filter out single-poll bid spikes.
    let need = cfg.alert_confirm_count.max(1) as usize;
    let recent: Vec<(Option<i64>, Option<i64>)> = db
        .prepare("SELECT cost,net FROM market_samples WHERE item=? ORDER BY at DESC LIMIT ?")?
        .query_map(params![id, need as i64], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    if recent.len() < need
        || !recent.iter().all(|(c, n)| {
            matches!((c, n), (Some(c), Some(n)) if *c > 0 && *n > 0 && crate::strategy::ratio_bp(*c, *n).is_some_and(|bp| bp <= target))
        })
    {
        return Ok(());
    }

    // Enforce cooldown per item unless effective ratio materially improved.
    let prev: Option<(i64, String)> = db
        .query_row(
            "SELECT at, snapshot FROM alerts WHERE item=? ORDER BY at DESC, id DESC LIMIT 1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((last_at, last_snap)) = prev
        && t - last_at < cfg.alert_cooldown_secs
    {
        let last_bp = serde_json::from_str::<Value>(&last_snap)
            .ok()
            .and_then(|v| {
                v["effectiveRatioBp"].as_i64().or_else(|| {
                    let lc = v["best"]["cost"].as_i64()?;
                    let ln = v["best"]["net"].as_i64()?;
                    crate::strategy::ratio_bp(lc, ln)
                })
            });
        if last_bp.is_some_and(|old_bp| eff_bp > old_bp - cfg.alert_min_improve_bp) {
            return Ok(());
        }
    }

    let mut best = best.clone();
    best["bid"] = direct["cny"].clone();
    best["url"] = item["links"][plat].clone();
    if let Some(q) = item["quotes"]
        .as_array()
        .and_then(|rows| rows.iter().find(|q| q["platform"] == plat))
    {
        best["ask"] = q["ask"].clone();
        best["fee"] = q["fee"].clone();
    }
    if let Some(fn_v) = fc_net {
        best["forecastNet"] = json!(fn_v);
        best["forecastRatio"] = json!(crate::pricing::discount(cost.into(), fn_v.into(), 100));
    }
    let snapshot = json!({
        "best": best,
        "target": target,
        "effectiveRatioBp": eff_bp,
        "forecast": fc,
        "sizing": sizing,
        "source": "steam-direct",
        "steamAt": steam_at,
        "version": 3
    });
    db.execute(
        "INSERT INTO alerts(item,at,snapshot) VALUES(?,?,?)",
        params![id, t, snapshot.to_string()],
    )?;
    Ok(())
}

const DAY: i64 = 86400;

pub fn snapshot(
    db: &Connection,
    id: i64,
    t: i64,
    sold: Option<i64>,
    median: Option<i64>,
) -> Result<()> {
    let tx = db.unchecked_transaction()?;
    if !tx.query_row("SELECT EXISTS(SELECT 1 FROM tracking t LEFT JOIN watch w ON w.item=t.item WHERE t.item=? AND coalesce(w.enabled,1)=1) AND NOT EXISTS(SELECT 1 FROM service_state WHERE key='low_space' AND value='yes')",[id],|r|r.get::<_,bool>(0))? {return Ok(())}
    if let Some(n) = sold {
        tx.execute(
            "INSERT OR REPLACE INTO market_volume VALUES(?,?,?)",
            params![id, t, n],
        )?;
    }
    // First complete observation for each Shanghai date. Never add rolling volumes.
    tx.execute("INSERT INTO market_days VALUES(?,?,?,?,?) ON CONFLICT(item,day) DO UPDATE SET at=excluded.at,sold=excluded.sold,median_usd=excluded.median_usd WHERE (market_days.median_usd IS NULL OR market_days.sold IS NULL) AND (excluded.median_usd IS NOT NULL AND excluded.sold IS NOT NULL)",params![id,(t+28800)/DAY,t,sold,median])?;
    tx.commit()?;
    Ok(())
}

pub fn daily(db: &Connection, id: i64, days: i64, now: i64) -> Result<Value> {
    anyhow::ensure!(matches!(days, 7 | 30 | 90 | 365), "区间无效");
    let end = (now + 28800) / DAY;
    let start = end - days + 1;
    let mut dates = BTreeMap::new();
    let mut stmt = db.prepare(
        "SELECT day,at,sold,median_usd FROM market_days WHERE item=? AND day BETWEEN ? AND ?",
    )?;
    let mut rows = stmt.query(params![id, start, end])?;
    while let Some(r) = rows.next()? {
        let day = r.get::<_, i64>(0)?;
        dates.insert(day,json!({"day":day,"at":r.get::<_,i64>(1)?,"sold":r.get::<_,Option<i64>>(2)?,"median":r.get::<_,Option<i64>>(3)?}));
    }
    // Include pre-migration prices. Pick the latest valid synchronized pair per day.
    let mut stmt=db.prepare("SELECT (at+28800)/86400,max(at),cost,net,ratio,platform FROM market_samples WHERE item=? AND at BETWEEN ? AND ? AND cost IS NOT NULL AND net IS NOT NULL GROUP BY 1")?;
    let mut rows = stmt.query(params![id, start * DAY - 28800, now])?;
    while let Some(r) = rows.next()? {
        let day = r.get::<_, i64>(0)?;
        let point = dates.entry(day).or_insert_with(|| json!({"day":day}));
        point["best"] = json!({"at":r.get::<_,i64>(1)?,"cost":r.get::<_,i64>(2)?,"net":r.get::<_,i64>(3)?,"ratio":r.get::<_,String>(4)?,"platform":r.get::<_,String>(5)?});
    }
    Ok(
        json!({"daily":true,"start":start,"end":end,"points":dates.into_values().collect::<Vec<_>>()}),
    )
}

pub fn history(db: &Connection, id: i64, start: i64, end: i64) -> Result<Option<Value>> {
    let mut stmt=db.prepare("SELECT at,bid,net,buff,uu,c5,platform,cost,ratio FROM market_samples WHERE item=? AND at BETWEEN ? AND ? ORDER BY at")?;
    let mut rows = stmt.query(params![id, start, end])?;
    let mut points = BTreeMap::new();
    let mut samples = 0;
    let mut valid = 0;
    let mut segment = 0;
    let mut last = 0;
    let mut parts = [0; 3];
    let mut present = [false; 3];
    let (first,last_at):(i64,i64)=db.query_row("SELECT coalesce(min(at),0),coalesce(max(at),0) FROM market_samples WHERE item=? AND at BETWEEN ? AND ?",params![id,start,end],|r|Ok((r.get(0)?,r.get(1)?)))?;
    let step = (last_at - first) / 720 + 1;
    while let Some(r) = rows.next()? {
        samples += 1;
        let at: i64 = r.get(0)?;
        let Some(cost) = r.get::<_, Option<i64>>(7)? else {
            last = 0;
            continue;
        };
        valid += 1;
        if last == 0 || at - last > 900 {
            segment += 1;
            present.fill(false);
        }
        last = at;
        let index = ((at - first) / step).min(719);
        let mut prices = json!({});
        for (j, p) in ["BUFF", "UU", "C5"].iter().enumerate() {
            let amount = r.get::<_, Option<i64>>(3 + j)?;
            if let Some(c) = amount {
                if !present[j] {
                    parts[j] += 1;
                }
                prices[*p] = json!({"cost":c,"part":parts[j]});
            }
            present[j] = amount.is_some();
        }
        points.insert(index,json!({"index":index,"at":at,"bid":r.get::<_,i64>(1)?,"segment":segment,"prices":prices,
        "best":{"cost":cost,"net":r.get::<_,i64>(2)?,"platform":r.get::<_,String>(6)?,"ratio":r.get::<_,String>(8)?}}));
    }
    if valid == 0 {
        return Ok(None);
    }
    Ok(Some(
        json!({"points":points.into_values().collect::<Vec<_>>(),"start":start,"end":end,"samples":samples,"valid":valid,"estimated":true}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    const T: i64 = 1797612800;
    fn sample(cost: i64, t: i64) -> Value {
        json!({"id":1,"name":"Fever Case","links":{"C5":url("C5","1229154709812346880")},"direct":{"at":t,"currency":"USD","bid":17,"cny":115,"net":100},"quotes":[{"platform":"C5","ask":cost,"fee":0}],
        "choices":[{"at":t,"platform":"C5","cost":cost,"ratio":crate::pricing::discount(cost.into(),100,100),"expires":t+899,"net":100}]})
    }
    #[test]
    fn daily_rollover_missing_days_and_no_alerts() -> Result<()> {
        let db = Connection::open_in_memory()?;
        crate::db::init(&db)?;
        crate::panel::settings(&db, &json!({"name":"Test Skin","category":"skin"}), T)?;
        let midnight = ((T + 28800) / DAY + 1) * DAY - 28800;
        snapshot(&db, 1, midnight - 1, Some(10), None)?;
        snapshot(&db, 1, midnight, Some(0), Some(50))?;
        snapshot(&db, 1, midnight + 100, Some(25), Some(55))?;
        snapshot(&db, 1, midnight + 2 * DAY, Some(12), Some(60))?;
        let mut item = sample(60, midnight);
        item["mode"] = json!("daily");
        save(&db, &item, 0, &json!({}), midnight)?;
        let h = daily(&db, 1, 7, midnight + 2 * DAY)?;
        assert_eq!(h["points"].as_array().unwrap().len(), 3);
        assert!(h["points"][0]["median"].is_null());
        assert_eq!(h["points"][1]["median"], 50);
        assert_eq!(h["points"][1]["sold"], 0);
        assert_eq!(h["points"][1]["best"]["cost"], 60);
        assert_eq!(h["points"][2]["day"], midnight / DAY + 3);
        assert_eq!(
            db.query_row("SELECT count(*) FROM alerts", [], |r| r.get::<_, i64>(0))?,
            0
        );
        Ok(())
    }
    #[test]
    fn strict_crossings_links_and_trend() -> Result<()> {
        let mut db = Connection::open_in_memory()?;
        crate::db::init(&db)?;
        db.execute("INSERT INTO items VALUES(1,'Fever Case','case')", [])?;
        db.execute("INSERT INTO channels(id,kind,mask,fp,shared,allowed,active,verified,events,quiet_start,quiet_end) VALUES('a','onebot','group','fingerprint',1,1,1,1,'[\"deal\"]',0,0)",[])?;
        // Relax unit-price/liquidity thresholds only for this unit test fixture (cost=69 fen).
        crate::strategy::save(
            &db,
            &json!({
                "min_unit_price_fen": 0,
                "min_sell_count": 0,
                "min_daily_volume": 0,
                "max_qty_for_target": 500,
                "alert_cooldown_secs": 1800,
                "alert_min_improve_bp": 100,
                "alert_confirm_count": 2,
                "use_forecast_for_alerts": false
            }),
        )?;
        let fx = json!({"micros":6764706});
        // 71 (miss), 69 (1st hit, awaiting confirm), 69 (2nd hit -> ALERT #1),
        // 69 (cooldown -> suppressed), 67 (improved by >0.10 fold -> ALERT #2)
        for (j, n) in [71, 69, 69, 69, 67].into_iter().enumerate() {
            let t = T + j as i64 * 300;
            save(&db, &sample(n, t), 1, &fx, t)?;
            save(&db, &sample(n, t), 1, &fx, t)?;
            assert_eq!(
                db.query_row("SELECT count(*) FROM alerts", [], |r| r.get::<_, i64>(0))?,
                [0, 0, 1, 1, 2][j]
            );
            if j == 2 {
                crate::notify::generate(&db, t)?;
                assert!(crate::notify::claim(&mut db, t + 299)?.is_null());
                let job = crate::notify::claim(&mut db, t + 300)?;
                assert!(
                    job["payload"]["text"]
                        .as_str()
                        .unwrap()
                        .contains("1229154709812346880/item/sell")
                );
            }
        }
        let h = crate::panel::history(&db, 1, 30, T + 1200)?;
        assert_eq!(h["points"].as_array().unwrap().len(), 5);
        assert_eq!(h["points"][1]["prices"]["C5"]["cost"], 69);
        assert_eq!(h["points"][1]["best"]["ratio"], "6.90");
        assert_eq!(h["points"][1]["bid"], 115);
        assert!(url("UU", "108492").unwrap().ends_with("templateId=108492"));
        assert!(url("BUFF", "1?evil").is_none());
        Ok(())
    }
}
