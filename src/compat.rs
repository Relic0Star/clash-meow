//! Local protocol bridge for static outbounds not implemented by Meow.
//! A session has one ephemeral SS2022 listener and a separate, random identity
//! per outbound. The helper has no public port, REST API, TUN or direct fallback.
use crate::config::{Config, ProxyConfig};
use anyhow::{ensure, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    net::IpAddr,
    sync::Arc,
};

mod process;
mod routes;

const CIPHER: &str = "2022-blake3-aes-128-gcm";
const BAD: &str = "TUIC、SSR 或 Hysteria 兼容节点启动失败，请检查协议和参数";

pub fn kind(s: &str) -> bool {
    matches!(s, "tuic" | "hysteria" | "ssr")
}
pub fn needed(c: &Config) -> bool {
    c.proxies.iter().flatten().any(|n| kind(&n.proxy_type))
}

fn bandwidth(value: &Value) -> bool {
    if let Some(n) = value.as_u64() {
        return (1..=1_000_000).contains(&n);
    }
    let Some(s) = value.as_str().filter(|s| s.len() <= 32) else {
        return false;
    };
    let n = s.trim_start_matches(|c: char| c.is_ascii_digit());
    let digits = &s[..s.len() - n.len()];
    digits
        .parse::<u32>()
        .is_ok_and(|v| (1..=1_000_000).contains(&v) && (n.trim_start() != "bps" || v >= 8))
        && (n.is_empty() || !n.trim().is_empty())
        && matches!(
            n.trim_start(),
            "" | "bps" | "Bps" | "Kbps" | "KBps" | "Mbps" | "MBps" | "Gbps" | "GBps"
        )
}

// Validate again when preparing the typed runtime document. The service only
// accepts native nodes. No file paths, plugins or executable commands pass through.
pub fn valid(n: &ProxyConfig) -> bool {
    let ty = n.proxy_type.as_str();
    let d = &n.details;
    let string = |key: &str| d.get(key).and_then(Value::as_str).unwrap_or("");
    let host = string("server");
    if !kind(ty)
        || host.is_empty()
        || host.len() > 255
        || (host.parse::<IpAddr>().is_err()
            && (host.contains(['/', '\\', ':', '?', '#', '@', '%'])
                || host.chars().any(char::is_whitespace)
                || url::Host::parse(host).is_err()))
        || !d
            .get("port")
            .and_then(Value::as_u64)
            .is_some_and(|v| (1..=65535).contains(&v))
    {
        return false;
    }
    for (k, v) in d {
        let k = k.as_str();
        let s = v.as_str().unwrap_or("");
        let safe = |s: &str| s.len() <= 8192 && !s.chars().any(char::is_control);
        if v.is_string() && !safe(s) {
            return false;
        }
        let ok = match k {
            "server" | "port" => true,
            "udp" | "tfo" => v.is_boolean(),
            "password" if ty != "hysteria" => v.is_string(),
            "cipher" | "protocol-param" | "obfs-param" if ty == "ssr" => v.is_string(),
            "protocol" | "obfs" if ty != "tuic" => v.is_string(),
            "sni" | "servername" if ty != "ssr" => v.is_string(),
            "ip-version" => matches!(s, "dual" | "ipv4" | "ipv6" | "ipv4-prefer" | "ipv6-prefer"),
            "alpn" if ty != "ssr" => v.as_array().is_some_and(|l| {
                !l.is_empty()
                    && l.len() <= 16
                    && l.iter().all(|s| {
                        s.as_str()
                            .is_some_and(|s| !s.is_empty() && s.len() <= 255 && safe(s))
                    })
            }),
            "fingerprint" if ty != "ssr" => {
                let pin = s.replace(':', "");
                pin.len() == 64 && pin.bytes().all(|b| b.is_ascii_hexdigit())
            }
            "skip-cert-verify" | "disable-sni" if ty != "ssr" => v == false,
            "fast-open" | "disable-mtu-discovery" if ty != "ssr" => v.is_boolean(),
            "recv-window-conn" | "recv-window" if ty != "ssr" => {
                v.as_u64().is_some_and(|i| i <= 268435456)
            }
            "uuid" | "token" if ty == "tuic" => v.is_string(),
            "ip" if ty == "tuic" => s.parse::<IpAddr>().is_ok(),
            "udp-relay-mode" if ty == "tuic" => matches!(s, "native" | "quic"),
            "congestion-controller" if ty == "tuic" => matches!(s, "cubic" | "bbr" | "new_reno"),
            "reduce-rtt" | "udp-over-stream" if ty == "tuic" => v.is_boolean(),
            "heartbeat-interval" | "request-timeout" if ty == "tuic" => {
                v.as_u64().is_some_and(|i| (1..=3600000).contains(&i))
            }
            "max-udp-relay-packet-size"
            | "max-open-streams"
            | "cwnd"
            | "max-datagram-frame-size"
                if ty == "tuic" =>
            {
                v.as_u64().is_some_and(|i| (1..=65535).contains(&i))
            }
            "up" | "down" if ty == "hysteria" => bandwidth(v),
            "auth-str" if ty == "hysteria" => v.is_string(),
            "auth" if ty == "hysteria" => v.is_string() && STANDARD.decode(s).is_ok(),
            "ports" if ty == "hysteria" => crate::api::links::hopping_port(s).is_some(),
            "hop-interval" if ty == "hysteria" => {
                v.as_u64().is_some_and(|i| (5..=86400).contains(&i))
            }
            _ => false,
        };
        if !ok {
            return false;
        }
    }
    if d.contains_key("servername")
        && d.contains_key("sni")
        && string("servername") != string("sni")
    {
        return false;
    }
    match ty {
        "tuic" => {
            if !string("token").is_empty() {
                return !d.contains_key("uuid") && !d.contains_key("password");
            }
            let id = string("uuid");
            !d.contains_key("token")
                && !string("password").is_empty()
                && id.len() == 36
                && id.bytes().enumerate().all(|(i, b)| {
                    if matches!(i, 8 | 13 | 18 | 23) {
                        b == b'-'
                    } else {
                        b.is_ascii_hexdigit()
                    }
                })
        }
        "ssr" => {
            !string("password").is_empty()
                && matches!(
                    string("cipher"),
                    "aes-128-cfb"
                        | "aes-192-cfb"
                        | "aes-256-cfb"
                        | "aes-128-ctr"
                        | "aes-192-ctr"
                        | "aes-256-ctr"
                        | "chacha20"
                        | "chacha20-ietf"
                        | "xchacha20"
                        | "rc4-md5"
                        | "none"
                )
                && matches!(
                    string("protocol"),
                    "origin"
                        | "auth_sha1_v4"
                        | "auth_aes128_md5"
                        | "auth_aes128_sha1"
                        | "auth_chain_a"
                        | "auth_chain_b"
                )
                && matches!(
                    string("obfs"),
                    "plain"
                        | "http_simple"
                        | "http_post"
                        | "random_head"
                        | "tls1.2_ticket_auth"
                        | "tls1.2_ticket_fastauth"
                )
        }
        "hysteria" => {
            d.contains_key("up")
                && d.contains_key("down")
                && !(d.contains_key("auth") && d.contains_key("auth-str"))
                && matches!(string("protocol"), "" | "udp" | "wechat-video" | "faketcp")
        }
        _ => false,
    }
}

fn key() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("无法生成本机连接密钥"))?;
    Ok(STANDARD.encode(bytes))
}

// Meow owns the TUN routes. Pin the companion's external sockets to the
// physical default gateway so they cannot loop back through the Meow TUN.
fn default_adapter(v6: bool) -> Option<String> {
    use windows::Win32::{
        NetworkManagement::{IpHelper::*, Ndis::IfOperStatusUp},
        Networking::WinSock::{AF_INET, AF_INET6},
    };
    let family = if v6 { AF_INET6 } else { AF_INET };
    let mut table = std::ptr::null_mut();
    // SAFETY: the table is valid up to NumEntries until FreeMibTable.
    unsafe {
        GetIpForwardTable2(family, &mut table).ok().ok()?;
        if table.is_null() {
            return None;
        }
        let rows = std::slice::from_raw_parts(
            std::ptr::addr_of!((*table).Table).cast::<MIB_IPFORWARD_ROW2>(),
            (*table).NumEntries as usize,
        );
        let best = rows
            .iter()
            .filter(|r| {
                r.DestinationPrefix.PrefixLength == 0
                    && !r.Loopback.as_bool()
                    && r.ValidLifetime > 0
            })
            .filter_map(|r| {
                let mut row = MIB_IF_ROW2 {
                    InterfaceIndex: r.InterfaceIndex,
                    ..Default::default()
                };
                GetIfEntry2(&mut row).ok().ok()?;
                if row.OperStatus != IfOperStatusUp
                    || row.InterfaceAndOperStatusFlags._bitfield & 1 == 0
                {
                    return None;
                }
                let mut ip = MIB_IPINTERFACE_ROW {
                    Family: family,
                    InterfaceIndex: r.InterfaceIndex,
                    ..Default::default()
                };
                GetIpInterfaceEntry(&mut ip).ok().ok()?;
                let len = row.Alias.iter().position(|&w| w == 0)?;
                Some((
                    r.Metric.saturating_add(ip.Metric),
                    String::from_utf16_lossy(&row.Alias[..len]),
                ))
            })
            .min_by_key(|x| x.0);
        FreeMibTable(table.cast());
        best.map(|(_, s)| s)
    }
}

type Fields = BTreeMap<String, Value>;

// Keep display names and positional helper names out of the remote identity.
fn outbounds(nodes: &mut [ProxyConfig]) -> Result<Vec<Fields>> {
    let mut proxies = Vec::new();
    for n in nodes.iter_mut().filter(|n| kind(&n.proxy_type)) {
        ensure!(valid(n), BAD);
        let mut remote = std::mem::take(&mut n.details);
        if let Some(sni) = remote.remove("servername") {
            remote.insert("sni".into(), sni);
        }
        if let Some(pin) = remote.get_mut("fingerprint") {
            *pin = json!(pin
                .as_str()
                .unwrap_or_default()
                .replace(':', "")
                .to_ascii_lowercase());
        }
        for k in ["up", "down"] {
            if let Some(v) = remote.get_mut(k).filter(|v| v.is_number()) {
                *v = Value::String(v.to_string());
            }
        }
        remote.insert("type".into(), json!(n.proxy_type));
        proxies.push(remote);
    }
    Ok(proxies)
}

type Identity = [u8; 32];

fn identities(proxies: &[Fields]) -> Result<Vec<Identity>> {
    proxies
        .iter()
        .map(|remote| {
            let mut hash = Sha256::new();
            serde_json::to_writer(&mut hash, remote)?;
            Ok(hash.finalize().into())
        })
        .collect()
}

// Map each occurrence to exactly one existing listener identity. Two entries
// with identical transport settings still retain separate local credentials.
fn matching_bindings<'a>(
    previous: &[Identity],
    bindings: &'a [Fields],
    next: &[Identity],
) -> Option<Vec<&'a Fields>> {
    if previous.len() != next.len() || bindings.len() != next.len() {
        return None;
    }
    if previous == next {
        return Some(bindings.iter().collect());
    }
    let mut available = HashMap::<_, Vec<_>>::with_capacity(previous.len());
    for (id, binding) in previous.iter().zip(bindings).rev() {
        available.entry(id).or_default().push(binding);
    }
    next.iter().map(|id| available.get_mut(id)?.pop()).collect()
}

fn document(mut proxies: Vec<Fields>, port: u16) -> Result<(Value, Vec<Fields>)> {
    let master = key()?;
    let mut users = serde_json::Map::new();
    let mut rules = Vec::with_capacity(proxies.len() + 1);
    let mut bindings = Vec::with_capacity(proxies.len());
    for (i, remote) in proxies.iter_mut().enumerate() {
        remote.insert("name".into(), json!(format!("out{i}")));
        let secret = key()?;
        let udp = remote.get("udp").and_then(Value::as_bool).unwrap_or(true);
        users.insert(format!("cm{i}"), json!(secret));
        rules.push(format!("IN-USER,cm{i},out{i}"));
        bindings.push(Fields::from([
            ("server".into(), json!("127.0.0.1")),
            ("port".into(), json!(port)),
            ("cipher".into(), json!(CIPHER)),
            ("password".into(), json!(format!("{master}:{secret}"))),
            ("udp".into(), json!(udp)),
        ]));
    }
    rules.push("MATCH,REJECT".to_owned());
    let mut doc = json!({
        "allow-lan":false,"mode":"rule","log-level":"silent","ipv6":true,"find-process-mode":"off",
        "profile":{"store-selected":false,"store-fake-ip":false},"geodata-loader":"memconservative",
        "listeners":[{"name":"meow-local","type":"shadowsocks","listen":"127.0.0.1","port":port,
         "udp":true,"cipher":CIPHER,"password":master,"users":users}],"rules":rules
    });
    doc["proxies"] = Value::Array(
        proxies
            .into_iter()
            .map(|p| Value::Object(p.into_iter().collect()))
            .collect(),
    );
    Ok((doc, bindings))
}

fn bind<'a>(
    nodes: &mut [ProxyConfig],
    bindings: impl IntoIterator<Item = &'a Fields>,
) -> Result<()> {
    let mut next = bindings.into_iter();
    for n in nodes.iter_mut().filter(|n| kind(&n.proxy_type)) {
        n.details = next.next().ok_or_else(|| anyhow::anyhow!(BAD))?.clone();
        n.proxy_type = "ss".into();
    }
    ensure!(next.next().is_none(), BAD);
    Ok(())
}

struct Session {
    identities: Vec<Identity>,
    bindings: Vec<Fields>,
    worker: process::Worker,
    image: Arc<process::Image>,
}

// Hold the previous session until the controller and the on-disk commit have
// both succeeded. Discarding a staged reload must only stop its own child.
#[derive(Clone)]
pub(crate) struct Bridge(Arc<Session>);
impl Bridge {
    pub fn warning(&self) -> Option<&'static str> {
        self.0.worker.warning()
    }

    pub fn prepare(config: &mut Config, previous: Option<&Self>) -> Result<Option<Self>> {
        let nodes = config.proxies.as_deref_mut().unwrap_or_default();
        let proxies = outbounds(nodes)?;
        if proxies.is_empty() {
            return Ok(None);
        }
        let identities = identities(&proxies)?;
        if let Some(old) = previous.filter(|s| s.warning().is_none()) {
            if let Some(bindings) =
                matching_bindings(&old.0.identities, &old.0.bindings, &identities)
            {
                bind(nodes, bindings)?;
                return Ok(Some(old.clone()));
            }
        }
        let image = match previous {
            Some(old) => old.0.image.clone(),
            None => Arc::new(process::Image::extract()?),
        };
        let sockets = process::reserve()?;
        let port = sockets.0.local_addr()?.port();
        let (data, bindings) = document(proxies, port)?;
        bind(nodes, &bindings)?;
        let worker = process::Worker::start(image.clone(), data, sockets)?;
        Ok(Some(Self(Arc::new(Session {
            identities,
            bindings,
            worker,
            image,
        }))))
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reorder_preserves_duplicates_and_invalidates_changed_credentials() {
        let make = |token: &str| -> ProxyConfig {
            serde_json::from_value(json!({"name":"demo","type":"tuic","server":"127.0.0.1",
                "port":443,"token":token}))
            .unwrap()
        };
        let mut nodes = vec![make("a"), make("b"), make("a")];
        let proxies = outbounds(&mut nodes).unwrap();
        let ids = identities(&proxies).unwrap();
        let (doc, bindings) = document(proxies, 12345).unwrap();
        assert_eq!(doc["proxies"][2]["name"], "out2");
        assert_eq!(ids[0], ids[2]);
        assert_ne!(ids[0], ids[1]);
        let mut changed = vec![make("b"), make("a"), make("a")];
        changed[0].name = "renamed".into();
        let next = identities(&outbounds(&mut changed).unwrap()).unwrap();
        let mapped = matching_bindings(&ids, &bindings, &next).unwrap();
        bind(&mut changed, mapped).unwrap();
        for (node, original) in changed.iter().zip([1, 0, 2]) {
            assert_eq!(node.details, bindings[original]);
        }
        assert_ne!(
            changed[1].details["password"],
            changed[2].details["password"]
        );
        assert!(matching_bindings(&ids, &bindings, &[ids[0], ids[1], ids[1]]).is_none());
        assert!(matching_bindings(&ids, &bindings, &ids[..2]).is_none());
        let mut rotated = vec![make("a"), make("b"), make("new-token")];
        let next = identities(&outbounds(&mut rotated).unwrap()).unwrap();
        assert!(matching_bindings(&ids, &bindings, &next).is_none());
    }

    #[test]
    fn bridge_isolates_users_and_preserves_native_nodes() {
        let mut nodes: Vec<ProxyConfig> = serde_json::from_value(json!([
            {"name":"A,REJECT","type":"tuic","server":"127.0.0.1","port":443,"token":"token-a"},
            {"name":"B","type":"hysteria","server":"::1","port":443,"up":10,"down":20,"auth-str":"secret-b"},
            {"name":"C","type":"socks5","server":"127.0.0.1","port":1080}
        ])).unwrap();
        let (doc, bindings) = document(outbounds(&mut nodes).unwrap(), 12345).unwrap();
        bind(&mut nodes, &bindings).unwrap();
        assert_eq!(
            doc["rules"],
            json!(["IN-USER,cm0,out0", "IN-USER,cm1,out1", "MATCH,REJECT"])
        );
        assert_eq!(doc["listeners"].as_array().unwrap().len(), 1);
        assert_eq!(doc["listeners"][0]["listen"], "127.0.0.1");
        assert_eq!(nodes[0].name, "A,REJECT");
        assert_eq!(nodes[0].details["port"], nodes[1].details["port"]);
        assert_ne!(nodes[0].details["password"], nodes[1].details["password"]);
        assert_eq!(nodes[2].proxy_type, "socks5");
        let local = serde_json::to_string(&nodes).unwrap();
        assert!(!local.contains("secret-b") && !local.contains("token-a"));
        assert!(Bridge::prepare(&mut Config::default(), None)
            .unwrap()
            .is_none());
    }
}
