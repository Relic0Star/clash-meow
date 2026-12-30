#![cfg_attr(windows, windows_subsystem = "windows")]

mod api;
mod app_routing;
mod args;
mod autostart;
mod compat;
mod config;
mod core;
#[cfg(windows)]
#[path = "../meow-rs-core/meow-listener-0.32.0/src/tun/dns_recovery.rs"]
mod dns_recovery;
#[cfg(windows)]
mod installer;
mod language;
mod profile_store;
mod proxy_chain;
mod subscription;
mod system_proxy;
mod tun_state;
mod ui;
mod updates;
#[cfg(windows)]
mod wintun;

use api::ApiServer;
use args::Args;
use clap::Parser;
use config::load_config;
use std::path::PathBuf;
use ui::webview;

// The manager only handles local UI I/O. Meow runs forwarding on its own runtime.
#[tokio::main(worker_threads = 2)]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    // Packaging checks the pins in this exact executable before copying
    // anything. Do not open a profile, request elevation or contact a service.
    #[cfg(windows)]
    if let Some(pair) = args.check_tun_bundle {
        std::process::exit(i32::from(!api::service::platform::matches_bundle(&pair)));
    }
    #[cfg(windows)]
    if let Some(owner) = args.tun_worker {
        return api::service::dispatch(owner).map_err(Into::into);
    }
    #[cfg(windows)]
    if let Some(action) = args.service_action {
        std::process::exit(
            if api::service::manage(action == "install", args.service_owner).is_ok() {
                0
            } else {
                1
            },
        );
    }
    #[cfg(windows)]
    if let Some(target) = args.quit_for_install.as_deref() {
        std::process::exit(installer::close_for_setup(target));
    }
    if !args.headless {
        updates::cleanup_previous();
    }

    let config_path = resolve_config_path(args.config)?;
    #[cfg(windows)]
    if !args.headless && relaunch_for_saved_tun(&config_path, args.tray) {
        return Ok(());
    }
    let (mut config, existing_yaml) = load_config(&config_path)?;
    language::load(&config_path);

    normalize_core_config(&mut config);
    let normalized_yaml = serde_yaml::to_string(&config)?;
    if existing_yaml != normalized_yaml {
        profile_store::ProfileStore::write_atomic(&config_path, normalized_yaml.as_bytes())?;
    }
    drop(existing_yaml);

    // Bind before starting the child. A second instance must not touch the active core.
    let api_server = ApiServer::new(
        "127.0.0.1",
        args.api_port.unwrap_or(9090),
        config,
        config_path,
        &normalized_yaml,
    );
    drop(normalized_yaml);
    let listener =
        match tokio::net::TcpListener::bind((api_server.host.as_str(), api_server.port)).await {
            Ok(listener) => listener,
            #[cfg(windows)]
            Err(e)
                if e.kind() == std::io::ErrorKind::AddrInUse
                    && !args.headless
                    && !args.tray
                    && installer::show_existing() =>
            {
                return Ok(())
            }
            Err(e) => return Err(e.into()),
        };
    let port = api_server.port;
    #[cfg(windows)]
    if unsafe { windows::Win32::UI::Shell::IsUserAnAdmin().as_bool() } {
        core::meow_core::recover_dns(None);
    }
    let shutdown = api_server.clone();
    #[cfg(windows)]
    let desktop_boot = if !args.headless {
        let boot = api_server.clone();
        Some(tokio::spawn(async move { boot.start_desktop().await }))
    } else {
        None
    };

    println!(
        "Starting Clash Meow API server on 127.0.0.1:{}",
        api_server.port
    );
    let api_task = tokio::spawn(async move {
        if let Err(e) = api_server.run(listener).await {
            eprintln!("API server error: {}", e);
        }
    });
    let result = if args.headless {
        tokio::signal::ctrl_c().await.map_err(Into::into)
    } else {
        webview::run(port, args.tray)
    };
    api_task.abort();
    let _ = api_task.await;
    #[cfg(windows)]
    if let Some(task) = desktop_boot {
        let _ = task.await;
    }
    let managed = system_proxy::status().is_ok_and(|s| s.managed);
    shutdown.shutdown().await?;
    updates::on_exit(managed)?;
    result
}

pub(crate) fn normalize_core_config(config: &mut config::Config) {
    // Only a local UI action may enable the adapter. Do not inherit enable from a subscription.
    config.mode.make_ascii_lowercase();
    config.tun.get_or_insert_with(Default::default).enable = false;
    let controller_conflicts_with_manager = config
        .external_controller
        .as_deref()
        .map(|value| {
            value.trim().is_empty() || value.trim().trim_end_matches('/').ends_with(":9090")
        })
        .unwrap_or(true);
    if controller_conflicts_with_manager {
        config.external_controller = Some("127.0.0.1:9091".to_owned());
    }
    if config.redir_port != 0 {
        config.redir_port = 0;
    }
}

fn resolve_config_path(explicit: Option<PathBuf>) -> Result<PathBuf, Box<dyn std::error::Error>> {
    if let Some(path) = explicit {
        if path.is_absolute() {
            return Ok(path);
        }
        return Ok(std::env::current_dir()?.join(path));
    }

    let mut candidates = Vec::new();
    if let Ok(current_dir) = std::env::current_dir() {
        candidates.push(current_dir.join("config.yaml"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.insert(0, dir.join("config.yaml"));
        }
    }

    candidates
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| {
            "config.yaml not found; place it beside clash-meow.exe or pass --config PATH".into()
        })
}

// Ask Windows for its normal UAC prompt only when the user last left TUN on.
// Declining the prompt still opens the desktop with the adapter off.
#[cfg(windows)]
fn relaunch_for_saved_tun(config: &std::path::Path, tray: bool) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        core::{w, PCWSTR},
        Win32::UI::{
            Shell::{IsUserAnAdmin, ShellExecuteW},
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    };
    if unsafe { IsUserAnAdmin().as_bool() }
        || api::service::installed()
        || (!tun_state::TunState::load(config).snapshot().saved
            && !api::remembered_protection(config))
    {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let exe: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    let prefix = if tray {
        "--tray --config \""
    } else {
        "--config \""
    };
    let args: Vec<u16> = prefix
        .encode_utf16()
        .chain(config.as_os_str().encode_wide())
        .chain("\"\0".encode_utf16())
        .collect();
    unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            PCWSTR(exe.as_ptr()),
            PCWSTR(args.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
        .0 as isize
            > 32
    }
}
