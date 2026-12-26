//! Local decoding only. Never dereference a link, pass it to a plugin, or
//! include the source (which usually contains credentials) in an error.
use super::{ApiError, StatusCode, PROFILE_BODY_LIMIT};
use crate::config::ProxyConfig;
use base64::{engine::general_purpose::*, Engine};
use percent_encoding::percent_decode_str;
use serde_json::{json, Value};
use std::collections::BTreeMap;

mod compat_links;
mod json_nodes;
#[path = "../../meow-rs-core/meow-proxy-0.32.0/src/vless/encryption_format.rs"]
mod vless_format;

const INVALID: &str = "未找到可用节点，请检查订阅格式、协议和证书选项";
const LIMIT: usize = 32_768;

fn invalid() -> ApiError {
    (StatusCode::BAD_REQUEST, INVALID.into())
}

fn decode64(input: &str) -> Option<Vec<u8>> {
    let engine = match (input.contains(['-', '_']), input.ends_with('=')) {
        (true, true) => URL_SAFE,
        (true, false) => URL_SAFE_NO_PAD,
        (false, true) => STANDARD,
        (false, false) => STANDARD_NO_PAD,
    };
    engine.decode(input).ok()
}

fn base64_text(input: &str) -> Option<String> {
    String::from_utf8(decode64(input)?).ok()
}

fn payload(mut text: String) -> Result<String, ApiError> {
    if text.len() > PROFILE_BODY_LIMIT {
        return Err((
            StatusCode::PAYLOAD_TOO_LARGE,
            "订阅内容超过 32 MiB，已停止下载".into(),
        ));
    }
    if text.starts_with('\u{feff}') {
        text.remove(0);
    }
    if !text.contains(':')
        || (text.trim_start().starts_with('#') && lines(&text).all(|s| !s.contains(':')))
    {
        if text.contains('#') {
            text = lines(&text).collect();
        }
        text.retain(|c| !c.is_ascii_whitespace());
        text = base64_text(&text).ok_or_else(invalid)?;
        if text.starts_with('\u{feff}') {
            text.remove(0);
        }
    }
    Ok(text)
}

fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('#'))
}

fn uri(line: &str) -> bool {
    line.split_once("://").is_some_and(|(name, _)| {
        !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))
    })
}

#[derive(Debug)]
pub(super) struct Normalized {
    pub text: String,
    pub skipped: usize,
    pub proxies: Option<Vec<ProxyConfig>>,
}

// Do not extract incidental URIs from a broken YAML document or login page.
pub(super) fn normalize(text: String) -> Result<Normalized, ApiError> {
    let text = payload(text)?;
    let first = lines(&text).next().unwrap_or_default();
    if first.starts_with('{') && (text.contains("\"outbounds\"") || text.contains("\"servers\"")) {
        if let Some(imported) = json_nodes::normalize(&text) {
            return imported;
        }
    }
    if first.starts_with("- ") || first.starts_with('[') {
        let proxies = match serde_yaml::from_str::<Vec<ProxyConfig>>(&text) {
            Ok(nodes) => nodes,
            Err(_) => {
                let list: Vec<String> = serde_yaml::from_str(&text).map_err(|_| invalid())?;
                return parse_lines(list.iter().map(|s| s.trim()));
            }
        };
        if proxies.is_empty() || proxies.len() > LIMIT {
            return Err(invalid());
        }
        return encode(proxies, 0);
    }
    if !uri(first) {
        return Ok(Normalized {
            text,
            skipped: 0,
            proxies: None,
        });
    }
    parse_lines(lines(&text))
}

fn parse_lines<'a>(entries: impl Iterator<Item = &'a str>) -> Result<Normalized, ApiError> {
    let mut proxies = Vec::new();
    let mut skipped = 0;
    for line in entries {
        if !uri(line) || proxies.len() + skipped >= LIMIT {
            return Err(invalid());
        }
        if let Some(node) = (line.len() <= 65536).then(|| parse(line)).flatten() {
            proxies.push(node);
        } else {
            skipped += 1;
        }
    }
    if proxies.is_empty() {
        return Err(invalid());
    }
    encode(proxies, skipped)
}

fn encode(proxies: Vec<ProxyConfig>, skipped: usize) -> Result<Normalized, ApiError> {
    #[derive(serde::Serialize)]
    struct List<'a> {
        proxies: &'a [ProxyConfig],
    }
    let yaml = serde_yaml::to_string(&List { proxies: &proxies }).map_err(|_| invalid())?;
    if yaml.len() > PROFILE_BODY_LIMIT {
        return Err(invalid());
    }
    Ok(Normalized {
        text: yaml,
        skipped,
        proxies: Some(proxies),
    })
}

fn decoded(s: &str) -> Option<String> {
    for (i, _) in s.match_indices('%') {
        if !s
            .as_bytes()
            .get(i + 1..i + 3)
            .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
        {
            return None;
        }
    }
    let s = percent_decode_str(s).decode_utf8().ok()?;
    (!s.chars().any(char::is_control)).then(|| s.into_owned())
}

type Fields = BTreeMap<String, Value>;
type Params = BTreeMap<String, String>;

fn query(s: &str) -> Option<Params> {
    let mut params = Params::new();
    for item in s.split('&').filter(|s| !s.is_empty()) {
        let (k, v) = item.split_once('=').unwrap_or((item, ""));
        let mut key = decoded(k)?;
        key.make_ascii_lowercase();
        let key = match key.as_str() {
            "publickey" => "public-key".into(),
            "presharedkey" | "pre-sharedkey" => "pre-shared-key".into(),
            "keepalive" | "persistentkeepalive" => "persistent-keepalive".into(),
            "hopinterval" => "hop-interval".into(),
            _ => key,
        };
        let v = decoded(v)?;
        if !v.is_empty() && params.insert(key, v).is_some() {
            return None;
        }
    }
    Some(params)
}

fn node(kind: &str, name: String, host: &str, port: u16) -> Option<ProxyConfig> {
    if port == 0
        || host.is_empty()
        || host.contains(['@', '/', '\\', '?', '#', '%'])
        || host.chars().any(char::is_whitespace)
        || name.chars().any(char::is_control)
        || name.len() > 1024
    {
        return None;
    }
    let server = if let Ok(ip) = host.parse::<std::net::Ipv6Addr>() {
        ip.to_string()
    } else {
        match url::Host::parse(host).ok()? {
            url::Host::Ipv6(ip) => ip.to_string(),
            other => other.to_string(),
        }
    };
    let mut details = Fields::from([
        ("server".into(), json!(server)),
        ("port".into(), json!(port)),
    ]);
    if !matches!(kind, "http" | "socks5" | "snell" | "trusttunnel") {
        details.insert("udp".into(), json!(true));
    }
    Some(ProxyConfig {
        name,
        proxy_type: kind.to_string(),
        details,
    })
}

fn uuid(id: &str) -> bool {
    let compact = id.replace('-', "");
    compact.len() == 32 && compact.bytes().all(|b| b.is_ascii_hexdigit())
}

fn transport(
    fields: &mut Fields,
    net: &str,
    host: &str,
    path: &str,
    service: &str,
    vless: bool,
) -> Option<()> {
    let path = if path.is_empty() { "/" } else { path };
    if [host, path, service]
        .iter()
        .any(|s| s.chars().any(char::is_control))
    {
        return None;
    }
    let mut options = json!({"path":path});
    let key = match net {
        "" | "tcp" | "raw" => return Some(()),
        "ws" => {
            if !host.is_empty() {
                options["headers"] = json!({"Host":host});
            }
            "ws-opts"
        }
        "grpc" if vless => {
            options = if service.is_empty() {
                json!({})
            } else {
                json!({"grpc-service-name":service})
            };
            "grpc-opts"
        }
        "h2" if vless => {
            if !host.is_empty() {
                options["host"] = json!([host]);
            }
            "h2-opts"
        }
        "httpupgrade" | "xhttp" if vless => {
            if !host.is_empty() {
                options["host"] = json!(host);
            }
            if net == "xhttp" {
                "xhttp-opts"
            } else {
                "http-upgrade-opts"
            }
        }
        _ => return None,
    };
    fields.insert("network".into(), json!(net));
    fields.insert(key.into(), options);
    Some(())
}

fn field(fields: &mut Fields, key: &str, value: &str) {
    if !value.is_empty() {
        fields.insert(key.into(), json!(value));
    }
}

fn alpn(fields: &mut Fields, value: &str) {
    if !value.is_empty() {
        fields.insert(
            "alpn".into(),
            json!(value.split(',').map(str::trim).collect::<Vec<_>>()),
        );
    }
}

fn vmess(body: &str, fragment: String) -> Option<ProxyConfig> {
    let data: Value = serde_json::from_slice(&decode64(body)?).ok()?;
    let get = |key: &str| data.get(key).and_then(Value::as_str).unwrap_or_default();
    let port = match &data["port"] {
        Value::Number(n) => u16::try_from(n.as_u64()?).ok()?,
        Value::String(s) => s.parse().ok()?,
        _ => return None,
    };
    let name = if get("ps").is_empty() {
        fragment
    } else {
        get("ps").to_owned()
    };
    for key in [
        "add", "id", "net", "host", "path", "sni", "fp", "scy", "alpn", "type",
    ] {
        if data
            .get(key)
            .is_some_and(|v| !v.is_string() && !v.is_null())
            || get(key).chars().any(char::is_control)
        {
            return None;
        }
    }
    let mut n = node("vmess", name, get("add"), port)?;
    let fields = &mut n.details;
    if !uuid(get("id")) || !matches!(get("type"), "" | "none") {
        return None;
    }
    for k in [
        "allowInsecure",
        "insecure",
        "skip-cert-verify",
        "aid",
        "alterId",
        "ech",
        "pinSHA256",
        "pinnedPeerCertificateChainSha256",
        "fingerprint",
        "pinnedPeerCertificatePublicKeySha256",
        "reality-opts",
    ] {
        if let Some(v) = data.get(k) {
            if !(v.is_null()
                || v == false
                || v == 0
                || matches!(v.as_str(), Some("" | "0" | "false")))
            {
                return None;
            }
        }
    }
    field(fields, "uuid", get("id"));
    field(fields, "cipher", vmess_cipher(get("scy"))?);
    match data.get("tls") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => {}
        Some(Value::String(s)) if matches!(s.as_str(), "" | "none" | "false" | "0") => {}
        Some(Value::Bool(true)) | Some(Value::String(_))
            if data["tls"] == true || matches!(get("tls"), "tls" | "true" | "1") =>
        {
            fields.insert("tls".into(), json!(true));
            field(
                fields,
                "servername",
                if get("sni").is_empty() {
                    get("host")
                } else {
                    get("sni")
                },
            );
            field(fields, "client-fingerprint", get("fp"));
            alpn(fields, get("alpn"));
        }
        _ => return None,
    }
    transport(fields, get("net"), get("host"), get("path"), "", false)?;
    Some(n)
}

fn vmess_cipher(value: &str) -> Option<&str> {
    match value {
        "" => Some("auto"),
        "auto" | "aes-128-gcm" | "chacha20-poly1305" | "none" => Some(value),
        _ => None,
    }
}

fn ss(auth: &str, fields: &mut Fields, plugin: &str) -> Option<()> {
    let user = if auth.contains(':') {
        auth.to_owned()
    } else {
        base64_text(auth)?
    };
    let (method, password) = user.split_once(':')?;
    if password.is_empty() || password.chars().any(char::is_control) {
        return None;
    }
    match method {
        "aes-128-gcm" | "aes-256-gcm" | "chacha20-ietf-poly1305" => {}
        "2022-blake3-aes-128-gcm" | "2022-blake3-aes-256-gcm" | "2022-blake3-chacha20-poly1305" => {
            let length = if method.contains("128") { 16 } else { 32 };
            for part in password.split(':') {
                if STANDARD.decode(part).ok()?.len() != length {
                    return None;
                }
            }
        }
        _ => return None,
    }
    field(fields, "cipher", method);
    field(fields, "password", password);
    if plugin.is_empty() {
        return Some(());
    }
    // Only built-in Meow adapters. No subprocesses or plugin paths.
    let mut parts = plugin.split(';');
    let kind = match parts.next()? {
        "obfs-local" | "simple-obfs" | "obfs" => "obfs",
        "v2ray-plugin" => "v2ray-plugin",
        _ => return None,
    };
    let mut opts = json!({});
    for opt in parts.filter(|s| !s.is_empty()) {
        let (key, value) = opt.split_once('=').unwrap_or((opt, ""));
        match (kind, key, value) {
            ("obfs", "obfs", "tls" | "http") => opts["mode"] = json!(value),
            ("obfs", "obfs-host", _) => opts["host"] = json!(value),
            ("v2ray-plugin", "tls", "" | "true") => opts["tls"] = json!(true),
            ("v2ray-plugin", "mode", "websocket") | ("v2ray-plugin", "host" | "path", _) => {
                opts[key] = json!(value)
            }
            _ => return None,
        }
    }
    if kind == "obfs" && opts.get("mode").is_none() {
        return None;
    }
    field(fields, "plugin", kind);
    fields.insert("plugin-opts".into(), opts);
    Some(())
}

fn wg_key(value: &str) -> Option<Value> {
    let bytes = decode64(value)?;
    (bytes.len() == 32 && bytes.iter().any(|b| *b != 0)).then(|| json!(STANDARD.encode(bytes)))
}

fn wireguard(auth: &str, fields: &mut Fields, params: &Params) -> Option<()> {
    fields.insert("private-key".into(), wg_key(auth)?);
    fields.insert("public-key".into(), wg_key(params.get("public-key")?)?);
    if let Some(key) = params.get("pre-shared-key") {
        fields.insert("pre-shared-key".into(), wg_key(key)?);
    }
    tunnel_addresses(fields, params, false)?;
    for key in ["mtu", "persistent-keepalive"] {
        if let Some(value) = params.get(key) {
            let n = value.parse::<u16>().ok()?;
            if key == "mtu" && !(640..=9000).contains(&n) {
                return None;
            }
            fields.insert(key.into(), json!(n));
        }
    }
    if let Some(value) = params.get("reserved") {
        let bytes = if value.contains(',') {
            value
                .split(',')
                .map(|v| v.trim().parse::<u8>())
                .collect::<Result<Vec<_>, _>>()
                .ok()?
        } else {
            decode64(value)?
        };
        if bytes.len() != 3 {
            return None;
        }
        fields.insert("reserved".into(), json!(bytes));
    }
    Some(())
}

fn tunnel_addresses(fields: &mut Fields, params: &Params, masque: bool) -> Option<()> {
    for key in ["address", "ip", "ipv6"] {
        let Some(list) = params.get(key) else {
            continue;
        };
        for entry in list.split(',').map(str::trim) {
            let (ip, prefix) = entry
                .split_once('/')
                .map_or((entry, None), |(ip, bits)| (ip, Some(bits)));
            let addr = ip.parse::<std::net::IpAddr>().ok()?;
            let (family, bits) = if addr.is_ipv4() {
                ("ip", 32)
            } else {
                ("ipv6", 128)
            };
            if (key != "address" && key != family)
                || fields.contains_key(family)
                || addr.is_unspecified()
                || addr.is_multicast()
                || (masque
                    && (addr.is_loopback()
                        || match addr {
                            std::net::IpAddr::V4(ip) => ip.octets()[0] >= 240,
                            std::net::IpAddr::V6(ip) => {
                                ip.to_ipv4_mapped().is_some() || ip.is_unicast_link_local()
                            }
                        }))
            {
                return None;
            }
            if let Some(prefix) = prefix {
                if prefix.parse::<u8>().ok()? > bits {
                    return None;
                }
            }
            fields.insert(family.into(), json!(addr.to_string()));
        }
    }
    if !fields.contains_key("ip") && !fields.contains_key("ipv6") {
        return None;
    }
    Some(())
}

fn masque(auth: &str, fields: &mut Fields, q: &Params) -> Option<()> {
    // Meow validates the DER key types, curve and public key when loading.
    for (name, value) in [
        ("private-key", auth),
        ("public-key", q.get("public-key")?.as_str()),
    ] {
        if value.len() > 4096 {
            return None;
        }
        let der = decode64(value)?;
        if der.first() != Some(&0x30) || der.len() < 48 {
            return None;
        }
        fields.insert(name.into(), json!(STANDARD.encode(der)));
    }
    tunnel_addresses(fields, q, true)?;
    if let Some(value) = q.get("mtu") {
        let mtu = value.parse::<u16>().ok()?;
        if !(576..=9000).contains(&mtu) || (fields.contains_key("ipv6") && mtu < 1280) {
            return None;
        }
        fields.insert("mtu".into(), json!(mtu));
    }
    if let Some(value) = q.get("congestion-controller") {
        if !matches!(value.as_str(), "bbr" | "bbr_meta_v2" | "cubic" | "new_reno") {
            return None;
        }
        field(fields, "congestion-controller", value);
    }
    fields.insert("network".into(), json!("quic"));
    Some(())
}

pub(crate) fn hopping_port(spec: &str) -> Option<u16> {
    let mut first = None;
    let mut count = 0u32;
    for part in spec.split(',') {
        let (a, b) = part.split_once('-').unwrap_or((part, part));
        let (start, end) = (a.parse::<u16>().ok()?, b.parse::<u16>().ok()?);
        if start == 0 || start > end {
            return None;
        }
        count += u32::from(end - start) + 1;
        if count > u32::from(u16::MAX) {
            return None;
        }
        first.get_or_insert(start);
    }
    first
}

fn parse(line: &str) -> Option<ProxyConfig> {
    let (scheme, rest) = line.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let (body, fragment) = rest.split_once('#').unwrap_or((rest, ""));
    let name = decoded(fragment)?;
    let kind = match scheme.as_str() {
        "ssr" | "shadowsocksr" => return compat_links::ssr(body, name),
        "tuic" | "tuic-v4" | "tuic-v5" => "tuic",
        "hy" | "hysteria1" | "hysteria" => "hysteria",
        "vmess" if !body.contains('@') => return vmess(body, name),
        "vmess" | "masque" => scheme.as_str(),
        "hy2" => "hysteria2",
        "socks" | "socks5h" | "socks5s" => "socks5",
        "wg" | "wireguard" => "wireguard",
        "shadowsocks" => "ss",
        k @ ("trusttunnel" | "snell") => k,
        "https" => "http",
        k @ ("http" | "ss" | "vless" | "trojan" | "socks5" | "hysteria2" | "anytls") => k,
        _ => return None,
    };
    let (authority, raw) = body.split_once('?').unwrap_or((body, ""));
    let q = query(raw)?;
    let legacy = !authority.contains('@')
        && (kind == "ss" || (kind == "socks5" && !authority.contains(':')));
    let unpacked;
    let authority = if legacy {
        unpacked = base64_text(&decoded(authority)?)?;
        if unpacked.chars().any(char::is_control) {
            return None;
        }
        &unpacked[..]
    } else {
        authority
    };
    let (auth, endpoint) = match authority.rsplit_once('@') {
        Some((a, e)) if !a.is_empty() => (if legacy { a.to_owned() } else { decoded(a)? }, e),
        None if matches!(kind, "http" | "socks5" | "tuic" | "hysteria") => {
            (String::new(), authority)
        }
        _ => return None,
    };
    let endpoint = endpoint.strip_suffix('/').unwrap_or(endpoint);
    let mut hopping = q.get("ports").map_or("", String::as_str);
    let (host, port) = match endpoint.rsplit_once(':') {
        Some((host, spec))
            if matches!(kind, "hysteria2" | "hysteria")
                && !spec.ends_with(']')
                && spec.contains([',', '-']) =>
        {
            if !hopping.is_empty() {
                return None;
            }
            hopping = spec;
            (host, hopping_port(spec)?)
        }
        Some((host, p)) if !p.ends_with(']') => (host, p.parse().ok()?),
        _ if matches!(
            kind,
            "hysteria2" | "trusttunnel" | "masque" | "tuic" | "hysteria"
        ) =>
        {
            (endpoint, 443)
        }
        _ => return None,
    };
    if host.contains(':') && !(host.starts_with('[') && host.ends_with(']')) {
        return None;
    }
    configure(node(kind, name, host, port)?, &scheme, auth, &q, hopping)
}

// Both URI and JSON importers use the same per-protocol validation. Structured
// credentials never need to be serialized into a URL or parsed a second time.
fn configure(
    mut n: ProxyConfig,
    scheme: &str,
    auth: String,
    q: &Params,
    hopping: &str,
) -> Option<ProxyConfig> {
    let kind = n.proxy_type.as_str();
    if matches!(kind, "tuic" | "hysteria") {
        return compat_links::configure(n, scheme, auth, q, hopping);
    }
    let get = |key: &str| q.get(key).map_or("", String::as_str);
    // A subscription cannot opt out of certificate verification. Do not
    // silently discard pinning, an unknown transport, or other required options.
    for (key, value) in q {
        match key.as_str() {
            "allowinsecure" | "insecure" | "skip-cert-verify" | "skipcertverify"
                if matches!(value.as_str(), "false" | "0" | "no") => {}
            "plugin" if kind == "ss" => {}
            "udp" if kind != "http" && matches!(value.as_str(), "1" | "0" | "true" | "false") => {}
            "sni" | "servername"
                if matches!(
                    kind,
                    "vless"
                        | "vmess"
                        | "trojan"
                        | "anytls"
                        | "hysteria2"
                        | "trusttunnel"
                        | "masque"
                ) => {}
            "alpn"
                if matches!(
                    kind,
                    "vless" | "vmess" | "anytls" | "hysteria2" | "trojan" | "trusttunnel"
                ) => {}
            "fp" if matches!(kind, "vless" | "vmess" | "anytls" | "trojan") => {}
            "security" | "type" | "host" | "path"
                if matches!(kind, "vless" | "vmess" | "trojan") => {}
            "encryption" if kind == "vmess" => {}
            "aid" | "alterid" if kind == "vmess" && value == "0" => {}
            "public-key" | "address" | "ip" | "ipv6" | "mtu" | "congestion-controller"
                if kind == "masque" => {}
            "network" if kind == "masque" && value == "quic" => {}
            "encryption" | "flow" | "pbk" | "sid" | "pqv" | "servicename" | "spx"
                if kind == "vless" => {}
            "headertype" if value == "none" && kind == "vless" => {}
            "mode"
                if kind == "vless"
                    && ((get("type") == "grpc" && value == "gun")
                        || (get("type") == "xhttp"
                            && (value == "stream-one"
                                || (value == "auto" && get("security") == "reality")))) => {}
            "obfs" | "obfs-password" | "pinsha256" | "hop-interval" | "ports"
                if kind == "hysteria2" => {}
            "version" if kind == "snell" => {}
            "public-key"
            | "pre-shared-key"
            | "address"
            | "ip"
            | "ipv6"
            | "reserved"
            | "mtu"
            | "persistent-keepalive"
                if kind == "wireguard" => {}
            "quic"
                if kind == "trusttunnel"
                    && matches!(value.as_str(), "true" | "false" | "1" | "0") => {}
            "tls"
                if matches!(kind, "http" | "socks5") && matches!(value.as_str(), "1" | "true") => {}
            _ => return None,
        }
    }
    let fields = &mut n.details;
    if !get("udp").is_empty() {
        fields.insert("udp".into(), json!(matches!(get("udp"), "1" | "true")));
    }
    if !get("sni").is_empty() && !get("servername").is_empty() && get("sni") != get("servername") {
        return None;
    }
    let sni = if get("sni").is_empty() {
        get("servername")
    } else {
        get("sni")
    };
    field(
        fields,
        if matches!(kind, "vless" | "vmess") {
            "servername"
        } else {
            "sni"
        },
        sni,
    );
    field(fields, "client-fingerprint", get("fp"));
    alpn(fields, get("alpn"));
    match kind {
        "masque" => masque(&auth, fields, q)?,
        "wireguard" => wireguard(&auth, fields, q)?,
        "snell" => {
            let version = match get("version") {
                "" => 4,
                n => n.strip_prefix('v').unwrap_or(n).parse::<u8>().ok()?,
            };
            if !(3..=6).contains(&version) {
                return None;
            }
            field(fields, "psk", &auth);
            fields.insert("version".into(), json!(version));
        }
        "http" | "socks5" | "trusttunnel" => {
            if !auth.is_empty() {
                let unpacked;
                let credentials = if kind == "socks5" && !auth.contains(':') {
                    unpacked = base64_text(&auth)?;
                    unpacked.as_str()
                } else {
                    auth.as_str()
                };
                let (u, p) = credentials.split_once(':')?;
                if u.is_empty()
                    || p.is_empty()
                    || credentials.chars().any(char::is_control)
                    || (kind == "socks5" && (u.len() > 255 || p.len() > 255))
                {
                    return None;
                }
                field(fields, "username", u);
                field(fields, "password", p);
            }
            if kind == "trusttunnel" {
                let quic = matches!(get("quic"), "true" | "1");
                if !get("alpn").is_empty() && get("alpn") != if quic { "h3" } else { "h2" } {
                    return None;
                }
                fields.insert("quic".into(), json!(quic));
            } else if matches!(scheme, "https" | "socks5s") || !get("tls").is_empty() {
                fields.insert("tls".into(), json!(true));
            }
        }
        "ss" => ss(&auth, fields, get("plugin"))?,
        "vmess" => {
            if !uuid(&auth) {
                return None;
            }
            field(fields, "uuid", &auth);
            field(fields, "cipher", vmess_cipher(get("encryption"))?);
            match get("security") {
                "tls" => {
                    fields.insert("tls".into(), json!(true));
                }
                "" | "none" if sni.is_empty() && get("fp").is_empty() && get("alpn").is_empty() => {
                }
                _ => return None,
            }
        }
        "vless" => {
            if !uuid(&auth) || !matches!(get("flow"), "" | "xtls-rprx-vision") {
                return None;
            }
            let encrypted =
                vless_format::validate_client_encryption_format(get("encryption")).ok()?;
            if encrypted {
                field(fields, "encryption", get("encryption"));
            } else if !get("flow").is_empty() && !matches!(get("type"), "" | "tcp" | "raw") {
                return None;
            }
            field(fields, "uuid", &auth);
            field(fields, "flow", get("flow"));
            if get("security") != "reality"
                && ["pbk", "sid", "pqv"].iter().any(|k| !get(k).is_empty())
            {
                return None;
            }
            match get("security") {
                "tls" | "reality" => {
                    fields.insert("tls".into(), json!(true));
                }
                "" | "none"
                    if get("flow").is_empty()
                        && sni.is_empty()
                        && get("alpn").is_empty()
                        && get("fp").is_empty() => {}
                _ => return None,
            }
            if get("security") == "reality" {
                let sid = get("sid");
                let key = decode64(get("pbk"))?;
                if key.len() != 32
                    || key.iter().all(|b| *b == 0)
                    || sid.len() > 16
                    || !sid.len().is_multiple_of(2)
                    || !sid.bytes().all(|b| b.is_ascii_hexdigit())
                    || sni.is_empty()
                    || get("fp").is_empty()
                {
                    return None;
                }
                let mut opts = json!({"public-key":get("pbk"),"short-id":sid});
                if !get("pqv").is_empty() {
                    opts["mldsa65-verify"] = json!(get("pqv"));
                }
                fields.insert("reality-opts".into(), opts);
            }
        }
        "trojan" | "anytls" | "hysteria2" => {
            field(fields, "password", &auth);
            if kind == "trojan" && !matches!(get("security"), "" | "tls") {
                return None;
            }
            if kind == "hysteria2" {
                if !hopping.is_empty() {
                    hopping_port(hopping)?;
                    field(fields, "ports", hopping);
                }
                if !get("hop-interval").is_empty() {
                    let interval = get("hop-interval");
                    let seconds = interval
                        .strip_suffix('s')
                        .unwrap_or(interval)
                        .parse::<u32>()
                        .ok()?;
                    if hopping.is_empty() || seconds < 5 {
                        return None;
                    }
                    fields.insert("hop-interval".into(), json!(seconds));
                }
                if !matches!(get("alpn"), "" | "h3")
                    || !matches!(get("obfs"), "" | "salamander" | "gecko")
                    || get("obfs").is_empty() != get("obfs-password").is_empty()
                {
                    return None;
                }
                for key in ["obfs", "obfs-password"] {
                    field(fields, key, get(key));
                }
                let pin = get("pinsha256").replace(':', "");
                if !pin.is_empty()
                    && (pin.len() != 64 || !pin.bytes().all(|b| b.is_ascii_hexdigit()))
                {
                    return None;
                }
                field(fields, "fingerprint", &pin);
            }
        }
        _ => return None,
    }
    if matches!(kind, "vless" | "vmess" | "trojan") {
        transport(
            fields,
            get("type"),
            get("host"),
            get("path"),
            get("servicename"),
            kind == "vless",
        )?;
        if get("type") == "xhttp" && !get("mode").is_empty() {
            fields.get_mut("xhttp-opts")?["mode"] = json!(get("mode"));
        }
    }
    Some(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::Config,
        profile_store::{inherit_listeners, prepare_profile},
    };

    fn profile(text: &str) -> Config {
        let source = normalize(text.into()).unwrap();
        assert_eq!(source.skipped, 0);
        let mut config: Config = serde_yaml::from_str(&source.text).unwrap();
        prepare_profile(&mut config).unwrap();
        config
    }

    #[test]
    fn compatibility_links_preserve_credentials_and_reject_unsafe_options() {
        let id = "12345678-1234-4567-8456-000000000000";
        let tuic =
            format!("tuic://{id}:a%3Ab%40c@localhost:443?congestion_control=bbr&alpn=h3#test");
        let ssr = URL_SAFE_NO_PAD.encode(format!(
            "[::1]:444:origin:aes-256-cfb:plain:{}/?remarks={}&obfsparam={}",
            URL_SAFE_NO_PAD.encode("p:@"),
            URL_SAFE_NO_PAD.encode("测试"),
            URL_SAFE_NO_PAD.encode("a.test")
        ));
        let nodes = profile(&format!("{tuic}\ntuic-v4://key@localhost\nhy://localhost:443?auth=a%2Bb&upmbps=10&downmbps=100&mport=5000-5010\nssr://{ssr}")).proxies.unwrap();
        assert_eq!(nodes[0].details["password"], "a:b@c");
        assert_eq!(nodes[0].details["congestion-controller"], "bbr");
        assert_eq!(nodes[1].details["token"], "key");
        assert_eq!(nodes[2].details["auth-str"], "a+b");
        assert_eq!(nodes[2].details["ports"], "5000-5010");
        assert_eq!(nodes[3].name, "测试");
        assert_eq!(nodes[3].details["server"], "::1");
        assert_eq!(nodes[3].details["obfs-param"], "a.test");
        for invalid in [
            "tuic-v4://t@localhost?insecure=1",
            "tuic://bad:pw@localhost",
            "tuic-v5://key@localhost",
            "hy://localhost?up=0&down=10",
            "hy://localhost?up=10&down=1&ports=90-20",
            "hy://localhost?up=10&down=1&skip-cert-verify=true",
            "hy://localhost?auth=a&auth-str=b&up=1&down=1",
            "ssr://invalid",
        ] {
            assert!(parse(invalid).is_none());
        }
    }

    #[test]
    fn sing_box_compatibility_preserves_units_and_binary_auth() {
        let tuic = json!({"type":"tuic","server":"example.test","server_port":443,"uuid":"12345678-1234-4567-8456-000000000000","password":"test","heartbeat":"10s","udp_over_stream":false,"udp_relay_mode":"native","tls":{"enabled":true}});
        let hy = json!({"type":"hysteria","server":"localhost","server_ports":["8000:8100"],"hop_interval":"10s","auth":"AP8B","auth_str":"","up":"10 Mbps","down_mbps":20,"recv_window_conn":65536,"recv_window":1000000,"disable_mtu_discovery":true,"tls":{"enabled":true}});
        let mut ambiguous = hy.clone();
        ambiguous["auth_str"] = json!("other");
        let mut conflict = tuic.clone();
        conflict["udp_over_stream"] = json!(true);
        let sub = normalize(json!({"outbounds":[tuic,hy,ambiguous,conflict]}).to_string()).unwrap();
        assert_eq!(sub.skipped, 2);
        let nodes = sub.proxies.unwrap();
        assert_eq!(nodes[0].details["heartbeat-interval"], 10000);
        assert_eq!(nodes[1].details["auth"], "AP8B");
        assert!(!nodes[1].details.contains_key("auth-str"));
        assert_eq!(nodes[1].details["ports"], "8000-8100");
        assert_eq!(nodes[1].details["recv-window-conn"], 65536);
        assert_eq!(nodes[1].details["disable-mtu-discovery"], true);
        for bad in [
            "heartbeat=200",
            "heartbeat=10s&heartbeat-interval=10000",
            "heartbeat=999999m",
            "allow_insecure=true",
            "skip_cert_verify=1",
        ] {
            assert!(parse(&format!("tuic-v4://secret@localhost?{bad}")).is_none());
        }
        let n = parse("tuic-v4://secret@localhost?heartbeat=500ms&skip_cert_verify=false").unwrap();
        assert_eq!(n.details["heartbeat-interval"], 500);
        let n=profile("proxies: [{name: TUIC, type: tuic, server: localhost, port: 444, token: test, alpn: h3}]");
        assert_eq!(n.proxies.unwrap()[0].details["alpn"], json!(["h3"]));
    }

    #[test]
    fn compatibility_json_and_mixed_yaml() {
        let json = json!({"outbounds":[
           {"type":"hysteria","server":"127.0.0.1","server_port":443,"up_mbps":10,"down_mbps":50,"auth_str":"x:y","tls":{"enabled":true}},
           {"type":"tuic","server":"127.0.0.1","server_port":443,"uuid":"12345678-1234-4567-8456-000000000000","password":"test","tls":{"enabled":true,"alpn":["h3"]}}
        ]});
        let nodes = profile(&json.to_string()).proxies.unwrap();
        assert_eq!(nodes[0].details["auth-str"], "x:y");
        assert_eq!(nodes[1].details["alpn"], json!(["h3"]));
        let mut c: Config = serde_yaml::from_str("proxies:\n - {type: ssr, name: bad, server: localhost, port: 123, password: a, protocol: origin, cipher: unknown, obfs: plain}\n - {type: hy, name: ok, server: localhost, port: '443', auth-str: 1234, up: 20 Mbps, down: 100}").unwrap();
        assert_eq!(prepare_profile(&mut c).unwrap(), 1);
        let nodes = c.proxies.unwrap();
        assert_eq!(nodes[0].details["auth-str"], "1234");
    }

    #[test]
    fn json_nodes_keep_secrets_and_settings_separate() {
        let sip = json!({"version":1,"servers":[
            {"id":"fixture","remarks":"SS","method":"aes-256-gcm","server":"::1","server_port":444,"password":"a:@/?#+%"},
            {"method":"aes-256-gcm","server":"example.test","server_port":443,"password":"private","plugin":"C:/not-a-plugin.exe"}
        ]});
        let sub = normalize(STANDARD.encode(sip.to_string())).unwrap();
        assert_eq!(sub.skipped, 1);
        assert_eq!(sub.proxies.unwrap()[0].details["password"], "a:@/?#+%");
        let id = "0d93beef-fa11-4000-9abc-a0b1c2d3e4f5";
        let value = json!({"inbounds":[{"listen_port":9090}],"dns":{"servers":["ignored"]},"route":{"final":"direct"},"outbounds":[
            {"type":"vless","server":"test.invalid","server_port":"443","uuid":id,"tag":"A",
             "tls":{"enabled":true,"server_name":"node.invalid","alpn":["h2"]},"transport":{"type":"grpc","service_name":"one"},"network":"tcp"},
            {"type":"vmess","server":"::1","server_port":443,"uuid":id,"tag":"A","security":"auto","alter_id":0,
             "tls":{"enabled":true,"server_name":"node.invalid"},"transport":{"type":"ws","path":"/path?a=1&b=2","headers":{"Host":["edge.invalid"]}}},
            {"type":"direct","tag":"direct"},{"type":"selector","outbounds":["A"]},
            {"type":"http","server":"localhost","server_port":1234,"detour":"other"},
            {"type":"hysteria2","server":"localhost","password":"pw","server_ports":["5000:5100","5200"],"hop_interval":"15s","tls":{"enabled":true}}
        ]});
        let sub = normalize(value.to_string()).unwrap();
        assert_eq!(sub.skipped, 3);
        let c = profile(&sub.text);
        assert!(c.dns.is_none());
        assert_eq!(c.port, 0);
        let nodes = c.proxies.unwrap();
        assert_eq!(nodes.len(), 3);
        assert_eq!(nodes[0].details["grpc-opts"]["grpc-service-name"], "one");
        assert_eq!(nodes[0].details["udp"], false);
        assert_eq!(nodes[1].name, "A (2)");
        assert_eq!(
            nodes[1].details["ws-opts"]["headers"]["Host"],
            "edge.invalid"
        );
        assert_eq!(nodes[1].details["ws-opts"]["path"], "/path?a=1&b=2");
        assert_eq!(nodes[2].details["ports"], "5000-5100,5200");
        assert_eq!(nodes[2].details["hop-interval"], 15);
    }

    #[test]
    fn json_nodes_reject_lossy_conversions_and_unsupported_security() {
        let base = json!({"type":"trojan","server":"example.test","server_port":443,"password":"private","tls":{"enabled":true}});
        for extra in [
            json!({"tls":{"enabled":false}}),
            json!({"tls":{"enabled":true,"insecure":true}}),
            json!({"tls":{"enabled":true,"certificate_path":"file"}}),
            json!({"tls":{"enabled":true,"certificate_public_key_sha256":["private"]}}),
            json!({"transport":{"type":"grpc"}}),
            json!({"transport":{"type":"ws","headers":{"Origin":"x"}}}),
            json!({"multiplex":{"enabled":true}}),
            json!({"detour":"via"}),
            json!({"server_port":0}),
            json!({"server":"bad@host"}),
            json!({"password":"a\r\nprivate"}),
            json!({"network":"udp"}),
        ] {
            let mut item = base.clone();
            item.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            let error = normalize(json!({"outbounds":[item]}).to_string()).unwrap_err();
            assert!(!error.1.contains("private"));
        }
        for value in [
            json!({"outbounds":[base.clone()],"proxies":[]}),
            json!({"outbounds":[]}),
            json!({"outbounds":"bad"}),
            json!({"version":2,"servers":[base]}),
        ] {
            assert!(normalize(value.to_string()).is_err());
        }
    }

    #[test]
    fn alternate_uri_encodings_keep_tls_and_auth() {
        let id = "0d93beef-fa11-4000-9abc-a0b1c2d3e4f5";
        let vm=parse(&format!("vmess://{id}@[::1]:443?type=ws&security=tls&encryption=aes-128-gcm&path=%2Fws&sni=node.test")).unwrap();
        assert_eq!(vm.details["tls"], true);
        assert_eq!(vm.details["servername"], "node.test");
        assert_eq!(vm.details["cipher"], "aes-128-gcm");
        let encoded = URL_SAFE_NO_PAD.encode("user:p@ss:[x]@[::1]:1080");
        let socks = parse(&format!("socks5s://{encoded}#T")).unwrap();
        assert_eq!(socks.details["tls"], true);
        assert_eq!(socks.details["password"], "p@ss:[x]");
        let encryption = format!(
            "mlkem768x25519plus.native.1rtt.{}",
            URL_SAFE_NO_PAD.encode([5; 32])
        );
        let vl = parse(&format!(
            "vless://{id}@localhost:443?encryption={encryption}"
        ))
        .unwrap();
        assert_eq!(vl.details["encryption"], encryption);
        for s in [
            format!("vmess://{id}@localhost:443?type=grpc"),
            format!("vmess://{id}@localhost:443?security=none&sni=must-not-drop"),
            format!("vmess://{id}@localhost:443?encryption=zero"),
            format!("vless://{id}@localhost:443?encryption=unknown"),
            format!("vless://{id}@localhost:443?security=tls&type=ws&flow=xtls-rprx-vision"),
            "masque://secret@host:443?publickey=invalid&ip=10.1.1.2".into(),
        ] {
            assert!(parse(&s).is_none());
        }
    }

    #[test]
    fn complete_yaml_is_preserved_and_not_harvested() {
        let yaml="# ss://ignore\nmixed-port: 4231\nproxies: [{name: A, type: http, server: localhost, port: 99}]\nproxy-groups: [{name: Pick, type: select, proxies: [A]}]\nrules: ['MATCH,REJECT']\n";
        for s in [
            yaml.to_owned(),
            STANDARD.encode(yaml),
            URL_SAFE_NO_PAD.encode(yaml),
        ] {
            assert_eq!(normalize(s).unwrap().text, yaml);
        }
        let cfg = profile(yaml);
        assert!(!cfg.strict);
        assert_eq!(cfg.proxy_groups.unwrap()[0].name, "Pick");
        assert_eq!(cfg.rules.unwrap()[0], "MATCH,REJECT");
    }

    #[test]
    fn uri_names_ports_and_authentication() {
        let text="\u{feff}# links\nsocks5://user:p%40ss%3A%2B@[::1]:1080#DIRECT\nhttps://a:443#A\nhttp://b:80#a\nhttp://c:8080#a%20(2)\nhttps://d:443\n";
        let mut config = profile(&STANDARD.encode(text));
        assert!(config.strict);
        let nodes = config.proxies.as_ref().unwrap();
        assert_eq!(nodes[0].details["server"], "::1");
        assert_eq!(nodes[0].details["password"], "p@ss:+");
        assert_eq!(nodes[1].details["tls"], true);
        assert_eq!(
            nodes.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(),
            ["DIRECT (2)", "A", "a (2)", "a (2) (2)", "http 5"]
        );
        let local = Config {
            port: 1234,
            socks_port: 1235,
            secret: Some("local".into()),
            ..Default::default()
        };
        inherit_listeners(&mut config, &local);
        assert_eq!(config.port, 1234);
        assert_eq!(config.secret, local.secret);
    }

    #[test]
    fn sequence_and_numeric_yaml() {
        let config = profile("- {type: hy2, server: example.test, port: '443', password: 12345}\n");
        let node = &config.proxies.unwrap()[0];
        assert_eq!(node.proxy_type, "hysteria2");
        assert_eq!(node.details["password"], "12345");
        assert_eq!(node.details["port"], 443);
    }

    #[test]
    fn new_links_keep_their_transport_and_reject_conflicts() {
        let secret = URL_SAFE_NO_PAD.encode([251; 32]);
        let public = URL_SAFE_NO_PAD.encode([252; 32]);
        let wg = format!("wg://{secret}@[::1]:1234?publicKey={public}&address=10.0.0.1%2F32%2Cfd00%3A%3A2%2F128&reserved=1,2,3&mtu=1280&keepalive=25");
        let node = parse(&wg).unwrap();
        assert_eq!(node.proxy_type, "wireguard");
        assert_eq!(node.details["private-key"], STANDARD.encode([251; 32]));
        assert_eq!(node.details["public-key"], STANDARD.encode([252; 32]));
        assert_eq!(node.details["ip"], "10.0.0.1");
        assert_eq!(node.details["ipv6"], "fd00::2");
        assert_eq!(node.details["reserved"], json!([1, 2, 3]));
        assert_eq!(node.details["persistent-keepalive"], 25);
        for suffix in [
            "&ip=10.0.0.2",
            "&public-key=invalid",
            "&mtu=10",
            "&dns=invalid",
        ] {
            assert!(parse(&format!("{wg}{suffix}")).is_none());
        }
        let h3 =
            parse("trusttunnel://test:p%40ss@[::1]?quic=true&alpn=h3&sni=test.invalid").unwrap();
        assert_eq!(h3.details["password"], "p@ss");
        assert_eq!(h3.details["quic"], true);
        assert_eq!(h3.details["port"], 443);
        let hy = parse("hy2://test@localhost:443,5000-5100?hopInterval=10s").unwrap();
        assert_eq!(hy.details["port"], 443);
        assert_eq!(hy.details["ports"], "443,5000-5100");
        assert_eq!(hy.details["hop-interval"], 10);
        for invalid in [
            "hy2://test@host:500-443",
            "hy2://test@host:0-65535",
            "hy2://test@host:1-65535,33",
            "snell://test@host:123?version=v2",
            "snell://test@host:123?version=vv3",
            "trusttunnel://test:pass@host:443?quic=true&alpn=h2",
            "trusttunnel://test@host:443",
            "trusttunnel://test:pass@host:443?insecure=1",
            "socks5s://host:1080?tls=false",
            "wg://test@host:2000?address=10.1.0.1&publicKey=bad",
            "vless://0d93beef-fa11-4000-9abc-a0b1c2d3e4f5@host:443?type=xhttp&mode=packet-up",
        ] {
            assert!(parse(invalid).is_none());
        }
    }

    #[tokio::test]
    async fn array_and_wrapped_links_match_saved_profile_on_reopen() {
        let entries = [
            "snell://local@localhost:123?version=v4#A",
            "socks5s://dXNlcjpwYXNz@localhost:345#B",
            "unknown://ignored",
        ];
        for text in [
            serde_json::to_string(&entries).unwrap(),
            serde_yaml::to_string(&entries).unwrap(),
            format!(
                "# profile: test\r\n{}\n",
                STANDARD.encode(entries.join("\n"))
            ),
        ] {
            let source = normalize(text).unwrap();
            let (text, config, skipped) = super::super::parse_profile(source).await.unwrap();
            assert_eq!(skipped, 1);
            let reopened = profile(&text);
            assert_eq!(
                serde_json::to_value(&config).unwrap(),
                serde_json::to_value(reopened).unwrap()
            );
            let nodes = config.proxies.unwrap();
            assert_eq!(nodes[0].details["version"], 4);
            assert_eq!(nodes[1].details["tls"], true);
            assert_eq!(nodes[1].details["username"], "user");
        }
    }

    #[test]
    fn invalid_links_do_not_reveal_auth_or_downgrade() {
        for link in [
            "trojan://private@host:443?insecure=1",
            "vless://private@host:443?security=unknown",
            "ss://aes-256-gcm:private@host:443?plugin=external",
            "ss://bad:private@host:22",
            "socks5://private@host:22",
            "http://private:123@host:0",
            "https://private:123@host:443/api/sub",
            "anytls://private@host:443?allowInsecure=true",
            "hy2://private@host:443?pinSHA256=invalid",
            "hysteria2://private@host:443?obfs=salamander",
            "trojan://private@host:443?security=tls&security=none",
            "trojan://private@host:443#bad%0Dname",
            "trojan://private@host:443?path=%xx",
            "trojan://private@host:443\nmixed-port: 33",
        ] {
            let error = normalize(link.into()).unwrap_err();
            assert_eq!(error.0, StatusCode::BAD_REQUEST);
            assert!(!error.1.contains("private"));
        }
    }

    #[test]
    fn transport_and_security_options_survive_conversion() {
        let id = "0d93beef-fa11-4000-9abc-a0b1c2d3e4f5";
        for (net, key) in [
            ("ws", "ws-opts"),
            ("grpc", "grpc-opts"),
            ("h2", "h2-opts"),
            ("httpupgrade", "http-upgrade-opts"),
        ] {
            let n=parse(&format!("vless://{id}@example.test:443?security=tls&type={net}&sni=example.test&path=%2Fstream&host=example.test&serviceName=grpc&alpn=h2%2Chttp%2F1.1")).unwrap();
            assert!(n.details.contains_key(key));
            assert_eq!(n.details["tls"], true);
            assert_eq!(n.details["alpn"], json!(["h2", "http/1.1"]));
        }
        let pin = "ab".repeat(32);
        let hy = parse(&format!("hy2://auth@host/?pinSHA256={pin}")).unwrap();
        assert_eq!(hy.details["fingerprint"], pin);
        assert_eq!(hy.details["port"], 443);
        let ss = parse(
            "ss://aes-128-gcm:one%3Atwo@host:44/?plugin=v2ray-plugin%3Btls%3Bhost%3Dexample.test",
        )
        .unwrap();
        assert_eq!(ss.details["password"], "one:two");
        assert_eq!(ss.details["plugin-opts"]["tls"], true);
    }
}
