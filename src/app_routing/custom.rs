use super::{process_name, process_predicate, Config, GAME};
use anyhow::{bail, ensure, Result};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, net::IpAddr};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    kind: String,
    value: String,
    pub target: String,
    pub enabled: bool,
}

fn valid_target(name: &str) -> bool {
    !name.is_empty()
        && name != GAME
        && name.trim() == name
        && !name.contains(',')
        && !name.chars().any(char::is_control)
}

pub fn targets(config: &Config) -> impl Iterator<Item = &str> {
    ["DIRECT", "REJECT", "GLOBAL"]
        .into_iter()
        .chain(
            config
                .proxy_groups
                .iter()
                .flatten()
                .map(|g| g.name.as_str()),
        )
        .chain(config.proxies.iter().flatten().map(|p| p.name.as_str()))
        .filter(|name| valid_target(name))
}

pub fn validate(rules: &mut [Rule]) -> Result<()> {
    ensure!(rules.len() <= 512, "最多添加 512 条自定义规则");
    for r in rules {
        ensure!(valid_target(&r.target), "请选择有效的规则目标");
        let value = r.value.trim();
        ensure!(
            !value.is_empty() && value.len() <= 1024 && !value.chars().any(char::is_control),
            "请输入有效的匹配内容"
        );
        r.value = match r.kind.as_str() {
            "DOMAIN" | "DOMAIN-SUFFIX" => {
                let host = value.strip_suffix('.').unwrap_or(value);
                let host = if r.kind == "DOMAIN-SUFFIX" {
                    host.strip_prefix("*.")
                        .or_else(|| host.strip_prefix('.'))
                        .unwrap_or(host)
                } else {
                    host
                };
                let Ok(url::Host::Domain(domain)) = url::Host::parse(host) else {
                    bail!("请输入有效的域名");
                };
                ensure!(
                    domain.len() <= 253
                        && domain.split('.').all(|s| !s.is_empty()
                            && s.len() <= 63
                            && !s.starts_with('-')
                            && !s.ends_with('-')
                            && s.bytes()
                                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')),
                    "请输入有效的域名"
                );
                domain
            }
            "DOMAIN-KEYWORD" => {
                ensure!(
                    value
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"-._".contains(&c)),
                    "请输入有效的域名关键词"
                );
                value.to_ascii_lowercase()
            }
            "PROCESS-NAME" => process_name(value)?,
            "IP-CIDR" => {
                let (ip, prefix) = value
                    .split_once('/')
                    .map_or((value, None), |(a, b)| (a, Some(b)));
                let Ok(ip) = ip.parse::<IpAddr>() else {
                    bail!("请输入有效的 IP 地址或网段")
                };
                let max = if ip.is_ipv4() { 32 } else { 128 };
                let Ok(bits) = prefix.map(str::parse::<u8>).transpose() else {
                    bail!("请输入有效的 IP 地址或网段")
                };
                let bits = bits.unwrap_or(max);
                ensure!(bits <= max, "请输入有效的 IP 地址或网段");
                format!("{ip}/{bits}")
            }
            "DST-PORT" => {
                let Ok(port @ 1..) = value.parse::<u16>() else {
                    bail!("请输入 1 到 65535 之间的端口")
                };
                port.to_string()
            }
            "NETWORK" if value.eq_ignore_ascii_case("tcp") || value.eq_ignore_ascii_case("udp") => {
                value.to_ascii_uppercase()
            }
            _ => bail!("请输入有效的匹配内容"),
        };
    }
    Ok(())
}

fn active<'a>(rules: &'a [Rule], available: &'a HashSet<&str>) -> impl Iterator<Item = &'a Rule> {
    rules
        .iter()
        .filter(move |r| r.enabled && available.contains(r.target.as_str()))
}

pub fn changed(config: &Config, previous: &[Rule], next: &[Rule]) -> Result<bool> {
    let available: HashSet<_> = targets(config).collect();
    if next.iter().any(|r| !available.contains(r.target.as_str())) {
        let saved: HashSet<_> = previous.iter().map(|r| r.target.as_str()).collect();
        let known =
            |r: &Rule| available.contains(r.target.as_str()) || saved.contains(r.target.as_str());
        ensure!(next.iter().all(known), "请选择有效的规则目标");
    }
    Ok(active(previous, &available).ne(active(next, &available)))
}

pub(super) fn prepend(config: &mut Config, rules: &[Rule]) -> bool {
    let available: HashSet<_> = targets(config).collect();
    let mut processes = false;
    let mut custom = Vec::new();
    // Keep profile-specific targets dormant while another subscription is selected.
    for r in active(rules, &available) {
        let predicate = match r.kind.as_str() {
            "PROCESS-NAME" => {
                processes = true;
                process_predicate([&r.value])
            }
            "IP-CIDR" if r.value.contains(':') => format!("IP-CIDR6,{}", r.value),
            _ => format!("{},{}", r.kind, r.value),
        };
        custom.push(format!("{predicate},{}", r.target));
    }
    if !custom.is_empty() {
        custom.extend(config.rules.take().unwrap_or_default());
        config.rules = Some(custom);
    }
    processes
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rule(kind: &str, value: &str) -> Rule {
        Rule {
            kind: kind.into(),
            value: value.into(),
            target: "DIRECT".into(),
            enabled: true,
        }
    }
    #[test]
    fn edits_to_dormant_rules_do_not_reload_the_core() {
        let config = Config::default();
        let mut rows = [rule("DOMAIN", "a.test"), rule("PROCESS-NAME", "a.exe")];
        rows[0].target = "Unavailable".into();
        assert!(changed(&config, &[], &rows).is_err());
        let mut edited = rows.clone();
        edited[0].enabled = false;
        edited.swap(0, 1);
        assert!(!changed(&config, &rows, &edited).unwrap());
        edited[0].enabled = false;
        assert!(changed(&config, &rows, &edited).unwrap());
    }
    #[test]
    fn validates_and_quotes_user_input() {
        let mut rows = [
            rule("DOMAIN-SUFFIX", "*.例子.com."),
            rule("IP-CIDR", "::1"),
            rule("PROCESS-NAME", "A,B.EXE"),
        ];
        validate(&mut rows).unwrap();
        let mut config = Config::default();
        assert!(prepend(&mut config, &rows));
        assert_eq!(
            config.rules.unwrap(),
            [
                "DOMAIN-SUFFIX,xn--fsqu00a.com,DIRECT",
                "IP-CIDR6,::1/128,DIRECT",
                r"PROCESS-NAME-REGEX,^(?:a\x2cb\x2eexe)$,DIRECT"
            ]
        );
        for (k, v) in [
            ("DOMAIN", "a,DIRECT"),
            ("DOMAIN", "a..b"),
            ("DOMAIN-KEYWORD", "a\nb"),
            ("IP-CIDR", "::/129"),
            ("IP-CIDR", "127.0.0.1/33"),
            ("NETWORK", "all"),
            ("DST-PORT", "0"),
            ("DST-PORT", "65536"),
            ("MATCH", "x"),
        ] {
            assert!(validate(&mut [rule(k, v)]).is_err());
        }
        rows[0].target = "DIRECT,no-resolve".into();
        assert!(validate(&mut rows).is_err());
    }
}
