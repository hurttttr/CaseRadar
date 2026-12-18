use crate::import::Quote;
use chrono::{DateTime, FixedOffset};

pub fn local(at: i64) -> String {
    DateTime::from_timestamp_secs(at)
        .unwrap()
        .with_timezone(&FixedOffset::east_opt(8 * 3600).unwrap())
        .to_rfc3339()
}

fn decimal(value: i128) -> String {
    format!("{}.{:02}", value / 100, value % 100)
}
pub fn discount(cost: i128, net: i128, retained: i128) -> String {
    let denominator = net * retained;
    decimal((cost * 100000 + denominator / 2) / denominator)
}
pub fn evaluate(steam: &Quote, buy: &Quote, now: i64) -> Result<i128, &'static str> {
    if !(0..=1800).contains(&(now - buy.at)) {
        return Err("买入报价过期或时间异常");
    }
    if buy.at.abs_diff(steam.at) > 900 {
        return Err("两侧时间差超过 15 分钟");
    }
    let ask = buy.ask.ok_or("缺买入卖价")?;
    let fee = buy.fee.ok_or("买方待核费")?;
    Ok(i128::from(ask) + i128::from(fee))
}

pub fn summary(rows: &[Quote], now: i64) -> String {
    let Some(steam) = rows.iter().find(|q| q.platform == "STEAM") else {
        return "缺 Steam 报价".into();
    };
    if !(0..=1800).contains(&(now - steam.at)) {
        return "Steam 报价过期或时间异常".into();
    }
    let Some(net) = steam.net.map(i128::from) else {
        return "Steam 待核费".into();
    };
    let mut reasons = Vec::new();
    let best = rows
        .iter()
        .filter(|q| matches!(q.platform.as_str(), "BUFF" | "UU"))
        .filter_map(|q| match evaluate(steam, q, now) {
            Ok(cost) => Some((cost, q)),
            Err(reason) => {
                reasons.push(format!("{} {reason}", q.platform));
                None
            }
        })
        .min_by_key(|(cost, _)| *cost);
    let Some((cost, q)) = best else {
        return if reasons.is_empty() {
            "缺买入平台报价".into()
        } else {
            reasons.join("，")
        };
    };
    let level = if cost * 10000 <= 6800 * net {
        "优先"
    } else if cost * 10000 <= 7000 * net {
        "达标"
    } else {
        "超标"
    };
    let strict = if cost * 10000 * 100 <= 7000 * net * 95 {
        "达标"
    } else {
        "未达标"
    };
    let warning = match (steam.ask, steam.bid) {
        (Some(a), Some(b)) if i128::from(b) * 10 < i128::from(a) * 9 => " · 价差较大",
        _ => "",
    };
    format!(
        "{} {} 含费 {} 元 · Steam {} 净到 {} 元 · {} 折（{}） · 七折上限 {} 元 · 压力测试 -5% {} 折 / -10% {} 折 · 严格模式{}{}",
        q.platform,
        local(q.at),
        decimal(cost),
        local(steam.at),
        decimal(net),
        discount(cost, net, 100),
        level,
        decimal(net * 7000 / 10000),
        discount(cost, net, 95),
        discount(cost, net, 90),
        strict,
        warning
    )
}
