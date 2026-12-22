mod analytics;
mod channels;
mod db;
mod hangknife;
mod import;
mod ledger;
mod live;
mod monitor;
mod notify;
mod panel;
mod preferences;
mod pricing;
mod qq_webhook;
mod review;
mod steam_accel;
mod steamdt;
mod strategy;
mod validation;
mod web;
use anyhow::{Result, bail, ensure};
use rusqlite::Connection;
use std::{
    env,
    time::{SystemTime, UNIX_EPOCH},
};

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    if let Some(result) = web::command(&args) {
        return result;
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64;
    let usage = "用法: case-monitor serve | admin setup | backup DEST | healthcheck | list DB [RFC3339]";
    ensure!(args.len() >= 2, "{usage}");
    let db = Connection::open(&args[1])?;
    db::init(&db)?;
    println!("未接入实时行情 · 仅供手动核价");
    match args[0].as_str() {
        "list" if args.len() <= 3 => {
            let at = args
                .get(2)
                .map(|s| import::timestamp(s))
                .transpose()?
                .unwrap_or(now);
            println!(
                "{} · {} · 单件估算，数量待核",
                if args.len() == 3 {
                    "历史回放"
                } else {
                    "当前快照"
                },
                pricing::local(at)
            );
            let mut stmt =
                db.prepare("SELECT id,market_hash_name FROM items ORDER BY market_hash_name")?;
            let mut items = stmt.query([])?;
            let mut empty = true;
            while let Some(item) = items.next()? {
                empty = false;
                let rows = db::latest(&db, item.get(0)?, at)?;
                println!(
                    "{}  {}",
                    item.get::<_, String>(1)?,
                    pricing::summary(&rows, at)
                );
            }
            if empty {
                println!("暂无观察商品")
            }
        }
        _ => bail!("{usage}"),
    }
    Ok(())
}

#[cfg(test)]
mod tests;
