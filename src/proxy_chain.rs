//! A local, ordered TCP relay. Only the temporary kernel configuration contains the generated group.
use crate::config::{Config, ProxyConfig, ProxyGroupConfig};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

pub const TARGET: &str = "MEOW-CHAIN";

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Chain {
    pub enabled: bool,
    pub hops: Vec<String>,
}

fn path(config: &Path) -> PathBuf {
    config.with_file_name("data").join("proxy-chain.json")
}

fn supported(p: &ProxyConfig) -> bool {
    // All of these implement connect_over on Meow's existing TCP transport.
    matches!(
        p.proxy_type.as_str(),
        "vless" | "vmess" | "ss" | "trojan" | "socks5" | "http" | "anytls" | "snell"
    ) && !matches!(
        p.name.to_ascii_uppercase().as_str(),
        TARGET | "DIRECT" | "REJECT" | "REJECT-DROP" | "PASS" | "COMPATIBLE" | "GLOBAL" | "DNS"
    ) && p
        .details
        .get("server")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.trim().is_empty())
        && p.details.get("port").is_some_and(|v| {
            v.as_u64()
                .or_else(|| v.as_str()?.parse().ok())
                .is_some_and(|p| (1..=65535).contains(&p))
        })
        && p.details
            .get("dialer-proxy")
            .is_none_or(|v| v.is_null() || v.as_str() == Some(""))
}

impl Chain {
    pub fn load(config: &Path) -> Result<Self> {
        match fs::read(path(config)) {
            Ok(bytes) => serde_json::from_slice(&bytes).context("链式代理设置无法读取"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save(&self, config: &Path) -> Result<()> {
        let dest = path(config);
        fs::create_dir_all(dest.parent().unwrap())?;
        let tmp = dest.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(tmp, dest)?;
        Ok(())
    }

    pub fn view(&self, base: &Config) -> serde_json::Value {
        let candidates: Vec<_> = base
            .proxies
            .iter()
            .flatten()
            .filter(|p| supported(p))
            .map(|p| serde_json::json!({"name":p.name,"kind":p.proxy_type}))
            .collect();
        serde_json::json!({"enabled":self.enabled,"hops":self.hops,"candidates":candidates,"target":TARGET})
    }

    pub fn validate(&self, base: &Config) -> Result<()> {
        if self.enabled && self.hops.len() < 2 {
            bail!("请至少选择两个不同的节点");
        }
        let mut names = HashSet::new();
        for hop in &self.hops {
            if !names.insert(hop.to_lowercase()) {
                bail!("链路中不能重复使用同一节点");
            }
            if !base
                .proxies
                .iter()
                .flatten()
                .any(|p| &p.name == hop && supported(p))
            {
                bail!("链路节点已失效，请重新选择或关闭链式代理");
            }
        }
        Ok(())
    }

    #[cfg(test)]
    fn effective(&self, base: &Config) -> Result<Option<Config>> {
        let mut config = base.clone();
        self.apply(&mut config)?;
        Ok(self.enabled.then_some(config))
    }

    pub fn apply(&self, config: &mut Config) -> Result<()> {
        if !self.enabled {
            return Ok(());
        }
        self.validate(config)?;
        // Remove unrelated automatic probes and selectors. A relay must never
        // resolve to a dynamic group or silently fall back to the old selection.
        config
            .proxies
            .as_mut()
            .unwrap()
            .retain(|p| self.hops.contains(&p.name));
        config.rule_providers = None;
        config.proxy_providers = None;
        config.sub_rules = None;
        config.proxy_groups = Some(vec![ProxyGroupConfig {
            options: Default::default(),
            name: TARGET.to_owned(),
            group_type: "relay".into(),
            proxies: self.hops.clone(),
            url: None,
            interval: None,
            exclude_filter: None,
        }]);
        config.mode = "rule".into();
        // Multi-hop relay does not carry UDP. Explicit rejection also handles a
        // skipped relay rule instead of letting unmatched traffic go DIRECT.
        config.rules = Some(vec![
            "NETWORK,UDP,REJECT".into(),
            format!("MATCH,{TARGET}"),
            "MATCH,REJECT".into(),
        ]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn base() -> Config {
        serde_yaml::from_str("mode: global\nproxies:\n - {name: A, type: vless, server: a.test, port: 443}\n - {name: B, type: socks5, server: b.test, port: 1080}\n - {name: C, type: http, server: c.test, port: 8080}\nrules: [\"MATCH,DIRECT\"]").unwrap()
    }
    fn chain(names: &[&str]) -> Chain {
        Chain {
            enabled: true,
            hops: names.iter().map(|s| s.to_string()).collect(),
        }
    }
    #[test]
    fn relay_order_and_source_isolation() {
        let base = base();
        let out = chain(&["C", "A"]).effective(&base).unwrap().unwrap();
        assert_eq!(out.proxy_groups.unwrap()[0].proxies, ["C", "A"]);
        assert_eq!(out.proxies.unwrap().len(), 2);
        assert_eq!(
            out.rules.unwrap(),
            ["NETWORK,UDP,REJECT", "MATCH,MEOW-CHAIN", "MATCH,REJECT"]
        );
        assert_eq!(base.rules.unwrap(), ["MATCH,DIRECT"]);
        assert_eq!(base.proxies.unwrap().len(), 3);
    }
    #[test]
    fn invalid_or_ambiguous_hops_are_rejected() {
        let mut base = base();
        for names in [
            vec![],
            vec!["A"],
            vec!["A", "A"],
            vec!["A", "Missing"],
            vec!["A", "DIRECT"],
        ] {
            assert!(chain(&names).effective(&base).is_err());
        }
        let p = &mut base.proxies.as_mut().unwrap()[0];
        p.details.insert("dialer-proxy".into(), "B".into());
        assert!(chain(&["A", "B"]).effective(&base).is_err());
        assert!(Chain::default().effective(&base).unwrap().is_none());
    }
}
