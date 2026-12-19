pub mod config_manager;
pub mod meow_core;
pub mod proxy;
pub mod proxy_manager;
pub mod rule;
#[path = "tun.rs"]
pub mod tun;

use crate::config::Config;
use crate::core::meow_core::MeowCore;
use crate::core::proxy_manager::ProxyManager;
use crate::core::rule::RuleEngine;
use crate::core::tun::TUNDevice;

pub struct ClashCore {
    config: Config,
    rule_engine: RuleEngine,
    proxy_manager: ProxyManager,
    tun_device: Option<TUNDevice>,
    meow_core: Option<MeowCore>,
}

impl ClashCore {
    pub fn new(config: Config) -> Self {
        let rule_engine = RuleEngine::new(config.rules.clone().unwrap_or_default());
        let proxy_manager = ProxyManager::from_config(config.proxies.clone().unwrap_or_default());
        let tun_device = config
            .tun
            .as_ref()
            .filter(|t| t.enable)
            .map(|t| TUNDevice::new(&config));
        let meow_core = Some(MeowCore::new());

        Self {
            config,
            rule_engine,
            proxy_manager,
            tun_device,
            meow_core,
        }
    }

    pub fn get_config(&self) -> &Config {
        &self.config
    }

    pub fn get_rule_engine(&self) -> &RuleEngine {
        &self.rule_engine
    }

    pub fn get_proxy_manager(&self) -> &ProxyManager {
        &self.proxy_manager
    }

    pub fn get_tun_device(&self) -> Option<&TUNDevice> {
        self.tun_device.as_ref()
    }

    pub fn get_meow_core(&self) -> Option<&MeowCore> {
        self.meow_core.as_ref()
    }

    pub async fn start(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        if let Some(ref tun) = self.tun_device {
            tun.create()?;
        }
        if let Some(ref mut meow) = self.meow_core {
            meow.start(&self.config, std::path::Path::new("config.yaml"))
                .await
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub async fn stop(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        if let Some(ref mut meow) = self.meow_core {
            meow.stop().await.map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}
