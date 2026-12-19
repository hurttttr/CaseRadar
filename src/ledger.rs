use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

pub fn num(v: &Value, k: &str) -> Result<i64> {
    v[k].as_i64().with_context(|| format!("缺少整数 {k}"))
}
pub fn amount(v: &Value, k: &str) -> Result<i64> {
    let n = num(v, k)?;
    ensure!((1..=1_000_000_000_000).contains(&n), "金额或数量超出范围");
    Ok(n)
}

pub fn record(db: &mut Connection, op: &str, id: i64, v: &Value, now: i64) -> Result<Value> {
    let key = v["key"].as_str().context("缺少操作编号")?;
    ensure!((8..=128).contains(&key.len()), "无效操作编号");
    let tx = db.transaction()?;
    let payload = format!("{op}/{id}/{v}");
    if let Some(old) = tx
        .query_row("SELECT payload FROM actions WHERE key=?", [key], |r| {
            r.get::<_, String>(0)
        })
        .optional()?
    {
        ensure!(old == payload, "操作编号已用于不同内容");
        return Ok(json!({"repeat":true}));
    }
    match op {
        "buy" => {
            let item = num(v, "item")?;
            let platform = v["platform"].as_str().unwrap_or("");
            ensure!(matches!(platform, "BUFF" | "UU" | "C5"), "请选择买入平台");
            let qty = amount(v, "qty")?;
            let cost = amount(v, "cost")?;
            let received = num(v, "received")?;
            let available = if v["available"].is_null() {
                None
            } else {
                Some(num(v, "available")?)
            };
            ensure!(
                (1..=now).contains(&received)
                    && available.is_none_or(|a| a >= received && a < 253402300800),
                "请检查收货和可售时间"
            );
            tx.execute(
                "INSERT INTO lots(item,platform,qty,cost,received,available) VALUES (?,?,?,?,?,?)",
                params![item, platform, qty, cost, received, available],
            )?;
            if !v["signal"].is_null() {
                let signal = num(v, "signal")?;
                let lot = tx.last_insert_rowid();
                let linked=tx.execute("INSERT INTO lot_signals SELECT ?1,id FROM alerts WHERE id=?2 AND item=?3 AND json_extract(snapshot,'$.best.platform')=?4 AND at<?5",params![lot,signal,item,platform,received+60])?;
                ensure!(linked == 1, "信号与商品、平台或收货时间不匹配");
            }
        }
        "sell" | "update" => {
            let state = v["state"].as_str().unwrap_or("");
            let (lot, qty, prior_sold) = if op == "update" {
                let (lot, qty, old, version, sold): (i64, i64, String, i64, Option<i64>) = tx
                    .query_row(
                        "SELECT lot,qty,state,version,sold FROM sales WHERE id=?",
                        [id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                    )?;
                ensure!(version == num(v, "version")?, "版本冲突，请刷新");
                ensure!(
                    matches!(
                        (old.as_str(), state),
                        ("listed", "cancelled" | "pending" | "paid") | ("pending", "paid")
                    ),
                    "不允许重复结算或回退"
                );
                (lot, qty, sold)
            } else {
                ensure!(
                    matches!(state, "listed" | "pending" | "paid"),
                    "无效销售状态"
                );
                (id, amount(v, "qty")?, None)
            };
            let (left,received,available):(i64,i64,Option<i64>)=tx.query_row("SELECT qty-COALESCE((SELECT SUM(qty) FROM sales WHERE lot=lots.id AND state!='cancelled'),0),received,available FROM lots WHERE id=?",[lot],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
            ensure!(op == "update" || qty <= left, "超出可登记数量");
            let (net, sold, paid) = if matches!(state, "paid" | "pending") {
                let net = amount(v, "net")?;
                let sold = match prior_sold {
                    Some(t) => t,
                    None => num(v, "sold")?,
                };
                ensure!(
                    sold >= available.unwrap_or(received) && sold <= now,
                    "成交时间不在可售范围"
                );
                let paid = if state == "paid" {
                    let t = num(v, "paid")?;
                    ensure!((sold..=now).contains(&t), "到账时间无效");
                    Some(t)
                } else {
                    None
                };
                (Some(net), Some(sold), paid)
            } else {
                ensure!(
                    state == "cancelled" || available.is_none_or(|a| a <= now),
                    "仍在保护期"
                );
                (None, None, None)
            };
            if op == "sell" {
                tx.execute(
                    "INSERT INTO sales(lot,qty,state,net,sold,paid) VALUES (?,?,?,?,?,?)",
                    params![lot, qty, state, net, sold, paid],
                )?;
            } else {
                tx.execute(
                    "UPDATE sales SET state=?,net=?,sold=?,paid=?,version=version+1 WHERE id=?",
                    params![state, net, sold, paid, id],
                )?;
            }
        }
        _ => bail!("未知账本操作"),
    }
    tx.execute("INSERT INTO actions VALUES (?,?)", params![key, payload])?;
    tx.commit()?;
    Ok(json!({"saved":true}))
}

pub fn list(db: &Connection) -> Result<Vec<Value>> {
    let mut stmt = db.prepare(
        "SELECT id,item,platform,qty,cost,received,available,(SELECT signal FROM lot_signals WHERE lot=lots.id) FROM lots ORDER BY id DESC",
    )?;
    let mut sales =
        db.prepare("SELECT id,qty,state,net,sold,paid,version FROM sales WHERE lot=? ORDER BY id")?;
    let mut rows = stmt.query([])?;
    let mut lots = vec![];
    while let Some(r) = rows.next()? {
        let id: i64 = r.get(0)?;
        let qty: i64 = r.get(3)?;
        let cost: i64 = r.get(4)?;
        let mut entries = vec![];
        let mut s = sales.query([id])?;
        let (mut left, mut held, mut net, mut pending, mut last) = (qty, 0, 0i64, 0i64, 0i64);
        while let Some(e) = s.next()? {
            let n: i64 = e.get(1)?;
            let state: String = e.get(2)?;
            let value = e.get::<_, Option<i64>>(3)?.unwrap_or(0);
            let paid = e.get::<_, Option<i64>>(5)?;
            match state.as_str() {
                "listed" => held += n,
                "pending" => {
                    left -= n;
                    pending += value
                }
                "paid" => {
                    left -= n;
                    net += value;
                    last = last.max(paid.unwrap_or(0))
                }
                _ => {}
            }
            entries.push(json!({"id":e.get::<_,i64>(0)?,"qty":n,"state":state,"net":value,"sold":e.get::<_,Option<i64>>(4)?,"paid":paid,"version":e.get::<_,i64>(6)?}));
        }
        let remaining = cost - (i128::from(cost) * i128::from(qty - left) / i128::from(qty)) as i64;
        let mut changes = db.prepare(
            "SELECT at,previous,updated,reason FROM ledger_changes WHERE lot=? ORDER BY id DESC",
        )?;
        let audit=changes.query_map([id],|r|Ok(json!({"at":r.get::<_,i64>(0)?,"old":r.get::<_,i64>(1)?,"new":r.get::<_,i64>(2)?,"reason":r.get::<_,String>(3)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
        lots.push(json!({"id":id,"changes":audit,"signal":r.get::<_,Option<i64>>(7)?,"item":r.get::<_,i64>(1)?,"platform":r.get::<_,String>(2)?,"qty":qty,"cost":cost,"received":r.get::<_,i64>(5)?,"available":r.get::<_,Option<i64>>(6)?,"left":left,"held":held,"remaining":remaining,"net":net,"pending":pending,"closed":if left==0&&pending==0{Some(last)}else{None},"sales":entries}));
    }
    Ok(lots)
}
