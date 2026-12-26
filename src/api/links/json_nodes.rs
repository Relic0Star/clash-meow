//! Extract static nodes only. Never forward another client's listeners, routing,
//! executable plugin paths, file references or DNS settings to the Meow core.
use super::*;
use serde_json::Map;

type Object = Map<String, Value>;

pub(super) fn normalize(text: &str) -> Option<Result<Normalized, ApiError>> {
    let mut root: Object = serde_json::from_str(text).ok()?;
    let sing = root.contains_key("outbounds");
    let sip = root.contains_key("servers") && root.contains_key("version");
    if !sing && !sip {
        return None;
    }
    if (sing && sip)
        || [
            "proxies",
            "proxy-groups",
            "proxy-providers",
            "rules",
            "mixed-port",
            "port",
            "socks-port",
        ]
        .iter()
        .any(|key| root.contains_key(*key))
    {
        return Some(Err(invalid()));
    }
    if sip && root.get("version").and_then(Value::as_u64) != Some(1) {
        return Some(Err(invalid()));
    }
    let Some(Value::Array(entries)) = root.remove(if sing { "outbounds" } else { "servers" })
    else {
        return Some(Err(invalid()));
    };
    if entries.is_empty() || entries.len() > LIMIT {
        return Some(Err(invalid()));
    }
    let total = entries.len();
    let proxies: Vec<_> = entries
        .into_iter()
        .filter_map(|item| {
            let Value::Object(map) = item else {
                return None;
            };
            outbound(map, sip)
        })
        .collect();
    if proxies.is_empty() {
        return Some(Err(invalid()));
    }
    let skipped = total - proxies.len();
    Some(encode(proxies, skipped))
}

fn clean(value: &str) -> bool {
    value.len() <= 65536 && !value.chars().any(char::is_control)
}

fn string(map: &mut Object, key: &str) -> Option<String> {
    match map.remove(key) {
        None => Some(String::new()),
        Some(Value::String(s)) if clean(&s) => Some(s),
        _ => None,
    }
}

fn required(map: &mut Object, key: &str) -> Option<String> {
    string(map, key).filter(|s| !s.is_empty())
}

fn flag(map: &mut Object, key: &str) -> Option<bool> {
    match map.remove(key) {
        None => Some(false),
        Some(Value::Bool(v)) => Some(v),
        _ => None,
    }
}

fn object(map: &mut Object, key: &str) -> Option<Object> {
    match map.remove(key) {
        None => Some(Object::new()),
        Some(Value::Object(v)) => Some(v),
        _ => None,
    }
}

fn add(q: &mut Params, key: &str, value: String) {
    if !value.is_empty() {
        q.insert(key.to_string(), value);
    }
}

fn tls(mut tls: Object, kind: &str, server: &str, q: &mut Params) -> Option<()> {
    if !flag(&mut tls, "enabled")? {
        return (tls.is_empty()
            && !matches!(
                kind,
                "trojan" | "anytls" | "hysteria2" | "hysteria" | "tuic"
            ))
        .then_some(());
    }
    if flag(&mut tls, "insecure")? || flag(&mut tls, "disable_sni")? {
        return None;
    }
    let sni = string(&mut tls, "server_name")?;
    if kind == "http" {
        if !sni.is_empty() && !sni.eq_ignore_ascii_case(server) {
            return None;
        }
        add(q, "tls", "true".into());
    } else {
        add(q, "sni", sni);
    }
    if let Some(value) = tls.remove("alpn") {
        let list = match value {
            Value::Array(values) => values,
            Value::String(s) => vec![Value::String(s)],
            _ => return None,
        };
        let mut protocols = Vec::new();
        for v in &list {
            let s = v.as_str()?;
            if s.is_empty() || s.len() > 255 || !clean(s) || s.contains(',') {
                return None;
            }
            protocols.push(s);
        }
        if kind == "trojan" && !protocols.is_empty() {
            return None;
        }
        add(q, "alpn", protocols.join(","));
    }
    let mut utls = object(&mut tls, "utls")?;
    if flag(&mut utls, "enabled")? {
        if !matches!(kind, "vless" | "vmess" | "anytls") {
            return None;
        }
        add(q, "fp", required(&mut utls, "fingerprint")?);
    }
    let mut reality = object(&mut tls, "reality")?;
    if flag(&mut reality, "enabled")? {
        if kind != "vless" {
            return None;
        }
        add(q, "security", "reality".into());
        add(q, "pbk", required(&mut reality, "public_key")?);
        add(q, "sid", string(&mut reality, "short_id")?);
    } else if matches!(kind, "vless" | "vmess" | "trojan") {
        add(q, "security", "tls".into());
    }
    (tls.is_empty() && reality.is_empty() && utls.is_empty()).then_some(())
}

fn transport_options(mut opts: Object, q: &mut Params) -> Option<()> {
    let net = required(&mut opts, "type")?;
    match net.as_str() {
        "ws" => {
            let headers = object(&mut opts, "headers")?;
            if headers.len() > 1 {
                return None;
            }
            for (name, value) in headers {
                if !name.eq_ignore_ascii_case("host") {
                    return None;
                }
                let host = match &value {
                    Value::String(s) => s,
                    Value::Array(a) if a.len() == 1 => a[0].as_str()?,
                    _ => return None,
                };
                if !clean(host) {
                    return None;
                }
                add(q, "host", host.to_owned());
            }
            add(q, "path", string(&mut opts, "path")?);
        }
        "grpc" => add(q, "servicename", string(&mut opts, "service_name")?),
        "httpupgrade" => {
            add(q, "host", string(&mut opts, "host")?);
            add(q, "path", string(&mut opts, "path")?);
        }
        _ => return None,
    }
    add(q, "type", net);
    opts.is_empty().then_some(())
}

fn outbound(mut map: Object, sip: bool) -> Option<ProxyConfig> {
    let protocol = if sip {
        map.remove("id");
        "shadowsocks".to_string()
    } else {
        required(&mut map, "type")?
    };
    let kind = match protocol.as_str() {
        "shadowsocks" => "ss",
        "socks" => "socks5",
        "http" | "vmess" | "vless" | "trojan" | "hysteria2" | "anytls" | "tuic" | "hysteria" => {
            &protocol
        }
        _ => return None,
    };
    let name = string(&mut map, if sip { "remarks" } else { "tag" })?;
    let server = required(&mut map, "server")?;
    let mut q = Params::new();
    let hopping = if matches!(kind, "hysteria2" | "hysteria") && map.contains_key("server_ports") {
        let entries = match map.remove("server_ports")? {
            Value::String(s) => vec![Value::String(s)],
            Value::Array(a) => a,
            _ => return None,
        };
        let mut ranges = Vec::new();
        for entry in &entries {
            let s = entry.as_str()?;
            if !s.bytes().all(|b| b.is_ascii_digit() || b == b':') || s.matches(':').count() > 1 {
                return None;
            }
            ranges.push(s.replace(':', "-"));
        }
        let spec = ranges.join(",");
        hopping_port(&spec)?;
        add(&mut q, "hop-interval", string(&mut map, "hop_interval")?);
        spec
    } else {
        String::new()
    };
    let port = match map.remove("server_port").unwrap_or(Value::Null) {
        Value::Null if !hopping.is_empty() => hopping_port(&hopping)?,
        Value::Number(n) => u16::try_from(n.as_u64()?).ok()?,
        Value::String(s) => s.parse().ok()?,
        _ => return None,
    };
    let n = node(kind, name, &server, port)?;
    let auth = match kind {
        "ss" => {
            let method = required(&mut map, "method")?;
            if method.contains(':') {
                return None;
            }
            let plugin = string(&mut map, "plugin")?;
            let opts = string(&mut map, "plugin_opts")?;
            if plugin.contains(';') || (plugin.is_empty() && !opts.is_empty()) {
                return None;
            }
            if !plugin.is_empty() {
                add(&mut q, "plugin", format!("{plugin};{opts}"));
            }
            format!("{}:{}", method, required(&mut map, "password")?)
        }
        "socks5" | "http" => {
            if kind == "socks5" && !matches!(string(&mut map, "version")?.as_str(), "" | "5") {
                return None;
            }
            let u = string(&mut map, "username")?;
            let p = string(&mut map, "password")?;
            if u.contains(':') || u.is_empty() != p.is_empty() {
                return None;
            }
            if u.is_empty() {
                String::new()
            } else {
                format!("{u}:{p}")
            }
        }
        "vmess" | "vless" => {
            if kind == "vmess" {
                if map.remove("alter_id").is_some_and(|v| v != 0) {
                    return None;
                }
                add(&mut q, "encryption", string(&mut map, "security")?);
            } else {
                add(&mut q, "flow", string(&mut map, "flow")?);
            }
            required(&mut map, "uuid")?
        }
        "tuic" => {
            add(
                &mut q,
                "congestion-controller",
                string(&mut map, "congestion_control")?,
            );
            add(
                &mut q,
                "udp-relay-mode",
                string(&mut map, "udp_relay_mode")?,
            );
            if flag(&mut map, "zero_rtt_handshake")? {
                add(&mut q, "reduce-rtt", "true".into());
            }
            if flag(&mut map, "udp_over_stream")? {
                if q.contains_key("udp-relay-mode") {
                    return None;
                }
                add(&mut q, "udp-over-stream", "true".into());
            }
            add(&mut q, "heartbeat", string(&mut map, "heartbeat")?);
            format!(
                "{}:{}",
                required(&mut map, "uuid")?,
                required(&mut map, "password")?
            )
        }
        "hysteria" => {
            for (key, alias) in [("up", "up_mbps"), ("down", "down_mbps")] {
                let val = if let Some(v) = map.remove(alias) {
                    v.as_u64()?.to_string()
                } else {
                    required(&mut map, key)?
                };
                add(&mut q, key, val);
            }
            add(&mut q, "obfs", string(&mut map, "obfs")?);
            add(&mut q, "auth-base64", string(&mut map, "auth")?);
            for (source, key) in [
                ("recv_window_conn", "recv-window-conn"),
                ("recv_window", "recv-window"),
            ] {
                if let Some(v) = map.remove(source) {
                    add(&mut q, key, v.as_u64()?.to_string());
                }
            }
            if flag(&mut map, "disable_mtu_discovery")? {
                add(&mut q, "disable-mtu-discovery", "true".into());
            }
            string(&mut map, "auth_str")?
        }
        "trojan" | "hysteria2" | "anytls" => required(&mut map, "password")?,
        _ => return None,
    };
    if !sip {
        if !matches!(kind, "ss" | "socks5") {
            tls(object(&mut map, "tls")?, kind, &server, &mut q)?;
        }
        if map.contains_key("transport") {
            transport_options(object(&mut map, "transport")?, &mut q)?;
        }
        if kind == "hysteria2" && map.contains_key("obfs") {
            let mut obfs = object(&mut map, "obfs")?;
            add(&mut q, "obfs", required(&mut obfs, "type")?);
            add(&mut q, "obfs-password", required(&mut obfs, "password")?);
            if !obfs.is_empty() {
                return None;
            }
        }
        if kind != "http" {
            match map.remove("network") {
                None if kind == "socks5" => add(&mut q, "udp", "true".into()),
                None => {}
                Some(Value::String(s)) if s == "tcp" => add(&mut q, "udp", "false".into()),
                Some(Value::Array(a)) if a == [json!("tcp")] => add(&mut q, "udp", "false".into()),
                Some(Value::Array(a))
                    if a.len() == 2 && a.contains(&json!("tcp")) && a.contains(&json!("udp")) =>
                {
                    add(&mut q, "udp", "true".into())
                }
                _ => return None,
            }
        }
        let mut multiplex = object(&mut map, "multiplex")?;
        if flag(&mut multiplex, "enabled")? || !multiplex.is_empty() {
            return None;
        }
    }
    // In particular, never turn a chained outbound with a detour into a
    // standalone connection, or discard an unsupported TLS requirement.
    if !map.is_empty() {
        return None;
    }
    configure(n, kind, auth, &q, &hopping)
}
