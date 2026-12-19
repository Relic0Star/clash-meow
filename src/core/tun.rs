use crate::config::Config;
use crate::core::rule::RuleEngine;

pub struct TUNDevice {
    enable: bool,
    stack: String,
    auto_route: bool,
    strict_route: bool,
    endpoint_independent_nat: bool,
    mtu: u32,
    address: Vec<String>,
}

impl TUNDevice {
    pub fn new(config: &Config) -> Self {
        let tun_config = config.tun.clone().unwrap_or_default();

        Self {
            enable: tun_config.enable,
            stack: tun_config
                .stack
                .clone()
                .unwrap_or_else(|| "mixed".to_string()),
            auto_route: tun_config.auto_route,
            strict_route: tun_config.strict_route,
            endpoint_independent_nat: tun_config.endpoint_independent_nat,
            mtu: tun_config.mtu.unwrap_or(9000),
            address: tun_config.address.clone().unwrap_or_else(|| {
                vec![
                    "198.18.0.1/32".to_string(),
                    "fdfe:dcba:9876::1/126".to_string(),
                ]
            }),
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enable
    }

    pub fn create(&self) -> Result<(), Box<dyn std::error::Error>> {
        if !self.enable {
            return Err("TUN device is not enabled".into());
        }
        // TUN 设备创建逻辑
        Ok(())
    }
}
