use crate::config::Config;
use std::collections::HashMap;

pub struct ConfigManager {
    config: Config,
}

impl ConfigManager {
    pub fn new(config: Config) -> Self {
        Self { config }
    }

    pub fn get_config(&self) -> &Config {
        &self.config
    }

    pub fn reload(&mut self, config: Config) {
        self.config = config;
    }
}

pub fn load_config(path: &str) -> Result<Config, Box<dyn std::error::Error>> {
    let config_str = std::fs::read_to_string(path)?;
    let config: Config = serde_yaml::from_str(&config_str)?;
    Ok(config)
}
