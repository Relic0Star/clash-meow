use crate::config::ProxyConfig;
use crate::core::proxy::{Proxy, ShadowsocksProxy, VmessProxy};

pub struct ProxyManager {
    proxies: Vec<Box<dyn Proxy>>,
}

impl ProxyManager {
    pub fn new() -> Self {
        Self {
            proxies: Vec::new(),
        }
    }

    pub fn add_proxy(&mut self, proxy: Box<dyn Proxy>) {
        self.proxies.push(proxy);
    }

    pub fn get_proxy(&self, name: &str) -> Option<&Box<dyn Proxy>> {
        self.proxies.iter().find(|p| p.name() == name)
    }

    pub fn list_proxies(&self) -> Vec<&Box<dyn Proxy>> {
        self.proxies.iter().collect()
    }

    pub fn from_config(config: Vec<ProxyConfig>) -> Self {
        let mut manager = Self::new();
        for cfg in config {
            let proxy: Box<dyn Proxy> = match cfg.proxy_type.as_str() {
                "ss" => {
                    let host = cfg
                        .details
                        .get("host")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let port = cfg
                        .details
                        .get("port")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u16;
                    let password = cfg
                        .details
                        .get("password")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let method = cfg
                        .details
                        .get("method")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    Box::new(ShadowsocksProxy::new(
                        cfg.name, host, port, password, method,
                    ))
                }
                "vmess" => {
                    let host = cfg
                        .details
                        .get("host")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let port = cfg
                        .details
                        .get("port")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u16;
                    let uuid = cfg
                        .details
                        .get("uuid")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let alter_id = cfg
                        .details
                        .get("alterId")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u32;
                    let security = cfg
                        .details
                        .get("security")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    Box::new(VmessProxy::new(
                        cfg.name, host, port, uuid, alter_id, security,
                    ))
                }
                _ => continue,
            };
            manager.add_proxy(proxy);
        }
        manager
    }
}
