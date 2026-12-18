use super::*;
use import::{Quote, read_batch};
fn sample() -> Vec<Quote> {
    read_batch("tests/fixtures/sample.csv".as_ref()).unwrap().1
}
fn now() -> i64 {
    import::timestamp("2026-12-18T14:35:00+08:00").unwrap()
}

#[test]
fn preview_repeat_and_replay() -> Result<()> {
    let mut db = Connection::open_in_memory()?;
    db::init(&db)?;
    let rows = sample();
    assert_eq!(db::apply(&mut db, &rows, now(), false)?, 2);
    assert!(db::latest(&db, 1, now())?.is_empty());
    assert_eq!(db::apply(&mut db, &rows, now(), true)?, 2);
    assert_eq!(db::apply(&mut db, &rows, now() + 3600, true)?, 0);
    let saved = db::latest(&db, 1, now())?;
    assert_eq!(saved, rows);
    let s = pricing::summary(&saved, now());
    for part in ["6.75 折", "1.12 元", "7.11 折", "7.50 折"] {
        assert!(s.contains(part), "{s}")
    }
    assert!(pricing::summary(&saved, now() + 3600).contains("过期"));
    Ok(())
}
#[test]
fn conflict_rolls_back() -> Result<()> {
    let mut db = Connection::open_in_memory()?;
    db::init(&db)?;
    let mut rows = sample();
    let mut other = sample().remove(0);
    other.ask = Some(1);
    rows.push(other);
    assert!(db::apply(&mut db, &rows, now(), true).is_err());
    assert!(db::latest(&db, 1, now())?.is_empty());
    Ok(())
}
#[test]
fn exact_threshold() {
    let mut rows = sample();
    for (price, expected) in [(112, "（达标）"), (113, "（超标）")] {
        rows[0].ask = Some(price);
        let s = pricing::summary(&rows, now());
        assert!(s.contains(expected) && s.contains("严格模式未达标"));
    }
    rows[0].ask = Some(7001);
    rows[1].net = Some(10000);
    rows[1].bid = Some(11000);
    assert!(pricing::summary(&rows, now()).contains("7.00 折（超标）"));
}
#[test]
fn lowest_valid_cost() {
    let mut rows = sample();
    let mut uu = sample().remove(0);
    uu.platform = "UU".into();
    uu.ask = Some(105);
    uu.at -= 2700;
    rows.push(uu);
    assert!(pricing::summary(&rows, now()).starts_with("BUFF"));
    rows[2].at = rows[0].at - 901;
    assert!(pricing::summary(&rows, now()).starts_with("BUFF"));
    rows[2].at += 1;
    assert!(pricing::summary(&rows, now()).starts_with("UU"));
    rows[2].fee = Some(4);
    assert!(pricing::summary(&rows, now()).starts_with("BUFF"));
}
#[test]
fn unknowns() {
    let mut rows = sample();
    rows[0].fee = None;
    assert!(pricing::summary(&rows, now()).contains("买方待核费"));
    rows[1].net = None;
    assert!(pricing::summary(&rows, now()).contains("Steam 待核费"));
}

use serde_json::json;
fn panel_db() -> Result<Connection> {
    let mut db = Connection::open_in_memory()?;
    db::init(&db)?;
    db::apply(&mut db, &sample(), now(), true)?;
    Ok(db)
}
#[test]
fn fee_rules_and_history() -> Result<()> {
    let mut db = panel_db()?;
    db.execute("UPDATE quotes SET net_bid_fen=NULL", [])?;
    panel::settings(&db, &json!({"bid":183,"net":159}), now())?;
    assert_eq!(
        panel::dashboard(&db, now())?["items"][0]["reason"],
        "Steam 待核费"
    );
    panel::settings(&db, &json!({"bid":184,"net":160}), now())?;
    let snapshot = panel::dashboard(&db, now())?;
    assert_eq!(snapshot["items"][0]["choices"][0]["ratio"], "6.75");
    assert_eq!(panel::history(&db, 1, 7, now())?["valid"], 0);
    let mut rows = sample();
    for q in &mut rows {
        q.at = now() + 2592000;
        q.net = None;
    }
    db::apply(&mut db, &rows, now() + 2592000, true)?;
    assert!(panel::dashboard(&db, now() + 2592000)?["items"][0]["net"].is_null());
    Ok(())
}
#[test]
fn watch_and_gaps() -> Result<()> {
    let mut db = panel_db()?;
    panel::settings(&db, &json!({"item":1,"target":6700,"enabled":false}), now())?;
    let result = panel::dashboard(&db, now())?;
    assert_eq!(result["items"][0]["enabled"], false);
    assert_eq!(result["items"][0]["choices"][0]["hit"], false);
    let mut rows = sample();
    for q in &mut rows {
        q.at += 7200;
    }
    db::apply(&mut db, &rows, now() + 7200, true)?;
    let h = panel::history(&db, 1, 30, now() + 7200)?;
    assert_eq!(h["valid"], 2);
    assert_eq!(h["points"][0]["prices"]["BUFF"]["cost"], 108);
    assert!(h["points"][0]["prices"]["UU"].is_null());
    assert_eq!(panel::history(&db, 1, 365, now() + 7200)?["valid"], 2);
    assert!(panel::history(&db, 1, 366, now()).is_err());
    assert_ne!(h["points"][0]["segment"], h["points"][1]["segment"]);
    Ok(())
}
fn bought() -> Result<Connection> {
    let mut db = panel_db()?;
    let buy = json!({"key":"purchase1","item":1,"platform":"UU","received":now()-8000,"available":now()-1000,"qty":10,"cost":1080});
    for _ in 0..2 {
        ledger::record(&mut db, "buy", 0, &buy, now())?;
    }
    assert_eq!(ledger::list(&db)?.len(), 1);
    Ok(db)
}
#[test]
fn partial_then_full_sale() -> Result<()> {
    let mut db = bought()?;
    ledger::record(
        &mut db,
        "sell",
        1,
        &json!({"key":"sale-001","state":"pending","qty":6,"net":960,"sold":now()}),
        now(),
    )?;
    let lots = ledger::list(&db)?;
    assert_eq!(lots[0]["remaining"], 432);
    assert_eq!(lots[0]["pending"], 960);
    assert_eq!(lots[0]["net"], 0);
    assert!(
        ledger::record(
            &mut db,
            "sell",
            1,
            &json!({"key":"sale-002","state":"listed","qty":5}),
            now()
        )
        .is_err()
    );
    let confirm = json!({"key":"confirm1","version":1,"state":"paid","paid":now(),"net":960});
    for _ in 0..2 {
        ledger::record(&mut db, "update", 1, &confirm, now())?;
    }
    assert_eq!(ledger::list(&db)?[0]["left"], 4);
    ledger::record(
        &mut db,
        "sell",
        1,
        &json!({"key":"sale-003","state":"paid","qty":4,"net":640,"sold":now(),"paid":now()}),
        now(),
    )?;
    let done = ledger::list(&db)?;
    assert_eq!(done[0]["closed"], now());
    assert_eq!(done[0]["remaining"], 0);
    assert_eq!(done[0]["net"], 1600);
    Ok(())
}
#[test]
fn listing_reserves_stock_and_cancel_releases_it() -> Result<()> {
    let mut db = bought()?;
    ledger::record(
        &mut db,
        "sell",
        1,
        &json!({"key":"listing1","state":"listed","qty":10}),
        now(),
    )?;
    assert_eq!(ledger::list(&db)?[0]["held"], 10);
    assert!(
        ledger::record(
            &mut db,
            "sell",
            1,
            &json!({"key":"listing2","state":"listed","qty":1}),
            now()
        )
        .is_err()
    );
    ledger::record(
        &mut db,
        "update",
        1,
        &json!({"key":"cancel01","state":"cancelled","version":1}),
        now(),
    )?;
    assert_eq!(ledger::list(&db)?[0]["held"], 0);
    Ok(())
}
