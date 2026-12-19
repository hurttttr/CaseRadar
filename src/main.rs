mod analytics;
mod channels;
mod db;
mod import;
mod ledger;
mod live;
mod monitor;
mod notify;
mod panel;
mod preferences;
mod pricing;
mod review;
mod steamdt;
mod validation;
mod web;
use anyhow::{Result, bail, ensure};
use rusqlite::Connection;
use std::{
    env,
    time::{SystemTime, UNIX_EPOCH},
};

fn amount(v: Option<i64>) -> String {
    v.map(|v| v.to_string()).unwrap_or_else(|| "未知".into())
}
fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    if let Some(result) = web::command(&args) {
        return result;
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64;
    let usage = "用法: case-monitor preview DB CSV | confirm DB CSV ID | list DB [RFC3339]";
    ensure!(args.len() >= 2, "{usage}");
    let mut db = Connection::open(&args[1])?;
    db::init(&db)?;
    println!("未接入实时行情 · 仅供手动核价");
    match args[0].as_str() {
        "preview" | "confirm" => {
            let confirm = args[0] == "confirm";
            ensure!(args.len() == if confirm { 4 } else { 3 }, "{usage}");
            let (id, rows) = import::read_batch(args[2].as_ref())?;
            ensure!(!confirm || args[3] == id, "批次编号不匹配，请重新预览");
            let added = db::apply(&mut db, &rows, now, confirm)?;
            println!(
                "共 {} 条，{} {} 条，重复 {} 条",
                rows.len(),
                if confirm { "新增" } else { "预计新增" },
                added,
                rows.len() - added
            );
            if !confirm {
                for q in rows.iter().take(10) {
                    println!(
                        "{} {} {} 卖价 {} 求购 {} 买费 {} 净到 {}（分）",
                        q.name,
                        q.platform,
                        pricing::local(q.at),
                        amount(q.ask),
                        amount(q.bid),
                        amount(q.fee),
                        amount(q.net)
                    )
                }
                println!("批次编号 {id}");
            }
        }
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
                println!("暂无报价，请先导入 CSV")
            }
        }
        _ => bail!("{usage}"),
    }
    Ok(())
}

#[cfg(test)]
mod tests;
