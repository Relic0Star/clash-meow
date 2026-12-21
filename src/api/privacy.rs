//! Explicit, session-only Windows protection. Neither downloaded profiles nor
//! a saved TUN preference can arm a machine-wide filter.
use super::*;
use crate::config::{Config, ProxyConfig};
use serde_json::{json, Value};
use std::{net::IpAddr, sync::Mutex};

#[cfg(windows)]
mod wfp;

#[derive(Default)]
pub(super) struct Guard(Mutex<Option<Active>>);
struct Active {
    #[cfg(windows)]
    _session: wfp::Session,
    node: String,
    ready: bool,
    blocked: usize,
    block_http: bool,
}

const LOCKED: &str = "请先在「安全」中关闭本次网络保护";
const INELIGIBLE: &str = "请选择启用证书验证的加密节点或 AEAD 节点，服务器必须是 IP 地址";
const NOT_READY: &str = "请以管理员身份开启本机 TUN，关闭应用分流、链式代理和加速器优先";
const FAILED: &str = "保护配置未就绪，已保持系统阻断。请在「安全」中关闭保护并检查配置";
const DNS: &str = "1.1.1.1";
const TARGET: &str = "MEOW-SECURE";
const V6: &str = "fd42:6d65:6f77:1::1/126";
const BAD_LIST: &str = "阻断名单最多 256 条，每行填写一个 IP、CIDR 或域名";
const HTTP_PORTS: &[u16] = &[80, 8000, 8080, 8888];
const PORTS: &[u16] = &[21, 23, 25, 110, 135, 139, 143, 445, 3389, 5900];

fn invalid(message: &str) -> ApiError {
    (StatusCode::BAD_REQUEST, message.to_owned())
}

impl Guard {
    pub(super) fn active(&self) -> bool {
        self.0.lock().unwrap().is_some()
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
fn endpoint(p: &ProxyConfig) -> Option<Endpoint> {
    let opt = &p.details;
    let ip: IpAddr = opt
        .get("server")?
        .as_str()?
        .trim_matches(['[', ']'])
        .parse()
        .ok()?;
    let port = opt.get("port")?;
    let port = port
        .as_u64()
        .and_then(|n| u16::try_from(n).ok())
        .or_else(|| port.as_str()?.parse().ok())?;
    if ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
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
    secure.then_some(Endpoint {
        ip,
        port,
        protocols,
    })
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
    let doh = format!("https://{DNS}/dns-query");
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
    let active = state
        .privacy
        .0
        .lock()
        .unwrap()
        .as_ref()
        .map(|v| (v.node.clone(), v.ready, v.blocked, v.block_http));
    if let Some((node, ready, blocked, block_http)) = active {
        let ready = ready && protection_ready(&state).await.unwrap_or(false);
        return Json(
            json!({"active":true,"ready":ready,"node":node,"blocked":blocked,"dns":DNS,"ports":PORTS,"httpPorts":HTTP_PORTS,"blockHttp":block_http}),
        );
    }
    let config = state.config.read().await;
    let (resolvers, unverified) = dns_audit(&config);
    let nodes: Vec<_> = config
        .proxies
        .iter()
        .flatten()
        .filter(|p| endpoint(p).is_some())
        .map(|p| json!({"name":p.name,"type":p.proxy_type}))
        .collect();
    let excluded = config.proxies.as_ref().map_or(0, Vec::len) - nodes.len();
    Json(
        json!({"active":false,"resolvers":resolvers,"unverified":unverified,"nodes":nodes,"excluded":excluded,"admin":elevated(),"dns":DNS,"ports":PORTS,"httpPorts":HTTP_PORTS}),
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
    node: String,
    #[serde(default)]
    deny: String,
    #[serde(default, rename = "blockHttp")]
    block_http: bool,
}
pub(super) async fn update(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(choice): Json<Choice>,
) -> Result<StatusCode, ApiError> {
    // Explicit same-origin UI confirmation. No activation by subscriptions,
    // autostart, tray shortcuts or a cross-origin form.
    let host = headers
        .get("host")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if !choice.confirm
        || host != format!("127.0.0.1:{}", state.manager_port)
        || headers.get("origin").and_then(|v| v.to_str().ok())
            != Some(format!("http://{host}").as_str())
    {
        return Err((StatusCode::FORBIDDEN, "请从本机「安全」页面确认操作".into()));
    }
    let _guard = state.config_change.lock().await;
    if !choice.enable {
        if state.privacy.active() {
            // Keep the filters through shutdown. An explicit release must
            // still be possible if the child has already died.
            let _ = suspend_tun(&state).await;
            state
                .meow
                .lock()
                .await
                .stop()
                .await
                .map_err(internal_error)?;
            state.privacy.0.lock().unwrap().take();
            start_and_verify(&state, false).await?;
            if state.tun.snapshot().saved {
                set_tun(&state, true).await?;
            }
        }
        return Ok(StatusCode::NO_CONTENT);
    }
    state.privacy.check_idle()?;
    if !elevated()
        || state.accelerator.snapshot().mode != accelerator::Mode::Off
        || crate::proxy_chain::Chain::load(&state.config_path)
            .map_err(internal_error)?
            .enabled
        || crate::app_routing::Routing::load(&state.config_path)
            .map_err(internal_error)?
            .has_policy()
        || !state.tun.snapshot().saved
        || state.tun.snapshot().pending.is_some()
    {
        return Err(invalid(NOT_READY));
    }
    let live = live_tun(&state).await?;
    // The controller omits inet4-address when the existing adapter uses
    // the default. Only the first two reserved Fake-IP hosts are safe.
    let address = match live.address.and_then(|v| v.as_str().map(str::to_owned)) {
        Some(ip) if ip.starts_with("198.18.0.2/") => json!("198.18.0.2/30"),
        _ => json!("198.18.0.1/30"),
    };
    let config = state.config.read().await;
    let tun = config.tun.as_ref().ok_or_else(|| invalid(NOT_READY))?;
    if !live.enable
        || !tun.auto_route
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
    let remote = endpoint(node).ok_or_else(|| invalid(INELIGIBLE))?;
    let (yaml, blocked) = document(&config, node, &choice.deny, choice.block_http, &address)?;
    let device = tun.device.clone();
    drop(config);
    #[cfg(windows)]
    let yaml = {
        let index = state
            .tun
            .adapter
            .owned_index(&device)
            .ok_or_else(|| invalid(NOT_READY))?;
        let exe = std::env::current_exe()
            .map_err(internal_error)?
            .with_file_name("meow.exe");
        // Reject unsupported subscription parameters before a global
        // filter is installed or the working TUN session is interrupted.
        let path = state.config_path.clone();
        let binary = exe.clone();
        let yaml = tokio::task::spawn_blocking(move || {
            use std::os::windows::process::CommandExt;
            let file =
                crate::app_routing::RuntimeFile::create(&path, &yaml).map_err(internal_error)?;
            let check = std::process::Command::new(binary)
                .creation_flags(0x08000000)
                .current_dir(path.parent().unwrap_or_else(|| std::path::Path::new(".")))
                .arg("-t")
                .arg("-f")
                .arg(&file.path)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .map_err(internal_error)?;
            if !check.success() {
                return Err(invalid(INELIGIBLE));
            }
            Ok(yaml)
        })
        .await
        .map_err(internal_error)??;
        let session = tokio::task::spawn_blocking(move || {
            wfp::Session::install(index, &exe, remote, DNS.parse().unwrap())
        })
        .await
        .map_err(internal_error)?
        .map_err(internal_error)?;
        *state.privacy.0.lock().unwrap() = Some(Active {
            _session: session,
            node: choice.node,
            ready: false,
            blocked,
            block_http: choice.block_http,
        });
        yaml
    };
    #[cfg(not(windows))]
    return Err(invalid(NOT_READY));
    let run = async {
        set_tun(&state, false).await?;
        {
            let cfg = state.config.read().await;
            let mut core = state.meow.lock().await;
            core.stop().await.map_err(internal_error)?;
            core.start(&cfg, &state.config_path, Some(&yaml))
                .await
                .map_err(internal_error)?;
        }
        wait_for_controller(&state).await?;
        wait_for_protection(&state).await
    }
    .await;
    if run.is_err() {
        let _ = suspend_tun(&state).await;
        let _ = state.meow.lock().await.stop().await;
        return Err((StatusCode::BAD_GATEWAY, FAILED.into()));
    }
    if let Some(active) = state.privacy.0.lock().unwrap().as_mut() {
        active.ready = true;
    }
    Ok(StatusCode::NO_CONTENT)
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

    #[test]
    fn dns_audit_includes_policy_and_fallback() {
        let mut c = fixture();
        let dns = c.dns.as_mut().unwrap();
        dns.fallback = Some(vec!["https://1.1.1.1/dns-query".into(), "system".into()]);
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
            let (yaml, _) = document(&c, &node, "", enabled, &json!("198.18.0.1/30")).unwrap();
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
        let c = fixture();
        let before = serde_yaml::to_string(&c).unwrap();
        let (yaml, count) = document(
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
            assert_eq!(d["dns"][name], json!(["https://1.1.1.1/dns-query"]));
        }
        assert_eq!(
            d["rules"].as_array().unwrap().last().unwrap(),
            "MATCH,REJECT"
        );
    }
    #[test]
    #[ignore = "Requires the packaged Meow binary. Offline validation only."]
    fn validate_private_profile_offline() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("test.yaml");
        std::fs::write(&file, sample()).unwrap();
        let exe = std::env::current_dir()
            .unwrap()
            .join("release-windows/meow.exe");
        let result = std::process::Command::new(exe)
            .current_dir(dir.path())
            .arg("-t")
            .arg("-f")
            .arg(file)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{} {}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
    }
}
