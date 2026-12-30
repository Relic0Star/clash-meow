use clap::Parser;
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "clash-meow")]
#[command(about = "A Clash implementation based on meow-rs", long_about = None)]
pub struct Args {
    #[cfg(windows)]
    #[arg(long, hide = true)]
    pub check_tun_bundle: Option<String>,
    #[cfg(windows)]
    #[arg(long, hide = true)]
    pub quit_for_install: Option<PathBuf>,
    #[cfg(windows)]
    #[arg(long, hide = true)]
    pub tun_worker: Option<String>,
    #[cfg(windows)]
    #[arg(long, hide=true,value_parser=["install","remove"])]
    pub service_action: Option<String>,
    #[cfg(windows)]
    #[arg(long, hide = true)]
    pub service_owner: Option<String>,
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

    /// Start in the notification area without loading WebView2.
    #[arg(long, conflicts_with = "headless")]
    pub tray: bool,

    /// Override the loopback management port for an isolated instance.
    #[arg(long, value_parser = clap::value_parser!(u16).range(1..))]
    pub api_port: Option<u16>,
}
