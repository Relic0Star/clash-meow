//! Yield Windows routing to another tunnel without editing its adapter, the
//! subscription, or the user's TUN preference. All transitions hold config_change.
use super::*;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::watch;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Mode {
    #[default]
    Off,
    Auto,
    Always,
}

#[derive(Clone, Copy, Debug, Default, Serialize, PartialEq, Eq)]
pub(super) struct Snapshot {
    pub(super) mode: Mode,
    pub(super) active: bool,
    error: Option<&'static str>,
}

pub(super) struct Guard {
    status: watch::Sender<Snapshot>,
    resume_proxy: AtomicBool,
}

const SCAN_ERROR: &str = "无法读取路由表，请使用始终避让";
const PAUSE_ERROR: &str = "避让未完成，请检查 TUN 和系统代理状态";
const RESUME_ERROR: &str = "未能恢复全部代理设置，请检查 TUN 和系统代理";
const HELD: &str = "加速器优先正在生效，请先关闭避让";

fn path(config: &std::path::Path) -> PathBuf {
    config.with_file_name("data").join("accelerator.json")
}

impl Guard {
    pub(super) fn load(config: &std::path::Path) -> Self {
        let mode = std::fs::read(path(config))
            .ok()
            .and_then(|data| serde_json::from_slice::<Mode>(&data).ok())
            .unwrap_or_default();
        Self {
            status: watch::channel(Snapshot {
                mode,
                active: mode == Mode::Always,
                error: None,
            })
            .0,
            resume_proxy: false.into(),
        }
    }
    pub(super) fn snapshot(&self) -> Snapshot {
        *self.status.borrow()
    }
    fn publish(&self, next: Snapshot) {
        self.status.send_if_modified(|prev| {
            if *prev == next {
                return false;
            }
            *prev = next;
            true
        });
    }
    pub(super) fn remember_proxy(&self, resume: bool) {
        self.resume_proxy.store(resume, Ordering::Relaxed);
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Choice {
    mode: Mode,
}

async fn detect(state: &AppState) -> Option<bool> {
    let device = state.config.read().await.tun.as_ref()?.device.clone();
    tokio::task::spawn_blocking(move || competing_route(&device))
        .await
        .ok()
        .flatten()
}

// Check before restoring TUN so an accelerator that started first retains its routes.
pub(super) async fn before_start(state: &AppState) {
    let mut status = state.accelerator.snapshot();
    if status.mode == Mode::Auto {
        let detected = detect(state).await;
        // Do not restore capture before the first reliable routing snapshot.
        status.active = detected.unwrap_or(true);
        status.error = detected.is_none().then_some(SCAN_ERROR);
        state.accelerator.publish(status);
    }
}

// A manual click may arrive before the Windows route notification.
pub(super) async fn check_capture(state: &AppState) -> Result<(), ApiError> {
    let current = state.accelerator.snapshot();
    if !current.active && current.mode == Mode::Auto {
        match detect(state).await {
            Some(true) => reconcile(state, Mode::Auto, true).await,
            None => return Err(internal_error(SCAN_ERROR)),
            Some(false) => {}
        }
    }
    if state.accelerator.snapshot().active {
        return Err((StatusCode::CONFLICT, HELD.into()));
    }
    Ok(())
}

pub(super) async fn update(
    State(state): State<AppState>,
    Json(Choice { mode }): Json<Choice>,
) -> Result<Json<Snapshot>, ApiError> {
    let _lock = state.config_change.write().await;
    state.privacy.check_idle()?;
    if mode != Mode::Off
        && crate::app_routing::Routing::load(&state.config_path)
            .map_err(internal_error)?
            .mode
            == crate::app_routing::Mode::Games
    {
        return Err((StatusCode::CONFLICT, "请先关闭游戏分流".into()));
    }
    let target = match mode {
        Mode::Off => false,
        Mode::Always => true,
        Mode::Auto => detect(&state)
            .await
            .ok_or_else(|| internal_error(SCAN_ERROR))?,
    };
    if state.accelerator.snapshot().mode != mode {
        ProfileStore::write_atomic(
            &path(&state.config_path),
            &serde_json::to_vec(&mode).map_err(internal_error)?,
        )
        .map_err(internal_error)?;
    }
    reconcile(&state, mode, target).await;
    let status = state.accelerator.snapshot();
    if let Some(error) = status.error {
        return Err(internal_error(error));
    }
    Ok(Json(status))
}

async fn reconcile(state: &AppState, mode: Mode, active: bool) {
    let guard = &state.accelerator;
    let old = guard.snapshot();
    let mut next = Snapshot {
        mode,
        active,
        error: None,
    };
    let running = state.meow.lock().await.status() == crate::core::meow_core::Status::Running;
    if active && (!old.active || old.error.is_some()) {
        // Never touch a proxy/PAC owned by another application. Restore our
        // proxy later only when the user hasn't replaced or cancelled it.
        let proxy = crate::system_proxy::status().and_then(|current| {
            if current.managed {
                crate::system_proxy::disable()?;
                guard.remember_proxy(true);
            }
            Ok(())
        });
        let paused = async {
            if running && tun_enabled(state).await? {
                set_tun(state, false).await?;
            }
            Ok::<(), ApiError>(())
        }
        .await;
        if paused.is_err() || proxy.is_err() {
            next.error = Some(PAUSE_ERROR);
        }
    } else if !active && old.active {
        if running && state.tun.snapshot().saved {
            state.tun.begin(true);
            let result = set_tun(state, true).await;
            state
                .tun
                .finish(result.as_ref().err().map(|(_, msg)| msg.clone()));
            if result.is_err() {
                next.error = Some(RESUME_ERROR);
            }
        }
        if guard.resume_proxy.swap(false, Ordering::Relaxed)
            && running
            && restore_idle_proxy(state).await.is_err()
        {
            next.error = Some(RESUME_ERROR);
        }
    }
    guard.publish(next);
}

// No route polling in the default or manual mode. Don't resume on transient
// route withdrawal while an accelerator switches servers or reconnects.
fn ready(active: bool, detected: bool, clear: &mut u8) -> bool {
    if !active || detected {
        *clear = 0;
        return detected;
    }
    *clear = clear.saturating_add(1);
    *clear < 3
}

// Callback has no borrowed pointers or application state. The signal is
// coalesced and the actual snapshot is read on the blocking pool.
static CHANGED: tokio::sync::Notify = tokio::sync::Notify::const_new();

#[cfg(windows)]
mod events {
    use windows::Win32::{
        Foundation::{BOOLEAN, HANDLE},
        NetworkManagement::IpHelper::{
            CancelMibChangeNotify2, NotifyRouteChange2, MIB_IPFORWARD_ROW2, MIB_NOTIFICATION_TYPE,
        },
        Networking::WinSock::AF_INET,
    };
    pub(super) struct Subscription(usize);
    unsafe extern "system" fn changed(
        _: *const std::ffi::c_void,
        _: *const MIB_IPFORWARD_ROW2,
        _: MIB_NOTIFICATION_TYPE,
    ) {
        super::CHANGED.notify_one();
    }
    impl Subscription {
        pub(super) fn new() -> Option<Self> {
            let mut handle = HANDLE::default();
            unsafe {
                NotifyRouteChange2(
                    AF_INET,
                    Some(changed),
                    std::ptr::null(),
                    BOOLEAN(1),
                    &mut handle,
                )
            }
            .ok()
            .ok()?;
            Some(Self(handle.0 as usize))
        }
    }
    impl Drop for Subscription {
        fn drop(&mut self) {
            // Cancellation happens on the watcher, never in the callback.
            let _ = unsafe { CancelMibChangeNotify2(HANDLE(self.0 as *mut _)) };
        }
    }
}

pub(super) async fn watch_routes(state: &AppState) {
    let mut rx = state.accelerator.status.subscribe();
    let mut clear = 0;
    #[cfg(windows)]
    let mut events = None;
    loop {
        let current = *rx.borrow_and_update();
        if current.mode != Mode::Auto {
            #[cfg(windows)]
            drop(events.take());
            clear = 0;
            if rx.changed().await.is_err() {
                return;
            }
            continue;
        }
        #[cfg(windows)]
        if events.is_none() {
            events = events::Subscription::new();
        }
        #[cfg(windows)]
        let listening = events.is_some();
        #[cfg(not(windows))]
        let listening = false;
        // While paused, sample at fixed intervals. A burst of route deletions
        // must never satisfy all three clear samples in a single instant.
        let fast = current.active || !listening || current.error.is_some();
        tokio::select! {
            _ = rx.changed() => { clear = 0; continue; }
            _ = CHANGED.notified(), if !current.active => {
                tokio::time::sleep(Duration::from_millis(70)).await;
            }
            _ = tokio::time::sleep(Duration::from_secs(if fast { 2 } else { 15 })) => {}
        }
        let _lock = state.config_change.write().await;
        if state.accelerator.snapshot() != current {
            continue;
        }
        observe(state, current, detect(state).await, &mut clear).await;
    }
}

async fn observe(state: &AppState, current: Snapshot, detected: Option<bool>, clear: &mut u8) {
    let Some(detected) = detected else {
        *clear = 0;
        state.accelerator.publish(Snapshot {
            error: Some(SCAN_ERROR),
            ..current
        });
        return;
    };
    let target = ready(current.active, detected, clear);
    if target != current.active || matches!(current.error, Some(PAUSE_ERROR | SCAN_ERROR)) {
        reconcile(state, Mode::Auto, target).await;
    }
}

#[cfg(any(windows, test))]
fn external_route(ip: std::net::Ipv4Addr, bits: u8) -> bool {
    if bits <= 1 {
        return true;
    }
    let [a, b, _, _] = ip.octets();
    !(a == 0
        || a >= 224
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || (a == 100 && (64..=127).contains(&b))
        || (a == 198 && matches!(b, 18 | 19)))
}

pub(super) async fn adapters(State(state): State<AppState>) -> Result<Json<Vec<String>>, ApiError> {
    let device = state
        .config
        .read()
        .await
        .tun
        .as_ref()
        .map(|t| t.device.clone())
        .unwrap_or_default();
    tokio::task::spawn_blocking(move || virtual_adapters(&device))
        .await
        .map_err(internal_error)?
        .map(Json)
        .map_err(internal_error)
}

#[cfg(not(windows))]
fn virtual_adapters(_: &str) -> anyhow::Result<Vec<String>> {
    Ok(vec![])
}

#[cfg(windows)]
fn virtual_adapters(own: &str) -> anyhow::Result<Vec<String>> {
    use windows::Win32::NetworkManagement::{IpHelper::*, Ndis::IfOperStatusUp};
    let mut table = std::ptr::null_mut();
    unsafe { GetIfTable2(&mut table) }.ok()?;
    anyhow::ensure!(!table.is_null(), "无法读取网卡");
    // Windows owns the variable-length table. Copy aliases before freeing it.
    let rows = unsafe {
        std::slice::from_raw_parts(
            std::ptr::addr_of!((*table).Table).cast::<MIB_IF_ROW2>(),
            (*table).NumEntries as usize,
        )
    };
    let mut names: Vec<_> = rows
        .iter()
        .filter(|row| {
            row.OperStatus == IfOperStatusUp
                && row.Type != IF_TYPE_SOFTWARE_LOOPBACK
                && row.InterfaceAndOperStatusFlags._bitfield & 1 == 0
        })
        .map(|row| {
            String::from_utf16_lossy(
                &row.Alias[..row
                    .Alias
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(row.Alias.len())],
            )
        })
        .filter(|name| {
            !name.is_empty()
                && !name.eq_ignore_ascii_case(own)
                && !name.eq_ignore_ascii_case("MeowTun")
        })
        .collect();
    unsafe { FreeMibTable(table.cast()) }
    names.sort();
    Ok(names)
}

#[cfg(windows)]
fn competing_route(own_device: &str) -> Option<bool> {
    use windows::Win32::{
        NetworkManagement::{IpHelper::*, Ndis::IfOperStatusUp},
        Networking::WinSock::{AF_INET, MIB_IPPROTO_LOCAL},
    };
    struct Table(*mut MIB_IPFORWARD_TABLE2);
    impl Drop for Table {
        fn drop(&mut self) {
            unsafe { FreeMibTable(self.0.cast()) }
        }
    }
    let mut raw = std::ptr::null_mut();
    unsafe { GetIpForwardTable2(AF_INET, &mut raw) }.ok().ok()?;
    if raw.is_null() {
        return None;
    }
    let table = Table(raw);
    // IP Helper owns the variable-length array until FreeMibTable. AF_INET
    // restricts the union below to IPv4. Never create or delete OS routes here.
    let rows = unsafe {
        std::slice::from_raw_parts(
            std::ptr::addr_of!((*table.0).Table).cast::<MIB_IPFORWARD_ROW2>(),
            (*table.0).NumEntries as usize,
        )
    };
    let mut seen = std::collections::HashSet::new();
    let mut incomplete = false;
    for row in rows {
        if row.Protocol == MIB_IPPROTO_LOCAL || row.Loopback.as_bool() || row.ValidLifetime == 0 {
            continue;
        }
        let prefix = row.DestinationPrefix;
        let addr = unsafe { prefix.Prefix.Ipv4.sin_addr.S_un.S_addr };
        if !external_route(addr.to_ne_bytes().into(), prefix.PrefixLength)
            || !seen.insert(row.InterfaceIndex)
        {
            continue;
        }
        let mut iface = MIB_IF_ROW2 {
            InterfaceIndex: row.InterfaceIndex,
            ..Default::default()
        };
        if unsafe { GetIfEntry2(&mut iface) }.is_err() {
            incomplete = true;
            continue;
        }
        // The low flag is HardwareInterface. Ignore the normal physical
        // gateway, loopback, inactive interfaces and this instance's adapter.
        if iface.OperStatus != IfOperStatusUp
            || iface.Type == IF_TYPE_SOFTWARE_LOOPBACK
            || iface.InterfaceAndOperStatusFlags._bitfield & 1 != 0
        {
            continue;
        }
        let end = iface
            .Alias
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(iface.Alias.len());
        if !String::from_utf16_lossy(&iface.Alias[..end]).eq_ignore_ascii_case(own_device) {
            return Some(true);
        }
    }
    (!incomplete).then_some(false)
}

#[cfg(not(windows))]
fn competing_route(_: &str) -> Option<bool> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[tokio::test]
    async fn windows_route_subscription_receives_initial_notice() {
        let registration = events::Subscription::new().expect("route notification registration");
        tokio::time::timeout(Duration::from_secs(3), CHANGED.notified())
            .await
            .unwrap();
        drop(registration);
    }

    #[tokio::test]
    async fn automatic_pause_survives_scan_failure_and_reconnect() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yaml");
        let mut config = crate::config::Config::default();
        normalize_core_config(&mut config);
        let yaml = serde_yaml::to_string(&config).unwrap();
        let state = ApiServer::new("127.0.0.1", 0, config, path.clone(), &yaml).app_state();
        state.tun.remember(true).unwrap();
        let mut clear = 0;
        let guard = &state.accelerator;
        guard.publish(Snapshot {
            mode: Mode::Auto,
            ..Default::default()
        });
        let check = async |value| {
            let status = guard.snapshot();
            assert_eq!(status.active, value);
            assert!(state.tun.snapshot().saved);
            if value {
                assert_eq!(
                    check_capture(&state).await.unwrap_err().0,
                    StatusCode::CONFLICT
                );
            }
        };
        for (detected, active) in [
            (Some(true), true),
            (Some(false), true),
            (None, true),
            (Some(false), true),
            (Some(false), true),
            (Some(true), true),
            (Some(false), true),
            (Some(false), true),
            (Some(false), false),
        ] {
            observe(&state, guard.snapshot(), detected, &mut clear).await;
            check(active).await;
            assert_eq!(guard.snapshot().error.is_some(), detected.is_none());
        }
        let _ = update(State(state.clone()), Json(Choice { mode: Mode::Always }))
            .await
            .unwrap();
        assert!(Guard::load(&path).snapshot().active);
        let _ = update(State(state.clone()), Json(Choice { mode: Mode::Off }))
            .await
            .unwrap();
        assert_eq!(Guard::load(&path).snapshot(), Snapshot::default());
        assert!(state.tun.snapshot().saved);
    }

    #[test]
    fn ignore_local_routes_and_delay_resume() {
        for ip in [
            "192.168.3.1",
            "100.64.0.1",
            "198.18.0.1",
            "127.0.0.1",
            "224.0.0.0",
            "169.254.3.2",
            "10.0.0.0",
        ] {
            assert!(!external_route(ip.parse().unwrap(), 24));
        }
        for (ip, prefix) in [
            ("0.0.0.0", 0),
            ("0.0.0.0", 1),
            ("128.0.0.0", 1),
            ("203.0.113.14", 32),
        ] {
            assert!(external_route(ip.parse().unwrap(), prefix));
        }
        let mut clear = 0;
        assert!(ready(false, true, &mut clear));
        assert!(ready(true, false, &mut clear));
        assert!(ready(true, false, &mut clear));
        assert!(ready(true, true, &mut clear));
        assert!(ready(true, false, &mut clear));
        assert!(ready(true, false, &mut clear));
        assert!(!ready(true, false, &mut clear));
    }
}
