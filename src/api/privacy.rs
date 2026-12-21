//! Restore only a locally confirmed, fingerprinted node on desktop startup.
use super::*;
use crate::config::{Config, ProxyConfig};
use serde_json::{json, Value};
use std::{net::IpAddr, sync::Mutex};

mod resolve;
pub(super) mod resolver;
use resolver::Resolver;
#[cfg(windows)]
mod wfp;

#[derive(Default)]
pub(super) struct Guard {
    session: Mutex<Option<Active>>,
    restore_error: Mutex<Option<String>>,
    dns: Mutex<Resolver>,
    probe: tokio::sync::Mutex<()>,
}
struct Active {
    #[cfg(windows)]
    _session: Option<wfp::Session>,
    node: String,
    ready: bool,
    blocked: usize,
    block_http: bool,
}

const LOCKED: &str = "请先在「安全」中关闭本次网络保护";
const INELIGIBLE: &str = "该节点未通过保护配置校验，请更换加密节点";
const UNRESOLVED: &str = "加密 DNS 未能解析出可用的公网地址，未更改当前网络";
const NOT_READY: &str = "请开启 TUN 自动路由，关闭应用分流、链式代理和加速器优先";
const FAILED: &str = "保护配置未就绪，已保持系统阻断。请在「安全」中关闭保护并检查配置";
const STALE_DNS: &str = "加密 DNS 选择已更改，请刷新后重试";
const TARGET: &str = "MEOW-SECURE";
const V6: &str = "fd42:6d65:6f77:1::1/126";
const BAD_LIST: &str = "阻断名单最多 256 条，每行填写一个 IP、CIDR 或域名";
const HTTP_PORTS: &[u16] = &[80, 8000, 8080, 8888];
const PORTS: &[u16] = &[21, 23, 25, 110, 135, 139, 143, 445, 3389, 5900];

fn invalid(message: &str) -> ApiError {
    (StatusCode::BAD_REQUEST, message.to_owned())
}

impl Guard {
    pub(super) fn load(config: &std::path::Path) -> Self {
        Self {
            dns: Mutex::new(Resolver::load(config)),
            ..Self::default()
        }
    }
    pub(super) fn resolver(&self) -> Resolver {
        *self.dns.lock().unwrap()
    }
    pub(super) fn active(&self) -> bool {
        self.session.lock().unwrap().is_some()
    }
    pub(super) fn error(&self) -> Option<String> {
        self.restore_error.lock().unwrap().clone()
    }
    pub(super) async fn disconnected(&self, state: &AppState) -> bool {
        let remote = self
            .session
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|a| a._session.is_none());
        remote
            && !state
                .meow
                .lock()
                .await
                .lease()
                .is_some_and(service::Lease::service_alive)
    }
    pub(super) fn check_idle(&self) -> Result<(), ApiError> {
        if self.active() {
            return Err((StatusCode::CONFLICT, LOCKED.into()));
        }
        Ok(())
    }
}

// Refuse ambiguous transport flags and nested overrides instead of trying
// to repair TLS or interpreting a subscription name as proof of encryption.
struct Endpoint {
    ip: IpAddr,
    port: u16,
    protocols: &'static [u8],
}
enum Server<'a> {
    Ip(IpAddr),
    Domain(&'a str),
}

// Pass through the core's existing VLESS settings only. Do not accept
// arbitrary nested overrides or synthesize authentication material.
fn supported_reality(p: &ProxyConfig, value: &Value) -> bool {
    use base64::{
        engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD},
        Engine,
    };
    let Some(map) = value.as_object() else {
        return false;
    };
    if p.proxy_type != "vless"
        || !p
            .details
            .get("client-fingerprint")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
        || map
            .get("support-x25519mlkem768")
            .is_some_and(|v| !v.is_boolean() && !v.is_null())
        || map
            .get("mldsa65-verify")
            .is_some_and(|v| !v.is_string() && !v.is_null())
        || map.keys().any(|k| {
            !matches!(
                k.as_str(),
                "public-key" | "short-id" | "support-x25519mlkem768" | "mldsa65-verify"
            )
        })
    {
        return false;
    }
    let Some(key) = map.get("public-key").and_then(Value::as_str) else {
        return false;
    };
    if !(43..=44).contains(&key.len())
        || !URL_SAFE_NO_PAD
            .decode(key)
            .or_else(|_| URL_SAFE.decode(key))
            .is_ok_and(|bytes| bytes.len() == 32 && bytes.iter().any(|&b| b != 0))
    {
        return false;
    }
    let id = match map.get("short-id") {
        None | Some(Value::Null) => return true,
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) if n.is_u64() => n.to_string(),
        _ => return false,
    };
    id.len() <= 16 && id.len() % 2 == 0 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn candidate(p: &ProxyConfig) -> Option<(Server<'_>, u16, &'static [u8])> {
    let opt = &p.details;
    let raw = opt.get("server")?.as_str()?;
    let host = if let Ok(ip) = raw.parse::<IpAddr>() {
        Server::Ip(ip)
    } else if let Some(v6) = raw.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        Server::Ip(IpAddr::V6(v6.parse().ok()?))
    } else {
        Server::Domain(resolve::hostname(raw)?)
    };
    let port = opt.get("port")?;
    let port = port
        .as_u64()
        .and_then(|n| u16::try_from(n).ok())
        .or_else(|| port.as_str()?.parse().ok())?;
    if matches!(host, Server::Ip(ip) if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() || matches!(ip,IpAddr::V6(v) if v.to_ipv4_mapped().is_some()))
        || opt
            .get("reality-opts")
            .is_some_and(|r| !supported_reality(p, r))
        || matches!(port, 0 | 53)
        || p.name.trim().is_empty()
        || opt.keys().any(|k| {
            !matches!(
                k.as_str(),
                "server"
                    | "port"
                    | "password"
                    | "uuid"
                    | "cipher"
                    | "udp"
                    | "tls"
                    | "skip-cert-verify"
                    | "sni"
                    | "servername"
                    | "network"
                    | "alpn"
                    | "alterId"
                    | "alter-id"
                    | "flow"
                    | "reality-opts"
                    | "client-fingerprint"
                    | "congestion-controller"
                    | "udp-relay-mode"
                    | "up"
                    | "down"
                    | "tfo"
                    | "ip-version"
                    | "token"
            )
        })
        || ["skip-cert-verify", "insecure", "allow-insecure"]
            .iter()
            .any(|k| opt.get(*k).is_some_and(|v| v.as_bool() != Some(false)))
        || opt
            .get("network")
            .is_some_and(|v| v.as_str() != Some("tcp"))
    {
        return None;
    }
    let secure = match p.proxy_type.as_str() {
        "ss" => matches!(
            opt.get("cipher")?.as_str()?,
            "aes-128-gcm"
                | "aes-192-gcm"
                | "aes-256-gcm"
                | "chacha20-ietf-poly1305"
                | "xchacha20-ietf-poly1305"
                | "2022-blake3-aes-128-gcm"
                | "2022-blake3-aes-256-gcm"
                | "2022-blake3-chacha20-poly1305"
        ),
        "trojan" | "hysteria2" | "tuic" => opt.get("tls").is_none_or(|v| v.as_bool() == Some(true)),
        "vless" | "vmess" => opt.get("tls")?.as_bool() == Some(true),
        _ => false,
    };
    // Restrict the physical adapter exception to the actual transport.
    // UDP carried inside a TLS tunnel still leaves the device as TCP.
    let protocols: &'static [u8] = match p.proxy_type.as_str() {
        "hysteria2" | "tuic" => &[17],
        "ss" if opt.get("udp").and_then(Value::as_bool) != Some(false) => &[6, 17],
        _ => &[6],
    };
    secure.then_some((host, port, protocols))
}

pub(super) fn eligible(p: &ProxyConfig) -> bool {
    candidate(p).is_some()
}

fn endpoint(p: &ProxyConfig) -> Option<Endpoint> {
    let (Server::Ip(ip), port, protocols) = candidate(p)? else {
        return None;
    };
    Some(Endpoint {
        ip,
        port,
        protocols,
    })
}

fn pin(node: &mut ProxyConfig, address: IpAddr) -> Result<(), ApiError> {
    let Some((Server::Domain(host), _, _)) = candidate(node) else {
        return Err(invalid(INELIGIBLE));
    };
    if !resolve::public_address(address) {
        return Err(invalid(UNRESOLVED));
    }
    let original = host.to_owned();
    let key = match node.proxy_type.as_str() {
        "vless" | "vmess" => Some("servername"),
        "ss" => None,
        _ => Some("sni"),
    };
    if let Some(key) = key {
        let needs_name = match node.details.get(key) {
            None | Some(Value::Null) => true,
            Some(Value::String(s)) => s.trim().is_empty(),
            _ => return Err(invalid(INELIGIBLE)),
        };
        if needs_name {
            node.details.insert(key.into(), json!(original));
        }
    }
    node.details.insert("server".into(), json!(address));
    Ok(())
}

pub(super) async fn preview_node(
    node: ProxyConfig,
    dns: Resolver,
) -> Result<ProxyConfig, ApiError> {
    prepare_node(node, dns).await.map(|(node, _)| node)
}

async fn prepare_node(
    mut node: ProxyConfig,
    dns: Resolver,
) -> Result<(ProxyConfig, Endpoint), ApiError> {
    if let (Server::Domain(host), _, _) = candidate(&node).ok_or_else(|| invalid(INELIGIBLE))? {
        let family = node
            .details
            .get("ip-version")
            .and_then(Value::as_str)
            .unwrap_or("dual");
        let ip = resolve::selected(dns, host, family)
            .await
            .ok_or_else(|| invalid(UNRESOLVED))?;
        pin(&mut node, ip)?;
    }
    let remote = endpoint(&node).ok_or_else(|| invalid(INELIGIBLE))?;
    Ok((node, remote))
}

fn deny_rule(input: &str) -> Option<String> {
    let (host, prefix) = match input.split_once('/') {
        Some((host, bits)) => (host, Some(bits.parse::<u8>().ok()?)),
        None => (input, None),
    };
    if let Ok(ip) = host.parse::<IpAddr>() {
        let max = if ip.is_ipv4() { 32 } else { 128 };
        let bits = prefix.unwrap_or(max);
        if bits > max {
            return None;
        }
        let kind = if ip.is_ipv4() { "IP-CIDR" } else { "IP-CIDR6" };
        return Some(format!("{kind},{ip}/{bits},REJECT,no-resolve"));
    }
    if prefix.is_some()
        || host.len() > 253
        || !host.contains('.')
        || host.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        || !host.split('.').all(|part| {
            (1..=63).contains(&part.len())
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return None;
    }
    Some(format!(
        "DOMAIN-SUFFIX,{},REJECT",
        host.to_ascii_lowercase()
    ))
}

fn document(
    dns: Resolver,
    base: &Config,
    node: &ProxyConfig,
    deny: &str,
    block_http: bool,
    address: &Value,
) -> Result<(String, usize), ApiError> {
    endpoint(node).ok_or_else(|| invalid(INELIGIBLE))?;
    let mut rules = Vec::new();
    for line in deny.lines().map(str::trim).filter(|s| !s.is_empty()) {
        if rules.len() >= 256 {
            return Err(invalid(BAD_LIST));
        }
        rules.push(deny_rule(line).ok_or_else(|| invalid(BAD_LIST))?);
    }
    let count = rules.len();
    rules.extend(PORTS.iter().map(|p| format!("DST-PORT,{p},REJECT")));
    if block_http {
        rules.extend(HTTP_PORTS.iter().map(|p| format!("DST-PORT,{p},REJECT")));
    }
    // DNS on the actual TUN is intercepted before rule matching. Never
    // forward ordinary resolver traffic from a mixed/SOCKS listener.
    rules.push("DST-PORT,53,REJECT".into());
    rules.push(format!("MATCH,{TARGET}"));
    rules.push("MATCH,REJECT".into());
    let mut proxy = node.clone();
    proxy.name = TARGET.into();
    let doh = dns.url();
    let tun = base.tun.as_ref().ok_or_else(|| invalid(NOT_READY))?;
    // Build from an allowlist. No subscription DNS policies, forwarding
    // listeners, provider refreshes, direct exceptions or fallback groups.
    let config = json!({
        "strict":true,"mode":"rule","log-level":"warning","ipv6":true,
        "port":base.port,"socks-port":base.socks_port,"mixed-port":base.mixed_port.unwrap_or(0),
        "allow-lan":false,"bind-address":"127.0.0.1","authentication":base.authentication,
        "external-controller":base.external_controller,"secret":base.secret,
        "proxies":[proxy],"rules":rules,
        "dns":{"enable":true,"ipv6":true,"enhanced-mode":"fake-ip",
            "fake-ip-range":"198.18.0.1/16","fake-ip-range6":"fd42:6d65:6f77:2::1/64",
            "nameserver":[doh],"default-nameserver":[doh],"proxy-server-nameserver":[doh],
            "fallback":[],"use-hosts":false,"use-system-hosts":false},
        "tun":{"enable":true,"stack":"system","device":tun.device,"auto-route":true,
            "inet4-address":address,"inet6-address":V6,"dns-hijack":["any:53"]}
    });
    Ok((
        serde_yaml::to_string(&config).map_err(internal_error)?,
        count,
    ))
}

// Audit only locally configured upstream transports. System DNS and unknown
// schemes remain unverified. No query or resolver address goes to the UI.
fn dns_audit(config: &Config) -> (usize, usize) {
    fn record(s: &str, total: &mut usize, plain: &mut usize) {
        *total += 1;
        if !["https://", "tls://", "quic://", "h3://"]
            .iter()
            .any(|prefix| s.starts_with(prefix))
        {
            *plain += 1;
        }
    }
    fn visit(v: &Value, total: &mut usize, plain: &mut usize) {
        match v {
            Value::String(s) => record(s, total, plain),
            Value::Array(items) => {
                for item in items {
                    visit(item, total, plain)
                }
            }
            Value::Object(items) => {
                for item in items.values() {
                    visit(item, total, plain)
                }
            }
            _ => {}
        }
    }
    let mut total = 0;
    let mut plain = 0;
    if let Some(dns) = config.dns.as_ref().filter(|d| d.enabled) {
        for s in dns.nameserver.iter().chain(&dns.fallback).flatten() {
            record(s, &mut total, &mut plain);
        }
        for (k, v) in &dns.options {
            if k.contains("nameserver") {
                visit(v, &mut total, &mut plain);
            }
        }
    }
    (total, plain)
}

pub(super) async fn status(State(state): State<AppState>) -> Json<Value> {
    let saved = remembered_protection(&state.config_path);
    let dns = state.privacy.resolver();
    let active = state
        .privacy
        .session
        .lock()
        .unwrap()
        .as_ref()
        .map(|v| (v.node.clone(), v.ready, v.blocked, v.block_http));
    if let Some((node, ready, blocked, block_http)) = active {
        let ready = ready && protection_ready(&state).await.unwrap_or(false);
        return Json(
            json!({"active":true,"saved":saved,"disconnected":state.privacy.disconnected(&state).await,"ready":ready,"node":node,"blocked":blocked,"dns":dns.ip,"dnsOptions":resolver::OPTIONS,"ports":PORTS,"httpPorts":HTTP_PORTS,"blockHttp":block_http}),
        );
    }
    let config = state.config.read().await;
    let (resolvers, unverified) = dns_audit(&config);
    let nodes: Vec<_> = config
        .proxies
        .iter()
        .flatten()
        .filter(|p| eligible(p))
        .map(|p| {
            let mut item = json!({"name":p.name,"type":p.proxy_type});
            if p.details.contains_key("reality-opts") {
                item["reality"] = json!(true);
            }
            item
        })
        .collect();
    let excluded = config.proxies.as_ref().map_or(0, Vec::len) - nodes.len();
    Json(
        json!({"active":false,"saved":saved,"restoreError":state.privacy.error(),"service":service::available(),"resolvers":resolvers,"unverified":unverified,"nodes":nodes,"excluded":excluded,"admin":elevated(),"dns":dns.ip,"dnsOptions":resolver::OPTIONS,"ports":PORTS,"httpPorts":HTTP_PORTS}),
    )
}

// Meow starts the HTTP controller before the TUN listener publishes its
// running handle. An exact profile with enable=false can still be starting.
// An unexpected profile must never be mistaken for that transient state.
async fn protection_ready(state: &AppState) -> Result<bool, ApiError> {
    let c = core_json(State(state.clone()), "/configs").await?;
    let t = &c["tun"];
    let cfg = state.config.read().await;
    let device = &cfg.tun.as_ref().ok_or_else(|| invalid(FAILED))?.device;
    if t["device"].as_str() != Some(device.as_str())
        || t["auto-route"] != true
        || t["stack"] != "system"
        || !matches!(
            t["inet4-address"].as_str(),
            Some("198.18.0.1/30" | "198.18.0.2/30")
        )
        || t["inet6-address"] != V6
        || t["dns-hijack"] != json!(["any:53"])
        || !t["route-exclude-address"].is_null()
        || c["ipv6"] != true
        || c["allow-lan"] != false
        || !c["mode"]
            .as_str()
            .is_some_and(|m| m.eq_ignore_ascii_case("rule"))
    {
        return Err(invalid(FAILED));
    }
    t["enable"].as_bool().ok_or_else(|| invalid(FAILED))
}

async fn wait_for_protection(state: &AppState) -> Result<(), ApiError> {
    tokio::time::timeout(Duration::from_secs(15), async {
        while !protection_ready(state).await? {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Ok(())
    })
    .await
    .map_err(|_| invalid(FAILED))?
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Choice {
    enable: bool,
    confirm: bool,
    #[serde(default)]
    dns: Option<std::net::Ipv4Addr>,
    #[serde(default)]
    node: String,
    #[serde(default)]
    deny: String,
    #[serde(default, rename = "blockHttp")]
    block_http: bool,
}
pub(super) fn local_origin(headers: &axum::http::HeaderMap, port: u16) -> bool {
    let host = format!("127.0.0.1:{port}");
    headers.get("host").and_then(|v| v.to_str().ok()) == Some(host.as_str())
        && headers.get("origin").and_then(|v| v.to_str().ok())
            == Some(format!("http://{host}").as_str())
}

#[derive(serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    node: String,
    fingerprint: String,
    deny: String,
    block_http: bool,
    dns: std::net::Ipv4Addr,
}
fn preference(config: &std::path::Path) -> PathBuf {
    config
        .with_file_name("data")
        .join("privacy-preference.json")
}
pub(crate) fn remembered_protection(config: &std::path::Path) -> bool {
    preference(config).is_file()
}
fn fingerprint(node: &ProxyConfig) -> Result<String, ApiError> {
    use sha2::{Digest, Sha256};
    Ok(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(node).map_err(internal_error)?)
    ))
}
impl Saved {
    fn load(config: &std::path::Path) -> Option<Self> {
        let bytes = std::fs::read(preference(config)).ok()?;
        serde_json::from_slice(&bytes).ok()
    }
    fn save(&self, config: &std::path::Path) -> Result<(), ApiError> {
        ProfileStore::write_atomic(
            &preference(config),
            &serde_json::to_vec(self).map_err(internal_error)?,
        )
        .map_err(|_| internal_error("未能保存网络保护设置"))
    }
    fn clear(config: &std::path::Path) -> Result<(), ApiError> {
        match std::fs::remove_file(preference(config)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(internal_error("未能取消自动恢复")),
        }
    }
}
pub(super) async fn restore(state: &AppState) -> Result<(), ApiError> {
    let _guard = state.config_change.lock().await;
    if !remembered_protection(&state.config_path) || state.privacy.active() {
        return Ok(());
    }
    let result = async {
        let s = Saved::load(&state.config_path)
            .ok_or_else(|| invalid("保护设置无法读取，请重新确认"))?;
        apply(
            state,
            Choice {
                confirm: false,
                enable: true,
                node: s.node,
                dns: Some(s.dns),
                deny: s.deny,
                block_http: s.block_http,
            },
            Some(s.fingerprint),
        )
        .await
    }
    .await;
    *state.privacy.restore_error.lock().unwrap() = result.as_ref().err().map(|(_, e)| e.clone());
    result
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Retry {
    confirm: bool,
}
pub(super) async fn retry(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(input): Json<Retry>,
) -> Result<StatusCode, ApiError> {
    if !input.confirm || !local_origin(&headers, state.manager_port) {
        return Err((StatusCode::FORBIDDEN, "请从本机「安全」页面确认操作".into()));
    }
    restore(&state).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn update(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(choice): Json<Choice>,
) -> Result<StatusCode, ApiError> {
    if !choice.confirm || !local_origin(&headers, state.manager_port) {
        return Err((StatusCode::FORBIDDEN, "请从本机「安全」页面确认操作".into()));
    }
    let _guard = state.config_change.lock().await;
    if !choice.enable {
        Saved::clear(&state.config_path)?;
        let pending = state.privacy.restore_error.lock().unwrap().take().is_some();
        let active = state.privacy.active();
        if active {
            let _ = suspend_tun(&state).await;
            state
                .meow
                .lock()
                .await
                .stop()
                .await
                .map_err(internal_error)?;
            state.privacy.session.lock().unwrap().take();
        }
        if active || (pending && state.meow.lock().await.status() != Status::Running) {
            start_and_verify(&state, false).await?;
            if state.tun.snapshot().saved {
                set_tun(&state, true).await?;
            }
        }
    } else {
        apply(&state, choice, None).await?;
        state.privacy.restore_error.lock().unwrap().take();
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(windows)]
fn preflight(exe: &std::path::Path, path: &std::path::Path, yaml: &str) -> anyhow::Result<()> {
    use std::os::windows::process::CommandExt;
    // Use a separate temporary file. An active chain or routing config can
    // already own the manager's per-process runtime filename.
    let tmp = tempfile::tempdir_in(path.parent().unwrap_or_else(|| std::path::Path::new(".")))?;
    let file = crate::app_routing::RuntimeFile::create(&tmp.path().join("config.yaml"), yaml)?;
    let check = std::process::Command::new(exe)
        .creation_flags(0x08000000)
        .current_dir(path.parent().unwrap_or_else(|| std::path::Path::new(".")))
        .arg("-t")
        .arg("-f")
        .arg(&file.path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()?;
    anyhow::ensure!(check.success());
    Ok(())
}
#[cfg(windows)]
pub(super) fn service_policy(
    config: &Config,
    policy: service::Protection,
    index: u32,
    exe: &std::path::Path,
    path: &std::path::Path,
) -> anyhow::Result<(String, impl Drop)> {
    use anyhow::{ensure, Context};
    let dns = resolver::OPTIONS
        .iter()
        .find(|d| d.ip == policy.dns)
        .copied()
        .context("resolver")?;
    let remote = endpoint(&policy.node).context("endpoint")?;
    ensure!(resolve::public_address(remote.ip));
    let address = secure_address(config.tun.as_ref().and_then(|t| t.inet4_address.as_ref()));
    let (yaml, _) = document(
        dns,
        config,
        &policy.node,
        &policy.deny,
        policy.block_http,
        &address,
    )
    .map_err(|_| anyhow::anyhow!("policy"))?;
    preflight(exe, path, &yaml)?;
    let filters = wfp::Session::install(index, exe, remote, dns.ip.into())?;
    Ok((yaml, filters))
}
fn secure_address(value: Option<&Value>) -> Value {
    if value
        .and_then(Value::as_str)
        .is_some_and(|ip| ip.starts_with("198.18.0.2/"))
    {
        json!("198.18.0.2/30")
    } else {
        json!("198.18.0.1/30")
    }
}
async fn apply(state: &AppState, choice: Choice, expected: Option<String>) -> Result<(), ApiError> {
    state.privacy.check_idle()?;
    let dns = state.privacy.resolver();
    if choice.dns.is_some_and(|ip| ip != dns.ip) {
        return Err(invalid(STALE_DNS));
    }
    if !elevated() && !service::available() {
        return Err(invalid("请在设置中安装或修复 TUN 服务"));
    }
    if state.accelerator.snapshot().mode != accelerator::Mode::Off
        || crate::proxy_chain::Chain::load(&state.config_path)
            .map_err(internal_error)?
            .enabled
        || crate::app_routing::Routing::load(&state.config_path)
            .map_err(internal_error)?
            .has_policy()
        || state.tun.snapshot().pending.is_some()
        || choice.deny.len() > 262144
    {
        return Err(invalid(NOT_READY));
    }
    let config = state.config.read().await.clone();
    let tun = config.tun.as_ref().ok_or_else(|| invalid(NOT_READY))?;
    if !tun.auto_route
        || config.core_path.is_some()
        || !config
            .external_controller
            .as_deref()
            .and_then(|s| s.parse::<std::net::SocketAddr>().ok())
            .is_some_and(|a| a.ip().is_loopback())
    {
        return Err(invalid(NOT_READY));
    }
    let mut matches = config
        .proxies
        .iter()
        .flatten()
        .filter(|p| p.name == choice.node);
    let node = matches
        .next()
        .filter(|_| matches.next().is_none())
        .ok_or_else(|| invalid(INELIGIBLE))?;
    let hash = fingerprint(node)?;
    if expected.as_ref().is_some_and(|v| v != &hash) {
        return Err(invalid("节点配置已变化，请重新确认网络保护"));
    }
    let saved = Saved {
        node: choice.node.clone(),
        fingerprint: hash,
        deny: choice.deny.clone(),
        block_http: choice.block_http,
        dns: dns.ip,
    };
    let (node, remote) = prepare_node(node.clone(), dns).await?;
    let running = state.meow.lock().await.status() == Status::Running;
    let live = if running {
        Some(live_tun(state).await?)
    } else {
        None
    };
    let address = secure_address(live.as_ref().and_then(|t| t.address.as_ref()));
    let (yaml, blocked) = document(
        dns,
        &config,
        &node,
        &choice.deny,
        choice.block_http,
        &address,
    )?;
    let active = |session| Active {
        _session: session,
        node: choice.node,
        ready: false,
        blocked,
        block_http: choice.block_http,
    };
    if !elevated() {
        if !resolve::public_address(remote.ip) {
            return Err(invalid(INELIGIBLE));
        }
        let policy = service::Protection {
            node,
            dns: dns.ip,
            deny: choice.deny,
            block_http: choice.block_http,
        };
        if let Err(e) = service::begin(state, config, Some(policy)).await {
            if running && state.meow.lock().await.status() != Status::Running {
                start_and_verify(state, true).await?;
                if state.tun.snapshot().saved {
                    set_tun(state, true).await?;
                }
            }
            return Err(e);
        }
        *state.privacy.session.lock().unwrap() = Some(active(None));
    } else {
        let exe = std::env::current_exe()
            .map_err(internal_error)?
            .with_file_name("meow.exe");
        let path = state.config_path.clone();
        let binary = exe.clone();
        let yaml = tokio::task::spawn_blocking(move || {
            preflight(&binary, &path, &yaml).map_err(|_| invalid(INELIGIBLE))?;
            Ok::<_, ApiError>(yaml)
        })
        .await
        .map_err(internal_error)??;
        state
            .tun
            .adapter
            .ensure(tun.device.clone(), exe.with_file_name("wintun.dll"))
            .await;
        let index = state
            .tun
            .adapter
            .owned_index(&tun.device)
            .ok_or_else(|| invalid(NOT_READY))?;
        let session = tokio::task::spawn_blocking(move || {
            wfp::Session::install(index, &exe, remote, dns.ip.into())
        })
        .await
        .map_err(internal_error)?
        .map_err(internal_error)?;
        *state.privacy.session.lock().unwrap() = Some(active(Some(session)));
        let start = async {
            if live.is_some_and(|t| t.enable) {
                set_tun(state, false).await?;
            }
            let mut core = state.meow.lock().await;
            core.stop().await.map_err(internal_error)?;
            core.start(&config, &state.config_path, Some(&yaml))
                .await
                .map_err(internal_error)
        }
        .await;
        if start.is_err() {
            let _ = state.meow.lock().await.stop().await;
            return Err((StatusCode::BAD_GATEWAY, FAILED.into()));
        }
    }
    let run = async {
        wait_for_controller(state).await?;
        wait_for_protection(state).await
    }
    .await;
    if run.is_err() {
        if !state.meow.lock().await.managed() {
            let _ = suspend_tun(state).await;
            let _ = state.meow.lock().await.stop().await;
        }
        return Err((StatusCode::BAD_GATEWAY, FAILED.into()));
    }
    if let Some(active) = state.privacy.session.lock().unwrap().as_mut() {
        active.ready = true;
    }
    if expected.is_none() {
        saved.save(&state.config_path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Config {
        let mut c: Config = serde_yaml::from_str(
            r#"
mixed-port: 18889
external-controller: 127.0.0.1:18991
proxies:
 - {name: TLS, type: trojan, server: 192.0.2.10, port: 443, password: demo, sni: test.invalid}
 - {name: Plain, type: socks5, server: 192.0.2.11, port: 1080}
dns: {enable: true, nameserver: [192.0.2.1], nameserver-policy: {"example.test": 192.0.2.5}}
rules: ["MATCH,DIRECT"]
"#,
        )
        .unwrap();
        normalize_core_config(&mut c);
        c
    }

    #[tokio::test]
    async fn remembered_choice_is_local_and_changed_nodes_require_confirmation() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("config.yaml");
        let mut c = fixture();
        let node = &mut c.proxies.as_mut().unwrap()[0];
        let s = Saved {
            node: node.name.clone(),
            fingerprint: fingerprint(node).unwrap(),
            deny: "example.org".into(),
            block_http: true,
            dns: Resolver::default().ip,
        };
        assert!(!remembered_protection(&file));
        s.save(&file).unwrap();
        let bytes = std::fs::read_to_string(preference(&file)).unwrap();
        for key in ["password", "demo", "192.0.2.10", "confirm"] {
            assert!(!bytes.contains(key))
        }
        let previous = Saved::load(&file).unwrap();
        assert!(previous.block_http);
        assert_eq!(previous.deny, "example.org");
        node.details.insert("password".into(), json!("changed"));
        assert_ne!(fingerprint(node).unwrap(), previous.fingerprint);
        let state = ApiServer::new("127.0.0.1", 0, c, file.clone(), "").app_state();
        assert!(restore(&state).await.is_err());
        assert!(!state.privacy.active());
        assert!(state.privacy.error().is_some());
        assert!(remembered_protection(&file));
        Saved::clear(&file).unwrap();
        Saved::clear(&file).unwrap();
        assert!(!remembered_protection(&file));
    }
    #[test]
    fn dns_audit_includes_policy_and_fallback() {
        let mut c = fixture();
        let dns = c.dns.as_mut().unwrap();
        dns.fallback = Some(vec!["https://223.5.5.5/dns-query".into(), "system".into()]);
        assert_eq!(dns_audit(&c), (4, 3));
    }

    #[test]
    fn no_plaintext_or_ambiguous_endpoints() {
        let mut nodes = fixture().proxies.unwrap();
        assert!(endpoint(&nodes[1]).is_none());
        let p = &mut nodes[0];
        assert!(endpoint(p).is_some());
        for (key, val) in [
            ("skip-cert-verify", json!(true)),
            ("insecure", json!("true")),
            ("dialer-proxy", json!("other")),
            ("tls", json!(false)),
            ("skip_cert_verify", json!(true)),
        ] {
            p.details.insert(key.into(), val);
            assert!(endpoint(p).is_none());
            p.details.remove(key);
        }
        p.proxy_type = "vless".into();
        assert!(endpoint(p).is_none());
        p.details.insert("tls".into(), json!(true));
        assert!(endpoint(p).is_some());
        p.details.insert("server".into(), json!("example.invalid"));
        assert!(endpoint(p).is_none());
    }
    fn domain_vless() -> ProxyConfig {
        serde_json::from_value(json!({
            "name":"Domain","type":"vless","server":"node.example.com","port":443,"tls":true,
            "skip-cert-verify":false,"servername":"test.invalid","udp":true,
            "uuid":"0d93beef-fa11-4000-9abc-a0b1c2d3e4f5","client-fingerprint":"chrome",
            "flow":"xtls-rprx-vision",
            "reality-opts":{"public-key":"hSDwCYkwp1R0i33ctD73Wg2_Og0mOBr066SpjqqbTmo","short-id":"1234","support-x25519mlkem768":true}
        })).unwrap()
    }
    #[test]
    fn protected_domain_preserves_identity_and_requires_a_pinned_address() {
        let base = fixture();
        let original = domain_vless();
        let mut node = original.clone();
        assert!(candidate(&node).is_some());
        assert!(endpoint(&node).is_none());
        let local = json!("198.18.0.1/30");
        assert!(document(Resolver::default(), &base, &node, "", false, &local).is_err());
        assert!(pin(&mut node, "127.0.0.1".parse().unwrap()).is_err());
        let address = "9.9.9.9".parse().unwrap();
        pin(&mut node, address).unwrap();
        let remote = endpoint(&node).unwrap();
        assert_eq!(remote.ip, address);
        assert_eq!(remote.protocols, &[6]);
        let yaml = document(Resolver::default(), &base, &node, "", false, &local)
            .unwrap()
            .0;
        let v: Value = serde_yaml::from_str(&yaml).unwrap();
        let out = &v["proxies"][0];
        assert_eq!(out["server"], remote.ip.to_string());
        assert_eq!(out["port"], remote.port);
        assert_eq!(out["servername"], "test.invalid");
        assert_eq!(out["reality-opts"], original.details["reality-opts"]);
        assert_eq!(original.details["server"], "node.example.com");
        let mut trojan = base.proxies.unwrap().remove(0);
        trojan.details.remove("sni");
        trojan
            .details
            .insert("server".into(), json!("node.example.com"));
        pin(&mut trojan, "2606:4700:4700::1111".parse().unwrap()).unwrap();
        assert_eq!(trojan.details["sni"], "node.example.com");
    }
    #[test]
    fn reject_insecure_or_ambiguous_domain_nodes() {
        for (key, val) in [
            ("tls", json!(false)),
            ("skip-cert-verify", json!(true)),
            ("network", json!("ws")),
            ("reality-opts", json!({})),
            ("reality-opts", json!({"public-key":"bad"})),
            ("server", json!("file:///example")),
            ("server", json!("[::ffff:127.0.0.1]")),
        ] {
            let mut node = domain_vless();
            node.details.insert(key.into(), val);
            assert!(candidate(&node).is_none(), "{key}");
        }
        let mut node = domain_vless();
        node.details.get_mut("reality-opts").unwrap()["other"] = json!(true);
        assert!(candidate(&node).is_none());
        let mut node = domain_vless();
        node.proxy_type = "trojan".to_owned();
        assert!(candidate(&node).is_none());
    }
    #[test]
    #[ignore = "Optional read-only local profile. No DNS, connections or active filters."]
    fn local_protection_compatibility() {
        let Some(path) = std::env::var_os("MEOW_CHECK_PROFILE") else {
            return;
        };
        let Ok((mut config, _)) = crate::config::load_config(std::path::Path::new(&path)) else {
            panic!("Could not load local profile")
        };
        normalize_core_config(&mut config);
        let nodes = config.proxies.as_deref().unwrap_or_default();
        let mut eligible = 0;
        let mut validated = 0;
        let dir = tempfile::tempdir().unwrap();
        let exe = std::env::current_dir()
            .unwrap()
            .join("release-windows/meow.exe");
        for source in nodes {
            let Some((host, _, _)) = candidate(source) else {
                continue;
            };
            eligible += 1;
            let mut node = source.clone();
            if matches!(host, Server::Domain(_)) {
                // Placeholder for the resolved address. No DNS queries in this test.
                pin(&mut node, "9.9.9.9".parse().unwrap()).unwrap();
            }
            let yaml = document(
                Resolver::default(),
                &config,
                &node,
                "",
                false,
                &json!("198.18.0.1/30"),
            )
            .unwrap()
            .0;
            let file =
                crate::app_routing::RuntimeFile::create(&dir.path().join("config.yaml"), &yaml)
                    .unwrap();
            let result = std::process::Command::new(&exe)
                .current_dir(dir.path())
                .arg("-t")
                .arg("-f")
                .arg(&file.path)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap();
            if result.success() {
                validated += 1
            }
        }
        println!(
            "Profile candidates: {eligible}/{}, offline Meow checks: {validated}/{eligible}",
            nodes.len()
        );
        assert!(eligible > 0);
        assert_eq!(validated, eligible);
    }
    #[test]
    fn risk_rules_cannot_inject_a_direct_fallback() {
        for s in [
            "example.com,DIRECT",
            "127.0.0.1/33",
            "::1/129",
            "a..b",
            "*.test",
            "9.9.9.999",
            "1.2.3.4/24,PROXY",
        ] {
            assert!(deny_rule(s).is_none(), "{s}");
        }
        assert_eq!(
            deny_rule("Example.org").unwrap(),
            "DOMAIN-SUFFIX,example.org,REJECT"
        );
        assert_eq!(
            deny_rule("2001:db8::1").unwrap(),
            "IP-CIDR6,2001:db8::1/128,REJECT,no-resolve"
        );
    }
    #[test]
    fn transport_exceptions_and_optional_http_ports() {
        let c = fixture();
        let mut node = c.proxies.as_ref().unwrap()[0].clone();
        assert_eq!(endpoint(&node).unwrap().protocols, &[6]);
        for enabled in [false, true] {
            let (yaml, _) = document(
                Resolver::default(),
                &c,
                &node,
                "",
                enabled,
                &json!("198.18.0.1/30"),
            )
            .unwrap();
            let doc: Value = serde_yaml::from_str(&yaml).unwrap();
            let rules = doc["rules"].as_array().unwrap();
            let end = rules.iter().position(|v| v == "MATCH,MEOW-SECURE").unwrap();
            for p in HTTP_PORTS {
                assert_eq!(
                    rules[..end].contains(&json!(format!("DST-PORT,{p},REJECT"))),
                    enabled
                );
            }
            assert!(!rules.contains(&json!("DST-PORT,443,REJECT")));
        }
        node.proxy_type = "hysteria2".to_owned();
        assert_eq!(endpoint(&node).unwrap().protocols, &[17]);
        node.proxy_type = "ss".to_owned();
        node.details.insert("cipher".into(), json!("aes-256-gcm"));
        assert_eq!(endpoint(&node).unwrap().protocols, &[6, 17]);
        node.details.insert("udp".into(), json!(false));
        assert_eq!(endpoint(&node).unwrap().protocols, &[6]);
    }
    fn sample() -> String {
        sample_for(Resolver::default())
    }
    fn sample_for(resolver: Resolver) -> String {
        let c = fixture();
        let before = serde_yaml::to_string(&c).unwrap();
        let (yaml, count) = document(
            resolver,
            &c,
            &c.proxies.as_ref().unwrap()[0],
            "example.org\n192.0.2.0/24\n2001:db8::/32",
            true,
            &json!("198.18.0.1/30"),
        )
        .unwrap();
        assert_eq!(count, 3);
        assert_eq!(before, serde_yaml::to_string(&c).unwrap());
        yaml
    }
    #[tokio::test]
    async fn cold_start_waits_for_tun_and_rejects_a_changed_policy() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut config = fixture();
        config.external_controller = Some(listener.local_addr().unwrap().to_string());
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let policy: Value = serde_yaml::from_str(&sample()).unwrap();
        let router = Router::new().route(
            "/configs",
            get(move || {
                let mut body = policy.clone();
                let i = count.fetch_add(1, SeqCst);
                body["tun"]["enable"] = json!(i > 0);
                if i >= 2 {
                    body["ipv6"] = json!(false);
                }
                async move { Json(body) }
            }),
        );
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let dir = tempfile::tempdir().unwrap();
        let state =
            ApiServer::new("127.0.0.1", 0, config, dir.path().join("config.yaml"), "").app_state();
        *state.meow.lock().await = MeowCore::with_test_controller();
        wait_for_protection(&state).await.unwrap();
        assert_eq!(calls.load(SeqCst), 2);
        assert!(wait_for_protection(&state).await.is_err());
        assert_eq!(calls.load(SeqCst), 3);
        server.abort();
    }

    #[test]
    fn isolated_dual_stack_policy_replaces_subscription_dns_and_rules() {
        let yaml = sample();
        let d: Value = serde_yaml::from_str(&yaml).unwrap();
        assert_eq!(d["tun"]["inet6-address"], V6);
        assert_eq!(d["tun"]["dns-hijack"], json!(["any:53"]));
        assert_eq!(d["proxies"].as_array().unwrap().len(), 1);
        assert!(
            !yaml.contains("DIRECT")
                && !yaml.contains("nameserver-policy")
                && !yaml.contains("socks5")
        );
        assert_eq!(d["dns"]["fallback"], json!([]));
        for name in [
            "nameserver",
            "default-nameserver",
            "proxy-server-nameserver",
        ] {
            assert_eq!(d["dns"][name], json!(["https://223.5.5.5/dns-query"]));
        }
        assert_eq!(
            d["rules"].as_array().unwrap().last().unwrap(),
            "MATCH,REJECT"
        );
    }
    #[test]
    fn each_resolver_is_the_only_upstream() {
        for &item in resolver::OPTIONS {
            let d: Value = serde_yaml::from_str(&sample_for(item)).unwrap();
            for field in [
                "nameserver",
                "default-nameserver",
                "proxy-server-nameserver",
            ] {
                assert_eq!(d["dns"][field], json!([item.url()]));
            }
            assert_eq!(d["dns"]["fallback"], json!([]));
            assert_eq!(d["dns"]["use-system-hosts"], false);
        }
    }
    #[test]
    #[ignore = "Requires the packaged Meow binary. Offline validation only."]
    fn validate_private_profile_offline() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("test.yaml");
        for &item in resolver::OPTIONS {
            std::fs::write(&file, sample_for(item)).unwrap();
            let exe = std::env::current_dir()
                .unwrap()
                .join("release-windows/meow.exe");
            let result = std::process::Command::new(exe)
                .current_dir(dir.path())
                .arg("-t")
                .arg("-f")
                .arg(&file)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{item:?} {:?} {} {}",
                result.status,
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
        }
    }
}
