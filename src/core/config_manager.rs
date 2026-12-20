use crate::config::Config;
use std::path::Path;

pub fn load_config(path: &Path) -> Result<(Config, String), Box<dyn std::error::Error>> {
    let config_str = std::fs::read_to_string(path)?;
    let config: Config = serde_yaml::from_str(&config_str)?;
    Ok((config, config_str))
}
