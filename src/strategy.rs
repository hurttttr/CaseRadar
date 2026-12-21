use crate::{import, pricing};
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};

const DAY: i64 = 86400;

/// 24 researched high-volume candidates from docs/volume-candidates-2026-12-19.csv
pub const CANDIDATES: [(&str, &str); 24] = [
    ("Sealed Dead Hand Terminal", "terminal"),
    ("Sealed Genesis Terminal", "terminal"),
    ("Paris 2023 Mirage Souvenir Package", "package"),
    ("Anubis Collection Package", "package"),
    ("Operation Wildfire Case", "case"),
    ("Operation Broken Fang Case", "case"),
    ("Chroma Case", "case"),
    ("Austin 2025 Contenders Sticker Capsule", "capsule"),
    ("Paris 2023 Challengers Autograph Capsule", "capsule"),
    ("Antwerp 2022 Contenders Autograph Capsule", "capsule"),
    ("Shanghai 2024 Legends Autograph Capsule", "capsule"),
    ("Antwerp 2022 Contenders Sticker Capsule", "capsule"),
    ("Paris 2023 Legends Autograph Capsule", "capsule"),
    ("2020 RMR Legends", "capsule"),
    ("Austin 2025 Challengers Sticker Capsule", "capsule"),
    ("Copenhagen 2024 Contenders Sticker Capsule", "capsule"),
    ("M4A1-S | Night Terror (Field-Tested)", "skin"),
    ("AK-47 | Wintergreen (Field-Tested)", "skin"),
    ("USP-S | Silent Shot (Field-Tested)", "skin"),
    ("Desert Eagle | Tilted (Field-Tested)", "skin"),
    ("Glock-18 | Ocean Topo (Field-Tested)", "skin"),
    ("M4A1-S | Emphorosaur-S (Field-Tested)", "skin"),
    ("USP-S | Ticket to Hell (Field-Tested)", "skin"),
    ("AK-47 | VariCamo Grey (Field-Tested)", "skin"),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Strategy {
    pub wallet_target_fen: i64,
    pub min_unit_price_fen: i64,
    pub min_sell_count: i64,
    pub min_daily_volume: i64,
    pub max_qty_for_target: i64,
    pub alert_cooldown_secs: i64,
    pub alert_min_improve_bp: i64,
    pub alert_confirm_count: i64,
    pub use_forecast_for_alerts: bool,
}

impl Default for Strategy {
    fn default() -> Self {
        Self {
            wallet_target_fen: 10_000, // ¥100.00
            min_unit_price_fen: 200,   // ¥2.00
            min_sell_count: 50,
            min_daily_volume: 300,
            max_qty_for_target: 60,
            alert_cooldown_secs: 21_600, // 6h
            alert_min_improve_bp: 150,   // 0.15 折
            alert_confirm_count: 2,
            use_forecast_for_alerts: true,
        }
    }
}

impl Strategy {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (1_000..=1_000_000).contains(&self.wallet_target_fen),
            "目标钱包额度须在 ¥10 到 ¥10,000 之间"
        );
        ensure!(
            (0..=1_000_000).contains(&self.min_unit_price_fen),
            "最低单件买入价须在 ¥0 到 ¥10,000 之间"
        );
        ensure!(
            (0..=1_000_000).contains(&self.min_sell_count),
            "最低在售量须在 0 到 1,000,000 之间"
        );
        ensure!(
            (0..=1_000_000).contains(&self.min_daily_volume),
            "最低日成交量须在 0 到 1,000,000 之间"
        );
        ensure!(
            (1..=5_000).contains(&self.max_qty_for_target),
            "最大买入件数须在 1 到 5,000 之间"
        );
        ensure!(
            (1_800..=172_800).contains(&self.alert_cooldown_secs),
            "提醒冷却须在 0.5 到 48 小时之间"
        );
        ensure!(
            (0..=3_000).contains(&self.alert_min_improve_bp),
            "重报改进阈值须在 0 到 3.00 折之间"
        );
        ensure!(
            (1..=5).contains(&self.alert_confirm_count),
            "连续确认次数须在 1 到 5 次之间"
        );
        Ok(())
    }
}

pub fn load(db: &Connection) -> Result<Strategy> {
    let raw: Option<String> = db
        .query_row(
            "SELECT value FROM service_state WHERE key='strategy'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(raw
        .and_then(|s| serde_json::from_str::<Strategy>(&s).ok())
        .unwrap_or_default())
}

pub fn save(db: &Connection, v: &Value) -> Result<Strategy> {
    let cur = load(db)?;
    let num = |k: &str, d: i64| v[k].as_i64().unwrap_or(d);
    let next = Strategy {
        wallet_target_fen: num("wallet_target_fen", cur.wallet_target_fen),
        min_unit_price_fen: num("min_unit_price_fen", cur.min_unit_price_fen),
        min_sell_count: num("min_sell_count", cur.min_sell_count),
        min_daily_volume: num("min_daily_volume", cur.min_daily_volume),
        max_qty_for_target: num("max_qty_for_target", cur.max_qty_for_target),
        alert_cooldown_secs: num("alert_cooldown_secs", cur.alert_cooldown_secs),
        alert_min_improve_bp: num("alert_min_improve_bp", cur.alert_min_improve_bp),
        alert_confirm_count: num("alert_confirm_count", cur.alert_confirm_count),
        use_forecast_for_alerts: v["use_forecast_for_alerts"]
            .as_bool()
            .unwrap_or(cur.use_forecast_for_alerts),
    };
    next.validate()?;
    db.execute(
        "INSERT OR REPLACE INTO service_state VALUES('strategy',?)",
        [serde_json::to_string(&next)?],
    )?;
    Ok(next)
}

pub fn setup_candidates(db: &Connection, now: i64) -> Result<usize> {
    let done: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM service_state WHERE key='candidates_v11')",
        [],
        |r| r.get(0),
    )?;
    if done {
        return Ok(0);
    }
    let added = enroll_pairs(
        db,
        &CANDIDATES
            .iter()
            .map(|(n, c)| ((*n).to_owned(), (*c).to_owned(), "auto".to_owned()))
            .collect::<Vec<_>>(),
        now,
    )?;
    db.execute(
        "INSERT OR REPLACE INTO service_state VALUES('candidates_v11','1')",
        [],
    )?;
    Ok(added)
}

pub fn candidates_status(db: &Connection) -> Result<Vec<Value>> {
    let mut out = Vec::with_capacity(CANDIDATES.len());
    for (name, category) in CANDIDATES {
        let mode: Option<String> = db
            .query_row(
                "SELECT coalesce(t.mode,'local') FROM items i LEFT JOIN tracking t ON t.item=i.id WHERE i.market_hash_name=?",
                [name],
                |r| r.get(0),
            )
            .optional()?;
        out.push(json!({
            "name": name,
            "category": category,
            "enrolled": mode.is_some(),
            "mode": mode,
        }));
    }
    Ok(out)
}

fn enroll_pairs(db: &Connection, items: &[(String, String, String)], now: i64) -> Result<usize> {
    let mut added = 0usize;
    for (name, category, mode) in items {
        let inserted = db.execute(
            "INSERT INTO items(market_hash_name,category) VALUES(?,?) ON CONFLICT(market_hash_name) DO NOTHING",
            params![name, category],
        )?;
        if inserted == 0 {
            continue;
        }
        let id = db.last_insert_rowid();
        let (track_mode, adaptive) = match mode.as_str() {
            "fast" => ("fast", 0),
            "daily" => ("daily", 0),
            _ => ("daily", 1), // auto
        };
        db.execute(
            "INSERT OR IGNORE INTO tracking(item,mode,adaptive,added,due) VALUES(?,?,?,?,0)",
            params![id, track_mode, adaptive, now],
        )?;
        db.execute(
            "INSERT OR REPLACE INTO tracking_events VALUES(?,?,?)",
            params![id, now, track_mode],
        )?;
        added += 1;
    }
    if added > 0 {
        db.execute(
            "UPDATE poll_control SET next_at=min(next_at,allowed_at) WHERE failures=0 AND paused=''",
            [],
        )?;
    }
    Ok(added)
}

pub fn bulk_enroll(db: &mut Connection, v: &Value, now: i64) -> Result<Value> {
    let tx = db.transaction()?;
    let mut rows: Vec<(String, String, String)> = Vec::new();
    let mut errors: Vec<String> = Vec::new();

    if v["preset"] == "candidates_24" {
        let mode = v["mode"].as_str().unwrap_or("auto");
        ensure!(matches!(mode, "auto" | "daily" | "fast"), "无效采集频率");
        for (name, cat) in CANDIDATES {
            rows.push((name.to_owned(), cat.to_owned(), mode.to_owned()));
        }
    } else if let Some(text) = v["text"].as_str() {
        let default_mode = v["mode"].as_str().unwrap_or("auto");
        ensure!(
            matches!(default_mode, "auto" | "daily" | "fast"),
            "无效采集频率"
        );
        ensure!(text.len() <= 32_768, "批量文本过长");
        for (idx, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parts: Vec<&str> = line.split(',').map(str::trim).collect();
            let Some(name) = parts.first().copied().filter(|s| !s.is_empty()) else {
                continue;
            };
            if name.len() > 512 || name.chars().any(char::is_control) {
                errors.push(format!("第 {} 行商品名无效", idx + 1));
                continue;
            }
            let category = parts
                .get(1)
                .copied()
                .filter(|s| !s.is_empty())
                .unwrap_or("skin");
            if !import::valid_category(category) {
                errors.push(format!("第 {} 行品类无效: {category}", idx + 1));
                continue;
            }
            let mode = parts
                .get(2)
                .copied()
                .filter(|s| !s.is_empty())
                .unwrap_or(default_mode);
            if !matches!(mode, "auto" | "daily" | "fast") {
                errors.push(format!("第 {} 行频率无效: {mode}", idx + 1));
                continue;
            }
            rows.push((name.to_owned(), category.to_owned(), mode.to_owned()));
        }
    } else if let Some(arr) = v["items"].as_array() {
        ensure!(arr.len() <= 200, "单次最多导入 200 件");
        for (idx, item) in arr.iter().enumerate() {
            let name = item["name"].as_str().unwrap_or("").trim();
            let category = item["category"].as_str().unwrap_or("skin").trim();
            let mode = item["mode"].as_str().unwrap_or("auto").trim();
            if name.is_empty() || name.len() > 512 || name.chars().any(char::is_control) {
                errors.push(format!("第 {} 项商品名无效", idx + 1));
                continue;
            }
            if !import::valid_category(category) {
                errors.push(format!("第 {} 项品类无效: {category}", idx + 1));
                continue;
            }
            if !matches!(mode, "auto" | "daily" | "fast") {
                errors.push(format!("第 {} 项频率无效: {mode}", idx + 1));
                continue;
            }
            rows.push((name.to_owned(), category.to_owned(), mode.to_owned()));
        }
    } else {
        anyhow::bail!("请提供 preset、text 或 items");
    }

    ensure!(
        !rows.is_empty() || !errors.is_empty(),
        "未识别到可导入的商品"
    );
    let total = rows.len();
    let added = enroll_pairs(&tx, &rows, now)?;
    tx.commit()?;
    Ok(json!({
        "added": added,
        "skipped": total.saturating_sub(added),
        "errors": errors,
    }))
}

pub fn save_depth(
    db: &Connection,
    item_id: i64,
    platform: &str,
    at: i64,
    sell_count: Option<i64>,
    bid_count: Option<i64>,
) -> Result<()> {
    if sell_count.is_none() && bid_count.is_none() {
        return Ok(());
    }
    db.execute(
        "INSERT INTO market_depth(item,platform,at,sell_count,bid_count) VALUES(?,?,?,?,?)
         ON CONFLICT(item,platform) DO UPDATE SET
           at=excluded.at,
           sell_count=coalesce(excluded.sell_count, market_depth.sell_count),
           bid_count=coalesce(excluded.bid_count, market_depth.bid_count)
         WHERE excluded.at>=market_depth.at",
        params![item_id, platform, at, sell_count, bid_count],
    )?;
    Ok(())
}

pub fn all_depths(db: &Connection) -> Result<HashMap<i64, Value>> {
    let mut stmt = db.prepare("SELECT item,platform,at,sell_count,bid_count FROM market_depth")?;
    let mut map: HashMap<i64, Value> = HashMap::new();
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let item: i64 = r.get(0)?;
        let p: String = r.get(1)?;
        let entry = map.entry(item).or_insert_with(|| json!({}));
        entry[p] = json!({
            "at": r.get::<_, i64>(2)?,
            "sellCount": r.get::<_, Option<i64>>(3)?,
            "bidCount": r.get::<_, Option<i64>>(4)?,
        });
    }
    Ok(map)
}

fn percentile_sorted(vals: &[i64], pct: usize) -> i64 {
    debug_assert!(!vals.is_empty());
    let n = vals.len();
    if n == 1 {
        return vals[0];
    }
    let idx = (pct * (n - 1)) / 100;
    vals[idx.min(n - 1)]
}

fn median_i64(mut vals: Vec<i64>) -> i64 {
    vals.sort_unstable();
    let n = vals.len();
    if n % 2 == 1 {
        vals[n / 2]
    } else {
        (vals[n / 2 - 1] + vals[n / 2]) / 2
    }
}

pub fn ratio_bp(cost: i64, net: i64) -> Option<i64> {
    if cost <= 0 || net <= 0 {
        return None;
    }
    let bp = (i128::from(cost) * 10_000 + i128::from(net) - 1) / i128::from(net);
    i64::try_from(bp).ok()
}

/// Conservative 7-day forecast computed purely from hourly-median Steam net proceeds
/// over the past 30 days (protects against upward bid spikes and single-poll noise).
pub fn forecast(db: &Connection, item_id: i64, now: i64) -> Result<Value> {
    let start = now - 30 * DAY;
    let mut stmt = db.prepare(
        "SELECT at, net FROM market_samples WHERE item=? AND at>=? AND at<=? AND net IS NOT NULL AND net>0 ORDER BY at",
    )?;
    let mut hourly: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
    let mut days: BTreeSet<i64> = BTreeSet::new();
    let mut sample_count = 0usize;
    let mut rows = stmt.query(params![item_id, start, now])?;
    while let Some(r) = rows.next()? {
        let at: i64 = r.get(0)?;
        let net: i64 = r.get(1)?;
        hourly.entry(at / 3600).or_default().push(net);
        days.insert((at + 28_800) / DAY);
        sample_count += 1;
    }

    let daily_rows: Vec<(i64, i64)> = db
        .prepare("SELECT day, median_usd FROM market_days WHERE item=? AND day>=? AND median_usd IS NOT NULL ORDER BY day")?
        .query_map(params![item_id, (start + 28_800) / DAY], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?;

    let mut buckets: Vec<i64> = hourly.into_values().map(median_i64).collect();
    buckets.sort_unstable();
    let n_buckets = buckets.len();
    let n_days = days.len();

    if n_buckets < 6 {
        return Ok(json!({
            "confidence": "none",
            "label": "样本不足",
            "buckets": n_buckets,
            "days": n_days,
            "samples": sample_count,
            "dailyPoints": daily_rows.len(),
            "net": null,
        }));
    }

    let p10 = percentile_sorted(&buckets, 10);
    let p25 = percentile_sorted(&buckets, 25);
    let p50 = percentile_sorted(&buckets, 50);
    let p75 = percentile_sorted(&buckets, 75);
    let min_v = buckets[0];
    let max_v = buckets[n_buckets - 1];
    let spread_pct = if p50 > 0 {
        ((p75 - p25) as f64 * 100.0 / p50 as f64 * 10.0).round() / 10.0
    } else {
        0.0
    };
    let range_pct = if p50 > 0 {
        ((max_v - min_v) as f64 * 100.0 / p50 as f64 * 10.0).round() / 10.0
    } else {
        0.0
    };

    let conservative = p25.min(p50);
    let (confidence, label) = if n_days >= 7 {
        ("ready", "7日+历史")
    } else {
        ("early", "积累中")
    };

    Ok(json!({
        "confidence": confidence,
        "label": label,
        "buckets": n_buckets,
        "days": n_days,
        "samples": sample_count,
        "dailyPoints": daily_rows.len(),
        "net": conservative,
        "p10": p10,
        "p25": p25,
        "p50": p50,
        "p75": p75,
        "min": min_v,
        "max": max_v,
        "spreadPct": spread_pct,
        "rangePct": range_pct,
    }))
}

pub fn attach_item_metrics(
    db: &Connection,
    cfg: &Strategy,
    depths: &HashMap<i64, Value>,
    item: &mut Value,
    now: i64,
) -> Result<()> {
    let id = item["id"].as_i64().unwrap_or(0);
    let fc = forecast(db, id, now)?;
    let fc_net = fc["net"].as_i64();
    let depth = depths.get(&id).cloned().unwrap_or_else(|| json!({}));
    let volume = item["volume"].as_i64();

    if let Some(choices) = item["choices"].as_array_mut() {
        for c in choices.iter_mut() {
            let cost = c["cost"].as_i64().unwrap_or(0);
            let net = c["net"].as_i64().unwrap_or(0);
            let plat = c["platform"].as_str().unwrap_or("");
            let sc = depth[plat]["sellCount"].as_i64();
            let bc = depth[plat]["bidCount"].as_i64();
            c["sellCount"] = json!(sc);
            c["bidCount"] = json!(bc);
            if let Some(fn_v) = fc_net.filter(|&x| x > 0) {
                c["forecastNet"] = json!(fn_v);
                c["forecastRatio"] = json!(pricing::discount(cost.into(), fn_v.into(), 100));
                c["forecastRatioBp"] = json!(ratio_bp(cost, fn_v));
            }
            let cur_bp = ratio_bp(cost, net);
            c["ratioBp"] = json!(cur_bp);
            let eff_net = fc_net.unwrap_or(net);
            let sizing = evaluate_sizing(cfg, cost, eff_net, sc, volume);
            c["sizing"] = sizing;
        }
    }

    item["forecast"] = fc;
    item["depth"] = depth;
    if let Some(best) = item["choices"].as_array().and_then(|a| a.first()) {
        item["sizing"] = best["sizing"].clone();
    } else {
        item["sizing"] = json!({"eligible": false, "alertEligible": false, "reasons": ["暂无有效报价"]});
    }
    Ok(())
}

pub fn evaluate_sizing(
    cfg: &Strategy,
    cost: i64,
    effective_net: i64,
    sell_count: Option<i64>,
    volume: Option<i64>,
) -> Value {
    let mut reasons: Vec<String> = Vec::new();
    let mut pending: Vec<&'static str> = Vec::new();

    let unit_ok = cost >= cfg.min_unit_price_fen;
    if !unit_ok {
        reasons.push(format!(
            "单价低于 ¥{:.2}",
            cfg.min_unit_price_fen as f64 / 100.0
        ));
    }

    let qty = if effective_net > 0 {
        (cfg.wallet_target_fen + effective_net - 1) / effective_net
    } else {
        0
    };
    let qty_ok = qty > 0 && qty <= cfg.max_qty_for_target;
    if !qty_ok {
        reasons.push(format!(
            "凑 ¥{:.0} 需 {} 件（上限 {}）",
            cfg.wallet_target_fen as f64 / 100.0,
            qty,
            cfg.max_qty_for_target
        ));
    }

    let sell_ok = if cfg.min_sell_count == 0 {
        true
    } else if let Some(sc) = sell_count {
        if sc < cfg.min_sell_count {
            reasons.push(format!("在售 {} 件（低于 {}）", sc, cfg.min_sell_count));
            false
        } else {
            true
        }
    } else {
        pending.push("在售量待采");
        false
    };

    let vol_ok = if cfg.min_daily_volume == 0 {
        true
    } else if let Some(v) = volume {
        if v < cfg.min_daily_volume {
            reasons.push(format!("24h 成交 {} 件（低于 {}）", v, cfg.min_daily_volume));
            false
        } else {
            true
        }
    } else {
        pending.push("成交量待采");
        false
    };

    let eligible = unit_ok && qty_ok && (sell_ok || sell_count.is_none()) && (vol_ok || volume.is_none());
    let alert_eligible = unit_ok && qty_ok && sell_ok && vol_ok;

    json!({
        "qty": qty,
        "walletTargetFen": cfg.wallet_target_fen,
        "unitOk": unit_ok,
        "qtyOk": qty_ok,
        "sellOk": sell_ok,
        "volOk": vol_ok,
        "eligible": eligible,
        "alertEligible": alert_eligible,
        "reasons": reasons,
        "pending": pending,
    })
}

pub fn mark_alerts_read(db: &Connection, v: &Value, now: i64) -> Result<Value> {
    let changed = if v["all"].as_bool() == Some(true) {
        db.execute(
            "INSERT OR IGNORE INTO alert_reads(alert,at) SELECT id,? FROM alerts",
            [now],
        )?
    } else if let Some(ids) = v["ids"].as_array() {
        let mut count = 0;
        for id in ids.iter().filter_map(Value::as_i64) {
            count += db.execute(
                "INSERT OR IGNORE INTO alert_reads(alert,at) SELECT id,? FROM alerts WHERE id=?",
                params![now, id],
            )?;
        }
        count
    } else {
        anyhow::bail!("请提供 all=true 或 ids 数组");
    };
    Ok(json!({"marked": changed}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    const T: i64 = 1_797_700_000;

    #[test]
    fn candidates_are_valid_unique_and_idempotent() -> Result<()> {
        let db = Connection::open_in_memory()?;
        db::init(&db)?;
        let mut seen = BTreeSet::new();
        for (n, c) in CANDIDATES {
            assert!(import::valid_category(c), "invalid category {c}");
            assert!(seen.insert(n), "duplicate {n}");
        }
        assert_eq!(CANDIDATES.len(), 24);
        assert_eq!(setup_candidates(&db, T)?, 24);
        assert_eq!(setup_candidates(&db, T + 10)?, 0);
        let status = candidates_status(&db)?;
        assert!(status.iter().all(|s| s["enrolled"] == true));
        Ok(())
    }

    #[test]
    fn forecast_rejects_upward_bid_spike() -> Result<()> {
        let db = Connection::open_in_memory()?;
        db::init(&db)?;
        db.execute(
            "INSERT INTO items(id,market_hash_name,category) VALUES(1,'Dreams & Nightmares Case','case')",
            [],
        )?;
        // 24 hours of normal ~¥4.50 net, plus a brief spike to ¥6.93.
        for h in 0..24 {
            let at = T - (24 - h) * 3600;
            let net = if h == 23 { 693 } else { 445 + (h % 3) * 5 };
            db.execute(
                "INSERT INTO market_samples(item,at,steam_at,run,currency,bid,net,cost,ratio,platform) VALUES(1,?1,?1,1,'CNY',520,?2,410,'9.11','C5')",
                params![at, net],
            )?;
        }
        let fc = forecast(&db, 1, T)?;
        assert_eq!(fc["confidence"], "early");
        let fnet = fc["net"].as_i64().unwrap();
        assert!((445..=455).contains(&fnet), "expected ~450, got {fnet}");
        assert!(ratio_bp(410, fnet).unwrap() > 8900); // ~9.1折, NOT 5.92折!
        Ok(())
    }

    #[test]
    fn sizing_filters_low_unit_price_and_excess_qty() {
        let cfg = Strategy::default();
        let low = evaluate_sizing(&cfg, 29, 42, Some(10_857), Some(12_148));
        assert_eq!(low["eligible"], false);
        assert_eq!(low["alertEligible"], false);
        assert_eq!(low["qty"], 239);
        assert!(!low["reasons"].as_array().unwrap().is_empty());

        let good = evaluate_sizing(&cfg, 450, 700, Some(2_000), Some(1_500));
        assert_eq!(good["eligible"], true);
        assert_eq!(good["alertEligible"], true);
        assert_eq!(good["qty"], 15);
    }

    #[test]
    fn bulk_enroll_validates_and_skips_duplicates() -> Result<()> {
        let mut db = Connection::open_in_memory()?;
        db::init(&db)?;
        let res = bulk_enroll(
            &mut db,
            &json!({"text": "# comment\nAK-47 | Slate (Field-Tested),skin,auto\nAK-47 | Slate (Field-Tested),skin,auto\nBad,unknown,auto"}),
            T,
        )?;
        assert_eq!(res["added"], 1);
        assert_eq!(res["skipped"], 1);
        assert_eq!(res["errors"].as_array().unwrap().len(), 1);
        Ok(())
    }

    #[test]
    fn mark_alerts_read_works() -> Result<()> {
        let db = Connection::open_in_memory()?;
        db::init(&db)?;
        db.execute("INSERT INTO items VALUES(1,'Fever Case','case')", [])?;
        db.execute("INSERT INTO alerts VALUES(1,1,?,'{}')", [T])?;
        db.execute("INSERT INTO alerts VALUES(2,1,?,'{}')", [T + 1])?;
        assert_eq!(mark_alerts_read(&db, &json!({"ids":[1]}), T + 2)?["marked"], 1);
        assert_eq!(mark_alerts_read(&db, &json!({"all":true}), T + 3)?["marked"], 1);
        Ok(())
    }
}
