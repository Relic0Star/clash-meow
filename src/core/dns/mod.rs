use std::collections::HashMap;
use anyhow::Result;

pub struct DnsConfig {
    pub enabled: bool,
    pub listen: String,
    pub nameserver: Vec<String>,
    pub fallback: Vec<String>,
    pub fallback_filter: String,
}

impl DnsConfig {
    pub fn new() -> Self {
        Self {
            enabled: true,
            listen: "0.0.0.0:53".to_string(),
            nameserver: vec!["8.8.8.8".to_string(), "1.1.1.1".to_string()],
            fallback: Vec::new(),
            fallback_filter: "geoip".to_string(),
        }
    }
}

pub struct DnsClient {
    config: DnsConfig,
    cache: HashMap<String, Vec<String>>,
}

impl DnsClient {
    pub fn new(config: DnsConfig) -> Self {
        Self {
            config,
            cache: HashMap::new(),
        }
    }

    pub fn query(&mut self, domain: &str) -> Result<Vec<String>> {
        if let Some(ips) = self.cache.get(domain) {
            return Ok(ips.clone());
        }

        let ips = self.resolve(domain)?;
        self.cache.insert(domain.to_string(), ips.clone());
        Ok(ips)
    }

    fn resolve(&self, domain: &str) -> Result<Vec<String>> {
        if self.config.nameserver.is_empty() {
            return Ok(Vec::new());
        }

        let nameserver = &self.config.nameserver[0];
        self.query_dns_server(nameserver, domain)
    }

    fn query_dns_server(&self, _server: &str, _domain: &str) -> Result<Vec<String>> {
        // TODO: 集成 meow-rs 的 DNS 解析器
        Ok(vec![])
    }

    pub fn set_nameserver(&mut self, nameservers: Vec<String>) {
        self.config.nameserver = nameservers;
    }

    pub fn set_fallback(&mut self, fallback: Vec<String>) {
        self.config.fallback = fallback;
    }
}

impl Default for DnsClient {
    fn default() -> Self {
        Self::new(DnsConfig::new())
    }
}
