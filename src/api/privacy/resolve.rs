//! Resolve a single selected proxy before installing any system filters.
//! The runtime profile and WFP always receive the same literal address.
use super::{IpAddr, Resolver};
use hickory_proto::{
    op::{Message, MessageType, OpCode, Query, ResponseCode},
    rr::{DNSClass, Name, RData, RecordType},
};
use std::time::Duration;

pub(super) fn hostname(raw: &str) -> Option<&str> {
    let host = raw.strip_suffix('.').unwrap_or(raw);
    let (_, suffix) = host.rsplit_once('.')?;
    (host.len() <= 253
        && suffix.as_bytes().first()?.is_ascii_alphabetic()
        && !["local", "localhost", "internal", "arpa"]
            .iter()
            .any(|s| suffix.eq_ignore_ascii_case(s))
        && host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        }))
    .then_some(host)
}

// A DNS answer must never turn a domain node into a local-network,
// Fake-IP, documentation or special-use exception.
pub(super) fn public_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let [a, b, c, _] = v.octets();
            a != 0
                && a < 224
                && !v.is_loopback()
                && !v.is_private()
                && !v.is_link_local()
                && !v.is_documentation()
                && !matches!(
                    (a, b, c),
                    (100, 64..=127, _) | (192, 0, 0) | (192, 88, 99) | (198, 18..=19, _)
                )
        }
        IpAddr::V6(v) => {
            let [a, b, ..] = v.segments();
            (0x2000..=0x3fff).contains(&a)
                && !matches!(
                    (a, b),
                    (0x2001, 0..=0x1ff | 0xdb8) | (0x2002, _) | (0x3fff, 0..=0xfff)
                )
        }
    }
}

fn answer(query: &Query, bytes: &[u8]) -> Option<IpAddr> {
    let msg = Message::from_vec(bytes).ok()?;
    let meta = &msg.metadata;
    if meta.id != 0
        || meta.message_type != MessageType::Response
        || meta.op_code != OpCode::Query
        || meta.truncation
        || meta.response_code != ResponseCode::NoError
        || msg.queries.as_slice() != std::slice::from_ref(query)
    {
        return None;
    }
    let mut owner = query.name();
    for _ in 0..=12 {
        let mut alias = None;
        for rr in &msg.answers {
            if rr.dns_class != DNSClass::IN || rr.name != *owner {
                continue;
            }
            let ip = match &rr.data {
                RData::CNAME(name) => {
                    alias = Some(&name.0);
                    continue;
                }
                RData::A(v) if query.query_type() == RecordType::A => IpAddr::V4(v.0),
                RData::AAAA(v) if query.query_type() == RecordType::AAAA => IpAddr::V6(v.0),
                _ => continue,
            };
            if public_address(ip) {
                return Some(ip);
            }
        }
        owner = alias?;
    }
    None
}

async fn lookup(
    dns: Resolver,
    client: &reqwest::Client,
    name: &Name,
    ty: RecordType,
) -> Option<IpAddr> {
    let mut request = Message::new(0, MessageType::Query, OpCode::Query);
    request.metadata.recursion_desired = true;
    let q = Query::query(name.clone(), ty);
    request.add_query(q.clone());
    const MIME: &str = "application/dns-message";
    let mut res = client
        .post(dns.url())
        .header("Content-Type", MIME)
        .header("Accept", MIME)
        .body(request.to_vec().ok()?)
        .send()
        .await
        .ok()?;
    if res.status() != reqwest::StatusCode::OK
        || !res
            .headers()
            .get(reqwest::header::CONTENT_TYPE)?
            .to_str()
            .ok()?
            .split(';')
            .next()?
            .trim()
            .eq_ignore_ascii_case(MIME)
    {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = res.chunk().await.ok()? {
        if chunk.len() > 65535 - bytes.len() {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    answer(&q, &bytes)
}

pub(super) async fn selected(dns: Resolver, host: &str, family: &str) -> Option<IpAddr> {
    use RecordType::{A, AAAA};
    let name = Name::from_ascii(format!("{}.", hostname(host)?)).ok()?;
    let client = reqwest::Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .min_tls_version(reqwest::tls::Version::TLS_1_2)
        .timeout(Duration::from_secs(4))
        .build()
        .ok()?;
    let priorities: &[RecordType] = match family {
        "ipv4" => &[A],
        "ipv6" => &[AAAA],
        "ipv6-prefer" => &[AAAA, A],
        "dual" | "ipv4-prefer" => &[A, AAAA],
        _ => return None,
    };
    for &ty in priorities {
        if let Some(ip) = lookup(dns, &client, &name, ty).await {
            return Some(ip);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use hickory_proto::rr::{
        rdata::{A, AAAA, CNAME},
        Record,
    };

    #[test]
    fn reject_lan_fake_ip_and_ambiguous_names() {
        for host in [
            "",
            "localhost",
            "office.local",
            "host.internal",
            "x.localhost",
            "a..b",
            "[::1]",
            "1.2.3.999",
            "host:443",
            "a.b/",
            "*.example.com",
            "a.example..",
        ] {
            assert!(hostname(host).is_none(), "{host}");
        }
        assert_eq!(hostname("node.example.com."), Some("node.example.com"));
        for ip in [
            "::",
            "::1",
            "::ffff:127.0.0.1",
            "192.168.0.2",
            "10.0.0.1",
            "172.16.0.2",
            "127.0.0.1",
            "100.64.0.1",
            "169.254.1.2",
            "198.18.0.5",
            "198.19.2.11",
            "224.0.0.1",
            "fd42:6d65:6f77:2::1",
            "fe80::1",
            "2001:db8::1",
            "192.0.2.1",
        ] {
            assert!(!public_address(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn require_matching_question_and_answer_owners() {
        let host = Name::from_ascii("node.example.").unwrap();
        let alias = Name::from_ascii("next.example.").unwrap();
        let q = Query::query(host.clone(), RecordType::A);
        let mut msg = Message::response(0, OpCode::Query);
        msg.add_query(q.clone());
        let addr = "9.9.9.9".parse().unwrap();
        msg.add_answer(Record::from_rdata(alias.clone(), 60, RData::A(A(addr))));
        let check = |msg: &Message| answer(&q, &msg.to_vec().unwrap());
        assert!(check(&msg).is_none());
        msg.add_answer(Record::from_rdata(
            host.clone(),
            60,
            RData::CNAME(CNAME(alias)),
        ));
        assert_eq!(check(&msg), Some(IpAddr::V4(addr)));
        msg.metadata.truncation = true;
        assert!(check(&msg).is_none());
        msg.metadata.truncation = false;
        msg.metadata.response_code = ResponseCode::ServFail;
        assert!(check(&msg).is_none());
        msg.metadata.response_code = ResponseCode::NoError;
        let v6 = Query::query(host.clone(), RecordType::AAAA);
        msg.queries = vec![v6.clone()];
        assert!(check(&msg).is_none());
        let addr = "2606:4700:4700::1111".parse().unwrap();
        msg.answers = vec![Record::from_rdata(host, 60, RData::AAAA(AAAA(addr)))];
        assert_eq!(answer(&v6, &msg.to_vec().unwrap()), Some(IpAddr::V6(addr)));
        assert!(answer(&v6, &[0; 7]).is_none());
    }

    #[tokio::test]
    #[ignore = "Explicit live DoH test, only sends example.com to the configured resolver"]
    async fn live_public_doh() {
        assert!(selected(Resolver::default(), "example.com", "ipv4")
            .await
            .is_some_and(|ip| ip.is_ipv4()));
        assert!(selected(Resolver::default(), "example.com", "ipv6")
            .await
            .is_some_and(|ip| ip.is_ipv6()));
    }
}
