use clap::Parser;
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "clash-meow")]
#[command(about = "A Clash implementation based on meow-rs", long_about = None)]
pub struct Args {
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
}
