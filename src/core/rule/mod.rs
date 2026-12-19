use crate::config::Config;

pub mod matcher;
pub mod rule_set;

pub struct RuleEngine {
    rules: Vec<String>,
}

impl RuleEngine {
    pub fn new(rules: Vec<String>) -> Self {
        Self { rules }
    }

    pub fn match_rule(&self, domain: &str, ip: &str) -> Option<String> {
        for rule in &self.rules {
            if self.match_single_rule(rule, domain, ip) {
                return Some(rule.clone());
            }
        }
        None
    }

    fn match_single_rule(&self, rule: &str, domain: &str, ip: &str) -> bool {
        // 简化的规则匹配逻辑
        if rule.starts_with("DOMAIN,") {
            let target = rule.split(',').nth(1).unwrap_or("");
            domain.contains(target)
        } else if rule.starts_with("IP-CIDR,") {
            let target = rule.split(',').nth(1).unwrap_or("");
            self.match_ip_cidr(target, ip)
        } else if rule.starts_with("DOMAIN-SUFFIX,") {
            let target = rule.split(',').nth(1).unwrap_or("");
            domain.ends_with(target)
        } else if rule.starts_with("IP-CIDR6,") {
            false // IPv6 暂未实现
        } else {
            false
        }
    }

    fn match_ip_cidr(&self, cidr: &str, ip: &str) -> bool {
        // 简化的 IP CIDR 匹配逻辑
        let parts: Vec<&str> = cidr.split('/').collect();
        if parts.len() != 2 {
            return false;
        }

        let cidr_ip = parts[0];
        let prefix: u32 = parts[1].parse().unwrap_or(0);

        if prefix == 0 {
            return true;
        }

        // 简单的 IP 地址前缀匹配
        let ip_parts: Vec<u8> = cidr_ip.split('.').map(|s| s.parse().unwrap_or(0)).collect();
        let check_parts: Vec<u8> = ip.split('.').map(|s| s.parse().unwrap_or(0)).collect();

        if ip_parts.len() != 4 || check_parts.len() != 4 {
            return false;
        }

        let mask = (!0u32 << (32 - prefix)) as u32;
        let cidr_num = ((ip_parts[0] as u32) << 24)
            | ((ip_parts[1] as u32) << 16)
            | ((ip_parts[2] as u32) << 8)
            | (ip_parts[3] as u32);
        let check_num = ((check_parts[0] as u32) << 24)
            | ((check_parts[1] as u32) << 16)
            | ((check_parts[2] as u32) << 8)
            | (check_parts[3] as u32);

        (cidr_num & mask) == (check_num & mask)
    }
}
