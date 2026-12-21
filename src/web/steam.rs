use super::*;
use crate::steam_accel::{AccelConfig, AccelMode, LocalTunnel};
use reqwest::{Client, Url};
use std::collections::{BTreeMap, HashMap};

const OPENID: &str = "https://steamcommunity.com/openid/login";
const NS: &str = "http://specs.openid.net/auth/2.0";

#[derive(Default)]
pub(super) struct Account {
    pub id: Option<String>,
    pending: Option<(String, i64)>,
}
impl Account {
    pub(super) fn from_id(id: Option<String>) -> Self {
        Self { id, pending: None }
    }
}
struct NetClients {
    client: Client,
    rates: Client,
    cfg: AccelConfig,
    tunnel: Option<Arc<LocalTunnel>>,
    proxy_kind: Option<String>,
}
pub(super) struct Service {
    net: Mutex<NetClients>,
    market: Mutex<Market>,
    inventory: Semaphore,
}
fn error(s: &str) -> Error {
    (StatusCode::BAD_GATEWAY, s.into())
}
fn build_clients(cfg: AccelConfig) -> Result<NetClients> {
    let mut builder = Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(12));
    let mut rates = Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(8));
    let mut proxy_kind = None;
    let mut tunnel = None;
    if let Ok(raw) = env::var("STEAM_PROXY")
        && !raw.trim().is_empty()
    {
        let trimmed = raw.trim();
        let kind = trimmed
            .split_once("://")
            .map(|(s, _)| s.to_ascii_lowercase())
            .unwrap_or_else(|| "proxy".into());
        let proxy = reqwest::Proxy::all(trimmed)
            .map_err(|_| anyhow::anyhow!("STEAM_PROXY 地址无效"))?;
        rates = rates.proxy(proxy.clone());
        builder = builder.proxy(proxy);
        proxy_kind = Some(kind);
    } else if cfg.mode == AccelMode::Watt {
        let ips = cfg.resolved_ips()?;
        // When SNI is omitted at the rustls layer, skip ClientHello fragmentation.
        let use_fragment = cfg.fragment && !cfg.no_sni;
        let t = Arc::new(LocalTunnel::start(ips, use_fragment)?);
        let proxy = reqwest::Proxy::all(t.proxy_url())?;
        builder = builder.proxy(proxy);
        if cfg.no_sni {
            let tls = crate::steam_accel::build_no_sni_tls_config()?;
            builder = builder.use_preconfigured_tls(tls);
        }
        tunnel = Some(t);
    }
    Ok(NetClients {
        client: builder.build()?,
        rates: rates.build()?,
        cfg,
        tunnel,
        proxy_kind,
    })
}
impl Service {
    pub fn new(cfg: AccelConfig) -> Result<Self> {
        Ok(Self {
            net: Mutex::new(build_clients(cfg)?),
            market: Default::default(),
            inventory: Semaphore::new(1),
        })
    }
    pub fn apply_network(&self, cfg: AccelConfig) -> Result<()> {
        let built = build_clients(cfg)?;
        *self.net.lock().unwrap() = built;
        Ok(())
    }
    fn client(&self) -> Client {
        self.net.lock().unwrap().client.clone()
    }
    fn rates_client(&self) -> Client {
        self.net.lock().unwrap().rates.clone()
    }
    fn cfg(&self) -> AccelConfig {
        self.net.lock().unwrap().cfg.clone()
    }
    fn proxy_kind(&self) -> Option<String> {
        self.net.lock().unwrap().proxy_kind.clone()
    }
    fn tunnel(&self) -> Option<Arc<LocalTunnel>> {
        self.net.lock().unwrap().tunnel.clone()
    }
    fn active_ip(&self) -> Option<String> {
        self.net
            .lock()
            .unwrap()
            .tunnel
            .as_deref()
            .and_then(LocalTunnel::active_ip)
    }
    fn cn_header(&self) -> bool {
        self.net.lock().unwrap().cfg.cn_header
    }
    pub fn network_summary(&self, from_web: bool) -> Value {
        let net = self.net.lock().unwrap();
        let active_ip = net.tunnel.as_deref().and_then(LocalTunnel::active_ip);
        let live_pool = net.tunnel.as_deref().map(LocalTunnel::current_ips);
        net.cfg
            .public(net.proxy_kind.as_deref(), from_web, active_ip, live_pool)
    }
    async fn read(
        &self,
        request: reqwest::RequestBuilder,
        limit: usize,
    ) -> std::result::Result<Vec<u8>, Error> {
        let fail = || error("Steam 连接失败，请检查 Watt 加速节点或 STEAM_PROXY");
        let mut r = request.send().await.map_err(|_| fail())?;
        match r.status().as_u16() {
            200 => {}
            403 => return Err(error("Steam 拒绝访问，请检查库存是否公开")),
            429 => {
                return Err((
                    StatusCode::TOO_MANY_REQUESTS,
                    "Steam 限流，请稍后再试".into(),
                ));
            }
            _ => return Err(error("Steam 暂时无法提供数据")),
        }
        let mut bytes = vec![];
        while let Some(chunk) = r.chunk().await.map_err(|_| fail())? {
            if bytes.len() + chunk.len() > limit {
                return Err(error("Steam 响应过大"));
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }
    async fn json(
        &self,
        request: reqwest::RequestBuilder,
        limit: usize,
    ) -> std::result::Result<Value, Error> {
        serde_json::from_slice(&self.read(request, limit).await?)
            .map_err(|_| error("Steam 返回格式异常"))
    }
}

fn account<T>(
    app: &App,
    h: &HeaderMap,
    f: impl FnOnce(&mut Account) -> T,
) -> std::result::Result<T, Error> {
    let key = hash_token(cookie(h, app.lan));
    let mut auth = app.auth.lock().unwrap();
    let session = auth
        .sessions
        .iter_mut()
        .find(|(id, _, until, _)| *id == key && *until > now())
        .ok_or_else(busy)?;
    Ok(f(&mut session.3))
}
pub(super) async fn login(State(app): State<App>, h: HeaderMap) -> Reply {
    let origin = h
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| Url::parse(s).ok())
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
        .ok_or_else(|| error("请从面板发起登录"))?
        .origin()
        .ascii_serialization();
    let target = format!("{origin}/?steam_state={}", token());
    let mut url = Url::parse(OPENID).unwrap();
    let select = "http://specs.openid.net/auth/2.0/identifier_select";
    url.query_pairs_mut().extend_pairs([
        ("openid.ns", NS),
        ("openid.mode", "checkid_setup"),
        ("openid.return_to", &target),
        ("openid.realm", &format!("{origin}/")),
        ("openid.identity", select),
        ("openid.claimed_id", select),
    ]);
    account(&app, &h, |a| a.pending = Some((target, now() + 600)))?;
    Ok(Json(json!(url.as_str())))
}

fn identity(v: &HashMap<String, String>, target: &str) -> Option<String> {
    let get = |k: &str| v.get(k).map(String::as_str).unwrap_or("");
    if get("openid.ns") != NS
        || get("openid.mode") != "id_res"
        || get("openid.op_endpoint") != OPENID
        || get("openid.return_to") != target
        || get("openid.identity") != get("openid.claimed_id")
    {
        return None;
    }
    for key in [
        "claimed_id",
        "identity",
        "return_to",
        "op_endpoint",
        "response_nonce",
        "assoc_handle",
    ] {
        if !get("openid.signed").split(',').any(|s| s == key)
            || get(&format!("openid.{key}")).is_empty()
        {
            return None;
        }
    }
    let id = get("openid.identity").strip_prefix("https://steamcommunity.com/openid/id/")?;
    (id.len() == 17 && id.bytes().all(|b| b.is_ascii_digit())).then(|| id.to_owned())
}
pub(super) async fn verify(
    State(app): State<App>,
    h: HeaderMap,
    Json(mut v): Json<HashMap<String, String>>,
) -> Reply {
    let failed = || error("Steam 登录已取消或验证失败，请重试");
    let (target, _) = account(&app, &h, |a| a.pending.take())?
        .filter(|(_, t)| *t > now())
        .ok_or_else(failed)?;
    let id = identity(&v, &target).ok_or_else(failed)?;
    v.retain(|k, _| k.starts_with("openid."));
    v.insert("openid.mode".into(), "check_authentication".into());
    let service = &app.steam;
    let response = service
        .read(service.client().post(OPENID).form(&v), 8192)
        .await?;
    if !String::from_utf8_lossy(&response)
        .lines()
        .any(|l| l == "is_valid:true")
    {
        return Err(failed());
    }
    account(&app, &h, |a| a.id = Some(id.clone()))?;
    let key = hash_token(cookie(&h, app.lan));
    let sid = id.clone();
    let _ = app
        .execute(move |s| {
            s.db.execute(
                "UPDATE sessions SET steam_id=? WHERE id_hash=?",
                rusqlite::params![sid, key],
            )?;
            Ok(())
        })
        .await;
    Ok(Json(json!(id)))
}
pub(super) async fn unlink(State(app): State<App>, h: HeaderMap) -> Reply {
    account(&app, &h, |a| *a = Account::default())?;
    let key = hash_token(cookie(&h, app.lan));
    let _ = app
        .execute(move |s| {
            s.db.execute(
                "UPDATE sessions SET steam_id=NULL WHERE id_hash=?",
                [key],
            )?;
            Ok(())
        })
        .await;
    Ok(Json(json!(true)))
}

#[derive(Default, serde::Serialize)]
struct Holding {
    qty: u64,
    sellable: u64,
    commodity: bool,
    asset: Option<String>,
}
type Stock = BTreeMap<String, Holding>;
fn add_page(stock: &mut Stock, page: &Value) -> Option<()> {
    if page["success"] != 1 {
        return None;
    }
    if page["total_inventory_count"] == 0 {
        return Some(());
    }
    let key = |v: &Value| format!("{}:{}", v["classid"], v["instanceid"]);
    let descriptions: HashMap<_, _> = page["descriptions"]
        .as_array()?
        .iter()
        .map(|d| (key(d), d))
        .collect();
    for asset in page["assets"].as_array()? {
        let d = descriptions.get(&key(asset))?;
        let name = d["market_hash_name"]
            .as_str()
            .or_else(|| d["name"].as_str())?;
        let count = asset["amount"].as_str()?.parse::<u64>().ok()?;
        let entry = stock.entry(name.into()).or_default();
        entry.qty = entry.qty.checked_add(count)?;
        if d["marketable"] == 1 {
            entry.sellable = entry.sellable.checked_add(count)?;
            entry.commodity = d["commodity"] == 1;
            if entry.asset.is_none() {
                entry.asset = asset["assetid"]
                    .as_str()
                    .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
                    .map(str::to_owned);
            }
        }
    }
    Some(())
}
pub(super) async fn inventory(State(app): State<App>, h: HeaderMap) -> Reply {
    let id = account(&app, &h, |a| a.id.clone())?.ok_or_else(|| error("请先登录 Steam"))?;
    let s = &app.steam;
    let _permit = s.inventory.try_acquire().map_err(|_| busy())?;
    let mut stock = Stock::new();
    let mut cursor = String::new();
    for _ in 0..20 {
        let mut req = s.client().get(format!(
            "https://steamcommunity.com/inventory/{id}/730/2?l=english&count=500"
        ));
        if !cursor.is_empty() {
            req = req.query(&[("start_assetid", &cursor)]);
        }
        let page = s.json(req, 8 * 1024 * 1024).await?;
        let invalid = || error("无法读取完整库存，请确认 Steam 库存已公开并稍后重试");
        add_page(&mut stock, &page).ok_or_else(invalid)?;
        if page["more_items"] != 1 && page["more_items"] != true {
            let rows = stock
                .into_iter()
                .map(|(name, holding)| {
                    let mut row = json!(holding);
                    row["name"] = json!(name);
                    row
                })
                .collect::<Vec<_>>();
            return Ok(Json(json!({"id":id,"items":rows,"at":now()})));
        }
        cursor = page["last_assetid"]
            .as_str()
            .filter(|c| !c.is_empty() && *c != cursor)
            .ok_or_else(invalid)?
            .to_owned();
    }
    Err(error("库存超过 10000 件，未显示不完整数据"))
}

fn order(v: &Value) -> Option<Value> {
    if v["data"]["success"] != true {
        return None;
    }
    let book = &v["data"]["data"];
    let currency = match book["eCurrency"].as_u64()? {
        23 => "CNY",
        1 => "USD",
        8 => "JPY",
        3 => "EUR",
        2 => "GBP",
        _ => return None,
    };
    let amount = book["amtMaxBuyOrder"].as_u64()?;
    let bid = (amount > 0).then_some(amount);
    Some(json!({"currency":currency,"bid":bid,"at":now()}))
}
#[derive(Default, Clone)]
struct Market {
    bids: HashMap<i64, Value>,
    fx: Value,
    message: String,
}
fn micros(rate: f64) -> Option<i64> {
    (4.0..=12.0)
        .contains(&rate)
        .then(|| (rate * 1_000_000.0).round() as i64)
}
// Steam represents JPY in hundredths too, e.g. 1900 for a 19 yen order.
fn yen_micros(cny_per_usd: i64, yen_per_usd: f64) -> Option<i64> {
    let rate = cny_per_usd as f64 / yen_per_usd;
    (10_000.0..=150_000.0)
        .contains(&rate)
        .then(|| rate.round() as i64)
}

fn convert(amount: i64, currency: &str, fx: &Value, t: i64) -> Option<i64> {
    if !(1..=100_000_000_000).contains(&amount) {
        return None;
    }
    match currency {
        "CNY" => Some(amount),
        "USD" | "JPY" if (0..900).contains(&(t - fx["at"].as_i64()?)) => {
            let rate = fx[if currency == "JPY" {
                "jpyMicros"
            } else {
                "micros"
            }]
            .as_i64()?;
            Some((amount * rate + 500_000) / 1_000_000)
        }
        _ => None,
    }
}
// Invert Steam's buyer total. Each component is truncated separately, minimum one fen.
fn proceeds(total: i64) -> Option<i64> {
    let (mut lo, mut hi) = (0, total);
    while lo < hi {
        let n = (lo + hi + 1) / 2;
        if n + (n / 20).max(1) + (n / 10).max(1) <= total {
            lo = n
        } else {
            hi = n - 1
        }
    }
    (lo > 0).then_some(lo)
}
fn fresh_rate_date(raw: &str, t: i64) -> Option<chrono::NaiveDate> {
    let date = chrono::NaiveDate::parse_from_str(raw.trim(), "%Y-%m-%d").ok()?;
    let ts = date.and_hms_opt(0, 0, 0)?.and_utc().timestamp();
    // Allow up to 1 day ahead to tolerate UTC vs exchange/local date rollover.
    (-86400..=432000).contains(&(t - ts)).then_some(date)
}

fn parse_sina_line(text: &str, symbol: &str) -> Option<(f64, String)> {
    let prefix = format!("var hq_str_{symbol}=\"");
    let rest = text
        .lines()
        .find_map(|l| l.trim().strip_prefix(&prefix))?;
    let inner = rest.split('"').next()?;
    let parts: Vec<&str> = inner.split(',').collect();
    if parts.len() < 10 {
        return None;
    }
    let price = parts[8]
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && *n > 0.0)
        .or_else(|| parts[1].trim().parse::<f64>().ok())?;
    let date = parts.last()?.trim().to_owned();
    Some((price, date))
}

fn parse_sina_fx(raw: &[u8], t: i64) -> Option<Value> {
    let text = String::from_utf8_lossy(raw);
    let (usd_rate, date_raw) = parse_sina_line(&text, "fx_susdcny")?;
    let date = fresh_rate_date(&date_raw, t)?;
    let usd = micros(usd_rate)?;
    let jpy = parse_sina_line(&text, "fx_sjpycny").and_then(|(r, _)| {
        let m = r * 1_000_000.0;
        (10_000.0..=150_000.0).contains(&m).then(|| m.round() as i64)
    });
    Some(json!({
        "micros": usd,
        "jpyMicros": jpy,
        "at": t,
        "source": "新浪财经",
        "date": date.to_string()
    }))
}

impl Service {
    async fn exchange(&self) -> Option<Value> {
        let t = now();
        let request = self
            .rates_client()
            .get("https://api.coinbase.com/v2/exchange-rates?currency=USD");
        if let Ok(v) = self.json(request, 256 * 1024).await
            && v["data"]["currency"] == "USD"
            && let Some(rate) = v["data"]["rates"]["CNY"]
                .as_str()
                .and_then(|s| s.parse().ok())
                .and_then(micros)
        {
            let jpy = v["data"]["rates"]["JPY"]
                .as_str()
                .and_then(|s| s.parse().ok())
                .and_then(|n| yen_micros(rate, n));
            return Some(json!({"micros":rate,"jpyMicros":jpy,"at":t,"source":"Coinbase"}));
        }
        if let Ok(v) = self
            .json(
                self.rates_client()
                    .get("https://api.frankfurter.dev/v2/rate/USD/CNY"),
                8192,
            )
            .await
            && v["base"] == "USD"
            && v["quote"] == "CNY"
            && let Some(date) = v["date"].as_str().and_then(|s| fresh_rate_date(s, t))
            && let Some(usd) = v["rate"].as_f64().and_then(micros)
        {
            let jpy = self
                .json(
                    self.rates_client()
                        .get("https://api.frankfurter.dev/v2/rate/USD/JPY"),
                    8192,
                )
                .await
                .ok()
                .filter(|q| q["base"] == "USD" && q["quote"] == "JPY" && q["date"] == v["date"])
                .and_then(|q| yen_micros(usd, q["rate"].as_f64()?));
            return Some(
                json!({"micros":usd,"jpyMicros":jpy,"at":t,"source":"Frankfurter 参考价","date":date.to_string()}),
            );
        }
        // Mainland China direct fallback (Sina Finance).
        let sina_req = self
            .rates_client()
            .get("https://hq.sinajs.cn/list=fx_susdcny,fx_sjpycny")
            .header(header::REFERER, "https://finance.sina.com.cn");
        let raw = self.read(sina_req, 16 * 1024).await.ok()?;
        parse_sina_fx(&raw, t)
    }
    async fn request_bid(&self, name: &str) -> std::result::Result<Value, Error> {
        let build_req = || {
            let mut req = self
                .client()
                .get("https://steamcommunity.com/market/orderbook")
                .query(&[
                    ("q", "Load"),
                    ("qp", &json!([730, name]).to_string()),
                    ("currency", "23"),
                    ("country", "CN"),
                ]);
            if self.cn_header() {
                req = req.header(header::ACCEPT_LANGUAGE, "zh-CN,zh;q=0.9,en;q=0.5");
            }
            req
        };
        let tunnel = self.tunnel();
        let max_attempts = tunnel
            .as_ref()
            .map(|t| t.current_ips().len().clamp(1, 6))
            .unwrap_or(1);
        let mut last_err = None;
        for _ in 0..max_attempts {
            let tried = tunnel.as_deref().and_then(LocalTunnel::active_ip_addr);
            match self.json(build_req(), 1024 * 1024).await {
                Ok(v) => {
                    if let (Some(t), Some(ip)) = (tunnel.as_deref(), tried) {
                        t.set_active_ip(ip);
                    }
                    return order(&v).ok_or_else(|| error("无法识别 Steam 订单簿"));
                }
                Err(e @ (StatusCode::TOO_MANY_REQUESTS, _)) => return Err(e),
                Err(e) => {
                    if let (Some(t), Some(ip)) = (tunnel.as_deref(), tried) {
                        t.advance_ip(ip);
                    }
                    last_err = Some(e);
                }
            }
        }
        // If every current candidate failed and DoH refresh cooldown allows, pull fresh IPs once.
        if let Some(t) = tunnel.as_deref()
            && t.should_refresh_doh(now())
        {
            let extra = crate::steam_accel::resolve_doh_ips(&self.rates_client()).await;
            let added = t.merge_ips(extra);
            for _ in 0..added.min(3) {
                let tried = t.active_ip_addr();
                match self.json(build_req(), 1024 * 1024).await {
                    Ok(v) => {
                        if let Some(ip) = tried {
                            t.set_active_ip(ip);
                        }
                        return order(&v).ok_or_else(|| error("无法识别 Steam 订单簿"));
                    }
                    Err(e @ (StatusCode::TOO_MANY_REQUESTS, _)) => return Err(e),
                    Err(e) => {
                        if let Some(ip) = tried {
                            t.advance_ip(ip);
                        }
                        last_err = Some(e);
                    }
                }
            }
        }
        Err(last_err.unwrap_or_else(|| error("Steam 连接失败，请检查 Watt 加速节点或 STEAM_PROXY")))
    }
    // Run on the DB worker after either side of a quote changes, even with no web clients.
    pub(super) fn record(&self, s: &mut Store, only: Option<i64>) -> Result<()> {
        let t = now();
        let tx = s.db.transaction()?;
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM service_state WHERE key='low_space' AND value='yes')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            return Ok(());
        }
        let samples = crate::monitor::latest(&tx)?;
        let finished_run: Option<i64> = if only.is_none() {
            tx.query_row(
                "SELECT max(id) FROM poll_runs WHERE result='采集成功'",
                [],
                |r| r.get(0),
            )?
        } else {
            None
        };
        let market = self.market.lock().unwrap().clone();
        for (id, bid) in market.bids {
            if only.is_some_and(|x| x != id) {
                continue;
            }
            let Some(mut item)=tx.query_row("SELECT market_hash_name,category,t.mode,coalesce(t.last_run,0),coalesce(w.target,7000) FROM items i JOIN tracking t ON t.item=i.id LEFT JOIN watch w ON w.item=i.id WHERE i.id=? AND coalesce(enabled,1)=1",[id],|r|Ok(json!({"id":id,"name":r.get::<_,String>(0)?,"category":r.get::<_,String>(1)?,"choices":[],"target":r.get::<_,i64>(4)?,"mode":r.get::<_,String>(2)?,"run":r.get::<_,i64>(3)?}))).optional()? else{continue};
            let run = item["run"].as_i64().unwrap();
            if only.is_none() && finished_run != Some(run) {
                continue;
            }
            if only.is_some() {
                tx.execute(
                    "UPDATE tracking SET bid_at=? WHERE item=?",
                    rusqlite::params![t, id],
                )?;
            }
            attach_links(&mut item, &samples);
            estimate(&tx, &mut item, &bid, &market.fx, &samples, s.source.fees, t)?;
            crate::live::save(&tx, &item, run, &market.fx, t)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub(super) fn dashboard(&self, s: &Store) -> Result<Value> {
        let t = now();
        let mut value = panel::dashboard(&s.db, t)?;
        let source = crate::monitor::status(&s.db, &s.source, t)?;
        let market = self.market.lock().unwrap().clone();
        let samples = source["samples"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let cfg = crate::strategy::load(&s.db)?;
        let depths = crate::strategy::all_depths(&s.db)?;
        let mut volume =
            s.db.prepare("SELECT sold,at FROM market_volume WHERE item=? AND at>?")?;
        for item in value["items"].as_array_mut().unwrap() {
            if let Some((n, at)) = volume
                .query_row(rusqlite::params![item["id"].as_i64(), t - 86400], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
                })
                .optional()?
            {
                item["volume"] = json!(n);
                item["volumeAt"] = json!(at);
            }
            attach_links(item, samples);
            if item["enabled"] == true
                && item["mode"] != "local"
                && let Some(q) = market.bids.get(&item["id"].as_i64().unwrap())
            {
                estimate(&s.db, item, q, &market.fx, samples, s.source.fees, t)?;
            }
            crate::strategy::attach_item_metrics(&s.db, &cfg, &depths, item, t)?;
        }
        value["strategy"] = json!(cfg);
        value["source"] = source;
        let from_web = crate::steam_accel::has_web_config(&s.db)?;
        value["market"] = json!({"fx":market.fx,"message":market.message,"network":self.network_summary(from_web)});
        Ok(value)
    }
}
fn attach_links(item: &mut Value, samples: &[Value]) {
    let mut links = json!({});
    for q in samples.iter().filter(|q| q["name"] == item["name"]) {
        if let (Some(p), Some(id)) = (q["platform"].as_str(), q["platformItemId"].as_str())
            && let Some(url) = crate::live::url(p, id)
        {
            links[p] = json!(url)
        }
    }
    item["links"] = links;
}
fn estimate(
    db: &Connection,
    item: &mut Value,
    q: &Value,
    fx: &Value,
    samples: &[Value],
    fees: [Option<i64>; 3],
    t: i64,
) -> Result<()> {
    use crate::{import::Quote, steamdt::fen};
    let at = q["at"].as_i64().unwrap_or_default();
    if !(0..900).contains(&(t - at)) {
        return Ok(());
    }
    item["direct"] = q.clone();
    let bid = q["bid"]
        .as_i64()
        .and_then(|n| convert(n, q["currency"].as_str()?, fx, t));
    let net = bid.and_then(proceeds);
    item["direct"]["cny"] = json!(bid);
    item["direct"]["net"] = json!(net);
    let name = item["name"].as_str().unwrap_or_default();
    let category = item["category"].as_str().unwrap_or_default();
    let mut rows = vec![];
    for (p, fee) in ["BUFF", "UU", "C5"].into_iter().zip(fees) {
        if let Some(v) = samples
            .iter()
            .find(|s| s["name"] == name && s["platform"] == p)
            && let Some(ask) = fen(&v["ask"])
            && let Some(time) = v["at"].as_i64()
        {
            rows.push(Quote {
                name: name.into(),
                category: category.into(),
                platform: p.into(),
                at: time,
                ask: Some(ask),
                fee,
                bid: None,
                net: None,
            });
        }
    }
    if rows.is_empty() || net.is_none() {
        if item["choices"][0].is_object() {
            item["direct"] = Value::Null;
        }
        return Ok(());
    }
    rows.push(Quote {
        name: name.into(),
        category: category.into(),
        platform: "STEAM".into(),
        at,
        ask: None,
        fee: None,
        bid,
        net,
    });
    let mut offers = panel::offers(db, &rows, t, item["target"].as_i64().unwrap_or(7000))?;
    for choice in offers["choices"].as_array_mut().unwrap() {
        let mut expires = at + 899;
        if q["currency"] != "CNY" {
            expires = expires.min(fx["at"].as_i64().unwrap_or_default() + 899);
        }
        choice["expires"] = json!(expires.min(choice["expires"].as_i64().unwrap()));
    }
    for field in ["choices", "net", "reason", "ceiling", "wide", "checked"] {
        item[field] = offers[field].take()
    }
    item["source"] = json!("Steam 直查 · 估算");
    item["quotes"] = json!(rows);
    Ok(())
}
fn parse_volume(v: &Value) -> Option<i64> {
    if v["success"] != true {
        return None;
    }
    let count = v["volume"]
        .as_i64()
        .or_else(|| v["volume"].as_str()?.replace(',', "").parse().ok())?;
    (0..=1_000_000_000).contains(&count).then_some(count)
}

pub(super) async fn volumes(app: App) {
    loop {
        let pending=app.execute(|s|{
            let mut stmt=s.db.prepare("SELECT i.id,i.market_hash_name FROM items i JOIN tracking t ON t.item=i.id LEFT JOIN watch w ON w.item=i.id LEFT JOIN market_volume v ON v.item=i.id WHERE coalesce(w.enabled,1)=1 AND (v.at IS NULL OR (v.at+28800)/86400 < (?1+28800)/86400 OR (t.mode='fast' AND v.at<=?1-21600) OR (v.at<=?1-21600 AND NOT EXISTS(SELECT 1 FROM market_days d WHERE d.item=i.id AND d.day=(?1+28800)/86400 AND d.median_usd IS NOT NULL))) ORDER BY v.at,i.id")?;
            let list=stmt.query_map([now()],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(list)
        }).await;
        for (id, name) in pending.unwrap_or_default() {
            let req = app
                .steam
                .client()
                .get("https://steamcommunity.com/market/priceoverview/")
                .query(&[
                    ("appid", "730"),
                    ("currency", "1"),
                    ("market_hash_name", name.as_str()),
                ]);
            match app.steam.json(req, 65536).await {
                Ok(v) => {
                    let sold = parse_volume(&v);
                    let median = (v["success"] == true)
                        .then_some(&v["median_price"])
                        .and_then(Value::as_str)
                        .and_then(|p| p.strip_prefix('$'))
                        .and_then(|p| crate::steamdt::fen(&json!(p.replace(',', ""))));
                    if (sold.is_some() || median.is_some())
                        && app
                            .execute(move |s| crate::live::snapshot(&s.db, id, now(), sold, median))
                            .await
                            .is_err()
                    {
                        eprintln!("每日成交数据写入失败")
                    }
                }
                Err((StatusCode::TOO_MANY_REQUESTS, _)) => break,
                Err(_) => {}
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        tokio::time::sleep(Duration::from_secs(900)).await;
    }
}

pub(super) async fn watch(app: App) {
    let s = &app.steam;
    let mut cursor = 0;
    let mut ticker = tokio::time::interval(Duration::from_secs(300));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        ticker.tick().await;
        let Ok(mut items)=app.execute(|store|{
            crate::monitor::rebalance(&mut store.db,now())?;
            let mut stmt=store.db.prepare("SELECT i.id,i.market_hash_name FROM items i JOIN tracking t ON t.item=i.id LEFT JOIN watch w ON w.item=i.id WHERE coalesce(w.enabled,1)=1 AND (t.mode='fast' OR (t.bid_at+28800)/86400 < (?1+28800)/86400 OR EXISTS(SELECT 1 FROM poll_runs p WHERE p.id=t.last_run AND p.finished>t.bid_at+899 AND p.finished>?1-900)) ORDER BY i.id")?;
            let items=stmt.query_map([now()],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(items)
        }).await else{continue};

        if items.is_empty() {
            continue;
        }
        let size = items.len();
        items.rotate_left(cursor % size);
        let fx = s.exchange().await;
        {
            let mut market = s.market.lock().unwrap();
            market.bids.retain(|_, q| recent_bid(q));
            market.message.clear();
            if let Some(rate) = fx {
                market.fx = rate
            } else {
                market.message = "汇率更新失败，超过 15 分钟停止换算".into()
            }
        }
        let mut failures = 0;
        for (id, name) in items {
            cursor = (cursor + 1) % size;
            match s.request_bid(&name).await {
                Ok(q) => {
                    s.market.lock().unwrap().bids.insert(id, q);
                    let service = app.steam.clone();
                    if app
                        .execute(move |store| service.record(store, Some(id)))
                        .await
                        .is_err()
                    {
                        eprintln!("Steam 求购历史写入失败")
                    }
                    failures = 0;
                }
                Err((code, msg)) => {
                    s.market.lock().unwrap().message = msg;
                    failures += 1;
                    if code == StatusCode::TOO_MANY_REQUESTS {
                        tokio::time::sleep(Duration::from_secs(300)).await;
                        ticker.reset_immediately();
                        break;
                    }
                    if failures >= 3 {
                        break;
                    }
                }
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    }
}
fn recent_bid(q: &Value) -> bool {
    q["at"].as_i64().is_some_and(|t| now() - t < 900)
}

pub(super) async fn get_network(State(app): State<App>) -> Reply {
    let from_web = app
        .execute(|s| crate::steam_accel::has_web_config(&s.db))
        .await?;
    Ok(Json(app.steam.network_summary(from_web)))
}

pub(super) async fn save_network(State(app): State<App>, Json(v): Json<Value>) -> Reply {
    let cfg = app.execute(move |s| AccelConfig::save(&s.db, &v)).await?;
    app.steam
        .apply_network(cfg)
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let from_web = app
        .execute(|s| crate::steam_accel::has_web_config(&s.db))
        .await?;
    Ok(Json(app.steam.network_summary(from_web)))
}

pub(super) async fn test_network(State(app): State<App>) -> Reply {
    let proxy_kind = app.steam.proxy_kind();
    let cfg = app.steam.cfg();
    let nodes = if proxy_kind.is_none() && cfg.mode == AccelMode::Watt {
        let ips = if let Some(t) = app.steam.tunnel() {
            let extra = crate::steam_accel::resolve_doh_ips(&app.steam.rates_client()).await;
            t.mark_doh_refreshed(now());
            t.merge_ips(extra);
            t.current_ips()
        } else {
            cfg.resolved_ips().unwrap_or_default()
        };
        crate::steam_accel::bench_ips(&ips).await
    } else {
        vec![]
    };
    let start = std::time::Instant::now();
    let probe = app.steam.request_bid("Kilowatt Case").await;
    let latency = start.elapsed().as_millis() as i64;
    let active_ip = app.steam.active_ip();
    let cn_ref = if probe.is_ok() {
        let req = app
            .steam
            .client()
            .get("https://steamcommunity.com/market/priceoverview/")
            .query(&[
                ("appid", "730"),
                ("currency", "23"),
                ("market_hash_name", "Kilowatt Case"),
            ]);
        app.steam
            .json(req, 65536)
            .await
            .ok()
            .filter(|v| v["success"] == true)
            .map(|v| {
                json!({
                    "lowest": v["lowest_price"].clone(),
                    "median": v["median_price"].clone(),
                    "volume": v["volume"].clone(),
                })
            })
    } else {
        None
    };
    let (ok, currency, bid, err, hint) = match probe {
        Ok(v) => {
            let cur = v["currency"].as_str().unwrap_or("未知").to_owned();
            let h = if cur == "CNY" {
                "已直连获取国区人民币报价，无需汇率换算。"
            } else {
                "已连通 Steam，但 orderbook 按出口 IP 强制返回非人民币币种（系统将按实时汇率换算）。下方同时附带 priceoverview 国区人民币参考价（不含最高求购）。"
            };
            (true, Some(cur), v["bid"].clone(), None, Some(h))
        }
        Err((StatusCode::TOO_MANY_REQUESTS, msg)) => (
            false,
            None,
            Value::Null,
            Some(msg),
            Some("TLS 与节点本身已连通，只是触发了 Steam 短期频率限制，稍后重试即可。"),
        ),
        Err((_, msg)) => {
            let h = if proxy_kind.is_none() && cfg.mode == AccelMode::Watt {
                "可尝试开启「省略 TLS SNI」、更换下方 Akamai IP，或配置 STEAM_PROXY。"
            } else {
                "请检查网络连接或 STEAM_PROXY 配置。"
            };
            (false, None, Value::Null, Some(msg), Some(h))
        }
    };
    Ok(Json(json!({
        "ok": ok,
        "modeLabel": if proxy_kind.is_some() {
            format!("外部代理 ({})", proxy_kind.as_deref().unwrap_or("proxy"))
        } else {
            cfg.mode.label().to_owned()
        },
        "activeIp": active_ip,
        "latencyMs": latency,
        "currency": currency,
        "bid": bid,
        "cnRef": cn_ref,
        "nodes": nodes,
        "error": err,
        "hint": hint,
        "proxyConfigured": proxy_kind.is_some(),
        "proxyKind": proxy_kind,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn japan_proxy_yen_bid() {
        let q =
            order(&json!({"data":{"success":true,"data":{"eCurrency":8,"amtMaxBuyOrder":1900}}}))
                .unwrap();
        assert_eq!(q["currency"], "JPY");
        let fx = json!({"micros":6704973,"jpyMicros":yen_micros(6704973,161.781),"at":1000});
        assert_eq!(
            convert(q["bid"].as_i64().unwrap(), "JPY", &fx, 1001),
            Some(79)
        );
        assert_eq!(convert(1900, "JPY", &fx, 1900), None);
        assert_eq!(
            convert(1900, "JPY", &json!({"micros":6704973,"at":1000}), 1001),
            None
        );
        assert_eq!(yen_micros(6704973, 0.0), None);
    }
    #[test]
    fn forex_precision_expiry_and_fees() {
        let fx = json!({"micros":6705397,"at":1000});
        assert_eq!(convert(10, "USD", &fx, 1000), Some(67));
        assert_eq!(convert(10, "USD", &fx, 1900), None);
        assert_eq!(convert(10, "EUR", &fx, 1001), None);
        assert_eq!(convert(10, "CNY", &Value::Null, 1900), Some(10));
        assert_eq!(proceeds(2), None);
        assert_eq!(proceeds(3), Some(1));
        assert_eq!(proceeds(67), Some(59));
        assert_eq!(proceeds(115), Some(100));
        for gross in 3..10000 {
            let total = |n: i64| n + (n / 20).max(1) + (n / 10).max(1);
            let n = proceeds(gross).unwrap();
            assert!(total(n) <= gross && total(n + 1) > gross);
        }
    }
    #[test]
    fn live_comparison_uses_fees_and_excludes_unsynced_prices() -> Result<()> {
        let db = Connection::open_in_memory()?;
        let mut item = json!({"name":"case","category":"case","target":7000,"choices":[]});
        let q = json!({"at":1000,"currency":"USD","bid":10});
        let fx = json!({"micros":6705397,"at":900});
        let samples = [
            json!({"name":"case","platform":"C5","ask":"0.40","at":999}),
            json!({"name":"case","platform":"BUFF","ask":"0.42","at":999}),
            json!({"name":"case","platform":"UU","ask":"0.38","at":99}),
        ];
        estimate(
            &db,
            &mut item,
            &q,
            &fx,
            &samples,
            [Some(0), Some(0), Some(1)],
            1100,
        )?;
        assert_eq!(item["choices"].as_array().unwrap().len(), 2);
        let choice = &item["choices"][0];
        assert_eq!(choice["platform"], "C5");
        assert_eq!(choice["cost"], 41);
        assert_eq!(choice["net"], 59);
        assert_eq!(choice["ratio"], "6.95");
        assert_eq!(choice["expires"], 1799);
        assert_eq!(choice["hit"], true);
        Ok(())
    }

    #[test]
    fn order_currency_and_missing_bid() {
        let mut v = json!({"data":{"success":true,"data":{"amtMaxBuyOrder":9,"eCurrency":1}}});
        assert_eq!(order(&v).unwrap()["currency"], "USD");
        v["data"]["data"]["eCurrency"] = json!(23);
        assert_eq!(order(&v).unwrap()["bid"], 9);
        assert_eq!(order(&v).unwrap()["currency"], "CNY");
        v["data"]["data"]["amtMaxBuyOrder"] = json!(0);
        assert!(order(&v).unwrap()["bid"].is_null());
        v["data"]["data"]["eCurrency"] = json!(999);
        assert!(order(&v).is_none());
    }
    #[test]
    fn inventory_groups_across_pages_and_excludes_locked() {
        let mut stock = Stock::new();
        let mut page = json!({"success":1,"descriptions":[{"classid":"1","instanceid":"0","market_hash_name":"Case","marketable":1,"commodity":1}],"assets":[{"classid":"1","instanceid":"0","amount":"2","assetid":"123"}]});
        add_page(&mut stock, &page).unwrap();
        page["descriptions"][0]["marketable"] = json!(0);
        page["assets"][0]["assetid"] = json!("456");
        add_page(&mut stock, &page).unwrap();
        let h = &stock["Case"];
        assert_eq!((h.qty, h.sellable, h.asset.as_deref()), (4, 2, Some("123")));
        assert!(add_page(&mut stock, &json!({"success":0})).is_none());
    }
    #[test]
    fn openid_requires_matching_return_and_signed_identity() {
        let target = "https://example.org/?steam_state=123";
        let id = "https://steamcommunity.com/openid/id/76561198000000000";
        let mut v = HashMap::from(
            [
                ("openid.ns", NS),
                ("openid.mode", "id_res"),
                ("openid.op_endpoint", OPENID),
                ("openid.return_to", target),
                ("openid.identity", id),
                ("openid.claimed_id", id),
                ("openid.assoc_handle", "a"),
                ("openid.response_nonce", "b"),
                (
                    "openid.signed",
                    "claimed_id,identity,return_to,op_endpoint,response_nonce,assoc_handle",
                ),
            ]
            .map(|(k, v)| (k.to_owned(), v.to_owned())),
        );
        assert_eq!(identity(&v, target).as_deref(), Some("76561198000000000"));
        assert!(identity(&v, "wrong").is_none());
        v.insert("openid.signed".into(), "identity".into());
        assert!(identity(&v, target).is_none());
    }
    #[test]
    fn parses_sina_fx_and_allows_next_day_timezone() {
        // 2026-12-19 14:40:00 UTC (22:40 UTC+8)
        let t = chrono::NaiveDate::from_ymd_opt(2026, 12, 19)
            .unwrap()
            .and_hms_opt(14, 40, 0)
            .unwrap()
            .and_utc()
            .timestamp();
        assert!(fresh_rate_date("2026-12-20", t).is_some());
        assert!(fresh_rate_date("2026-12-19", t).is_some());
        assert!(fresh_rate_date("2026-12-22", t).is_none());
        assert!(fresh_rate_date("2026-12-01", t).is_none());

        let sample = concat!(
            "var hq_str_fx_susdcny=\"03:00:01,6.7030000000,6.7063000000,6.7030000000,90.0,6.7060,6.7095,6.7005,6.7030000000,USD/CNY,0,0,0,src,0,0,,2026-12-19\";\n",
            "var hq_str_fx_sjpycny=\"05:59:30,0.0414420164,0.0414420164,0.0414420164,2.9,0.0415,0.0417,0.0414,0.0414420164,JPY/CNY,0,0,0,src,0,0,,2026-12-19\";\n"
        );
        let fx = parse_sina_fx(sample.as_bytes(), t).unwrap();
        assert_eq!(fx["micros"], 6_703_000);
        assert_eq!(fx["jpyMicros"], 41_442);
        assert_eq!(fx["source"], "新浪财经");
        assert_eq!(fx["date"], "2026-12-19");
        assert_eq!(convert(1900, "JPY", &fx, t + 10), Some(79));
        assert!(parse_sina_fx(b"var hq_str_fx_susdcny=\"bad\";", t).is_none());
    }
}
