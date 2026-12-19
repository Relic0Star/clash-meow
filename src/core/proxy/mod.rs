use crate::config::ProxyConfig;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

pub type ProxyMap = Arc<RwLock<HashMap<String, Box<dyn Proxy + Send + Sync>>>>;
pub type ProxyGroupMap = Arc<RwLock<HashMap<String, Box<dyn ProxyGroup + Send + Sync>>>>;

pub trait Proxy: Send + Sync {
    fn name(&self) -> &str;
    fn proxy_type(&self) -> &str;
    fn host(&self) -> &str;
    fn port(&self) -> u16;
    fn verify(&self) -> bool;
}

pub trait ProxyGroup: Send + Sync {
    fn name(&self) -> &str;
    fn proxy_type(&self) -> &str;
    fn proxies(&self) -> Vec<String>;
    fn select(&self, name: &str);
    fn selected(&self) -> Option<String>;
}

pub struct ShadowsocksProxy {
    name: String,
    host: String,
    port: u16,
    password: String,
    method: String,
}

impl ShadowsocksProxy {
    pub fn new(name: String, host: String, port: u16, password: String, method: String) -> Self {
        Self {
            name,
            host,
            port,
            password,
            method,
        }
    }
}

impl Proxy for ShadowsocksProxy {
    fn name(&self) -> &str {
        &self.name
    }
    fn proxy_type(&self) -> &str {
        "ss"
    }
    fn host(&self) -> &str {
        &self.host
    }
    fn port(&self) -> u16 {
        self.port
    }
    fn verify(&self) -> bool {
        true
    }
}

pub struct VmessProxy {
    name: String,
    host: String,
    port: u16,
    uuid: String,
    alter_id: u32,
    security: String,
}

impl VmessProxy {
    pub fn new(
        name: String,
        host: String,
        port: u16,
        uuid: String,
        alter_id: u32,
        security: String,
    ) -> Self {
        Self {
            name,
            host,
            port,
            uuid,
            alter_id,
            security,
        }
    }
}

impl Proxy for VmessProxy {
    fn name(&self) -> &str {
        &self.name
    }
    fn proxy_type(&self) -> &str {
        "vmess"
    }
    fn host(&self) -> &str {
        &self.host
    }
    fn port(&self) -> u16 {
        self.port
    }
    fn verify(&self) -> bool {
        true
    }
}

pub struct SelectableProxyGroup {
    name: String,
    group_type: String,
    proxies: Vec<String>,
    selected: Option<String>,
}

impl SelectableProxyGroup {
    pub fn new(name: String, group_type: String, proxies: Vec<String>) -> Self {
        Self {
            name,
            group_type,
            proxies,
            selected: None,
        }
    }

    pub fn select(&mut self, name: &str) {
        if self.proxies.contains(&name.to_string()) {
            self.selected = Some(name.to_string());
        }
    }

    pub fn selected(&self) -> Option<String> {
        self.selected.clone()
    }
}

impl ProxyGroup for SelectableProxyGroup {
    fn name(&self) -> &str {
        &self.name
    }
    fn proxy_type(&self) -> &str {
        &self.group_type
    }
    fn proxies(&self) -> Vec<String> {
        self.proxies.clone()
    }
    fn select(&self, _name: &str) { /* not used */
    }
    fn selected(&self) -> Option<String> {
        self.selected.clone()
    }
}
