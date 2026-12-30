//! A single desktop account leases a kernel. The service is idle between leases.
use super::*;
use anyhow::ensure;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::OnceLock;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::windows::named_pipe::NamedPipeClient,
};
use windows_service::{
    service::*,
    service_control_handler::{self, ServiceControlHandlerResult as Reply},
    service_dispatcher,
};

mod broker;
#[path = "service/windows.rs"]
pub(crate) mod platform;
pub(crate) use platform::manage;
const NAME: &str = "ClashMeowTun";
// A v1 worker can leave loopback DNS behind on forced shutdown. Require the
// matching supervisor before handing a new TUN session to a service.
const PIPE: &str = r"\\.\pipe\ClashMeowTun-v2";
const MISSING: &str = "请点击 TUN 旁的齿轮安装或修复服务";
const FAILURE: &str = "TUN 服务启动失败，请检查端口、网卡和配置，或点击 TUN 旁的齿轮修复服务";
const UNSUPPORTED: &str = "服务模式仅支持本机监听、内置内核和静态节点，请检查配置";
static OWNER: OnceLock<String> = OnceLock::new();

pub(crate) fn installed() -> bool {
    platform::state().is_some()
}
pub(crate) fn available() -> bool {
    platform::pid().is_some()
}
pub(super) async fn status() -> Json<Value> {
    let s = platform::state();
    Json(
        json!({"installed":s.is_some(),"running":s.is_some_and(|s|s.current_state==ServiceState::Running),"admin":elevated()}),
    )
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Action {
    install: bool,
    confirm: bool,
}
pub(super) async fn configure(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(a): Json<Action>,
) -> Result<StatusCode, ApiError> {
    if !a.confirm || !privacy::local_origin(&headers, state.manager_port) {
        return Err((StatusCode::FORBIDDEN, "请从本机设置确认操作".into()));
    }
    let _guard = state.config_change.write().await;
    state.privacy.check_idle()?;
    if state.meow.lock().await.managed() || state.tun.snapshot().pending.is_some() {
        return Err((StatusCode::CONFLICT, "请先关闭 TUN 和网络保护".into()));
    }
    tokio::task::spawn_blocking(move || manage(a.install, None))
        .await
        .map_err(internal_error)?
        .map_err(|_| {
            (
                StatusCode::BAD_REQUEST,
                "服务操作未完成，请确认 Windows 授权并检查安装包".into(),
            )
        })?;
    Ok(StatusCode::NO_CONTENT)
}

windows_service::define_windows_service!(entry, worker);
pub(crate) fn dispatch(owner: String) -> Result<()> {
    OWNER
        .set(owner)
        .map_err(|_| anyhow::anyhow!("service already started"))?;
    service_dispatcher::start(NAME, entry)?;
    Ok(())
}
fn worker(_: Vec<std::ffi::OsString>) {
    let (tx, mut rx) = tokio::sync::mpsc::channel(1);
    let Ok(handle) = service_control_handler::register(NAME, move |event| match event {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            let _ = tx.try_send(());
            Reply::NoError
        }
        ServiceControl::Interrogate => Reply::NoError,
        _ => Reply::NotImplemented,
    }) else {
        return;
    };
    let report = |current_state, code| {
        handle.set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state,
            controls_accepted: if current_state == ServiceState::Running {
                ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
            } else {
                ServiceControlAccept::empty()
            },
            exit_code: ServiceExitCode::Win32(code),
            checkpoint: 0,
            wait_hint: Duration::default(),
            process_id: None,
        })
    };
    let result = (|| -> Result<()> {
        platform::verify_worker()?;
        crate::core::meow_core::recover_dns(None);
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?
            .block_on(async {
                let mut pipe = platform::server(OWNER.get().unwrap(), PIPE)?;
                report(ServiceState::Running, 0)?;
                let adapter = Arc::new(crate::wintun::Reservation::default());
                let mut warm = false;
                loop {
                    // Retain only the disconnected adapter briefly across service
                    // restarts and rapid toggles. An idle service does no polling.
                    tokio::select! {
                        _=rx.recv()=>break,
                        r=pipe.connect()=>r?,
                        _=tokio::time::sleep(Duration::from_secs(30)),if warm=>{
                            adapter.release().await;
                            warm=false;
                            continue;
                        }
                    }
                    warm = tokio::select! {
                        _=rx.recv()=>break,
                        result=broker::serve(&mut pipe,&adapter)=>result.is_ok()
                    };
                    if !warm {
                        adapter.release().await;
                    }
                    // Drop outstanding overlapped reads before accepting another
                    // account session. Never reuse a previous client's read buffer.
                    let _ = pipe.disconnect();
                    drop(pipe);
                    pipe = next_pipe(OWNER.get().unwrap(), PIPE).await?;
                }
                Ok(())
            })
    })();
    let _ = report(ServiceState::Stopped, if result.is_ok() { 0 } else { 1 });
}

async fn next_pipe(
    owner: &str,
    name: &str,
) -> Result<tokio::net::windows::named_pipe::NamedPipeServer> {
    for _ in 0..50 {
        if let Ok(pipe) = platform::server(owner, name) {
            return Ok(pipe);
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    platform::server(owner, name)
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Protection {
    pub node: crate::config::ProxyConfig,
    pub dns: std::net::Ipv4Addr,
    pub deny: String,
    pub block_http: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Start {
    pub config: crate::config::Config,
    pub processes: bool,
    pub protection: Option<Protection>,
}
#[derive(Serialize, Deserialize)]
struct Gateway {
    port: u16,
    key: String,
    #[serde(default)]
    large_reload: bool,
}
pub(crate) struct Lease {
    pipe: NamedPipeClient,
    gateway: Gateway,
    pid: u32,
}
impl Lease {
    pub(crate) fn large_reload(&self) -> bool {
        self.gateway.large_reload
    }

    pub(crate) fn alive(&self) -> bool {
        let mut buf = [0u8; 1];
        matches!(self.pipe.try_read(&mut buf),Err(e) if e.kind()==std::io::ErrorKind::WouldBlock)
    }
    pub(crate) fn service_alive(&self) -> bool {
        self.alive() && platform::pid() == Some(self.pid)
    }
    pub(crate) fn request(
        &self,
        client: &reqwest::Client,
        method: reqwest::Method,
        path: &str,
    ) -> reqwest::RequestBuilder {
        client
            .request(
                method,
                format!(
                    "http://127.0.0.1:{}/{}",
                    self.gateway.port,
                    path.trim_start_matches('/')
                ),
            )
            .bearer_auth(&self.gateway.key)
    }
    pub(crate) async fn close(mut self) {
        let _ = tokio::time::timeout(Duration::from_secs(6), async {
            self.pipe.write_u8(0).await?;
            self.pipe.read_u8().await
        })
        .await;
    }
}
async fn connect() -> Result<(NamedPipeClient, u32), ApiError> {
    let pid = platform::pid().ok_or((StatusCode::FORBIDDEN, MISSING.into()))?;
    for _ in 0..20 {
        if let Ok(p) = platform::connect(PIPE, pid) {
            return Ok((p, pid));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Err((
        StatusCode::SERVICE_UNAVAILABLE,
        "无法连接新版 TUN 服务，请点击 TUN 旁的齿轮并选择「修复服务」".into(),
    ))
}
fn prepare_start(
    path: &std::path::Path,
    mut config: crate::config::Config,
    protection: Option<Protection>,
    previous: Option<crate::compat::Bridge>,
) -> Result<(Vec<u8>, Option<crate::compat::Bridge>), ApiError> {
    let processes = if protection.is_some() {
        config.proxies = None;
        config.proxy_groups = None;
        config.rules = None;
        config.dns = None;
        config.rule_providers = None;
        config.proxy_providers = None;
        config.sub_rules = None;
        config.hosts = None;
        config.allow_lan = false;
        false
    } else {
        let chain = crate::proxy_chain::Chain::load(path).map_err(internal_error)?;
        let routing = crate::app_routing::Routing::load(path).map_err(internal_error)?;
        crate::app_routing::apply_runtime(&mut config, &chain, &routing).map_err(internal_error)?
    };
    config.secret = None;
    config.external_controller = None;
    // Only the desktop manager runs the companion. The service receives
    // native loopback SS2022 adapters, never the upstream credentials.
    let bridge =
        crate::compat::Bridge::prepare(&mut config, previous.as_ref()).map_err(internal_error)?;
    broker::validate(&config).map_err(|_| (StatusCode::BAD_REQUEST, UNSUPPORTED.into()))?;
    let data = serde_json::to_vec(&Start {
        config,
        processes,
        protection,
    })
    .map_err(internal_error)?;
    if data.len() > PROFILE_BODY_LIMIT {
        return Err((StatusCode::BAD_REQUEST, UNSUPPORTED.into()));
    }
    Ok((data, bridge))
}

pub(super) async fn begin(
    state: &AppState,
    config: crate::config::Config,
    protection: Option<Protection>,
) -> Result<(), ApiError> {
    let path = state.config_path.clone();
    let previous = state.meow.lock().await.bridge();
    let (data, bridge) =
        tokio::task::spawn_blocking(move || prepare_start(&path, config, protection, previous))
            .await
            .map_err(internal_error)??;
    // Finish all local validation before taking down a working listener.
    if state.meow.lock().await.managed() {
        state
            .meow
            .lock()
            .await
            .stop()
            .await
            .map_err(internal_error)?;
    }
    let (mut pipe, pid) = connect().await?;
    state
        .meow
        .lock()
        .await
        .stop()
        .await
        .map_err(internal_error)?;
    let start = async {
        pipe.write_u32(data.len() as u32).await?;
        pipe.write_all(&data).await?;
        let len = pipe.read_u32().await? as usize;
        ensure!((1..=4096).contains(&len));
        let mut body = vec![0; len];
        pipe.read_exact(&mut body).await?;
        Ok::<Gateway, anyhow::Error>(serde_json::from_slice(&body)?)
    };
    let gateway = tokio::time::timeout(Duration::from_secs(50), start)
        .await
        .ok()
        .and_then(Result::ok)
        .ok_or((StatusCode::BAD_GATEWAY, FAILURE.into()))?;
    state
        .meow
        .lock()
        .await
        .attach(Lease { pipe, gateway, pid }, bridge)
        .map_err(internal_error)
}

pub(super) async fn enable(state: &AppState) -> Result<(), ApiError> {
    let config = state.config.read().await.clone();
    let result = async {
        begin(state, config, None).await?;
        wait_for_controller(state).await?;
        tokio::time::timeout(Duration::from_secs(15), async {
            while !tun_enabled(state).await? {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            verify_proxy_chain(state).await
        })
        .await
        .map_err(|_| (StatusCode::BAD_GATEWAY, FAILURE.into()))?
    }
    .await;
    if result.is_err() {
        let mut core = state.meow.lock().await;
        let restore = core.managed() || core.status() != Status::Running;
        drop(core);
        if restore {
            start_and_verify(state, true).await?;
        }
    }
    result
}
