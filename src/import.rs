use anyhow::{Context, Result, bail, ensure};
use chrono::DateTime;
use csv::StringRecord;
use sha2::{Digest, Sha256};
use std::{fs::File, io::Read, path::Path};

const HEADER: &str =
    "market_hash_name,category,platform,currency,ask_fen,bid_fen,buy_fee_fen,net_bid_fen,source_at";
const LIMIT: usize = 1024 * 1024;

#[derive(Debug, PartialEq, Clone, serde::Serialize, serde::Deserialize)]
pub struct Quote {
    pub name: String,
    pub category: String,
    pub platform: String,
    pub ask: Option<i64>,
    pub bid: Option<i64>,
    pub fee: Option<i64>,
    pub net: Option<i64>,
    pub at: i64,
}

pub fn timestamp(s: &str) -> Result<i64> {
    let time = DateTime::parse_from_rfc3339(s).context("需要带时区的 ISO 8601 时间")?;
    ensure!(time.timestamp_subsec_nanos() == 0, "当前仅支持整秒时间");
    Ok(time.timestamp())
}

pub fn valid_category(s: &str) -> bool {
    matches!(s, "case" | "capsule" | "package" | "terminal" | "skin")
}

fn parse(row: &StringRecord) -> Result<Quote> {
    ensure!(
        !row[0].is_empty() && row[0].len() <= 512 && !row[0].chars().any(char::is_control),
        "无效商品名"
    );
    ensure!(valid_category(&row[1]), "未知品类");
    ensure!(
        matches!(&row[2], "STEAM" | "BUFF" | "UU"),
        "平台未启用或未知"
    );
    ensure!(&row[3] == "CNY", "仅支持 CNY");
    let amount = |i: usize| -> Result<Option<i64>> {
        let s = &row[i];
        if s.is_empty() {
            return Ok(None);
        }
        ensure!(
            s.bytes().all(|b| b.is_ascii_digit()),
            "第 {} 列须为整数分",
            i + 1
        );
        let v = s.parse::<i64>().context("金额越界")?;
        ensure!(v > 0 || i == 6, "只有费用可以为零");
        Ok(Some(v))
    };
    let (ask, bid, fee, net) = (amount(4)?, amount(5)?, amount(6)?, amount(7)?);
    ensure!(ask.is_some() || bid.is_some() || net.is_some(), "缺少报价");
    if let (Some(b), Some(n)) = (bid, net) {
        ensure!(n <= b, "净额超过买方价")
    }
    if let (Some(a), Some(f)) = (ask, fee) {
        a.checked_add(f).context("含费成本越界")?;
    }
    ensure!(&row[2] == "STEAM" || net.is_none(), "仅 Steam 可填净到");
    Ok(Quote {
        name: row[0].into(),
        category: row[1].into(),
        platform: row[2].into(),
        ask,
        bid,
        fee,
        net,
        at: timestamp(&row[8])?,
    })
}

pub fn read_batch(path: &Path) -> Result<(String, Vec<Quote>)> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take((LIMIT + 1) as u64)
        .read_to_end(&mut bytes)?;
    batch(&bytes)
}
pub fn batch(bytes: &[u8]) -> Result<(String, Vec<Quote>)> {
    ensure!(bytes.len() <= LIMIT, "文件超过 1 MiB");
    let id = format!("{:x}", Sha256::digest(bytes));
    let mut reader = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(bytes);
    ensure!(
        reader.headers()?.iter().eq(HEADER.split(',')),
        "表头与样例不一致"
    );
    let mut rows = Vec::new();
    let mut errors = Vec::new();
    for (i, record) in reader.records().enumerate() {
        ensure!(i < 5000, "超过 5000 条记录");
        match record.map_err(anyhow::Error::from).and_then(|r| parse(&r)) {
            Ok(q) => rows.push(q),
            Err(e) => {
                if errors.len() < 20 {
                    errors.push(format!("第 {} 条数据: {e}", i + 1))
                }
            }
        }
    }
    if !errors.is_empty() {
        bail!("导入失败（最多列出 20 条）\n{}", errors.join("\n"))
    }
    ensure!(!rows.is_empty(), "没有数据");
    Ok((id, rows))
}

#[test]
fn invalid_fields() {
    let line = "Recoil Case,case,BUFF,CNY,108,,0,,2026-12-18T14:30:00+08:00";
    for (a, b) in [
        ("CNY", "USD"),
        ("108", "0"),
        ("108", "-1"),
        ("108", "1.08"),
        ("BUFF", "C5"),
        ("+08:00", ""),
        ("2026-12-18T14:30:00+08:00", ""),
    ] {
        let data = line.replace(a, b);
        assert!(parse(&StringRecord::from(data.split(',').collect::<Vec<_>>())).is_err());
    }
}
