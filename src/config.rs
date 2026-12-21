use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub use crate::core::config_manager::load_config;

fn rule_mode() -> String {
    "rule".to_owned()
}

fn enabled() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub strict: bool,
    #[serde(default = "enabled", rename = "unified-delay", alias = "unified_delay")]
    pub unified_delay: bool,
    #[serde(
        default = "enabled",
        rename = "tcp-concurrent",
        alias = "tcp_concurrent"
    )]
    pub tcp_concurrent: bool,
    #[serde(default = "enabled", rename = "vision-preconnect")]
    pub vision_preconnect: bool,
    #[serde(default)]
    pub port: u16,

    #[serde(default)]
    #[serde(rename = "socks-port", alias = "socks_port")]
    pub socks_port: u16,

    #[serde(default)]
    #[serde(rename = "redir-port", alias = "redir_port")]
    pub redir_port: u16,

    #[serde(default)]
    pub tunnel_port: u16,

    #[serde(default)]
    pub authentication: Option<Vec<String>>,

    #[serde(default, rename = "mixed-port", alias = "mixed_port")]
    pub mixed_port: Option<u16>,

    #[serde(default)]
    #[serde(rename = "allow-lan", alias = "allow_lan")]
    pub allow_lan: bool,

    #[serde(default, rename = "bind-address", alias = "bind_address")]
    pub bind_address: String,

    #[serde(default = "rule_mode")]
    pub mode: String,

    #[serde(default, rename = "log-level", alias = "log_level")]
    pub log_level: String,

    #[serde(default)]
    pub ipv6: bool,

    #[serde(default, rename = "external-controller", alias = "external_controller")]
    pub external_controller: Option<String>,

    #[serde(default, rename = "core-path", alias = "core_path")]
    pub core_path: Option<String>,

    #[serde(default)]
    pub secret: Option<String>,

    #[serde(default)]
    pub dns: Option<DnsConfig>,

    #[serde(default)]
    pub tun: Option<TunConfig>,

    #[serde(default)]
    pub proxies: Option<Vec<ProxyConfig>>,

    #[serde(default)]
    #[serde(rename = "proxy-groups", alias = "proxy_groups")]
    pub proxy_groups: Option<Vec<ProxyGroupConfig>>,

    #[serde(default)]
    pub rules: Option<Vec<String>>,

    #[serde(
        default,
        rename = "rule-providers",
        skip_serializing_if = "Option::is_none"
    )]
    pub rule_providers: Option<serde_json::Value>,
    #[serde(
        default,
        rename = "proxy-providers",
        skip_serializing_if = "Option::is_none"
    )]
    pub proxy_providers: Option<serde_json::Value>,
    #[serde(default, rename = "sub-rules", skip_serializing_if = "Option::is_none")]
    pub sub_rules: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hosts: Option<serde_json::Value>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            strict: false,
            unified_delay: true,
            tcp_concurrent: true,
            vision_preconnect: true,
            port: 7890,
            socks_port: 7891,
            redir_port: 7892,
            tunnel_port: 0,
            authentication: None,
            mixed_port: None,
            allow_lan: false,
            bind_address: "0.0.0.0".to_string(),
            mode: rule_mode(),
            log_level: "info".to_string(),
            ipv6: false,
            external_controller: None,
            core_path: None,
            secret: None,
            dns: None,
            tun: None,
            proxies: None,
            proxy_groups: None,
            rules: None,
            rule_providers: None,
            proxy_providers: None,
            sub_rules: None,
            hosts: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DnsConfig {
    #[serde(default, rename = "enable", alias = "enabled")]
    pub enabled: bool,

    #[serde(default)]
    pub listen: Option<String>,

    #[serde(default)]
    pub nameserver: Option<Vec<String>>,

    #[serde(default)]
    pub fallback: Option<Vec<String>>,

    #[serde(
        default,
        rename = "fallback-filter",
        alias = "fallback_filter",
        skip_serializing_if = "Option::is_none"
    )]
    pub fallback_filter: Option<serde_json::Value>,

    // Keep nameserver-policy, default-nameserver, IPv6 and other kernel DNS options.
    #[serde(flatten)]
    pub options: BTreeMap<String, serde_json::Value>,

    #[serde(default, rename = "enhanced-mode", alias = "enhanced_mode")]
    pub enhanced_mode: Option<String>,

    #[serde(default, rename = "fake-ip-range", alias = "fake_ip_range")]
    pub fake_ip_range: Option<String>,

    #[serde(default, rename = "fake-ip-filter", alias = "fake_ip_filter")]
    pub fake_ip_filter: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "kebab-case")]
pub struct TunConfig {
    pub enable: bool,
    pub stack: Option<String>,
    pub device: String,
    #[serde(alias = "auto_route")]
    pub auto_route: bool,
    #[serde(alias = "strict_route")]
    pub strict_route: bool,
    #[serde(alias = "endpoint_independent_nat")]
    pub endpoint_independent_nat: bool,
    pub auto_detect_interface: bool,
    pub dns_hijack: Vec<String>,
    pub route_exclude_address: Vec<String>,
    pub mtu: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inet4_address: Option<serde_json::Value>,
}

impl Default for TunConfig {
    fn default() -> Self {
        Self {
            enable: false,
            stack: Some("system".into()),
            device: "MeowTun".into(),
            auto_route: true,
            strict_route: false,
            endpoint_independent_nat: false,
            auto_detect_interface: true,
            dns_hijack: vec![],
            route_exclude_address: vec![],
            mtu: Some(1500),
            address: None,
            inet4_address: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyConfig {
    #[serde(default)]
    pub name: String,
    #[serde(rename = "type")]
    pub proxy_type: String,
    #[serde(flatten)]
    pub details: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyGroupConfig {
    pub name: String,
    #[serde(rename = "type")]
    pub group_type: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proxies: Vec<String>,
    #[serde(flatten)]
    pub options: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub interval: Option<u64>,
    #[serde(
        default,
        rename = "exclude-filter",
        skip_serializing_if = "Option::is_none"
    )]
    pub exclude_filter: Option<String>,
}
