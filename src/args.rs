use clap::Parser;
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "clash-meow")]
#[command(about = "A Clash implementation based on meow-rs", long_about = None)]
pub struct Args {
    #[cfg(windows)]
    #[arg(long, hide = true)]
    pub quit_for_install: Option<PathBuf>,
    /// Path to the configuration file
    #[arg(short, long)]
    pub config: Option<PathBuf>,

    /// Path to the secrets file
    #[arg(short, long)]
    secrets: Option<PathBuf>,

    /// Enable verbose output
    #[arg(short, long)]
    verbose: bool,

    /// Start only the local API server without opening a desktop window
    #[arg(long)]
    pub headless: bool,

    /// Override the loopback management port for an isolated headless instance.
    #[arg(long, requires = "headless", value_parser = clap::value_parser!(u16).range(1..))]
    pub api_port: Option<u16>,
}
