use std::net::{IpAddr, Ipv4Addr};
use anyhow::Result;

pub struct TunConfig {
    pub name: String,
    pub ip: IpAddr,
    pub gateway: IpAddr,
    pub netmask: u32,
    pub mtu: u32,
    pub auto_route: bool,
}

impl TunConfig {
    pub fn new(name: String, ip: IpAddr, gateway: IpAddr, netmask: u32, mtu: u32, auto_route: bool) -> Self {
        Self {
            name,
            ip,
            gateway,
            netmask,
            mtu,
            auto_route,
        }
    }

    pub fn default_config() -> Self {
        Self {
            name: "clash-tun".to_string(),
            ip: IpAddr::V4(Ipv4Addr::new(198, 18, 0, 1)),
            gateway: IpAddr::V4(Ipv4Addr::new(198, 18, 0, 2)),
            netmask: 30,
            mtu: 9000,
            auto_route: true,
        }
    }
}

pub struct TunDevice {
    config: TunConfig,
    enabled: bool,
}

impl TunDevice {
    pub fn new(config: TunConfig) -> Self {
        Self {
            config,
            enabled: false,
        }
    }

    pub fn enable(&mut self) -> Result<()> {
        self.enabled = true;
        Ok(())
    }

    pub fn disable(&mut self) {
        self.enabled = false;
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn config(&self) -> &TunConfig {
        &self.config
    }

    pub fn name(&self) -> &str {
        &self.config.name
    }

    pub fn mtu(&self) -> u32 {
        self.config.mtu
    }
}

impl Default for TunDevice {
    fn default() -> Self {
        Self::new(TunConfig::default_config())
    }
}
