use super::*;

// A bare numeric heartbeat-interval is in milliseconds in Clash. sing-box
// heartbeat durations carry a unit and must never silently become milliseconds.
pub(super) fn duration_ms(s: &str) -> Option<u32> {
    let (digits, multiplier) = if let Some(v) = s.strip_suffix("ms") {
        (v, 1)
    } else if let Some(v) = s.strip_suffix('s') {
        (v, 1000)
    } else {
        (s.strip_suffix('m')?, 60_000)
    };
    digits.parse::<u32>().ok()?.checked_mul(multiplier)
}

pub(super) fn ssr(body: &str, fragment: String) -> Option<ProxyConfig> {
    let raw = base64_text(&decoded(body)?)?;
    if raw.chars().any(char::is_control) {
        return None;
    }
    let (head, query_text) = raw.split_once("/?").unwrap_or((&raw, ""));
    let mut parts = head.trim_end_matches('/').rsplitn(6, ':');
    let password = base64_text(parts.next()?)?;
    let obfs = parts.next()?;
    let cipher = parts.next()?;
    let protocol = parts.next()?;
    let port = parts.next()?.parse().ok()?;
    let host = parts.next()?;
    let mut params = query(query_text)?;
    let name = if let Some(s) = params.remove("remarks") {
        base64_text(&s)?
    } else {
        fragment
    };
    let mut n = node("ssr", name, host, port)?;
    for (k, v) in [
        ("password", password.as_str()),
        ("obfs", obfs),
        ("cipher", cipher),
        ("protocol", protocol),
    ] {
        field(&mut n.details, k, v);
    }
    for (k, v) in params {
        match k.as_str() {
            "obfsparam" | "protoparam" => {
                let value = base64_text(&v)?;
                field(
                    &mut n.details,
                    if k == "obfsparam" {
                        "obfs-param"
                    } else {
                        "protocol-param"
                    },
                    &value,
                );
            }
            "group" => {}
            "uot" if v == "0" => {}
            "udpport" if v == "0" || v == port.to_string() => {}
            _ => return None,
        }
    }
    crate::compat::valid(&n).then_some(n)
}

pub(super) fn configure(
    mut n: ProxyConfig,
    scheme: &str,
    auth: String,
    q: &Params,
    hopping: &str,
) -> Option<ProxyConfig> {
    let tuic = n.proxy_type == "tuic";
    let f = &mut n.details;
    let mut seen = std::collections::HashSet::new();
    let mut version = None;
    for (key, value) in q {
        let key = match key.as_str() {
            "peer" | "servername" => "sni",
            "congestion_control" | "congestion-control" | "congestion_controller" => {
                "congestion-controller"
            }
            "udp_relay_mode" => "udp-relay-mode",
            "upmbps" | "up_mbps" => "up",
            "downmbps" | "down_mbps" => "down",
            "mport" => "ports",
            "pinsha256" => "fingerprint",
            "auth" if !tuic => "auth-str",
            "zero_rtt_handshake" | "reduce_rtt" => "reduce-rtt",
            "fast_open" => "fast-open",
            "disable_sni" => "disable-sni",
            "allowinsecure" | "allow_insecure" | "insecure" | "skipcertverify"
            | "skip_cert_verify" => "skip-cert-verify",
            "heartbeat_interval" => "heartbeat-interval",
            "udp_over_stream" => "udp-over-stream",
            "disable_mtu_discovery" => "disable-mtu-discovery",
            s => s,
        };
        if !seen.insert(key) {
            return None;
        }
        match key {
            "skip-cert-verify" | "disable-sni"
                if matches!(value.as_str(), "0" | "false" | "no") => {}
            "sni" => field(f, key, value),
            "alpn" => alpn(f, value),
            "fingerprint" => field(f, key, &value.replace(':', "")),
            "version" if tuic => version = Some(value.as_str()),
            "congestion-controller" | "udp-relay-mode" | "token" if tuic => field(f, key, value),
            "udp" | "fast-open" | "reduce-rtt" | "udp-over-stream" | "disable-mtu-discovery" => {
                let b = match value.as_str() {
                    "1" | "true" => true,
                    "0" | "false" => false,
                    _ => return None,
                };
                f.insert(key.into(), json!(b));
            }
            "heartbeat" if tuic => {
                if !seen.insert("heartbeat-interval") {
                    return None;
                }
                f.insert("heartbeat-interval".into(), json!(duration_ms(value)?));
            }
            "heartbeat-interval"
            | "request-timeout"
            | "max-open-streams"
            | "max-udp-relay-packet-size"
                if tuic =>
            {
                f.insert(key.into(), json!(value.parse::<u32>().ok()?));
            }
            "auth-str" | "obfs" | "protocol" | "up" | "down" if !tuic => field(f, key, value),
            "auth-base64" if !tuic => field(f, "auth", &STANDARD.encode(decode64(value)?)),
            "recv-window" | "recv-window-conn" => {
                f.insert(key.into(), json!(value.parse::<u32>().ok()?));
            }
            "ports" if !tuic => {
                if !hopping.is_empty() && hopping != value {
                    return None;
                }
                hopping_port(value)?;
                field(f, key, value);
            }
            "hop-interval" if !tuic => {
                f.insert(
                    key.into(),
                    json!(value
                        .strip_suffix('s')
                        .unwrap_or(value)
                        .parse::<u32>()
                        .ok()?),
                );
            }
            _ => return None,
        }
    }
    if tuic {
        if let Some((id, pass)) = auth.split_once(':') {
            if version.is_some_and(|v| v != "5") || scheme == "tuic-v4" {
                return None;
            }
            field(f, "uuid", id);
            field(f, "password", pass);
        } else {
            if version.is_some_and(|v| v != "4") || scheme == "tuic-v5" {
                return None;
            }
            if !auth.is_empty() {
                if f.contains_key("token") || (version != Some("4") && scheme != "tuic-v4") {
                    return None;
                }
                field(f, "token", &auth);
            }
        }
    } else {
        if !auth.is_empty() {
            if f.contains_key("auth-str") {
                return None;
            }
            field(f, "auth-str", &auth);
        }
        if !hopping.is_empty() {
            hopping_port(hopping)?;
            field(f, "ports", hopping);
        }
    }
    crate::compat::valid(&n).then_some(n)
}
