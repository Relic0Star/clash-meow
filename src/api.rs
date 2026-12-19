use crate::core::meow_core::{MeowCore, Status};
use crate::normalize_core_config;
use crate::profile_store::ProfileStore;
use anyhow::Result;
use axum::extract::Query;
use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    response::Html,
    response::IntoResponse,
    routing::{any, get},
    Json, Router,
};
use serde::Deserialize;
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::RwLock as TokioRwLock;
use tokio::sync::RwLock;

const EMBEDDED_FRONTEND: &str = include_str!("../frontend/index.html");
const EMBEDDED_TAURI_BRIDGE: &str = include_str!("../frontend/tauri-bridge.js");

#[derive(Clone)]
pub struct ApiServer {
    tun: Arc<crate::tun_state::TunState>,
    config_change: Arc<tokio::sync::Mutex<()>>,
    pub host: String,
    pub port: u16,
    pub config: Arc<RwLock<crate::config::Config>>,
    pub config_path: PathBuf,
    pub profiles: ProfileStore,
    pub meow: Arc<tokio::sync::Mutex<MeowCore>>,
    pub subscription_client: Arc<TokioRwLock<reqwest::Client>>,
}

impl ApiServer {
    pub fn new(host: &str, port: u16, config: crate::config::Config, config_path: PathBuf) -> Self {
        let profiles = ProfileStore::new(
            config_path
                .parent()
                .unwrap_or_else(|| std::path::Path::new("."))
                .join("data"),
        );
        if profiles
            .list()
            .map(|items| items.is_empty())
            .unwrap_or(false)
        {
            if let Ok(yaml) = serde_yaml::to_string(&config) {
                let _ = profiles.create("默认配置", &yaml);
            }
        }
        Self {
            tun: Arc::new(crate::tun_state::TunState::load(&config_path)),
            config_change: Arc::new(tokio::sync::Mutex::new(())),
            host: host.to_string(),
            port,
            config: Arc::new(RwLock::new(config)),
            config_path,
            profiles,
            meow: Arc::new(tokio::sync::Mutex::new(MeowCore::new())),
            subscription_client: Arc::new(TokioRwLock::new(
                reqwest::Client::builder()
                    .timeout(std::time::Duration::from_secs(30))
                    .build()
                    .unwrap_or_default(),
            )),
        }
    }

    fn app_state(&self) -> Result<AppState> {
        Ok(AppState {
            tun: Arc::clone(&self.tun),
            config_change: Arc::clone(&self.config_change),
            config: Arc::clone(&self.config),
            config_path: self.config_path.clone(),
            profiles: self.profiles.clone(),
            meow: self.meow.clone(),
            subscription_client: self.subscription_client.clone(),
            // Local controller traffic must not go through the system proxy (possibly Meow itself).
            controller_client: reqwest::Client::builder()
                .no_proxy()
                // Restarts replace the server at the same address. Never reuse its old sockets.
                .pool_max_idle_per_host(0)
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(4))
                .build()?,
        })
    }

    pub async fn shutdown(&self) -> Result<()> {
        let _guard = self.config_change.lock().await;
        let _ = crate::system_proxy::disable();
        if let Ok(state) = self.app_state() {
            let _ = suspend_tun(&state).await;
        }
        self.meow.lock().await.stop().await
    }

    pub async fn run(&self, listener: tokio::net::TcpListener) -> Result<()> {
        let state = self.app_state()?;
        let frontend_root = std::env::current_exe()?
            .parent()
            .ok_or_else(|| anyhow::anyhow!("executable has no parent directory"))?
            .join("frontend");
        let app = Router::new()
            .route("/", get(index))
            .route(
                "/favicon.ico",
                get(|| async {
                    (
                        [(axum::http::header::CONTENT_TYPE, "image/x-icon")],
                        include_bytes!("../icon.ico").as_slice(),
                    )
                }),
            )
            .route("/tauri-bridge.js", get(tauri_bridge))
            .nest_service(
                "/assets",
                tower_http::services::ServeDir::new(frontend_root.join("assets")),
            )
            .route("/*path", any(serve_frontend_file))
            .route("/health", get(health))
            .route("/api/language", axum::routing::put(set_language))
            .route(
                "/api/updates/check",
                axum::routing::post(crate::updates::check),
            )
            .route(
                "/api/updates/open",
                axum::routing::post(crate::updates::open_release),
            )
            .route("/version", get(core_version))
            .route("/proxies", get(core_proxies))
            .route("/rules", get(core_rules))
            .route("/connections", get(core_connections))
            .route("/traffic", get(core_traffic))
            .route("/group", get(core_groups))
            .route("/configs", get(get_config))
            .route("/v1/status", get(get_status))
            .route("/v1/config", get(get_config).post(update_config))
            .route("/v1/config.yaml", get(get_config_yaml))
            .route("/api/runtime/yaml", get(get_config_yaml))
            .route("/api/clash-info", get(get_clash_info))
            .route("/api/runtime/config", get(get_config))
            .route("/v1/proxies", get(list_proxies))
            .route("/v1/rules", get(list_rules))
            .route("/api/profiles", get(list_profiles).post(import_profile))
            .route(
                "/api/profiles/:id/activate",
                axum::routing::post(activate_profile),
            )
            .route(
                "/api/profiles/save",
                axum::routing::post(save_profile_content),
            )
            .route("/api/profiles/:id/content", get(get_profile_content))
            .route(
                "/api/profiles/:id/update",
                axum::routing::post(update_profile),
            )
            .route(
                "/api/profiles/:id",
                axum::routing::patch(patch_profile).delete(delete_profile),
            )
            .route(
                "/api/profiles/reorder",
                axum::routing::put(reorder_profiles),
            )
            .route(
                "/api/app-routing",
                get(get_app_routing).put(update_app_routing),
            )
            .route("/api/running-apps", get(running_apps))
            .route("/api/state", get(get_state))
            .route("/api/core/start", axum::routing::post(start_core))
            .route("/api/core/stop", axum::routing::post(stop_core))
            .route("/api/core/reload", axum::routing::post(reload_core))
            .route("/api/logs", get(get_logs))
            .route("/api/logs/clear", axum::routing::post(clear_logs))
            .route("/api/core/tun", get(tun_status).put(toggle_tun))
            .route("/api/core/proxies", get(core_proxies))
            .route("/api/core/groups", get(core_groups))
            .route("/api/core/connections", get(core_connections))
            .route("/api/core/traffic", get(core_traffic))
            .route("/api/core/rules", get(core_rules))
            .route(
                "/api/core/groups/:name/select",
                axum::routing::put(select_core_proxy),
            )
            .route("/api/core/proxies/:name/delay", get(core_proxy_delay))
            .route("/api/core/dns/flush", axum::routing::post(flush_core_dns))
            .route(
                "/api/core/connections/close",
                axum::routing::delete(close_core_connections),
            )
            .route(
                "/api/system-proxy",
                get(get_system_proxy)
                    .post(enable_system_proxy)
                    .delete(disable_system_proxy),
            )
            .with_state(state);
        axum::serve(listener, app).await?;
        Ok(())
    }
}

#[derive(Clone)]
struct AppState {
    tun: Arc<crate::tun_state::TunState>,
    config_change: Arc<tokio::sync::Mutex<()>>,
    controller_client: reqwest::Client,
    config: Arc<RwLock<crate::config::Config>>,
    config_path: PathBuf,
    profiles: ProfileStore,
    meow: Arc<tokio::sync::Mutex<MeowCore>>,
    subscription_client: Arc<TokioRwLock<reqwest::Client>>,
}

async fn set_language(
    State(state): State<AppState>,
    Json(language): Json<crate::language::Language>,
) -> Result<StatusCode, ApiError> {
    crate::language::save(&state.config_path, language).map_err(internal_error)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn index() -> Html<String> {
    let path = std::env::current_exe().ok().and_then(|exe| {
        exe.parent()
            .map(|parent| parent.join("frontend/index.html"))
    });
    let mut html = match path {
        Some(path) => tokio::fs::read_to_string(path)
            .await
            .unwrap_or_else(|_| EMBEDDED_FRONTEND.to_owned()),
        None => EMBEDDED_FRONTEND.to_owned(),
    };
    html = html.replacen(
        "lang=\"zh-CN\"",
        &format!("lang=\"{}\"", crate::language::current().code()),
        1,
    );
    if let Some(pos) = html.find("</head>") {
        html.insert_str(pos, &format!(
            "<meta name=\"clash-meow-version\" content=\"{}\"><script src=\"/tauri-bridge.js\"></script>\n",
            crate::updates::CURRENT
        ));
    }
    Html(html)
}

async fn tauri_bridge() -> axum::response::Response {
    axum::response::Response::builder()
        .header(
            axum::http::header::CONTENT_TYPE,
            "text/javascript; charset=utf-8",
        )
        .body(axum::body::Body::from(EMBEDDED_TAURI_BRIDGE))
        .unwrap()
}

async fn serve_frontend_file(AxumPath(path): AxumPath<String>) -> axum::response::Response {
    let Some(root) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|parent| parent.join("frontend")))
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let relative = std::path::Path::new(&path);
    if relative
        .components()
        .any(|component| !matches!(component, std::path::Component::Normal(_)))
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    let bytes = tokio::fs::read(root.join(relative))
        .await
        .or_else(|e| match path.as_str() {
            "meow.js" => Ok(include_bytes!("../frontend/meow.js").to_vec()),
            "i18n.js" => Ok(include_bytes!("../frontend/i18n.js").to_vec()),
            "meow.css" => Ok(include_bytes!("../frontend/meow.css").to_vec()),
            _ => Err(e),
        });
    match bytes {
        Ok(bytes) => {
            let content_type = match relative
                .extension()
                .and_then(|value| value.to_str())
                .unwrap_or("")
            {
                "js" | "mjs" => "text/javascript; charset=utf-8",
                "css" => "text/css; charset=utf-8",
                "svg" => "image/svg+xml",
                "png" => "image/png",
                "jpg" | "jpeg" => "image/jpeg",
                "ico" => "image/x-icon",
                "woff" => "font/woff",
                "woff2" => "font/woff2",
                "ttf" => "font/ttf",
                "json" => "application/json",
                _ => "application/octet-stream",
            };
            axum::response::Response::builder()
                .header(axum::http::header::CONTENT_TYPE, content_type)
                .body(axum::body::Body::from(bytes))
                .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
        }
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({"ok": true}))
}

type ProxyResult = Result<Json<crate::system_proxy::SystemProxyStatus>, ApiError>;

async fn get_system_proxy() -> ProxyResult {
    crate::system_proxy::status()
        .map(Json)
        .map_err(internal_error)
}

async fn enable_system_proxy(State(state): State<AppState>) -> ProxyResult {
    let config = state.config.read().await;
    let port = config
        .mixed_port
        .filter(|p| *p > 0)
        .or((config.port > 0).then_some(config.port))
        .ok_or((StatusCode::BAD_REQUEST, "请先设置 HTTP 或混合端口".into()))?;
    let mut core = state.meow.lock().await;
    if core.status() != Status::Running {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "Meow 未运行，请先重启内核".into(),
        ));
    }
    tokio::time::timeout(
        Duration::from_secs(2),
        tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port)),
    )
    .await
    .ok()
    .and_then(Result::ok)
    .ok_or((
        StatusCode::BAD_GATEWAY,
        format!("本机端口 {port} 未就绪，请检查内核日志和端口占用"),
    ))?;
    crate::system_proxy::enable(port)
        .map(Json)
        .map_err(internal_error)
}

async fn disable_system_proxy() -> ProxyResult {
    crate::system_proxy::disable()
        .map(Json)
        .map_err(internal_error)
}
type ApiError = (StatusCode, String);

async fn get_status(State(state): State<AppState>) -> Json<serde_json::Value> {
    let (status, healthy, error) = core_health(&state).await;
    let controller = state.config.read().await.external_controller.clone();
    Json(serde_json::json!({
        "status":status,"core":status,"error":error,"version":"meow-rs",
        "controller":controller,"healthy":healthy
    }))
}

async fn start_core(State(state): State<AppState>) -> Result<Json<serde_json::Value>, ApiError> {
    launch_core(&state, false).await
}

async fn reload_core(State(state): State<AppState>) -> Result<Json<serde_json::Value>, ApiError> {
    launch_core(&state, true).await
}

async fn launch_core(state: &AppState, restart: bool) -> Result<Json<serde_json::Value>, ApiError> {
    if !restart
        && state.tun.snapshot().pending.is_some()
        && state.meow.lock().await.status() == Status::Running
    {
        return Ok(Json(
            serde_json::json!({"status":"running","core":"meow-rs","healthy":true,"reloaded":false}),
        ));
    }
    let guard = Arc::clone(&state.config_change).lock_owned().await;
    let cold = state.meow.lock().await.status() != Status::Running;
    let result = launch_core_locked(state, restart).await?;
    if cold && state.tun.snapshot().saved {
        // Enable after the controller is ready, independently of the first WebView paint.
        let state = state.clone();
        state.tun.begin(true);
        tokio::spawn(async move {
            let _guard = guard;
            let error = set_tun(&state, true).await.err().map(|(_, e)| e);
            state.tun.finish(error);
        });
    }
    Ok(result)
}

async fn launch_core_locked(
    state: &AppState,
    restart: bool,
) -> Result<Json<serde_json::Value>, ApiError> {
    let proxy = restart
        && crate::system_proxy::status()
            .map_err(internal_error)?
            .managed;
    if proxy {
        disable_system_proxy().await?;
    }
    let resume = restart && suspend_tun(state).await?;
    {
        let config = state.config.read().await;
        let mut core = state.meow.lock().await;
        if restart {
            core.stop().await.map_err(internal_error)?;
        }
        core.start(&config, &state.config_path)
            .await
            .map_err(|error| (StatusCode::BAD_REQUEST, error.to_string()))?;
    }
    wait_for_controller(state).await?;
    if proxy {
        enable_system_proxy(State(state.clone())).await?;
    }
    if resume {
        set_tun(state, true).await?;
    }
    Ok(Json(serde_json::json!({
        "status":"running", "core":"meow-rs", "healthy":true, "reloaded":restart
    })))
}

// A live process can still be loading rules and geodata. Keep stop and log requests responsive.
async fn wait_for_controller(state: &AppState) -> Result<(), ApiError> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    loop {
        let (status, healthy, error) = core_health(state).await;
        if healthy {
            return Ok(());
        }
        if status != "starting" || tokio::time::Instant::now() >= deadline {
            return Err((
                StatusCode::BAD_GATEWAY,
                error.unwrap_or_else(|| "meow 核心未运行".into()),
            ));
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}

async fn core_health(state: &AppState) -> (&'static str, bool, Option<String>) {
    {
        let mut core = state.meow.lock().await;
        let status = core.status();
        if status != Status::Running {
            return (status_name(&status), false, core.error());
        }
    }
    let request = match controller_request(state, reqwest::Method::GET, "/version").await {
        Ok(request) => request,
        Err((_, message)) => return ("error", false, Some(message)),
    };
    match request.timeout(Duration::from_millis(750)).send().await {
        Ok(response) if response.status().is_success() => ("running", true, None),
        Ok(response) => (
            "error",
            false,
            Some(format!("Meow 控制器返回 {}", response.status())),
        ),
        Err(error) if error.is_request() || error.is_connect() || error.is_timeout() => (
            "starting",
            false,
            Some("核心进程正在启动，控制器尚未就绪".into()),
        ),
        Err(error) => ("error", false, Some(error.to_string())),
    }
}

async fn stop_core(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let _guard = state.config_change.lock().await;
    crate::system_proxy::disable().map_err(internal_error)?;
    let _ = suspend_tun(&state).await;
    state
        .meow
        .lock()
        .await
        .stop()
        .await
        .map(|_| Json(serde_json::json!({"status":"stopped","core":"meow-rs","healthy":false})))
        .map_err(internal_error)
}

#[cfg(windows)]
fn elevated() -> bool {
    unsafe { windows::Win32::UI::Shell::IsUserAnAdmin().as_bool() }
}
#[cfg(not(windows))]
fn elevated() -> bool {
    false
}

async fn tun_enabled(state: &AppState) -> Result<bool, ApiError> {
    let config = core_json(State(state.clone()), "/configs").await?;
    Ok(config
        .pointer("/tun/enable")
        .and_then(|v| v.as_bool())
        .unwrap_or(false))
}

fn tun_response(state: &AppState, enabled: bool) -> Json<serde_json::Value> {
    let progress = state.tun.snapshot();
    Json(serde_json::json!({
        "enable":enabled,"admin":elevated(),"supported":cfg!(windows),
        "saved":progress.saved,"pending":progress.pending,"error":progress.error
    }))
}

async fn tun_status(State(state): State<AppState>) -> Result<Json<serde_json::Value>, ApiError> {
    let running = state.meow.lock().await.status() == Status::Running;
    let enabled = if let Some(target) = state.tun.snapshot().pending {
        // Report the last confirmed state during an in-flight transition.
        !target
    } else {
        running && tun_enabled(&state).await?
    };
    Ok(tun_response(&state, enabled))
}

#[derive(Deserialize)]
struct TunToggle {
    enable: bool,
}

async fn toggle_tun(
    State(state): State<AppState>,
    Json(toggle): Json<TunToggle>,
) -> Result<Json<serde_json::Value>, ApiError> {
    // A page refresh must not abandon an in-flight driver operation or its preference write.
    tokio::spawn(async move {
        let _guard = state.config_change.lock().await;
        let target = toggle.enable;
        let running = state.meow.lock().await.status() == Status::Running;
        let current = running && tun_enabled(&state).await?;
        state.tun.begin(target);
        let result = async {
            if current != target {
                set_tun(&state, target).await?;
            }
            state
                .tun
                .remember(target)
                .map_err(|e| internal_error(format!("无法保存 TUN 偏好：{e}")))?;
            Ok::<_, ApiError>(())
        }
        .await;
        state
            .tun
            .finish(result.as_ref().err().map(|(_, e)| e.clone()));
        result?;
        Ok(tun_response(&state, target))
    })
    .await
    .map_err(internal_error)?
}

async fn suspend_tun(state: &AppState) -> Result<bool, ApiError> {
    if state.meow.lock().await.status() != Status::Running
        || !tun_enabled(state).await.unwrap_or(false)
    {
        return Ok(false);
    }
    set_tun(state, false).await?;
    Ok(true)
}

async fn set_tun(state: &AppState, enable: bool) -> Result<(), ApiError> {
    if enable && !elevated() {
        return Err((
            StatusCode::FORBIDDEN,
            "请从托盘退出 Clash Meow，再右键以管理员身份运行后开启虚拟网卡。".into(),
        ));
    }
    let mut tun = state.config.read().await.tun.clone().unwrap_or_default();
    tun.enable = enable;
    #[cfg(windows)]
    if enable {
        let config = state.config.read().await;
        crate::tun_state::choose_address(&mut tun, config.dns.as_ref());
    }
    let request = controller_request(state, reqwest::Method::PATCH, "/configs").await?;
    {
        let mut core = state.meow.lock().await;
        if core.status() != Status::Running {
            return Err((StatusCode::SERVICE_UNAVAILABLE, "Meow 内核未运行".into()));
        }
        if enable
            && !core
                .path()
                .is_some_and(|p| p.with_file_name("wintun.dll").is_file())
        {
            return Err((
                StatusCode::BAD_REQUEST,
                "meow.exe 旁缺少 wintun.dll，请重新解压完整发布包。".into(),
            ));
        }
    }
    // config_change protects lifecycle operations. Release the process lock before
    // waiting for Wintun so that /state, /logs and /proxies remain responsive.
    let response = request
        .timeout(Duration::from_secs(40))
        .json(&serde_json::json!({"tun":tun}))
        .send()
        .await
        .map_err(internal_error)?;
    if !response.status().is_success() {
        return Err((response.status(), response.text().await.unwrap_or_default()));
    }
    if tun_enabled(state).await? != enable {
        return Err((
            StatusCode::BAD_GATEWAY,
            "Meow 未完成虚拟网卡切换，请检查管理员权限及其他客户端的 TUN 状态。".into(),
        ));
    }
    Ok(())
}

async fn get_logs(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(serde_json::json!({"logs":state.meow.lock().await.logs()}))
}

async fn clear_logs(State(state): State<AppState>) -> Json<serde_json::Value> {
    state.meow.lock().await.clear_logs();
    Json(serde_json::json!({"status":"success"}))
}

async fn get_state(State(state): State<AppState>) -> Json<serde_json::Value> {
    let (status, healthy, error) = core_health(&state).await;
    if status == "error" && state.meow.lock().await.status() == Status::Error {
        let _ = crate::system_proxy::disable();
    }
    let config = state.config.read().await;
    let core_guard = state.meow.lock().await;
    let core_path = config
        .core_path
        .clone()
        .or_else(|| core_guard.path().map(|p| p.to_string_lossy().to_string()));
    let logs = core_guard.logs();
    Json(
        serde_json::json!({"manager":"running","admin":elevated(),"core":status,"healthy":healthy,"error":error,"core_path":core_path,"message":error.clone().unwrap_or_default(),"mode":config.mode,"port":config.port,"socks-port":config.socks_port,"external-controller":config.external_controller,"proxy_count":config.proxies.as_ref().map_or(0,Vec::len),"rule_count":config.rules.as_ref().map_or(0,Vec::len),"logs":logs}),
    )
}

async fn list_profiles(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let profiles = state.profiles.list().map_err(internal_error)?;
    let current = profiles
        .iter()
        .find(|profile| profile.active)
        .map(|profile| profile.id.clone());
    let items: Vec<serde_json::Value> = profiles
        .into_iter()
        .enumerate()
        .map(|(index, profile)| {
            serde_json::json!({
                "uid": profile.id,
                "index": index.to_string(),
                "name": profile.name,
                "desc": "",
                "type": if profile.url.is_some() { "remote" } else { "local" },
                "url": profile.url,
                "file": profile.file,
                "selected": [],
                "updated": null,
                "option": profile.option.clone().unwrap_or_else(|| serde_json::json!({
                    "merge": null,
                    "script": null,
                    "rules": null,
                    "proxies": null,
                    "groups": null,
                    "with_proxy": false,
                    "self_proxy": false,
                    "user_agent": null,
                    "timeout_seconds": null,
                    "danger_accept_invalid_certs": false,
                    "allow_auto_update": true,
                })),
                "home": null,
            })
        })
        .collect();
    Ok(Json(serde_json::json!({"items":items,"current":current})))
}

async fn get_profile_content(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<String, (StatusCode, String)> {
    let info = state
        .profiles
        .list()
        .map_err(internal_error)?
        .into_iter()
        .find(|profile| profile.id == id)
        .ok_or((StatusCode::NOT_FOUND, "profile not found".into()))?;
    tokio::fs::read_to_string(state.profiles.root().join("profiles").join(info.file))
        .await
        .map_err(internal_error)
}

async fn delete_profile(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<StatusCode, (StatusCode, String)> {
    state.profiles.delete(&id).map_err(internal_error)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct ProfilePatch {
    name: Option<String>,
    url: Option<String>,
    option: Option<serde_json::Value>,
}

async fn patch_profile(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(payload): Json<ProfilePatch>,
) -> Result<StatusCode, (StatusCode, String)> {
    if let Some(url) = payload.url.as_deref().map(str::trim) {
        if !url.is_empty()
            && reqwest::Url::parse(url)
                .map(|parsed| !matches!(parsed.scheme(), "http" | "https"))
                .unwrap_or(true)
        {
            return Err((
                StatusCode::BAD_REQUEST,
                "订阅链接必须是有效的 HTTP 或 HTTPS URL".into(),
            ));
        }
    }
    let source_changed = payload.url.is_some() || payload.option.is_some();
    let active = state
        .profiles
        .list()
        .map_err(internal_error)?
        .into_iter()
        .find(|profile| profile.id == id)
        .map(|profile| profile.active)
        .ok_or((StatusCode::NOT_FOUND, "找不到指定配置".into()))?;
    if let Some(name) = payload.name.as_deref() {
        state
            .profiles
            .update_metadata(&id, Some(name))
            .map_err(internal_error)?;
    }
    if payload.url.is_some() || payload.option.is_some() {
        let current = state
            .profiles
            .list()
            .map_err(internal_error)?
            .into_iter()
            .find(|profile| profile.id == id)
            .ok_or((StatusCode::NOT_FOUND, "找不到指定配置".into()))?;
        let url = match payload.url {
            Some(url) => {
                let url = url.trim().to_owned();
                (!url.is_empty()).then_some(url)
            }
            None => current.url,
        };
        let option = payload.option.or(current.option);
        state
            .profiles
            .update_source(&id, url, option)
            .map_err(internal_error)?;
    }
    if active && source_changed {
        let profile = state
            .profiles
            .list()
            .map_err(internal_error)?
            .into_iter()
            .find(|profile| profile.id == id)
            .ok_or((StatusCode::NOT_FOUND, "找不到指定配置".into()))?;
        let config = serde_yaml::from_str::<crate::config::Config>(
            &tokio::fs::read_to_string(state.profiles.root().join("profiles").join(&profile.file))
                .await
                .map_err(internal_error)?,
        )
        .map_err(internal_error)?;
        apply_config(&state, config, ConfigSource::Profile).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct ReorderProfiles {
    active_id: String,
    over_id: String,
}

async fn reorder_profiles(
    State(state): State<AppState>,
    Json(payload): Json<ReorderProfiles>,
) -> Result<StatusCode, (StatusCode, String)> {
    state
        .profiles
        .reorder(&payload.active_id, &payload.over_id)
        .map_err(internal_error)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn update_profile(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(payload): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let profile = state
        .profiles
        .list()
        .map_err(internal_error)?
        .into_iter()
        .find(|profile| profile.id == id)
        .ok_or((StatusCode::NOT_FOUND, "找不到指定配置".into()))?;
    let url = profile.url.ok_or((
        StatusCode::BAD_REQUEST,
        "此配置未保存订阅链接，无法更新".into(),
    ))?;
    let option = payload
        .get("option")
        .filter(|value| !value.is_null())
        .or(profile.option.as_ref());
    let text = fetch_subscription(&state, &url, option).await?;
    let config: crate::config::Config = serde_yaml::from_str(&text).map_err(|error| {
        (
            StatusCode::BAD_REQUEST,
            format!("订阅内容不是有效的 Clash YAML：{error}"),
        )
    })?;
    crate::profile_store::validate_config(&config)
        .map_err(|error| (StatusCode::BAD_REQUEST, format!("订阅配置无效：{error}")))?;
    state
        .profiles
        .save_profile(&id, &text)
        .map_err(internal_error)?;
    state
        .profiles
        .update_source(&id, Some(url), option.cloned())
        .map_err(internal_error)?;
    if profile.active {
        apply_config(&state, config, ConfigSource::Profile).await?;
    }
    Ok(Json(serde_json::json!({"status":"success","id":id})))
}

#[derive(Deserialize)]
struct SaveProfileContent {
    index: Option<String>,
    uid: Option<String>,
    id: Option<String>,
    file_data: Option<String>,
}

async fn save_profile_content(
    State(state): State<AppState>,
    Json(payload): Json<SaveProfileContent>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let file_data = payload.file_data.unwrap_or_default();
    let config: crate::config::Config = serde_yaml::from_str(&file_data)
        .map_err(|error| (StatusCode::BAD_REQUEST, format!("配置无效: {error}")))?;
    crate::profile_store::validate_config(&config)
        .map_err(|error| (StatusCode::BAD_REQUEST, error))?;
    let profiles = state.profiles.list().map_err(internal_error)?;
    let profile = if let Some(id) = payload.uid.or(payload.id) {
        profiles.into_iter().find(|profile| profile.id == id)
    } else {
        let index = payload
            .index
            .unwrap_or_default()
            .parse::<usize>()
            .map_err(internal_error)?;
        profiles.into_iter().nth(index)
    }
    .ok_or((StatusCode::NOT_FOUND, "profile not found".into()))?;
    state
        .profiles
        .save_profile(&profile.id, &file_data)
        .map_err(internal_error)?;
    if profile.active {
        apply_config(&state, config, ConfigSource::Profile).await?;
    }
    Ok(Json(serde_json::json!({"status":"valid","errors":[]})))
}

#[derive(Deserialize)]
struct ImportProfile {
    path: Option<String>,
    url: Option<String>,
    name: Option<String>,
    content: Option<String>,
    file_data: Option<String>,
    #[serde(default)]
    option: Option<serde_json::Value>,
}

async fn fetch_subscription(
    state: &AppState,
    url: &str,
    option: Option<&serde_json::Value>,
) -> Result<String, (StatusCode, String)> {
    if option
        .and_then(|value| value.get("with_proxy"))
        .and_then(serde_json::Value::as_bool)
        == Some(true)
    {
        let timeout_seconds = option
            .and_then(|value| value.get("timeout_seconds"))
            .and_then(serde_json::Value::as_u64)
            .filter(|seconds| *seconds > 0)
            .unwrap_or(30);
        let danger_accept_invalid_certs = option
            .and_then(|value| value.get("danger_accept_invalid_certs"))
            .and_then(serde_json::Value::as_bool)
            == Some(true);
        let proxy_url = option
            .and_then(|value| value.get("proxy_url"))
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.is_empty())
            .unwrap_or("http://127.0.0.1:7890");
        let proxy = reqwest::Proxy::all(proxy_url).map_err(|error| {
            (
                StatusCode::BAD_REQUEST,
                format!("订阅代理地址无效：{error}"),
            )
        })?;
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(timeout_seconds))
            .danger_accept_invalid_certs(danger_accept_invalid_certs)
            .proxy(proxy)
            .build()
            .map_err(internal_error)?;
        let user_agent = option
            .and_then(|value| value.get("user_agent"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or("clash-verge/v2.6.1");
        let response = subscription_request(&client, url, user_agent)
            .await
            .map_err(|error| {
                (
                    StatusCode::BAD_GATEWAY,
                    format!("代理订阅请求失败：{error}"),
                )
            })?;
        return parse_subscription_response(response).await;
    }
    let timeout_seconds = option
        .and_then(|value| value.get("timeout_seconds"))
        .and_then(serde_json::Value::as_u64)
        .filter(|seconds| *seconds > 0)
        .unwrap_or(30);
    let danger_accept_invalid_certs = option
        .and_then(|value| value.get("danger_accept_invalid_certs"))
        .and_then(serde_json::Value::as_bool)
        == Some(true);
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(timeout_seconds))
        .danger_accept_invalid_certs(danger_accept_invalid_certs)
        .build()
        .map_err(internal_error)?;
    let self_proxy_port = if option
        .and_then(|value| value.get("self_proxy"))
        .and_then(serde_json::Value::as_bool)
        == Some(true)
    {
        let config = state.config.read().await.clone();
        Some(
            config
                .mixed_port
                .or((config.port > 0).then_some(config.port))
                .unwrap_or(7890),
        )
    } else {
        None
    };
    let user_agent = option
        .and_then(|value| value.get("user_agent"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("clash-verge/v2.6.1");
    let direct = subscription_request(&client, url, user_agent).await;
    match direct {
        Ok(response) if response.status().is_success() || self_proxy_port.is_none() => {
            parse_subscription_response(response).await
        }
        Err(error) if self_proxy_port.is_none() => {
            Err((StatusCode::BAD_GATEWAY, format!("订阅请求失败：{error}")))
        }
        direct_result => {
            let port = self_proxy_port.expect("self proxy port checked above");
            let proxy =
                reqwest::Proxy::all(format!("http://127.0.0.1:{port}")).map_err(internal_error)?;
            let proxy_client = reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(timeout_seconds))
                .danger_accept_invalid_certs(danger_accept_invalid_certs)
                .proxy(proxy)
                .build()
                .map_err(internal_error)?;
            match subscription_request(&proxy_client, url, user_agent).await {
                Ok(response) => parse_subscription_response(response).await,
                Err(proxy_error) => {
                    let direct_message = direct_result
                        .err()
                        .map(|error| error.to_string())
                        .unwrap_or_else(|| "订阅服务器返回非成功状态".into());
                    Err((
                        StatusCode::BAD_GATEWAY,
                        format!("直连失败（{direct_message}），本地代理请求也失败：{proxy_error}"),
                    ))
                }
            }
        }
    }
}

async fn subscription_request(
    client: &reqwest::Client,
    url: &str,
    user_agent: &str,
) -> reqwest::Result<reqwest::Response> {
    let request = client
        .get(url)
        .header(reqwest::header::USER_AGENT, user_agent);
    request.send().await.map_err(reqwest::Error::without_url)
}

async fn parse_subscription_response(
    response: reqwest::Response,
) -> Result<String, (StatusCode, String)> {
    let status = response.status();
    if !status.is_success() {
        return Err((
            StatusCode::BAD_GATEWAY,
            format!("订阅服务器返回 HTTP {status}，请检查订阅链接是否完整且可访问"),
        ));
    }
    let bytes = response.bytes().await.map_err(|error| {
        (
            StatusCode::BAD_GATEWAY,
            format!("读取订阅响应失败：{}", error.without_url()),
        )
    })?;
    let text = String::from_utf8_lossy(&bytes)
        .trim_start_matches('\u{feff}')
        .to_owned();
    let text = if looks_like_yaml(&text) {
        text
    } else {
        let decoded =
            base64::Engine::decode(&base64::engine::general_purpose::STANDARD, text.trim())
                .or_else(|_| {
                    base64::Engine::decode(&base64::engine::general_purpose::URL_SAFE, text.trim())
                });
        match decoded {
            Ok(decoded) => String::from_utf8(decoded).map_err(|_| {
                (
                    StatusCode::BAD_REQUEST,
                    "订阅响应不是有效的 UTF-8/YAML 或 Base64 配置".into(),
                )
            })?,
            Err(_) => text,
        }
    };
    Ok(text)
}

fn looks_like_yaml(text: &str) -> bool {
    let trimmed = text.trim_start();
    [
        "port:",
        "socks-port:",
        "mixed-port:",
        "proxies:",
        "proxy-groups:",
        "rules:",
        "dns:",
    ]
    .iter()
    .any(|prefix| trimmed.starts_with(prefix))
}

async fn import_profile(
    State(state): State<AppState>,
    Json(payload): Json<ImportProfile>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let text = if let Some(content) = payload.content.clone().or(payload.file_data.clone()) {
        content
    } else if let Some(url) = payload.url.as_deref() {
        fetch_subscription(&state, url, payload.option.as_ref()).await?
    } else if let Some(path) = payload.path {
        tokio::fs::read_to_string(path)
            .await
            .map_err(internal_error)?
    } else {
        return Err((
            StatusCode::BAD_REQUEST,
            "需要提供订阅链接或本地配置路径".into(),
        ));
    };
    let config: crate::config::Config = serde_yaml::from_str(&text).map_err(|error| {
        (
            StatusCode::BAD_REQUEST,
            format!("订阅内容不是受支持的 Clash YAML：{error}"),
        )
    })?;
    crate::profile_store::validate_config(&config)
        .map_err(|error| (StatusCode::BAD_REQUEST, format!("订阅配置无效：{error}")))?;
    let name = payload.name.unwrap_or_else(|| "导入配置".into());
    let source_url = payload
        .url
        .as_deref()
        .filter(|url| url.starts_with("http://") || url.starts_with("https://"));
    let id = state
        .profiles
        .create_with_source(&name, &text, source_url.map(str::to_owned), payload.option)
        .map_err(internal_error)?;
    Ok(Json(
        serde_json::json!({"status":"success","id":id,"name":name}),
    ))
}

async fn activate_profile(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let (profile, config, _) = state.profiles.activate(&id).map_err(internal_error)?;
    let was_running = apply_config(&state, config, ConfigSource::Profile).await?;
    Ok(Json(
        serde_json::json!({"status":"success","active_profile":profile,"reloaded":was_running}),
    ))
}

async fn update_config(
    State(state): State<AppState>,
    Json(payload): Json<crate::config::Config>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    crate::profile_store::validate_config(&payload).map_err(internal_error)?;
    let was_running = apply_config(&state, payload, ConfigSource::Settings).await?;
    Ok(Json(
        serde_json::json!({"status":"success","message":"Config updated","reloaded":was_running}),
    ))
}

enum ConfigSource {
    Profile,
    Settings,
}

// Keep imported YAML intact. Only normalize the runtime copy passed to Meow.
async fn apply_config(
    state: &AppState,
    mut config: crate::config::Config,
    source: ConfigSource,
) -> Result<bool, ApiError> {
    let _guard = state.config_change.lock().await;
    {
        let local = state.config.read().await;
        config.core_path = local.core_path.clone();
        // Subscriptions must not opt the user back into speculative traffic.
        if matches!(source, ConfigSource::Profile) {
            config.vision_preconnect = local.vision_preconnect;
        }
        if config.tun.is_none() {
            config.tun = local.tun.clone();
        }
    }
    normalize_core_config(&mut config);
    let yaml = serde_yaml::to_string(&config).map_err(internal_error)?;
    let proxy = crate::system_proxy::status()
        .map_err(internal_error)?
        .managed;
    if proxy {
        disable_system_proxy().await?;
    }
    let resume = suspend_tun(state).await?;
    {
        let mut current = state.config.write().await;
        let mut core = state.meow.lock().await;
        tokio::fs::write(&state.config_path, yaml)
            .await
            .map_err(internal_error)?;
        *current = config;
        if core.status() == Status::Stopped {
            return Ok(false);
        }
        core.stop().await.map_err(internal_error)?;
        core.start(&current, &state.config_path)
            .await
            .map_err(internal_error)?;
    }
    wait_for_controller(state).await?;
    if proxy {
        enable_system_proxy(State(state.clone())).await?;
    }
    if resume {
        set_tun(state, true).await?;
    }
    Ok(true)
}

async fn get_config_yaml(State(state): State<AppState>) -> Result<String, (StatusCode, String)> {
    let config = state.config.read().await;
    serde_yaml::to_string(&*config).map_err(internal_error)
}

async fn get_clash_info(State(state): State<AppState>) -> Json<serde_json::Value> {
    let config = state.config.read().await;
    Json(serde_json::json!({
        "mixed_port": config.mixed_port.unwrap_or(config.port),
        "socks_port": config.socks_port,
        "port": config.port,
        "redir_port": config.redir_port,
        "tproxy_port": config.tunnel_port,
        "allow_lan": config.allow_lan,
        "bind_address": config.bind_address,
        "mode": config.mode,
        "log_level": config.log_level,
        "ipv6": config.ipv6,
        "external_controller": config.external_controller,
        "secret": config.secret,
    }))
}

async fn get_config(State(state): State<AppState>) -> Json<serde_json::Value> {
    let config = state.config.read().await;
    let mut value = serde_json::to_value(&*config).unwrap_or_else(|_| serde_json::json!({}));
    if let Some(object) = value.as_object_mut() {
        object.insert("socks-port".into(), serde_json::json!(config.socks_port));
        object.insert("mixed-port".into(), serde_json::json!(config.mixed_port));
        object.insert(
            "external-controller".into(),
            serde_json::json!(config.external_controller),
        );
        object.insert("allow-lan".into(), serde_json::json!(config.allow_lan));
        object.insert(
            "bind-address".into(),
            serde_json::json!(config.bind_address),
        );
    }
    Json(value)
}

async fn list_proxies(State(state): State<AppState>) -> Json<serde_json::Value> {
    let config = state.config.read().await;
    Json(
        serde_json::json!({"proxies":config.proxies.clone().unwrap_or_default(),"groups":config.proxy_groups.clone().unwrap_or_default()}),
    )
}
async fn list_rules(State(state): State<AppState>) -> Json<serde_json::Value> {
    let config = state.config.read().await;
    Json(serde_json::json!({"rules":config.rules.clone().unwrap_or_default()}))
}

async fn controller_request(
    state: &AppState,
    method: reqwest::Method,
    path: &str,
) -> Result<reqwest::RequestBuilder, ApiError> {
    let config = state.config.read().await;
    let controller = config
        .external_controller
        .as_deref()
        .unwrap_or("")
        .trim()
        .trim_end_matches('/');
    if controller.is_empty() {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "Meow external-controller 未配置".into(),
        ));
    }
    let base = if controller.starts_with("http://") || controller.starts_with("https://") {
        controller.to_owned()
    } else {
        format!("http://{controller}")
    };
    let mut url = url::Url::parse(&base).map_err(internal_error)?;
    // A wildcard bind address cannot be used as a destination on Windows.
    match url.host() {
        Some(url::Host::Ipv4(ip)) if ip.is_unspecified() => {
            url.set_host(Some("127.0.0.1")).map_err(internal_error)?
        }
        Some(url::Host::Ipv6(ip)) if ip.is_unspecified() => {
            url.set_host(Some("[::1]")).map_err(internal_error)?
        }
        _ => {}
    }
    url.set_path(path);
    let mut request = state.controller_client.request(method, url);
    if let Some(secret) = config.secret.as_deref().filter(|value| !value.is_empty()) {
        request = request.bearer_auth(secret);
    }
    Ok(request)
}

async fn core_json(
    State(state): State<AppState>,
    path: &'static str,
) -> Result<Json<serde_json::Value>, ApiError> {
    if !matches!(state.meow.lock().await.status(), Status::Running) {
        return Err((StatusCode::SERVICE_UNAVAILABLE, "meow 核心未运行".into()));
    }
    let response = controller_request(&state, reqwest::Method::GET, path)
        .await?
        .send()
        .await
        .map_err(internal_error)?;
    let status = response.status();
    let body = response.text().await.map_err(internal_error)?;
    if !status.is_success() {
        return Err((StatusCode::BAD_GATEWAY, body));
    }
    serde_json::from_str(&body)
        .map(Json)
        .map_err(internal_error)
}
async fn core_version(
    state: State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    core_json(state, "/version").await
}
async fn core_proxies(
    state: State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    core_json(state, "/proxies").await
}
async fn core_groups(
    state: State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let value = core_json(state, "/proxies").await?;
    let mut groups = serde_json::Map::new();
    if let Some(proxies) = value.get("proxies").and_then(serde_json::Value::as_object) {
        for (name, proxy) in proxies {
            let kind = proxy
                .get("type")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            if ["Selector", "URLTest", "Fallback", "LoadBalance"]
                .iter()
                .any(|x| kind.eq_ignore_ascii_case(x))
            {
                let all = proxy
                    .get("all")
                    .and_then(serde_json::Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let mut members = all;
                if let Some(current) = proxy.get("now").and_then(serde_json::Value::as_str) {
                    if !members.iter().any(|member| {
                        member.as_str() == Some(current)
                            || member.get("name").and_then(serde_json::Value::as_str)
                                == Some(current)
                    }) {
                        members.push(serde_json::Value::String(current.to_owned()));
                    }
                }
                groups.insert(
                    name.clone(),
                    serde_json::json!({
                        "all": members,
                        "now": proxy.get("now").cloned().unwrap_or(serde_json::Value::Null),
                        "type": kind
                    }),
                );
            }
        }
    }
    Ok(Json(serde_json::json!({"proxies":groups})))
}
async fn core_connections(
    state: State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    core_json(state, "/connections").await
}
async fn core_traffic(
    state: State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    core_json(state, "/traffic").await
}
async fn core_rules(
    state: State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    core_json(state, "/rules").await
}

#[derive(Deserialize)]
struct SelectProxy {
    name: String,
    #[serde(default)]
    unfix: bool,
}

// In a URL path a space is %20. A literal '+' is part of the group name.
fn encode_proxy_name(name: &str) -> String {
    url::form_urlencoded::byte_serialize(name.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
}

async fn select_core_proxy(
    State(state): State<AppState>,
    AxumPath(name): AxumPath<String>,
    Json(body): Json<SelectProxy>,
) -> Result<StatusCode, (StatusCode, String)> {
    let encoded = encode_proxy_name(&name);
    let path = format!("/proxies/{encoded}");
    // Verge sends unfix on the second click of a pinned URLTest/Fallback node.
    let request = if body.unfix {
        controller_request(&state, reqwest::Method::DELETE, &path).await?
    } else {
        controller_request(&state, reqwest::Method::PUT, &path)
            .await?
            .json(&serde_json::json!({"name": body.name}))
    };
    let response = request.send().await.map_err(internal_error)?;
    if !response.status().is_success() {
        return Err((response.status(), response.text().await.unwrap_or_default()));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct DelayQuery {
    url: Option<String>,
    timeout: Option<u64>,
    expected: Option<String>,
}
async fn core_proxy_delay(
    State(state): State<AppState>,
    AxumPath(name): AxumPath<String>,
    Query(q): Query<DelayQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let encoded = encode_proxy_name(&name);
    let timeout = q.timeout.unwrap_or(5000);
    let url = q
        .url
        .unwrap_or_else(|| "https://www.gstatic.com/generate_204".into());
    let mut request = controller_request(
        &state,
        reqwest::Method::GET,
        &format!("/proxies/{encoded}/delay"),
    )
    .await?
    .timeout(Duration::from_millis(timeout.saturating_add(1000)))
    .query(&[("url", url), ("timeout", timeout.to_string())]);
    if let Some(expected) = q.expected {
        request = request.query(&[("expected", expected)]);
    }
    let response = request.send().await.map_err(|error| {
        if error.is_timeout() {
            (StatusCode::GATEWAY_TIMEOUT, "Meow 测速超时".into())
        } else {
            (StatusCode::BAD_GATEWAY, error.without_url().to_string())
        }
    })?;
    let status = response.status();
    let body = response.text().await.map_err(internal_error)?;
    if !status.is_success() {
        return Err((status, body));
    }
    let sample: serde_json::Value = serde_json::from_str(&body).map_err(internal_error)?;
    if sample
        .get("delay")
        .and_then(serde_json::Value::as_u64)
        .is_none()
    {
        return Err((StatusCode::BAD_GATEWAY, "Meow 未返回有效延迟".into()));
    }
    Ok(Json(sample))
}

async fn core_post_empty(state: &AppState, path: &str) -> Result<(), (StatusCode, String)> {
    let response = controller_request(state, reqwest::Method::POST, path)
        .await?
        .send()
        .await
        .map_err(internal_error)?;
    if response.status().is_success() {
        Ok(())
    } else {
        Err((
            StatusCode::BAD_GATEWAY,
            response.text().await.unwrap_or_default(),
        ))
    }
}
async fn close_core_connections(
    State(state): State<AppState>,
) -> Result<StatusCode, (StatusCode, String)> {
    let response = controller_request(&state, reqwest::Method::DELETE, "/connections")
        .await?
        .send()
        .await
        .map_err(internal_error)?;
    if response.status().is_success() {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err((
            StatusCode::BAD_GATEWAY,
            response.text().await.unwrap_or_default(),
        ))
    }
}
async fn flush_core_dns(State(state): State<AppState>) -> Result<StatusCode, (StatusCode, String)> {
    core_post_empty(&state, "cache/dns/flush").await?;
    Ok(StatusCode::NO_CONTENT)
}

fn status_name(status: &Status) -> &'static str {
    match status {
        Status::Stopped => "stopped",
        Status::Running => "running",
        Status::Error => "error",
    }
}
fn internal_error(error: impl std::fmt::Display) -> (StatusCode, String) {
    (StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
}

async fn get_app_routing(
    State(state): State<AppState>,
) -> Result<Json<crate::app_routing::Routing>, ApiError> {
    // The preferences file is published with an atomic rename.
    crate::app_routing::Routing::load(&state.config_path)
        .map(Json)
        .map_err(internal_error)
}

async fn running_apps() -> Result<Json<Vec<String>>, ApiError> {
    crate::app_routing::running_apps()
        .map(Json)
        .map_err(internal_error)
}

async fn update_app_routing(
    State(state): State<AppState>,
    Json(mut next): Json<crate::app_routing::Routing>,
) -> Result<Json<crate::app_routing::Routing>, ApiError> {
    next.validate()
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let _guard = state.config_change.lock().await;
    let previous = crate::app_routing::Routing::load(&state.config_path).map_err(internal_error)?;
    if previous == next {
        return Ok(Json(next));
    }
    let reload = (next.mode != previous.mode || next.active() != previous.active())
        && !state
            .config
            .read()
            .await
            .mode
            .eq_ignore_ascii_case("direct")
        && state.meow.lock().await.status() == Status::Running;
    let proxy = reload
        && crate::system_proxy::status()
            .map_err(internal_error)?
            .managed;
    let tun = reload && tun_enabled(&state).await?;
    next.save(&state.config_path).map_err(internal_error)?;
    if reload {
        if let Err((code, reason)) = launch_core_locked(&state, true).await {
            previous.save(&state.config_path).map_err(internal_error)?;
            launch_core_locked(&state, true)
                .await
                .map_err(|(_, e)| internal_error(format!("分流设置已撤销，恢复内核失败：{e}")))?;
            if proxy {
                let _ = enable_system_proxy(State(state.clone())).await?;
            }
            if tun && !tun_enabled(&state).await? {
                let _ = set_tun(&state, true).await?;
            }
            return Err((code, format!("应用分流未生效，已恢复上次设置。{reason}")));
        }
    }
    Ok(Json(next))
}
