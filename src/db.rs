use crate::import::Quote;
use anyhow::{Result, ensure};
use rusqlite::{Connection, params};

pub fn init(db: &Connection) -> Result<()> {
    db.execute_batch(include_str!("../migrations/001_quotes.sql"))?;
    db.execute_batch(include_str!("../migrations/002_panel.sql"))?;
    db.execute_batch(include_str!("../migrations/003_sources.sql"))?;
    db.execute_batch(include_str!("../migrations/004_review.sql"))?;
    db.execute_batch(include_str!("../migrations/005_m4.sql"))?;
    db.execute_batch(include_str!("../migrations/006_m5.sql"))?;
    db.execute_batch(include_str!("../migrations/007_validation.sql"))?;
    Ok(())
}

pub fn apply(db: &mut Connection, rows: &[Quote], now: i64, confirm: bool) -> Result<usize> {
    ensure!(
        !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM service_state WHERE key='low_space' AND value='yes')",
            [],
            |r| r.get::<_, bool>(0)
        )?,
        "空间不足，暂停行情写入"
    );
    let tx = db.transaction()?;
    let mut count = 0;
    for (i, q) in rows.iter().enumerate() {
        tx.execute(
            "INSERT INTO items(market_hash_name,category) VALUES (?1,?2) ON CONFLICT DO NOTHING",
            params![q.name, q.category],
        )?;
        let (id, category): (i64, String) = tx.query_row(
            "SELECT id,category FROM items WHERE market_hash_name=?1",
            [&q.name],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        ensure!(category == q.category, "第 {} 条商品品类冲突", i + 1);
        let added=tx.execute("INSERT INTO quotes(item_id,platform,source,source_at,fetched_at,currency,ask_fen,bid_fen,buy_fee_fen,net_bid_fen)
 VALUES (?1,?2,'csv',?3,?4,'CNY',?5,?6,?7,?8) ON CONFLICT DO NOTHING",params![id,q.platform,q.at,now,q.ask,q.bid,q.fee,q.net])?;
        if added == 0 {
            let same:bool=tx.query_row("SELECT ask_fen IS ?4 AND bid_fen IS ?5 AND buy_fee_fen IS ?6 AND net_bid_fen IS ?7 FROM quotes WHERE item_id=?1 AND platform=?2 AND source='csv' AND source_at=?3",params![id,q.platform,q.at,q.ask,q.bid,q.fee,q.net],|r|r.get(0))?;
            ensure!(same, "第 {} 条同时间报价冲突", i + 1);
        }
        count += added;
    }
    if confirm {
        tx.commit()?
    } else {
        tx.rollback()?
    }
    Ok(count)
}

pub fn latest(db: &Connection, id: i64, now: i64) -> Result<Vec<Quote>> {
    let mut stmt=db.prepare("SELECT market_hash_name,category,platform,ask_fen,bid_fen,buy_fee_fen,net_bid_fen,source_at
 FROM (SELECT 'BUFF' AS p UNION ALL SELECT 'STEAM' UNION ALL SELECT 'UU') feeds
 JOIN quotes q ON q.rowid=(SELECT rowid FROM quotes WHERE item_id=?1 AND platform=feeds.p
 AND source='csv' AND source_at<=?2 ORDER BY source_at DESC LIMIT 1)
 JOIN items i ON i.id=q.item_id ORDER BY platform")?;
    let rows = stmt.query_map(params![id, now], |r| {
        Ok(Quote {
            name: r.get(0)?,
            category: r.get(1)?,
            platform: r.get(2)?,
            ask: r.get(3)?,
            bid: r.get(4)?,
            fee: r.get(5)?,
            net: r.get(6)?,
            at: r.get(7)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
