//! Optional hints for nodes without a recognizable display name. Never send
//! server addresses to the browser, resolve hostnames or contact a GeoIP API.
use crate::config::ProxyConfig;
use maxminddb::{PathElement::Key, Reader};
use std::{
    collections::HashMap,
    net::IpAddr,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::SystemTime,
};

#[derive(Default)]
pub(super) struct Cache {
    modified: Option<SystemTime>,
    countries: HashMap<IpAddr, Option<String>>,
}

#[derive(Default)]
pub(super) struct Hints {
    labels: HashMap<String, String>,
    addresses: Vec<(String, IpAddr)>,
}

fn code(value: &str) -> Option<String> {
    let value = value.trim();
    ((2..=3).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_alphabetic()))
        .then(|| value.to_ascii_uppercase())
}

impl Hints {
    pub(super) fn collect(proxies: &[ProxyConfig]) -> Self {
        let mut result = Self::default();
        for p in proxies {
            if let Some(region) = ["country-code", "country_code", "country", "region"]
                .iter()
                .find_map(|key| code(p.details.get(*key)?.as_str()?))
            {
                result.labels.insert(p.name.clone(), region);
                continue;
            }
            let Some(server) = p.details.get("server").and_then(|v| v.as_str()) else {
                continue;
            };
            let server = server.trim().trim_matches(['[', ']']);
            if let Ok(ip) = server.parse::<IpAddr>() {
                if !ip.is_loopback()
                    && !ip.is_unspecified()
                    && !matches!(ip,IpAddr::V4(v) if v.is_private() || v.is_link_local())
                {
                    result.addresses.push((p.name.clone(), ip));
                }
            } else if let Some((label, _)) = server.split_once('.') {
                // Only accept a short location prefix, never the domain suffix.
                let prefix = label.split(['-', '_']).next().unwrap_or_default();
                if let Some(token) = code(prefix.trim_end_matches(|c: char| c.is_ascii_digit())) {
                    if !matches!(
                        token.as_str(),
                        "NS" | "SS"
                            | "WS"
                            | "IP"
                            | "GO"
                            | "TO"
                            | "IN"
                            | "IS"
                            | "IT"
                            | "MY"
                            | "ME"
                            | "AT"
                            | "AS"
                            | "NO"
                            | "DO"
                            | "BY"
                            | "SO"
                            | "ON"
                            | "UP"
                            | "TV"
                            | "IO"
                            | "AI"
                            | "ID"
                            | "AD"
                            | "CF"
                    ) {
                        result.labels.insert(p.name.clone(), token);
                    }
                }
            }
        }
        result
    }

    pub(super) async fn resolve(
        mut self,
        db: PathBuf,
        cache: Arc<Mutex<Cache>>,
    ) -> HashMap<String, String> {
        if self.addresses.is_empty() {
            return self.labels;
        }
        let addresses = self.addresses;
        let resolved = tokio::task::spawn_blocking(move || {
            let mut cache = cache.lock().ok()?;
            let modified = std::fs::metadata(&db).ok()?.modified().ok()?;
            if cache.modified != Some(modified) || cache.countries.len() > 8192 {
                cache.modified = Some(modified);
                cache.countries.clear();
            }
            // Only open the database for cache misses. Drop the file buffer
            // after the batch instead of retaining a second copy beside Meow.
            let reader = std::cell::OnceCell::new();
            let mut result = Vec::new();
            for (name, ip) in addresses {
                let found = cache.countries.entry(ip).or_insert_with(|| {
                    let database = reader
                        .get_or_init(|| Reader::open_readfile(&db).ok())
                        .as_ref()?;
                    database
                        .lookup(ip)
                        .ok()?
                        .decode_path::<String>(&[Key("country"), Key("iso_code")])
                        .ok()
                        .flatten()
                        // Some rule databases contain provider tags in this field.
                        .filter(|s| s.len() == 2 && s.bytes().all(|b| b.is_ascii_uppercase()))
                });
                if let Some(country) = found {
                    result.push((name, country.clone()))
                }
            }
            Some(result)
        })
        .await;
        if let Ok(Some(countries)) = resolved {
            self.labels.extend(countries)
        }
        self.labels
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn hints_do_not_expose_hosts_or_guess_at_private_ips() {
        let nodes: Vec<ProxyConfig> = serde_yaml::from_str(
            r#"
- {name: one, type: http, server: jp03.example.test}
- {name: two, type: http, server: us-1.example.test, country: sg}
- {name: three, type: http, server: 127.0.0.1}
- {name: four, type: http, server: example.jp}
- {name: five, type: http, server: 203.0.113.3}
- {name: six, type: http, server: '2001:db8::1'}
- {name: seven, type: http, server: 'ss01.example.test'}
- {name: eight, type: http, server: 'ws-04.example.test'}
- {name: nine, type: http, server: 'ws-04.example.test', country: SS}
"#,
        )
        .unwrap();
        let hints = Hints::collect(&nodes);
        assert_eq!(hints.addresses.len(), 2);
        let result = hints.resolve(PathBuf::new(), Default::default()).await;
        assert_eq!(result.len(), 3);
        assert_eq!(result["nine"], "SS");
        assert_eq!(result["one"], "JP");
        assert_eq!(result["two"], "SG");
    }
}
