//! Local decoding only. Never dereference a link, pass it to a plugin, or
//! include the source (which usually contains credentials) in an error.
use super::{ApiError, StatusCode, PROFILE_BODY_LIMIT};
use crate::config::ProxyConfig;
use base64::{engine::general_purpose::*, Engine};
use percent_encoding::percent_decode_str;
use serde_json::{json, Value};
use std::collections::BTreeMap;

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
    if !text.contains(':') && !text.trim_start().starts_with('#') {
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

// Do not extract incidental URIs from a broken YAML document or login page.
pub(super) fn normalize(text: String) -> Result<(String, usize), ApiError> {
    let text = payload(text)?;
    let first = lines(&text).next().unwrap_or_default();
    if first.starts_with("- ") || first.starts_with('[') {
        let proxies: Vec<ProxyConfig> = serde_yaml::from_str(&text).map_err(|_| invalid())?;
        if proxies.is_empty() || proxies.len() > LIMIT {
            return Err(invalid());
        }
        return encode(proxies, 0);
    }
    if !uri(first) {
        return Ok((text, 0));
    }
    let mut proxies = Vec::new();
    let mut skipped = 0;
    for line in lines(&text) {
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

fn encode(proxies: Vec<ProxyConfig>, skipped: usize) -> Result<(String, usize), ApiError> {
    #[derive(serde::Serialize)]
    struct List {
        proxies: Vec<ProxyConfig>,
    }
    let yaml = serde_yaml::to_string(&List { proxies }).map_err(|_| invalid())?;
    if yaml.len() > PROFILE_BODY_LIMIT {
        return Err(invalid());
    }
    Ok((yaml, skipped))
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
        let key = decoded(k)?.to_ascii_lowercase();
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
    if !matches!(kind, "http" | "socks5") {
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
        "httpupgrade" if vless => {
            if !host.is_empty() {
                options["host"] = json!(host);
            }
            "http-upgrade-opts"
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
    let cipher = match get("scy") {
        "" => "auto",
        v @ ("auto" | "aes-128-gcm" | "chacha20-poly1305" | "none") => v,
        _ => return None,
    };
    field(fields, "cipher", cipher);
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

fn ss(auth: &str, fields: &mut Fields, plugin: &str) -> Option<()> {
    let user = if auth.contains(':') {
        auth.to_owned()
    } else {
        base64_text(auth)?
    };
    let (method, password) = user.split_once(':')?;
    if password.is_empty() {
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

fn parse(line: &str) -> Option<ProxyConfig> {
    let (scheme, rest) = line.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let (body, fragment) = rest.split_once('#').unwrap_or((rest, ""));
    let name = decoded(fragment)?;
    let kind = match scheme.as_str() {
        "vmess" => return vmess(body, name),
        "hy2" => "hysteria2",
        "socks" | "socks5h" => "socks5",
        "https" => "http",
        k @ ("http" | "ss" | "vless" | "trojan" | "socks5" | "hysteria2" | "anytls") => k,
        _ => return None,
    };
    let (authority, raw) = body.split_once('?').unwrap_or((body, ""));
    let q = query(raw)?;
    let get = |key: &str| q.get(key).map_or("", String::as_str);
    // A subscription cannot opt out of certificate verification. Do not
    // silently discard pinning, an unknown transport, or other required options.
    for (key, value) in &q {
        match key.as_str() {
            "allowinsecure" | "insecure" | "skip-cert-verify" | "skipcertverify"
                if matches!(value.as_str(), "false" | "0" | "no") => {}
            "plugin" if kind == "ss" => {}
            "udp" if kind != "http" && matches!(value.as_str(), "1" | "0" | "true" | "false") => {}
            "sni" | "servername" if matches!(kind, "vless" | "trojan" | "anytls" | "hysteria2") => {
            }
            "alpn" if matches!(kind, "vless" | "anytls" | "hysteria2" | "trojan") => {}
            "fp" if matches!(kind, "vless" | "anytls" | "trojan") => {}
            "security" | "type" | "host" | "path" if matches!(kind, "vless" | "trojan") => {}
            "encryption" | "flow" | "pbk" | "sid" | "pqv" | "servicename" | "spx"
                if kind == "vless" => {}
            "headertype" if value == "none" && kind == "vless" => {}
            "mode" if kind == "vless" && value == "gun" => {}
            "obfs" | "obfs-password" | "pinsha256" if kind == "hysteria2" => {}
            _ => return None,
        }
    }
    let legacy = kind == "ss" && !authority.contains('@');
    let unpacked;
    let authority = if legacy {
        unpacked = base64_text(authority)?;
        &unpacked[..]
    } else {
        authority
    };
    let (auth, endpoint) = match authority.rsplit_once('@') {
        Some((a, e)) if !a.is_empty() => (if legacy { a.to_owned() } else { decoded(a)? }, e),
        None if matches!(kind, "http" | "socks5") => (String::new(), authority),
        _ => return None,
    };
    let endpoint = endpoint.strip_suffix('/').unwrap_or(endpoint);
    let (host, port) = match endpoint.rsplit_once(':') {
        Some((host, p)) if !p.ends_with(']') => (host, p.parse().ok()?),
        _ if kind == "hysteria2" => (endpoint, 443),
        _ => return None,
    };
    if host.contains(':') && !(host.starts_with('[') && host.ends_with(']')) {
        return None;
    }
    let mut n = node(kind, name, host, port)?;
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
        if kind == "vless" { "servername" } else { "sni" },
        sni,
    );
    field(fields, "client-fingerprint", get("fp"));
    alpn(fields, get("alpn"));
    match kind {
        "http" | "socks5" => {
            if !auth.is_empty() {
                let (u, p) = auth.split_once(':')?;
                if u.is_empty() || p.is_empty() {
                    return None;
                }
                field(fields, "username", u);
                field(fields, "password", p);
            }
            if scheme == "https" {
                fields.insert("tls".into(), json!(true));
            }
        }
        "ss" => ss(&auth, fields, get("plugin"))?,
        "vless" => {
            if !uuid(&auth)
                || !matches!(get("encryption"), "" | "none")
                || !matches!(get("flow"), "" | "xtls-rprx-vision")
            {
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
    if matches!(kind, "vless" | "trojan") {
        transport(
            fields,
            get("type"),
            get("host"),
            get("path"),
            get("servicename"),
            kind == "vless",
        )?;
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
        let (yaml, skipped) = normalize(text.into()).unwrap();
        assert_eq!(skipped, 0);
        let mut config: Config = serde_yaml::from_str(&yaml).unwrap();
        prepare_profile(&mut config).unwrap();
        config
    }

    #[test]
    fn complete_yaml_is_preserved_and_not_harvested() {
        let yaml="# ss://ignore\nmixed-port: 4231\nproxies: [{name: A, type: http, server: localhost, port: 99}]\nproxy-groups: [{name: Pick, type: select, proxies: [A]}]\nrules: ['MATCH,REJECT']\n";
        for s in [
            yaml.to_owned(),
            STANDARD.encode(yaml),
            URL_SAFE_NO_PAD.encode(yaml),
        ] {
            assert_eq!(normalize(s).unwrap().0, yaml);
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
