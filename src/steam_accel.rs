use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    env,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{
        Arc, Mutex as StdMutex,
        atomic::{AtomicI64, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinHandle,
};

const STATE_KEY: &str = "steam_network";
const TARGET_HOST: &str = "steamcommunity.com";
const TARGET_PORT: u16 = 443;

/// Default Akamai edge IP pool for steamcommunity.com (Watt Toolkit style).
/// Users can override or extend this list in the UI or via STEAM_IPS.
pub const DEFAULT_IPS: [&str; 6] = [
    "23.15.140.216",
    "23.63.77.13",
    "23.35.100.199",
    "23.215.10.22",
    "23.205.249.152",
    "23.199.132.14",
];

const DOH_URL: &str = "https://doh.pub/dns-query?name=steamcommunity.com&type=A";
const DOH_REFRESH_COOLDOWN_SECS: i64 = 600;
const MAX_POOL_IPS: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AccelMode {
    #[default]
    Watt,
    Direct,
}

impl AccelMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Watt => "watt",
            Self::Direct => "direct",
        }
    }
    pub fn label(&self) -> &'static str {
        match self {
            Self::Watt => "Watt 模式（无 SNI 直连隧道 + DoH 故障转移）",
            Self::Direct => "普通直连",
        }
    }
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "direct" | "off" | "none" => Self::Direct,
            _ => Self::Watt,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccelConfig {
    #[serde(default)]
    pub mode: AccelMode,
    #[serde(default)]
    pub custom_ips: String,
    #[serde(default = "default_true")]
    pub no_sni: bool,
    #[serde(default = "default_true")]
    pub fragment: bool,
    #[serde(default = "default_true")]
    pub cn_header: bool,
}

fn default_true() -> bool {
    true
}

impl Default for AccelConfig {
    fn default() -> Self {
        Self {
            mode: AccelMode::Watt,
            custom_ips: String::new(),
            no_sni: true,
            fragment: true,
            cn_header: true,
        }
    }
}

impl AccelConfig {
    pub fn from_env() -> Self {
        let mode = env::var("STEAM_ACCEL")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(|s| AccelMode::parse(&s))
            .unwrap_or(AccelMode::Watt);
        let custom_ips = env::var("STEAM_IPS").unwrap_or_default().trim().to_owned();
        let no_sni = env::var("STEAM_NO_SNI").as_deref() != Ok("0");
        let fragment = env::var("STEAM_FRAGMENT").as_deref() != Ok("0");
        let cn_header = env::var("STEAM_CN_HEADER").as_deref() != Ok("0");
        Self {
            mode,
            custom_ips,
            no_sni,
            fragment,
            cn_header,
        }
    }

    pub fn load(db: &Connection) -> Result<Self> {
        let raw: Option<String> = db
            .query_row("SELECT value FROM service_state WHERE key=?", [STATE_KEY], |r| {
                r.get(0)
            })
            .optional()?;
        match raw {
            Some(s) => {
                // Gracefully fall back if a legacy DNS config JSON is stored.
                Ok(serde_json::from_str::<Self>(&s).unwrap_or_else(|_| Self::from_env()))
            }
            None => Ok(Self::from_env()),
        }
    }

    pub fn resolved_ips(&self) -> Result<Vec<IpAddr>> {
        let parsed = parse_ip_list(&self.custom_ips)?;
        if !parsed.is_empty() {
            return Ok(parsed);
        }
        Ok(DEFAULT_IPS
            .iter()
            .filter_map(|s| s.parse::<IpAddr>().ok())
            .collect())
    }

    pub fn save(db: &Connection, v: &Value) -> Result<Self> {
        if v["reset"] == true {
            db.execute("DELETE FROM service_state WHERE key=?", [STATE_KEY])?;
            return Ok(Self::from_env());
        }
        ensure!(v.is_object(), "加速配置格式无效");
        let mode_str = v["mode"].as_str().unwrap_or("watt");
        ensure!(matches!(mode_str, "watt" | "direct"), "不支持的加速模式");
        let cfg = Self {
            mode: AccelMode::parse(mode_str),
            custom_ips: v["customIps"].as_str().unwrap_or("").trim().to_owned(),
            no_sni: v["noSni"].as_bool().unwrap_or(true),
            fragment: v["fragment"].as_bool().unwrap_or(true),
            cn_header: v["cnHeader"].as_bool().unwrap_or(true),
        };
        let _ = cfg.resolved_ips()?;
        db.execute(
            "INSERT OR REPLACE INTO service_state VALUES (?,?)",
            [STATE_KEY, &serde_json::to_string(&cfg)?],
        )?;
        Ok(cfg)
    }

    pub fn public(
        &self,
        proxy_kind: Option<&str>,
        from_web: bool,
        active_ip: Option<String>,
        live_pool: Option<Vec<IpAddr>>,
    ) -> Value {
        let custom_count = parse_ip_list(&self.custom_ips).map_or(0, |v| v.len());
        let ips = live_pool
            .unwrap_or_else(|| self.resolved_ips().unwrap_or_default())
            .into_iter()
            .map(|ip| ip.to_string())
            .collect::<Vec<_>>();
        json!({
            "mode": self.mode.as_str(),
            "modeLabel": self.mode.label(),
            "customIps": self.custom_ips,
            "customCount": custom_count,
            "ipPool": ips,
            "activeIp": active_ip,
            "noSni": self.no_sni,
            "fragment": self.fragment,
            "cnHeader": self.cn_header,
            "proxyConfigured": proxy_kind.is_some(),
            "proxyKind": proxy_kind,
            "fromWeb": from_web,
        })
    }
}

pub fn parse_ip_list(raw: &str) -> Result<Vec<IpAddr>> {
    let mut out = Vec::new();
    for entry in raw
        .split([',', ';', '\n', '\r', ' ', '\t'])
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('#'))
    {
        // Strip optional "steamcommunity.com=" prefix for convenience.
        let token = entry
            .split_once('=')
            .map(|(_, rhs)| rhs.trim())
            .unwrap_or(entry);
        let ip: IpAddr = token
            .parse()
            .with_context(|| format!("IP 地址无效：{token}"))?;
        ensure!(
            !ip.is_unspecified() && !ip.is_multicast(),
            "不支持的 IP 地址：{ip}"
        );
        ensure!(out.len() < 16, "最多配置 16 个节点 IP");
        if !out.contains(&ip) {
            out.push(ip);
        }
    }
    Ok(out)
}

pub fn has_web_config(db: &Connection) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM service_state WHERE key=?)",
        [STATE_KEY],
        |r| r.get(0),
    )?)
}

/// Split an initial TLS ClientHello record into two RFC-compliant TLS Handshake records,
/// slicing directly inside the SNI domain bytes to prevent plain-text SNI RST interception.
/// End-to-end TLS certificate verification remains completely intact.
fn fragment_client_hello(buf: &[u8], domain: &str) -> Vec<Vec<u8>> {
    if buf.len() < 6 || buf[0] != 0x16 || buf[1] != 0x03 {
        return vec![buf.to_vec()];
    }
    let rec_len = u16::from_be_bytes([buf[3], buf[4]]) as usize;
    if rec_len < 4 || buf.len() < 5 + rec_len {
        return vec![buf.to_vec()];
    }
    let payload = &buf[5..5 + rec_len];
    let tail = &buf[5 + rec_len..];
    let needle = domain.as_bytes();
    let split = payload
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|pos| pos + needle.len().min(5))
        .unwrap_or(payload.len() / 2);
    if split == 0 || split >= payload.len() {
        return vec![buf.to_vec()];
    }
    let wrap = |part: &[u8]| -> Vec<u8> {
        let len = (part.len() as u16).to_be_bytes();
        let mut r = Vec::with_capacity(5 + part.len());
        r.extend_from_slice(&[0x16, buf[1], buf[2], len[0], len[1]]);
        r.extend_from_slice(part);
        r
    };
    let mut parts = vec![wrap(&payload[..split]), wrap(&payload[split..])];
    if !tail.is_empty() {
        parts.push(tail.to_vec());
    }
    parts
}

/// Build a strict rustls ClientConfig that omits the TLS SNI extension while keeping
/// full WebPKI CA chain verification and strict SAN matching against steamcommunity.com.
pub fn build_no_sni_tls_config() -> Result<rustls::ClientConfig> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let mut tls = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_root_certificates(roots)
    .with_no_client_auth();
    tls.enable_sni = false;
    tls.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(tls)
}

fn is_usable_public_ipv4(ip: Ipv4Addr) -> bool {
    !ip.is_private()
        && !ip.is_loopback()
        && !ip.is_link_local()
        && !ip.is_unspecified()
        && !ip.is_multicast()
        && !ip.is_broadcast()
}

pub fn parse_doh_answers(v: &Value) -> Vec<IpAddr> {
    let mut out = Vec::new();
    let Some(answers) = v["Answer"].as_array() else {
        return out;
    };
    for ans in answers {
        if ans["type"].as_u64() != Some(1) {
            continue;
        }
        let Some(raw) = ans["data"].as_str() else {
            continue;
        };
        let Ok(ip) = raw.trim().parse::<Ipv4Addr>() else {
            continue;
        };
        if !is_usable_public_ipv4(ip) {
            continue;
        }
        let addr = IpAddr::V4(ip);
        if !out.contains(&addr) {
            out.push(addr);
        }
    }
    out
}

/// Resolve fresh Akamai edge IPs for steamcommunity.com via Tencent DoH (doh.pub).
pub async fn resolve_doh_ips(client: &reqwest::Client) -> Vec<IpAddr> {
    let req = client
        .get(DOH_URL)
        .header(reqwest::header::ACCEPT, "application/dns-json")
        .timeout(Duration::from_secs(4));
    let Ok(resp) = req.send().await else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(v) = resp.json::<Value>().await else {
        return Vec::new();
    };
    parse_doh_answers(&v)
}

struct TunnelState {
    ips: StdMutex<Vec<IpAddr>>,
    cursor: AtomicUsize,
    last_doh: AtomicI64,
    fragment: bool,
}

/// In-process loopback HTTP CONNECT proxy for steamcommunity.com:443 only.
/// Supports TLS-failure failover, runtime DoH IP merging, and optional ClientHello fragmentation.
pub struct LocalTunnel {
    addr: SocketAddr,
    state: Arc<TunnelState>,
    task: JoinHandle<()>,
}

impl LocalTunnel {
    pub fn start(ips: Vec<IpAddr>, fragment: bool) -> Result<Self> {
        ensure!(!ips.is_empty(), "节点 IP 列表为空");
        let std_listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        std_listener.set_nonblocking(true)?;
        let addr = std_listener.local_addr()?;
        let listener = TcpListener::from_std(std_listener)?;
        let state = Arc::new(TunnelState {
            ips: StdMutex::new(ips),
            cursor: AtomicUsize::new(0),
            last_doh: AtomicI64::new(0),
            fragment,
        });
        let st = state.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((client, _)) = listener.accept().await else {
                    break;
                };
                let state = st.clone();
                tokio::spawn(async move {
                    let _ = handle_connect(client, state).await;
                });
            }
        });
        Ok(Self { addr, state, task })
    }

    pub fn proxy_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn current_ips(&self) -> Vec<IpAddr> {
        self.state.ips.lock().unwrap().clone()
    }

    pub fn active_ip(&self) -> Option<String> {
        let ips = self.state.ips.lock().unwrap();
        if ips.is_empty() {
            return None;
        }
        let idx = self.state.cursor.load(Ordering::Relaxed) % ips.len();
        Some(ips[idx].to_string())
    }

    pub fn active_ip_addr(&self) -> Option<IpAddr> {
        let ips = self.state.ips.lock().unwrap();
        if ips.is_empty() {
            return None;
        }
        let idx = self.state.cursor.load(Ordering::Relaxed) % ips.len();
        Some(ips[idx])
    }

    /// Move cursor past `failed` if it is still the active IP.
    pub fn advance_ip(&self, failed: IpAddr) {
        let ips = self.state.ips.lock().unwrap();
        if ips.len() <= 1 {
            return;
        }
        let cur = self.state.cursor.load(Ordering::Relaxed) % ips.len();
        if ips[cur] == failed {
            self.state
                .cursor
                .store((cur + 1) % ips.len(), Ordering::Relaxed);
        }
    }

    pub fn set_active_ip(&self, ip: IpAddr) {
        let ips = self.state.ips.lock().unwrap();
        if let Some(idx) = ips.iter().position(|x| *x == ip) {
            self.state.cursor.store(idx, Ordering::Relaxed);
        }
    }

    /// Prepend newly discovered DoH IPs (deduplicated, capped at MAX_POOL_IPS).
    /// Returns the number of new IPs added.
    pub fn merge_ips(&self, extra: Vec<IpAddr>) -> usize {
        if extra.is_empty() {
            return 0;
        }
        let mut ips = self.state.ips.lock().unwrap();
        let mut added = 0;
        let mut merged = Vec::with_capacity((ips.len() + extra.len()).min(MAX_POOL_IPS));
        for ip in extra {
            if !ips.contains(&ip) && !merged.contains(&ip) && merged.len() < MAX_POOL_IPS {
                merged.push(ip);
                added += 1;
            }
        }
        if added == 0 {
            return 0;
        }
        for ip in ips.iter().copied() {
            if merged.len() >= MAX_POOL_IPS {
                break;
            }
            if !merged.contains(&ip) {
                merged.push(ip);
            }
        }
        *ips = merged;
        self.state.cursor.store(0, Ordering::Relaxed);
        added
    }

    pub fn should_refresh_doh(&self, now_ts: i64) -> bool {
        let prev = self.state.last_doh.load(Ordering::Relaxed);
        if now_ts - prev < DOH_REFRESH_COOLDOWN_SECS {
            return false;
        }
        self.state
            .last_doh
            .compare_exchange(prev, now_ts, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
    }

    pub fn mark_doh_refreshed(&self, now_ts: i64) {
        self.state.last_doh.store(now_ts, Ordering::Relaxed);
    }
}

impl Drop for LocalTunnel {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn read_connect_target(stream: &mut TcpStream) -> Result<String> {
    let mut buf = Vec::with_capacity(512);
    let mut byte = [0u8; 1024];
    loop {
        let n = stream.read(&mut byte).await?;
        ensure!(n > 0, "连接提前关闭");
        buf.extend_from_slice(&byte[..n]);
        ensure!(buf.len() <= 4096, "请求头过大");
        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    let text = String::from_utf8_lossy(&buf);
    let first = text.lines().next().context("缺少请求行")?;
    let mut parts = first.split_whitespace();
    ensure!(parts.next() == Some("CONNECT"), "仅支持 CONNECT");
    let target = parts.next().context("缺少目标地址")?.to_ascii_lowercase();
    Ok(target)
}

async fn connect_upstream(state: &TunnelState) -> Result<(TcpStream, IpAddr)> {
    let snapshot = state.ips.lock().unwrap().clone();
    let len = snapshot.len();
    ensure!(len > 0, "节点 IP 列表为空");
    let start = state.cursor.load(Ordering::Relaxed) % len;
    let mut last_err = None;
    for offset in 0..len {
        let idx = (start + offset) % len;
        let ip = snapshot[idx];
        let dest = SocketAddr::new(ip, TARGET_PORT);
        match tokio::time::timeout(Duration::from_secs(4), TcpStream::connect(dest)).await {
            Ok(Ok(sock)) => {
                let _ = sock.set_nodelay(true);
                state.cursor.store(idx, Ordering::Relaxed);
                return Ok((sock, ip));
            }
            Ok(Err(e)) => last_err = Some(format!("{ip}: {e}")),
            Err(_) => last_err = Some(format!("{ip}: 连接超时")),
        }
    }
    Err(anyhow::anyhow!(
        "所有 Akamai 节点均无法连接（{}）",
        last_err.unwrap_or_default()
    ))
}

async fn handle_connect(mut client: TcpStream, state: Arc<TunnelState>) -> Result<()> {
    let _ = client.set_nodelay(true);
    let target = read_connect_target(&mut client).await?;
    // Strict allowlist: never act as an open proxy even on loopback.
    if target != format!("{TARGET_HOST}:{TARGET_PORT}") {
        let _ = client
            .write_all(b"HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n")
            .await;
        return Ok(());
    }
    let (mut upstream, ip) = match connect_upstream(&state).await {
        Ok(s) => s,
        Err(_) => {
            let _ = client
                .write_all(b"HTTP/1.1 502 Bad Gateway\r\nConnection: close\r\n\r\n")
                .await;
            return Ok(());
        }
    };
    client
        .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
        .await?;

    if state.fragment {
        // Read the first ClientHello packet and split it across two TLS records.
        let mut first = [0u8; 4096];
        if let Ok(Ok(n)) =
            tokio::time::timeout(Duration::from_secs(3), client.read(&mut first)).await
            && n > 0
        {
            let chunks = fragment_client_hello(&first[..n], TARGET_HOST);
            for (i, part) in chunks.iter().enumerate() {
                if upstream.write_all(part).await.is_err() {
                    advance_state_ip(&state, ip);
                    return Ok(());
                }
                let _ = upstream.flush().await;
                if i + 1 < chunks.len() {
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
            }
        }
    }
    match tokio::io::copy_bidirectional(&mut client, &mut upstream).await {
        Ok((_, from_upstream)) if from_upstream < 128 => {
            // Upstream closed or reset before returning a real TLS handshake/response.
            advance_state_ip(&state, ip);
        }
        Err(_) => {
            advance_state_ip(&state, ip);
        }
        _ => {}
    }
    Ok(())
}

fn advance_state_ip(state: &TunnelState, failed: IpAddr) {
    let ips = state.ips.lock().unwrap();
    if ips.len() <= 1 {
        return;
    }
    let cur = state.cursor.load(Ordering::Relaxed) % ips.len();
    if ips[cur] == failed {
        state.cursor.store((cur + 1) % ips.len(), Ordering::Relaxed);
    }
}

/// Probe TCP connect latency for each node IP in parallel.
pub async fn bench_ips(ips: &[IpAddr]) -> Vec<Value> {
    let mut handles = Vec::with_capacity(ips.len());
    for &ip in ips {
        handles.push(tokio::spawn(async move {
            let start = Instant::now();
            let dest = SocketAddr::new(ip, TARGET_PORT);
            match tokio::time::timeout(Duration::from_secs(3), TcpStream::connect(dest)).await {
                Ok(Ok(_)) => json!({
                    "ip": ip.to_string(),
                    "ok": true,
                    "ms": start.elapsed().as_millis() as i64,
                }),
                Ok(Err(e)) => json!({
                    "ip": ip.to_string(),
                    "ok": false,
                    "ms": start.elapsed().as_millis() as i64,
                    "error": e.to_string(),
                }),
                Err(_) => json!({
                    "ip": ip.to_string(),
                    "ok": false,
                    "ms": 3000,
                    "error": "超时",
                }),
            }
        }));
    }
    let mut results = Vec::with_capacity(handles.len());
    for h in handles {
        if let Ok(v) = h.await {
            results.push(v);
        }
    }
    results.sort_by_key(|v| (v["ok"] != true, v["ms"].as_i64().unwrap_or(i64::MAX)));
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fragments_tls_client_hello_inside_sni() {
        let mut payload = vec![0x01, 0x00, 0x00, 0x40];
        payload.extend_from_slice(&[0xaa; 16]);
        payload.extend_from_slice(b"steamcommunity.com");
        payload.extend_from_slice(&[0xbb; 16]);
        let len = (payload.len() as u16).to_be_bytes();
        let mut record = vec![0x16, 0x03, 0x01, len[0], len[1]];
        record.extend_from_slice(&payload);

        let parts = fragment_client_hello(&record, TARGET_HOST);
        assert_eq!(parts.len(), 2);
        // Reassembling record payloads must match the original ClientHello byte-for-byte.
        let mut reassembled = Vec::new();
        for p in &parts {
            assert_eq!(&p[..3], &[0x16, 0x03, 0x01]);
            let l = u16::from_be_bytes([p[3], p[4]]) as usize;
            assert_eq!(p.len(), 5 + l);
            reassembled.extend_from_slice(&p[5..]);
        }
        assert_eq!(reassembled, payload);
        // Neither fragment alone should contain the full domain string.
        assert!(
            !parts[0][5..]
                .windows(TARGET_HOST.len())
                .any(|w| w == TARGET_HOST.as_bytes())
        );
        assert!(
            !parts[1][5..]
                .windows(TARGET_HOST.len())
                .any(|w| w == TARGET_HOST.as_bytes())
        );
    }

    #[test]
    fn parses_ip_list_and_legacy_prefix() {
        let ips = parse_ip_list("23.63.77.13\nsteamcommunity.com=23.35.100.199, 23.215.10.22").unwrap();
        assert_eq!(ips.len(), 3);
        assert!(parse_ip_list("bad-ip").is_err());
        assert!(parse_ip_list("0.0.0.0").is_err());
    }

    #[test]
    fn persists_and_resets_accel_config() -> Result<()> {
        let db = Connection::open_in_memory()?;
        crate::db::init(&db)?;
        let saved = AccelConfig::save(
            &db,
            &json!({
                "mode": "watt",
                "customIps": "23.63.77.13",
                "noSni": true,
                "fragment": true,
                "cnHeader": true
            }),
        )?;
        assert_eq!(saved.mode, AccelMode::Watt);
        assert!(saved.no_sni);
        assert!(has_web_config(&db)?);
        let reloaded = AccelConfig::load(&db)?;
        assert_eq!(reloaded.custom_ips, "23.63.77.13");
        assert!(reloaded.no_sni);
        let reset = AccelConfig::save(&db, &json!({"reset": true}))?;
        assert!(!has_web_config(&db)?);
        assert_eq!(reset.mode, AccelMode::Watt);
        Ok(())
    }

    #[test]
    fn parses_doh_and_builds_no_sni_tls_config() -> Result<()> {
        let sample = json!({
            "Status": 0,
            "Answer": [
                {"name": "steamcommunity.com.", "type": 5, "data": "e1.akamai.net."},
                {"name": "e1.akamai.net.", "type": 1, "data": "23.15.140.216"},
                {"name": "e1.akamai.net.", "type": 1, "data": "127.0.0.1"},
                {"name": "e1.akamai.net.", "type": 1, "data": "23.15.140.216"}
            ]
        });
        let ips = parse_doh_answers(&sample);
        assert_eq!(ips, vec!["23.15.140.216".parse::<IpAddr>()?]);
        let tls = build_no_sni_tls_config()?;
        assert!(!tls.enable_sni);
        Ok(())
    }

    #[tokio::test]
    async fn tunnel_rotates_and_merges_doh_ips() -> Result<()> {
        let a: IpAddr = "23.63.77.13".parse()?;
        let b: IpAddr = "23.35.100.199".parse()?;
        let c: IpAddr = "23.15.140.216".parse()?;
        let t = LocalTunnel::start(vec![a, b], false)?;
        assert_eq!(t.active_ip_addr(), Some(a));
        t.advance_ip(a);
        assert_eq!(t.active_ip_addr(), Some(b));
        assert_eq!(t.merge_ips(vec![c, a]), 1);
        assert_eq!(t.active_ip_addr(), Some(c));
        assert_eq!(t.current_ips(), vec![c, a, b]);
        t.set_active_ip(b);
        assert_eq!(t.active_ip_addr(), Some(b));
        Ok(())
    }
}
