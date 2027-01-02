mod accelerator;
pub(crate) mod links;
mod live_reload;
mod preview;
mod privacy;
mod regions;
#[cfg(windows)]
pub(crate) mod service;
mod transport;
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
pub(crate) use privacy::remembered_protection;
use serde::Deserialize;
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::RwLock;
use transport::fetch_subscription;

// Large local profiles can exceed Axum's 2 MiB default after JSON escaping.
const PROFILE_BODY_LIMIT: usize = 32 * 1024 * 1024;
const EMBEDDED_FRONTEND: &str = include_str!("../frontend/index.html");
const EMBEDDED_TAURI_BRIDGE: &str = include_str!("../frontend/tauri-bridge.js");

#[derive(Clone)]
pub struct ApiServer {
    privacy: Arc<privacy::Guard>,
    accelerator: Arc<accelerator::Guard>,
    regions: Arc<std::sync::Mutex<regions::Cache>>,
    tun: Arc<crate::tun_state::TunState>,
    config_change: Arc<RwLock<()>>,
    pub host: String,
    pub port: u16,
    pub config: Arc<RwLock<crate::config::Config>>,
    saved_yaml: Arc<std::sync::Mutex<Option<live_reload::SavedYaml>>>,
    pub config_path: PathBuf,
    pub profiles: ProfileStore,
    pub meow: Arc<tokio::sync::Mutex<MeowCore>>,
}

impl ApiServer {
    pub fn new(
        host: &str,
        port: u16,
        config: crate::config::Config,
        config_path: PathBuf,
        initial_yaml: &str,
    ) -> Self {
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
            let _ = profiles.create("默认配置", initial_yaml);
        }
        Self {
            privacy: Arc::new(privacy::Guard::load(&config_path)),
            accelerator: Arc::new(accelerator::Guard::load(&config_path)),
            regions: Default::default(),
            tun: Arc::new(crate::tun_state::TunState::load(&config_path)),
            config_change: Arc::new(RwLock::new(())),
            host: host.to_string(),
            port,
            config: Arc::new(RwLock::new(config)),
            saved_yaml: Arc::new(std::sync::Mutex::new(live_reload::SavedYaml::new(
                initial_yaml,
            ))),
            config_path,
            profiles,
            meow: Arc::new(tokio::sync::Mutex::new(MeowCore::new())),
        }
    }

    fn app_state(&self) -> AppState {
        AppState {
            manager_port: self.port,
            privacy: self.privacy.clone(),
            accelerator: self.accelerator.clone(),
            regions: self.regions.clone(),
            tun: Arc::clone(&self.tun),
            config_change: Arc::clone(&self.config_change),
            config: Arc::clone(&self.config),
            saved_yaml: self.saved_yaml.clone(),
            config_path: self.config_path.clone(),
            profiles: self.profiles.clone(),
            meow: self.meow.clone(),
        }
    }

    #[cfg(windows)]
    pub async fn start_desktop(&self) {
        // Startup belongs to the manager. Closing the UI during its first
        // navigation must not cancel launch or leave a saved TUN unrestored.
        let state = self.app_state();
        if privacy::remembered_protection(&state.config_path) {
            if privacy::restore(&state).await.is_ok() && crate::updates::resume_proxy() {
                let _ = restore_idle_proxy(&state).await;
            }
            return;
        }
        let (_, result) = tokio::join!(self.warm_saved_adapter(), launch_core(&state, false));
        if let Err((_, message)) = result {
            eprintln!("Meow startup: {message}");
        }
    }

    #[cfg(windows)]
    async fn warm_saved_adapter(&self) {
        // Previously enabled desktop instances can overlap driver setup with WebView startup.
        if !elevated() || !self.tun.previously_used() || self.accelerator.snapshot().active {
            return;
        }
        let config = self.config.read().await;
        let Some(tun) = config.tun.as_ref() else {
            return;
        };
        if config.core_path.is_some() {
            return;
        }
        let device = tun.device.clone();
        drop(config);
        if let Ok(exe) = std::env::current_exe() {
            self.tun
                .adapter
                .ensure(device, exe.with_file_name("wintun.dll"))
                .await;
        }
    }

    pub async fn shutdown(&self) -> Result<()> {
        let _guard = self.config_change.write().await;
        let _ = crate::system_proxy::disable();
        let _ = suspend_tun(&self.app_state()).await;
        let stopped = self.meow.lock().await.stop().await;
        #[cfg(windows)]
        self.tun.adapter.release().await;
        stopped
    }

    pub async fn run(&self, listener: tokio::net::TcpListener) -> Result<()> {
        let state = self.app_state();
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
            // Embedded assets keep the existing updater file list compatible.
            .route(
                "/regions.js",
                get(|| async {
                    (
                        [(
                            axum::http::header::CONTENT_TYPE,
                            "text/javascript; charset=utf-8",
                        )],
                        concat!(
                            "/* ",
                            include_str!("../frontend/LICENSE.flag-icons.txt"),
                            " */\n",
                            "((codes)=>{\n",
                            include_str!("../frontend/regions.js"),
                            "\n})(",
                            include_str!("../frontend/flag-codes.json"),
                            ");"
                        ),
                    )
                }),
            )
            .route(
                "/flags.webp",
                get(|| async {
                    (
                        [(axum::http::header::CONTENT_TYPE, "image/webp")],
                        include_bytes!("../frontend/flags.webp").as_slice(),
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
            .route("/api/night-mode", axum::routing::put(set_night_mode))
            .route("/api/autostart", axum::routing::put(set_autostart))
            .route(
                "/api/updates/check",
                axum::routing::post(crate::updates::check),
            )
            .route(
                "/api/updates/open",
                axum::routing::post(crate::updates::open_release),
            )
            .route(
                "/api/updates/repository",
                axum::routing::post(crate::updates::open_repo),
            )
            .route(
                "/api/updates/download",
                axum::routing::post(crate::updates::download),
            )
            .route("/api/updates/status", get(crate::updates::status))
            .route(
                "/api/updates/install",
                axum::routing::post(crate::updates::install),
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
            .route(
                "/api/profiles",
                get(list_profiles)
                    .post(import_profile)
                    .layer(axum::extract::DefaultBodyLimit::max(PROFILE_BODY_LIMIT)),
            )
            .route(
                "/api/profiles/:id/activate",
                axum::routing::post(activate_profile),
            )
            .route(
                "/api/profiles/save",
                axum::routing::post(save_profile_content)
                    .layer(axum::extract::DefaultBodyLimit::max(PROFILE_BODY_LIMIT)),
            )
            .route("/api/profiles/:id/content", get(get_profile_content))
            .route(
                "/api/profiles/:id/usage",
                axum::routing::post(refresh_usage),
            )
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
            .route(
                "/api/custom-rules",
                get(get_custom_rules).put(update_custom_rules),
            )
            .route(
                "/api/proxy-chain",
                get(get_proxy_chain).put(update_proxy_chain),
            )
            .route(
                "/api/proxy-chain/preview",
                axum::routing::post(preview::compare),
            )
            .route("/api/running-apps", get(running_apps))
            .route("/api/game-adapters", get(accelerator::adapters))
            .route("/api/state", get(get_state))
            .route("/api/ui/runtime", get(ui_runtime))
            .route("/api/ui/connections", get(ui_connections))
            .route("/api/ui/settings", get(ui_settings).patch(patch_settings))
            .route("/api/core/start", axum::routing::post(start_core))
            .route("/api/core/stop", axum::routing::post(stop_core))
            .route("/api/core/reload", axum::routing::post(reload_core))
            .route("/api/logs", get(get_logs))
            .route("/api/logs/clear", axum::routing::post(clear_logs))
            .route("/api/core/tun", get(tun_status).put(toggle_tun))
            .route(
                "/api/tun-service",
                get(service::status).put(service::configure),
            )
            .route("/api/privacy", get(privacy::status).put(privacy::update))
            .route("/api/privacy/restore", axum::routing::post(privacy::retry))
            .route(
                "/api/privacy/dns",
                axum::routing::put(privacy::resolver::change),
            )
            .route(
                "/api/privacy/dns/test",
                axum::routing::post(privacy::resolver::test),
            )
            .route(
                "/api/core/accelerator",
                axum::routing::put(accelerator::update),
            )
            .route("/api/core/proxies", get(core_proxies))
            .route("/api/core/groups", get(core_groups))
            .route("/api/core/groups/:name/selection", get(group_selection))
            .route("/api/core/connections", get(core_connections))
            .route("/api/core/traffic", get(core_traffic))
            .route("/api/core/rules", get(core_rules))
            .route(
                "/api/core/groups/:name/select",
                axum::routing::put(select_core_proxy),
            )
            .route("/api/core/proxies/:name/delay", get(core_proxy_delay))
            .route("/api/ui/delays", axum::routing::post(batch_delays))
            .route("/api/core/dns/flush", axum::routing::post(flush_core_dns))
            .route(
                "/api/core/connections/close",
                axum::routing::delete(close_core_connections),
            )
            .route(
                "/api/system-proxy",
                get(get_system_proxy)
                    .post(request_system_proxy)
                    .delete(release_system_proxy),
            )
            .layer(axum::middleware::from_fn(finish_config_writes))
            .with_state(state.clone());
        tokio::select! {
            result = async { axum::serve(listener, app).await } => result?,
            _ = accelerator::watch_routes(&state) => {}
        }
        Ok(())
    }
}

#[derive(Clone)]
struct AppState {
    manager_port: u16,
    privacy: Arc<privacy::Guard>,
    accelerator: Arc<accelerator::Guard>,
    regions: Arc<std::sync::Mutex<regions::Cache>>,
    tun: Arc<crate::tun_state::TunState>,
    config_change: Arc<RwLock<()>>,
    config: Arc<RwLock<crate::config::Config>>,
    saved_yaml: Arc<std::sync::Mutex<Option<live_reload::SavedYaml>>>,
    config_path: PathBuf,
    profiles: ProfileStore,
    meow: Arc<tokio::sync::Mutex<MeowCore>>,
}

// Keep the configuration lock and rollback alive if the UI closes or reloads
// after a mutation has started. Read-only traffic stays on the requesting task.
async fn finish_config_writes(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let path = request.uri().path();
    if request.method() != axum::http::Method::GET
        && (path.starts_with("/api/profiles/")
            || matches!(
                path,
                "/api/ui/settings"
                    | "/v1/config"
                    | "/api/privacy"
                    | "/api/privacy/restore"
                    | "/api/privacy/dns"
                    | "/api/tun-service"
                    | "/api/app-routing"
                    | "/api/custom-rules"
                    | "/api/core/reload"
                    | "/api/core/accelerator"
                    | "/api/system-proxy"
            ))
    {
        return tokio::spawn(next.run(request))
            .await
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
    }
    next.run(request).await
}

async fn set_autostart(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(enable): Json<bool>,
) -> Result<Json<bool>, ApiError> {
    if !privacy::local_origin(&headers, state.manager_port) {
        return Err((StatusCode::FORBIDDEN, "请从本机设置页面操作".into()));
    }
    crate::autostart::set(enable).map(Json).map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "无法更改开机自启动设置".into(),
        )
    })
}

async fn set_language(
    State(state): State<AppState>,
    Json(language): Json<crate::language::Language>,
) -> Result<StatusCode, ApiError> {
    crate::language::save(&state.config_path, language).map_err(internal_error)?;
    Ok(StatusCode::NO_CONTENT)
}

fn night_path(state: &AppState) -> PathBuf {
    state
        .config_path
        .with_file_name("data")
        .join("night-mode.json")
}

async fn set_night_mode(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(enabled): Json<bool>,
) -> Result<StatusCode, ApiError> {
    if !privacy::local_origin(&headers, state.manager_port) {
        return Err((StatusCode::FORBIDDEN, "请从本机设置页面操作".into()));
    }
    ProfileStore::write_atomic(
        &night_path(&state),
        if enabled { b"true" } else { b"false" },
    )
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "无法保存夜间模式设置".into(),
        )
    })?;
    Ok(StatusCode::NO_CONTENT)
}

async fn index(State(state): State<AppState>) -> Html<String> {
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
    // Apply the saved palette before the WebView paints its first frame.
    let night = tokio::fs::read(night_path(&state))
        .await
        .is_ok_and(|v| v == b"true");
    html = html.replacen(
        "lang=\"zh-CN\"",
        &format!(
            "lang=\"{}\"{}",
            crate::language::current().code(),
            if night { " class=\"night\"" } else { "" }
        ),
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

async fn request_system_proxy(State(state): State<AppState>) -> ProxyResult {
    let _guard = state.config_change.write().await;
    accelerator::check_capture(&state).await?;
    set_system_proxy(&state, true).await
}

async fn release_system_proxy(State(state): State<AppState>) -> ProxyResult {
    let _guard = state.config_change.write().await;
    state.accelerator.remember_proxy(false);
    disable_system_proxy().await
}

async fn restore_idle_proxy(state: &AppState) -> ProxyResult {
    set_system_proxy(state, false).await
}

async fn set_system_proxy(state: &AppState, take_over: bool) -> ProxyResult {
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
    crate::system_proxy::enable(port, take_over)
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
    let guard = Arc::clone(&state.config_change).write_owned().await;
    if !restart && state.privacy.active() && state.meow.lock().await.status() == Status::Running {
        return Ok(Json(
            serde_json::json!({"status":"running","core":"meow-rs","healthy":true,"reloaded":false}),
        ));
    }
    state.privacy.check_idle()?;
    let cold = state.meow.lock().await.status() != Status::Running;
    let result = launch_core_locked(state, restart).await?;
    if cold {
        accelerator::before_start(state).await;
        let restore = crate::updates::resume_proxy();
        if state.accelerator.snapshot().active {
            if restore {
                state.accelerator.remember_proxy(true);
            }
            return Ok(result);
        }
        if restore {
            let _ = restore_idle_proxy(state).await;
        }
    }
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
    // A restart uses the same listener. Keep the Windows proxy pointing at
    // that port so clients cannot briefly use the old route between hops.
    let resume = restart && suspend_tun(state).await?;
    start_and_verify(state, restart).await?;
    if resume {
        set_tun(state, true).await?;
    }
    Ok(Json(serde_json::json!({
        "status":"running", "core":"meow-rs", "healthy":true, "reloaded":restart
    })))
}

// The caller owns config_change and has already suspended TUN on the old controller.
async fn start_and_verify(state: &AppState, restart: bool) -> Result<(), ApiError> {
    {
        let config = state.config.read().await;
        let mut core = state.meow.lock().await;
        if restart {
            core.stop().await.map_err(internal_error)?;
        }
        core.start(&config, &state.config_path, None)
            .await
            .map_err(|error| (StatusCode::BAD_REQUEST, error.to_string()))?;
    }
    wait_for_controller(state).await?;
    verify_proxy_chain(state).await
}

// A live process can still be loading rules and geodata. Keep stop and log requests responsive.
async fn wait_for_controller(state: &AppState) -> Result<(), ApiError> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    // On Windows a connect issued just before bind can spend half a second
    // retrying even when the controller is already accepting fresh sockets.
    // Limit only the early startup probes. Keep the normal health timeout.
    let mut probe = Duration::from_millis(30);
    let mut retry = Duration::from_millis(10);
    loop {
        let (status, healthy, error) = probe_health(state, probe).await;
        if healthy {
            return Ok(());
        }
        if status != "starting" || tokio::time::Instant::now() >= deadline {
            return Err((
                StatusCode::BAD_GATEWAY,
                error.unwrap_or_else(|| "meow 核心未运行".into()),
            ));
        }
        tokio::time::sleep(retry).await;
        retry = (retry * 2).min(Duration::from_millis(150));
        probe = (probe * 3).min(Duration::from_millis(750));
    }
}

async fn core_health(state: &AppState) -> (&'static str, bool, Option<String>) {
    probe_health(state, Duration::from_millis(750)).await
}

async fn probe_health(state: &AppState, timeout: Duration) -> (&'static str, bool, Option<String>) {
    let request = match controller_request(state, reqwest::Method::GET, "/version").await {
        Ok(request) => request,
        Err((_, message)) => {
            let mut core = state.meow.lock().await;
            let status = core.status();
            if status != Status::Running {
                return (status_name(&status), false, core.error());
            }
            return ("error", false, Some(message));
        }
    };
    match request.timeout(timeout).send().await {
        Ok(response) if response.status().is_success() => {
            // Consume the small version body so idle polls can reuse the connection.
            let _ = response.bytes().await;
            ("running", true, None)
        }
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
    let _guard = state.config_change.write().await;
    state.privacy.check_idle()?;
    state.accelerator.remember_proxy(false);
    crate::system_proxy::disable().map_err(internal_error)?;
    let _ = suspend_tun(&state).await;
    state
        .meow
        .lock()
        .await
        .stop()
        .await
        .map_err(internal_error)?;
    #[cfg(windows)]
    state.tun.adapter.release().await;
    Ok(Json(
        serde_json::json!({"status":"stopped","core":"meow-rs","healthy":false}),
    ))
}

#[cfg(windows)]
fn elevated() -> bool {
    unsafe { windows::Win32::UI::Shell::IsUserAnAdmin().as_bool() }
}
#[cfg(not(windows))]
fn elevated() -> bool {
    false
}

// The controller also returns unrelated DNS, listener and routing settings.
// Skip them during TUN polling and never treat an incomplete reply as "off".
#[derive(Deserialize)]
struct LiveTun {
    enable: bool,
    #[serde(rename = "inet4-address", default)]
    address: Option<serde_json::Value>,
}

async fn live_tun(state: &AppState) -> Result<LiveTun, ApiError> {
    #[derive(Deserialize)]
    struct LiveConfig {
        tun: LiveTun,
    }
    let bytes = controller_bytes(state, "/configs").await?;
    serde_json::from_slice::<LiveConfig>(&bytes)
        .map(|config| config.tun)
        .map_err(|_| (StatusCode::BAD_GATEWAY, "无法读取 TUN 状态".into()))
}

async fn tun_enabled(state: &AppState) -> Result<bool, ApiError> {
    Ok(live_tun(state).await?.enable)
}

fn tun_response(
    state: &AppState,
    enabled: bool,
    progress: crate::tun_state::Progress,
) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "protected":state.privacy.active(),
        "enable":enabled,"admin":elevated(),"service":service::available(),"supported":cfg!(windows),
        "saved":progress.saved,"pending":progress.pending,"error":progress.error,
        "accelerator":state.accelerator.snapshot()
    }))
}

async fn tun_status(State(state): State<AppState>) -> Result<Json<serde_json::Value>, ApiError> {
    loop {
        // A service handoff may hold the process lock while the old kernel exits.
        // Return a coherent pending snapshot without waiting on that lock.
        let progress = state.tun.snapshot();
        if let Some(target) = progress.pending {
            return Ok(tun_response(&state, !target, progress));
        }
        let enabled = if state.meow.lock().await.status() == Status::Running {
            tun_enabled(&state).await
        } else {
            Ok(false)
        };
        // Discard a read (including a controller disconnect) from an old lease.
        if progress.revision == state.tun.snapshot().revision {
            return Ok(tun_response(&state, enabled?, progress));
        }
    }
}

#[derive(Deserialize)]
struct TunToggle {
    enable: bool,
    #[serde(default)]
    background: bool,
}

async fn toggle_tun(
    State(state): State<AppState>,
    Json(toggle): Json<TunToggle>,
) -> Result<Json<serde_json::Value>, ApiError> {
    // Keep the original synchronous API for callers that need the final result.
    // WebView gets a pending response before the Windows driver starts work.
    let guard = if toggle.background {
        state
            .config_change
            .clone()
            .try_write_owned()
            .map_err(|_| (StatusCode::CONFLICT, "正在应用配置，请稍后再操作".into()))?
    } else {
        state.config_change.clone().write_owned().await
    };
    state.privacy.check_idle()?;
    let target = toggle.enable;
    if target {
        accelerator::check_capture(&state).await?;
    }
    let running = state.meow.lock().await.status() == Status::Running;
    let current = running && tun_enabled(&state).await?;
    if current != target {
        state.tun.begin(target);
    }
    let pending = (toggle.background && current != target)
        .then(|| tun_response(&state, current, state.tun.snapshot()));
    let task = tokio::spawn(async move {
        let _guard = guard;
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
        Ok(tun_response(&state, target, state.tun.snapshot()))
    });
    if let Some(response) = pending {
        return Ok(response);
    }
    task.await.map_err(internal_error)?
}

async fn suspend_tun(state: &AppState) -> Result<bool, ApiError> {
    if state.meow.lock().await.status() != Status::Running
        || !tun_enabled(state).await.unwrap_or(false)
    {
        return Ok(false);
    }
    if !state.meow.lock().await.managed() {
        set_tun(state, false).await?;
    }
    Ok(true)
}

async fn set_tun(state: &AppState, enable: bool) -> Result<(), ApiError> {
    if enable && !elevated() {
        if !service::available() {
            return Err((
                StatusCode::FORBIDDEN,
                "请点击 TUN 旁的齿轮安装或修复服务".into(),
            ));
        }
        return service::enable(state).await;
    }
    if !enable && state.meow.lock().await.managed() {
        return start_and_verify(state, true).await;
    }
    let mut tun = state.config.read().await.tun.clone().unwrap_or_default();
    tun.enable = enable;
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
    #[cfg(windows)]
    if enable {
        let dll = state
            .meow
            .lock()
            .await
            .path()
            .ok_or_else(|| internal_error("Meow 内核未运行"))?
            .with_file_name("wintun.dll");
        let owned = state.tun.adapter.ensure(tun.device.clone(), dll).await;
        let config = state.config.read().await;
        crate::tun_state::choose_address(&mut tun, config.dns.as_ref(), owned);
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

#[derive(Clone, Copy, Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Overview {
    download_total: u64,
    upload_total: u64,
    // Count entries without allocating strings or maps for hosts, rules and processes.
    #[serde(alias = "connections", deserialize_with = "count_connections")]
    connection_count: usize,
}

fn count_connections<'de, D: serde::Deserializer<'de>>(d: D) -> Result<usize, D::Error> {
    struct Count;
    impl<'de> serde::de::Visitor<'de> for Count {
        type Value = usize;

        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("the active connection count or a legacy list")
        }

        fn visit_u64<E: serde::de::Error>(self, count: u64) -> Result<usize, E> {
            usize::try_from(count).map_err(E::custom)
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<usize, A::Error> {
            let mut count = 0;
            while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {
                count += 1;
            }
            Ok(count)
        }
    }
    d.deserialize_any(Count)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RuntimeQuery {
    overview: bool,
    sample: bool,
    logs: bool,
    since: Option<u64>,
}

// Negotiate the compact view on the regular authenticated controller. Older
// Meow builds ignore the header and return a normal version response.
async fn desktop_snapshot(
    state: &AppState,
    list: bool,
    revision: Option<&str>,
) -> Result<axum::body::Bytes, ApiError> {
    let mut request = controller_request(state, reqwest::Method::GET, "/version")
        .await?
        .header(
            "x-meow-snapshot",
            if list { "connections" } else { "summary" },
        );
    if let Some(cursor) =
        revision.filter(|v| v.len() == 16 && v.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        request = request.header("x-meow-revision", cursor);
    }
    let response = request.send().await.map_err(internal_error)?;
    if !response.status().is_success() {
        return Err((
            StatusCode::BAD_GATEWAY,
            format!("Meow 控制器返回 {}", response.status()),
        ));
    }
    if response
        .headers()
        .get("x-meow-snapshot")
        .is_some_and(|value| value == "1")
    {
        return response.bytes().await.map_err(internal_error);
    }
    controller_bytes(state, "/connections").await
}

#[derive(Deserialize)]
struct ConnectionQuery {
    revision: Option<String>,
}

async fn ui_connections(
    State(state): State<AppState>,
    Query(query): Query<ConnectionQuery>,
) -> Result<axum::response::Response, ApiError> {
    let body = desktop_snapshot(&state, true, query.revision.as_deref()).await?;
    // The connections page polls only this endpoint. Surface companion failures
    // even on counter-only snapshots, keeping the normal byte response intact.
    let warning = state.meow.lock().await.bridge().and_then(|b| b.warning());
    if let Some(message) = warning {
        let mut snapshot: serde_json::Map<String, serde_json::Value> =
            serde_json::from_slice(&body).map_err(internal_error)?;
        snapshot.insert("compatWarning".into(), message.into());
        return Ok(Json(snapshot).into_response());
    }
    snapshot_response(body)
}

// Share only the three traffic counters across overlapping UI polls. Each
// kernel gets its own slot. Manual refreshes and connection lists stay live.
#[derive(Default)]
pub(crate) struct OverviewSample(tokio::sync::Mutex<Option<(std::time::Instant, Overview)>>);

async fn read_overview(state: &AppState, sample: bool) -> Option<Overview> {
    let slot = state.meow.lock().await.overview.clone();
    let mut last = match slot.0.try_lock() {
        Ok(last) => last,
        Err(_) => {
            let pending = slot.0.lock().await;
            // A failed or cancelled request must not cause a queue of
            // identical controller timeouts behind it.
            pending.as_ref()?;
            pending
        }
    };
    if let Some((time, counters)) = *last {
        if sample && time.elapsed() < Duration::from_millis(50) {
            let mut core = state.meow.lock().await;
            return (Arc::ptr_eq(&slot, &core.overview) && core.status() == Status::Running)
                .then_some(counters);
        }
    }
    *last = None;
    let bytes = desktop_snapshot(state, false, None).await.ok()?;
    let counters = serde_json::from_slice::<Overview>(&bytes).ok()?;
    let mut core = state.meow.lock().await;
    if !Arc::ptr_eq(&slot, &core.overview) || core.status() != Status::Running {
        return None;
    }
    *last = Some((std::time::Instant::now(), counters));
    Some(counters)
}

#[cfg(test)]
#[tokio::test]
async fn overview_polls_share_counters_only_within_the_current_process() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let config = crate::config::Config {
        external_controller: Some(socket.local_addr().unwrap().to_string()),
        ..Default::default()
    };
    let state =
        ApiServer::new("127.0.0.1", 0, config, dir.path().join("config.yaml"), "").app_state();
    *state.meow.lock().await = MeowCore::with_test_controller();
    let requests = Arc::new(AtomicUsize::new(0));
    let calls = requests.clone();
    let router = Router::new().route(
        "/version",
        get(move || {
            let n = calls.fetch_add(1, Ordering::Relaxed) + 1;
            async move {
                (
                    [("x-meow-snapshot", "1")],
                    Json(serde_json::json!({
                        "connectionCount":n,"uploadTotal":0,"downloadTotal":0
                    })),
                )
            }
        }),
    );
    let server = tokio::spawn(async move { axum::serve(socket, router).await.unwrap() });
    let (first, concurrent) =
        tokio::join!(read_overview(&state, true), read_overview(&state, true));
    assert_eq!(first.unwrap().connection_count, 1);
    assert_eq!(concurrent.unwrap().connection_count, 1);
    assert_eq!(
        read_overview(&state, false).await.unwrap().connection_count,
        2
    );
    let slot = state.meow.lock().await.overview.clone();
    slot.0.lock().await.as_mut().unwrap().0 -= Duration::from_secs(1);
    assert_eq!(
        read_overview(&state, true).await.unwrap().connection_count,
        3
    );
    *state.meow.lock().await = MeowCore::with_test_controller();
    assert_eq!(
        read_overview(&state, true).await.unwrap().connection_count,
        4
    );
    state.meow.lock().await.stop().await.unwrap();
    assert!(read_overview(&state, true).await.is_none());
    assert_eq!(requests.load(Ordering::Relaxed), 4);
    server.abort();
}

// Serialize directly into the response instead of building, then discarding,
// JSON maps for every counter, log line and proxy field on each poll.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct RuntimeResponse {
    core: &'static str,
    healthy: bool,
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    compat_warning: Option<&'static str>,
    admin: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    protected: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    disconnected: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    restore_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    accelerator: Option<accelerator::Snapshot>,
    // A requested but unavailable overview must still serialize as null.
    #[serde(skip_serializing_if = "Option::is_none")]
    traffic: Option<Option<Overview>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    proxy: Option<crate::system_proxy::SystemProxyStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    revision: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    append: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    retained: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    logs: Option<Vec<String>>,
}

// Keep /api/state compatible for existing clients. The UI only needs the current page's data.
async fn ui_runtime(
    State(state): State<AppState>,
    Query(query): Query<RuntimeQuery>,
) -> Result<Json<RuntimeResponse>, ApiError> {
    let overview = if query.overview {
        read_overview(&state, query.sample && !state.privacy.active()).await
    } else {
        None
    };
    // A successful authenticated snapshot already establishes controller readiness.
    let (status, healthy, error) = if overview.is_some() {
        ("running", true, None)
    } else {
        checked_health(&state).await
    };
    let protected = state.privacy.active();
    let disconnected = if protected {
        Some(state.privacy.disconnected(&state).await)
    } else {
        None
    };
    let (logs, compat_warning) = {
        let core = state.meow.lock().await;
        (
            query.logs.then(|| core.log_snapshot(query.since)),
            core.bridge().and_then(|b| b.warning()),
        )
    };
    let delta = logs.as_ref().filter(|s| s.lines.is_some());
    // Display only. Privileged operations still check the current token directly.
    static ADMIN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    Ok(Json(RuntimeResponse {
        core: status,
        healthy,
        error,
        compat_warning,
        admin: *ADMIN.get_or_init(elevated),
        protected: protected.then_some(true),
        disconnected,
        restore_error: if protected {
            None
        } else {
            state.privacy.error()
        },
        accelerator: query
            .overview
            .then(|| state.accelerator.snapshot())
            .filter(|s| *s != accelerator::Snapshot::default()),
        traffic: query.overview.then_some(overview),
        proxy: query
            .overview
            .then(crate::system_proxy::status)
            .transpose()
            .map_err(internal_error)?,
        revision: logs.as_ref().map(|s| s.revision),
        append: delta.map(|s| s.append),
        retained: delta.map(|s| s.retained),
        logs: logs.and_then(|s| s.lines),
    }))
}

async fn checked_health(state: &AppState) -> (&'static str, bool, Option<String>) {
    let health = core_health(state).await;
    if health.0 == "error" {
        // A transient failed candidate must not release the active proxy lease during rollback.
        if let Ok(_guard) = state.config_change.try_write() {
            if state.meow.lock().await.status() == Status::Error {
                let _ = crate::system_proxy::disable();
            }
        }
    }
    health
}

async fn get_state(State(state): State<AppState>) -> Json<serde_json::Value> {
    let (status, healthy, error) = checked_health(&state).await;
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

// Only the manager needs the subscription URL, proxy credentials and custom
// headers. Return the flags needed for rendering, including for legacy entries
// that used their URL as the profile name.
fn profile_summary(
    mut profile: crate::profile_store::ProfileInfo,
) -> crate::profile_store::ProfileInfo {
    if let Ok(url) = url::Url::parse(profile.name.trim()) {
        if matches!(url.scheme(), "http" | "https") {
            profile.name = url.host_str().unwrap_or("订阅").to_owned();
        }
    }
    profile.url = None;
    if let Some(option) = profile.option.as_mut() {
        let update = option
            .get("allow_auto_update")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(true);
        *option = serde_json::json!({"allow_auto_update":update});
    }
    profile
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
            let remote=profile.url.is_some();
            let profile=profile_summary(profile);
            serde_json::json!({
                "uid": profile.id,
                "index": index.to_string(),
                "name": profile.name,
                "desc": "",
                "type": if remote { "remote" } else { "local" },
                "file": profile.file,
                "selected": [],
                "usage": profile.usage,
                "plan": profile.plan,
                "updated": profile.usage.as_ref().map(|s|s.checked),
                "option": profile.option.unwrap_or_else(|| serde_json::json!({"allow_auto_update":true})),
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
    let _guard = state.config_change.write().await;
    state
        .profiles
        .delete(&id)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct ProfilePatch {
    name: Option<String>,
    url: Option<String>,
    option: Option<serde_json::Value>,
    plan: Option<crate::subscription::Plan>,
}

async fn patch_profile(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    headers: axum::http::HeaderMap,
    Json(payload): Json<ProfilePatch>,
) -> Result<StatusCode, (StatusCode, String)> {
    if payload.plan.is_some() && !privacy::local_origin(&headers, state.manager_port) {
        return Err((StatusCode::FORBIDDEN, "请从本机设置页面操作".into()));
    }
    if let Some(url) = payload.url.as_deref().map(str::trim) {
        if !url.is_empty() {
            transport::source(url)?;
        }
    }
    let _guard = state.config_change.write().await;
    // Metadata changes never replace the local YAML or restart a working core.
    state
        .profiles
        .patch_metadata(
            &id,
            payload.name.as_deref(),
            payload.url.as_deref(),
            payload.option,
            payload.plan,
        )
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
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
    let _guard = state.config_change.write().await;
    state
        .profiles
        .reorder(&payload.active_id, &payload.over_id)
        .map_err(internal_error)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn refresh_usage(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(()): Json<()>,
) -> Result<Json<crate::subscription::Usage>, ApiError> {
    let profile = state
        .profiles
        .list()
        .map_err(internal_error)?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or((StatusCode::NOT_FOUND, "找不到指定配置".into()))?;
    let url = profile.url.ok_or((
        StatusCode::BAD_REQUEST,
        "此配置未保存订阅链接，无法更新".into(),
    ))?;
    let response = fetch_subscription(&state, &url, profile.option.as_ref()).await?;
    // Providers sometimes redirect expired links to a login page with HTTP
    // 200. Do not replace a known quota with an empty snapshot from that page.
    let headers = response.headers();
    let login_page = !headers.contains_key("subscription-userinfo")
        && headers
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|mime| {
                mime.split(';')
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .eq_ignore_ascii_case("text/html")
            });
    if !response.status().is_success() || login_page {
        return Err((StatusCode::BAD_GATEWAY, "无法获取订阅信息".into()));
    }
    let usage = crate::subscription::Usage::from_headers(response.headers(), &url);
    drop(response);
    let _guard = state.config_change.write().await;
    let current = state
        .profiles
        .list()
        .map_err(internal_error)?
        .into_iter()
        .find(|p| p.id == id && p.url.as_deref() == Some(&url))
        .ok_or((StatusCode::CONFLICT, "订阅来源已更改，请重新更新".into()))?;
    // A concurrent full update owns its newer snapshot.
    if let Some(newer) = current
        .usage
        .filter(|info| Some(info) != profile.usage.as_ref())
    {
        return Ok(Json(newer));
    }
    state
        .profiles
        .save_usage(&id, &url, usage.clone())
        .map_err(internal_error)?;
    Ok(Json(usage))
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
    let mut options = profile
        .option
        .clone()
        .unwrap_or_else(|| serde_json::json!({}));
    if let Some(overrides) = payload.get("option").and_then(serde_json::Value::as_object) {
        if let Some(saved) = options.as_object_mut() {
            saved.extend(overrides.clone());
        } else {
            options = serde_json::Value::Object(overrides.clone());
        }
    }
    let response = fetch_subscription(&state, &url, Some(&options)).await?;
    let usage = crate::subscription::Usage::from_headers(response.headers(), &url);
    let source = normalize_profile(parse_subscription_response(response).await?).await?;
    let _guard = state.config_change.write().await;
    let current = state
        .profiles
        .list()
        .map_err(internal_error)?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or((StatusCode::NOT_FOUND, "找不到指定配置".into()))?;
    if current.url.as_deref() != Some(url.as_str()) {
        return Err((StatusCode::CONFLICT, "订阅来源已更改，请重新更新".into()));
    }
    // Per-request network overrides must not replace the saved subscription options.
    let saved = tokio::fs::read(state.profiles.root().join("profiles").join(&current.file))
        .await
        .map_err(internal_error)?;
    if saved == source.text.as_bytes() {
        state
            .profiles
            .save_usage(&id, &url, usage)
            .map_err(internal_error)?;
        return Ok(Json(
            serde_json::json!({"status":"success","id":id,"reloaded":false,"skipped":source.skipped}),
        ));
    }
    let (text, config, skipped) = parse_profile(source).await?;
    let save = || state.profiles.save_download(&current, &text, &saved, usage);
    if current.active {
        apply_with_commit(&state, config, ConfigSource::Profile, save).await?;
    } else {
        save().map_err(internal_error)?;
    }
    Ok(Json(
        serde_json::json!({"status":"success","id":id,"skipped":skipped}),
    ))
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
    let source = normalize_profile(payload.file_data.unwrap_or_default()).await?;
    let (file_data, config, skipped) = parse_profile(source).await?;
    let _guard = state.config_change.write().await;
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
    let save = || state.profiles.save_validated(&profile, &file_data);
    if profile.active {
        apply_with_commit(&state, config, ConfigSource::Profile, save).await?;
    } else {
        save().map_err(internal_error)?;
    }
    Ok(Json(
        serde_json::json!({"status":"valid","errors":[],"skipped":skipped}),
    ))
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
    let bytes = transport::read_body(response).await?;
    String::from_utf8(bytes).map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            "订阅内容不是有效的 UTF-8 文本".into(),
        )
    })
}

async fn normalize_profile(text: String) -> Result<links::Normalized, ApiError> {
    tokio::task::spawn_blocking(move || links::normalize(text))
        .await
        .map_err(internal_error)?
}

async fn parse_profile(
    source: links::Normalized,
) -> Result<(String, crate::config::Config, usize), ApiError> {
    tokio::task::spawn_blocking(move || {
        let links::Normalized {
            text,
            proxies,
            skipped,
        } = source;
        // URI lists have already been decoded. Use serde's empty-document
        // defaults (no listener overrides), identical to reading the saved YAML.
        let mut config: crate::config::Config =
            serde_yaml::from_str(if proxies.is_some() { "{}" } else { &text }).map_err(
                |error| {
                    let at = error
                        .location()
                        .map(|pos| format!("（第 {} 行，第 {} 列）", pos.line(), pos.column()))
                        .unwrap_or_default();
                    (
                        StatusCode::BAD_REQUEST,
                        format!("无法识别订阅格式{at}，请提供 Clash YAML 或节点分享链接"),
                    )
                },
            )?;
        if proxies.is_some() {
            config.proxies = proxies;
        }
        let omitted = crate::profile_store::prepare_profile(&mut config)
            .map_err(|error| (StatusCode::BAD_REQUEST, format!("订阅配置无效：{error}")))?;
        Ok((text, config, skipped + omitted))
    })
    .await
    .map_err(internal_error)?
}

async fn import_profile(
    State(state): State<AppState>,
    Json(payload): Json<ImportProfile>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let source_url = payload
        .url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(url) = source_url {
        transport::source(url)?;
    }
    let mut usage = None;
    let text = if let Some(content) = payload.content.or(payload.file_data) {
        content
    } else if let Some(url) = source_url {
        let response = fetch_subscription(&state, url, payload.option.as_ref()).await?;
        usage = Some(crate::subscription::Usage::from_headers(
            response.headers(),
            url,
        ));
        parse_subscription_response(response).await?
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
    let source = normalize_profile(text).await?;
    let (text, _, skipped) = parse_profile(source).await?;
    let name = payload.name.unwrap_or_else(|| "导入配置".into());
    let _guard = state.config_change.write().await;
    let id = state
        .profiles
        .create_validated(
            &name,
            &text,
            source_url.map(str::to_owned),
            payload.option,
            usage,
        )
        .map_err(internal_error)?;
    let id = profile_summary(id);
    Ok(Json(
        serde_json::json!({"status":"success","id":id,"name":id.name,"skipped":skipped}),
    ))
}

async fn activate_profile(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let _guard = state.config_change.write().await;
    if crate::proxy_chain::Chain::load(&state.config_path)
        .map_err(internal_error)?
        .enabled
    {
        return Err((StatusCode::CONFLICT, "切换订阅前请先关闭链式代理".into()));
    }
    let profiles = state.profiles.clone();
    let (mut profile, config) = tokio::task::spawn_blocking(move || profiles.read_profile(&id))
        .await
        .map_err(internal_error)?
        .map_err(internal_error)?;
    let id = profile.id.clone();
    let was_running = apply_with_commit(&state, config, ConfigSource::Profile, || {
        state.profiles.mark_active(&id)
    })
    .await?;
    profile.active = true;
    Ok(Json(
        serde_json::json!({"status":"success","active_profile":profile_summary(profile),"reloaded":was_running}),
    ))
}

async fn ui_settings(State(state): State<AppState>) -> Json<serde_json::Value> {
    let c = state.config.read().await;
    Json(serde_json::json!({
        "autostart": crate::autostart::enabled().ok(),
        "port": c.port, "socks-port": c.socks_port, "mixed-port": c.mixed_port,
        "unified-delay": c.unified_delay, "tcp-concurrent": c.tcp_concurrent,
        "vision-preconnect": c.vision_preconnect,
        "tun": {"stack": c.tun.as_ref().and_then(|t| t.stack.as_deref())},
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct SettingsPatch {
    port: Option<u16>,
    socks_port: Option<u16>,
    mixed_port: Option<u16>,
    mode: Option<String>,
    unified_delay: Option<bool>,
    tcp_concurrent: Option<bool>,
    vision_preconnect: Option<bool>,
    tun: Option<StackPatch>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StackPatch {
    stack: String,
}

async fn patch_settings(
    State(state): State<AppState>,
    Json(patch): Json<SettingsPatch>,
) -> Result<Json<serde_json::Value>, ApiError> {
    // Read and merge under the same lock as profile changes. Never send the subscription
    // through the WebView just to change a switch.
    let _guard = state.config_change.write().await;
    let current = state.config.read().await;
    let mode_only = patch.mode.is_some()
        && patch.port.is_none()
        && patch.socks_port.is_none()
        && patch.mixed_port.is_none()
        && patch.unified_delay.is_none()
        && patch.tcp_concurrent.is_none()
        && patch.vision_preconnect.is_none()
        && patch.tun.is_none();
    let unchanged = patch.port.is_none_or(|v| v == current.port)
        && patch.socks_port.is_none_or(|v| v == current.socks_port)
        && patch
            .mixed_port
            .is_none_or(|v| v == current.mixed_port.unwrap_or(0))
        && patch
            .mode
            .as_deref()
            .is_none_or(|v| v.eq_ignore_ascii_case(&current.mode))
        && patch
            .unified_delay
            .is_none_or(|v| v == current.unified_delay)
        && patch
            .tcp_concurrent
            .is_none_or(|v| v == current.tcp_concurrent)
        && patch
            .vision_preconnect
            .is_none_or(|v| v == current.vision_preconnect)
        && patch
            .tun
            .as_ref()
            .is_none_or(|v| current.tun.as_ref().and_then(|t| t.stack.as_ref()) == Some(&v.stack));
    if unchanged {
        return Ok(Json(
            serde_json::json!({"status":"success","reloaded":false}),
        ));
    }
    let mut config = current.clone();
    drop(current);
    config.port = patch.port.unwrap_or(config.port);
    config.socks_port = patch.socks_port.unwrap_or(config.socks_port);
    config.mixed_port = patch.mixed_port.or(config.mixed_port);
    config.mode = patch.mode.unwrap_or(config.mode);
    config.unified_delay = patch.unified_delay.unwrap_or(config.unified_delay);
    config.tcp_concurrent = patch.tcp_concurrent.unwrap_or(config.tcp_concurrent);
    config.vision_preconnect = patch.vision_preconnect.unwrap_or(config.vision_preconnect);
    if let Some(tun) = patch.tun {
        if !matches!(tun.stack.as_str(), "system" | "mixed" | "gvisor") {
            return Err((StatusCode::BAD_REQUEST, "Invalid TUN stack".into()));
        }
        config.tun.get_or_insert_with(Default::default).stack = Some(tun.stack);
    }
    crate::profile_store::validate_config(&config).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let source = if mode_only {
        ConfigSource::Mode
    } else {
        ConfigSource::Settings
    };
    let reloaded = apply_config_locked(&state, config, source).await?;
    Ok(Json(
        serde_json::json!({"status":"success","reloaded":reloaded}),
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
    Mode,
    Settings,
}

// Keep imported YAML intact. Only normalize the runtime copy passed to Meow.
async fn apply_config(
    state: &AppState,
    config: crate::config::Config,
    source: ConfigSource,
) -> Result<bool, ApiError> {
    let _guard = state.config_change.write().await;
    apply_config_locked(state, config, source).await
}

async fn apply_config_locked(
    state: &AppState,
    config: crate::config::Config,
    source: ConfigSource,
) -> Result<bool, ApiError> {
    apply_with_commit(state, config, source, || Ok(())).await
}

// The caller holds config_change throughout. Do not publish a new profile or
// replace its source file until the runtime, relay and system integration agree.
async fn apply_with_commit(
    state: &AppState,
    mut config: crate::config::Config,
    source: ConfigSource,
    commit: impl FnOnce() -> Result<(), String>,
) -> Result<bool, ApiError> {
    state.privacy.check_idle()?;
    let local_port = |c: &crate::config::Config| c.mixed_port.filter(|p| *p > 0).unwrap_or(c.port);
    let port_changed = {
        let local = state.config.read().await;
        config.core_path = local.core_path.clone();
        if matches!(source, ConfigSource::Profile) {
            // These three switches belong to the client. A subscription
            // refresh must not silently change dial or measurement policy.
            config.unified_delay = local.unified_delay;
            config.tcp_concurrent = local.tcp_concurrent;
            config.vision_preconnect = local.vision_preconnect;
            crate::profile_store::inherit_listeners(&mut config, &local);
        }
        if config.tun.is_none() {
            config.tun = local.tun.clone();
        }
        local_port(&local) != local_port(&config)
    };
    normalize_core_config(&mut config);
    let chain = crate::proxy_chain::Chain::load(&state.config_path).map_err(internal_error)?;
    if chain.enabled {
        chain
            .validate(&config)
            .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    }
    let routing = crate::app_routing::Routing::load(&state.config_path).map_err(internal_error)?;
    routing
        .check_exit(&config)
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    // Large rule sets can take multiple scheduler ticks to serialize.
    let saved = if matches!(source, ConfigSource::Mode) {
        state
            .saved_yaml
            .lock()
            .unwrap()
            .map(|stamp| (stamp, state.config_path.clone()))
    } else {
        None
    };
    let (config, yaml, stamp) = tokio::task::spawn_blocking(move || {
        let yaml = match saved.and_then(|(stamp, path)| stamp.with_mode(&path, &config.mode)) {
            Some(yaml) => yaml,
            None => serde_yaml::to_string(&config)?,
        };
        let stamp = live_reload::SavedYaml::new(&yaml);
        Ok::<_, serde_yaml::Error>((config, yaml, stamp))
    })
    .await
    .map_err(internal_error)?
    .map_err(internal_error)?;
    let proxy = port_changed
        && crate::system_proxy::status()
            .map_err(internal_error)?
            .managed;
    let old_status = state.meow.lock().await.status();
    let restart = old_status != Status::Stopped;
    if old_status == Status::Running && matches!(source, ConfigSource::Profile | ConfigSource::Mode)
    {
        let compatible = {
            let current = state.config.read().await;
            live_reload::compatible(&current, &config)
        };
        if compatible {
            // An application filter can turn GLOBAL into a rule overlay. A
            // plain mode PATCH would bypass it, so reload that document instead.
            if matches!(source, ConfigSource::Mode)
                && !chain.enabled
                && !routing.has_policy()
                && !routing.has_custom()
                && live_reload::local_controller(&config)
            {
                live_reload::apply_mode(state, &config.mode, &yaml).await?;
                *state.config.write().await = config;
                *state.saved_yaml.lock().unwrap() = stamp;
                return Ok(false);
            }
            if let Some(prepared) =
                live_reload::Prepared::from_saved(state, &config, &yaml, &chain, routing).await?
            {
                let previous_yaml = std::fs::read(&state.config_path).map_err(internal_error)?;
                prepared
                    .apply(state, &chain, || {
                        ProfileStore::write_atomic(&state.config_path, yaml.as_bytes())?;
                        if let Err(error) = commit() {
                            ProfileStore::write_atomic(&state.config_path, &previous_yaml)?;
                            return Err(error);
                        }
                        Ok(())
                    })
                    .await?;
                *state.config.write().await = config;
                *state.saved_yaml.lock().unwrap() = stamp;
                return Ok(true);
            }
        }
    }
    {
        let current = state.config.read().await;
        crate::core::meow_core::check_listeners(
            &config,
            (old_status == Status::Running).then_some(&*current),
        )
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    }
    let resume = suspend_tun(state).await?;
    let mut previous = None;
    let attempt = async {
        // Keep the lease until the new listener is ready. Releasing it here
        // would expose a previous proxy/PAC in the middle of a port change.
        {
            let mut current = state.config.write().await;
            ProfileStore::write_atomic(&state.config_path, yaml.as_bytes())
                .map_err(internal_error)?;
            previous = Some(std::mem::replace(&mut *current, config));
        }
        if restart {
            start_and_verify(state, true).await?;
            if proxy {
                let _ = restore_idle_proxy(state).await?;
            }
            if resume {
                set_tun(state, true).await?;
            }
        }
        commit().map_err(internal_error)
    }
    .await;
    if let Err(error) = attempt {
        let restore = async {
            if let Some(old) = previous {
                let old_yaml = serde_yaml::to_string(&old).map_err(internal_error)?;
                {
                    let mut current = state.config.write().await;
                    *current = old;
                    ProfileStore::write_atomic(&state.config_path, old_yaml.as_bytes())
                        .map_err(internal_error)?;
                }
                if old_status == Status::Running {
                    start_and_verify(state, true).await?;
                } else {
                    state
                        .meow
                        .lock()
                        .await
                        .stop()
                        .await
                        .map_err(internal_error)?;
                }
            }
            if proxy {
                let _ = restore_idle_proxy(state).await?;
            }
            if resume && !tun_enabled(state).await? {
                set_tun(state, true).await?;
            }
            Ok::<(), ApiError>(())
        }
        .await;
        if restore.is_err() {
            return Err(internal_error("无法恢复上次配置，请检查端口并重启内核"));
        }
        if old_status == Status::Running {
            return Err((
                error.0,
                "新配置未生效，已恢复上次配置，请检查端口和节点设置".into(),
            ));
        }
        return Err(error);
    }
    *state.saved_yaml.lock().unwrap() = stamp;
    Ok(restart)
}

async fn get_config_yaml(State(state): State<AppState>) -> Result<String, (StatusCode, String)> {
    let config = state.config.read().await;
    serde_yaml::to_string(&*config).map_err(internal_error)
}

#[derive(Deserialize)]
struct InfoOptions {
    #[serde(default)]
    regions: bool,
}

async fn get_clash_info(
    State(state): State<AppState>,
    Query(options): Query<InfoOptions>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let chain = crate::proxy_chain::Chain::load(&state.config_path).map_err(internal_error)?;
    let config = state.config.read().await;
    let mut info = serde_json::json!({
        "chain": if chain.enabled { Some(chain.hops) } else { None },
        "mixed_port": config.mixed_port.filter(|p| *p > 0).unwrap_or(config.port),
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
    });
    if options.regions {
        // The node picker only needs display data. Keep the legacy controller
        // fields on the unqualified endpoint for existing bridge callers.
        if let Some(fields) = info.as_object_mut() {
            fields.remove("secret");
            fields.remove("external_controller");
        }
        let hints = regions::Hints::collect(config.proxies.as_deref().unwrap_or_default());
        drop(config);
        let db = state
            .config_path
            .with_file_name("meow")
            .join("Country.mmdb");
        info["regions"] = serde_json::json!(hints.resolve(db, state.regions).await);
    }
    Ok(Json(info))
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
    // Read the controller and its process-bound pool under one lock. A service
    // handoff must not pair a new lease's client with the previous local URL.
    let config = state.config.read().await;
    let client = {
        let mut core = state.meow.lock().await;
        if core.managed() {
            let client = core.controller().ok_or_else(|| {
                (
                    StatusCode::SERVICE_UNAVAILABLE,
                    "TUN 服务连接已断开，请检查网络保护状态".into(),
                )
            })?;
            return Ok(core.lease().unwrap().request(&client, method, path));
        }
        core.controller()
            .ok_or_else(|| (StatusCode::SERVICE_UNAVAILABLE, "meow 核心未运行".into()))?
    };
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
    let mut request = client.request(method, url);
    if let Some(secret) = config.secret.as_deref().filter(|value| !value.is_empty()) {
        request = request.bearer_auth(secret);
    }
    Ok(request)
}

async fn controller_bytes(
    state: &AppState,
    path: &'static str,
) -> Result<axum::body::Bytes, ApiError> {
    let response = controller_request(state, reqwest::Method::GET, path)
        .await?
        .send()
        .await
        .map_err(internal_error)?;
    let status = response.status();
    let body = response.bytes().await.map_err(internal_error)?;
    if !status.is_success() {
        return Err((
            StatusCode::BAD_GATEWAY,
            String::from_utf8_lossy(&body).into_owned(),
        ));
    }
    Ok(body)
}

async fn core_json(
    State(state): State<AppState>,
    path: &'static str,
) -> Result<Json<serde_json::Value>, ApiError> {
    let bytes = controller_bytes(&state, path).await?;
    serde_json::from_slice(&bytes)
        .map(Json)
        .map_err(internal_error)
}

// Forward large snapshots without building and reserializing a second JSON tree.
async fn forward_snapshot(
    State(state): State<AppState>,
    path: &'static str,
) -> Result<axum::response::Response, ApiError> {
    let body = controller_bytes(&state, path).await?;
    snapshot_response(body)
}

fn snapshot_response(body: axum::body::Bytes) -> Result<axum::response::Response, ApiError> {
    serde_json::from_slice::<serde::de::IgnoredAny>(&body).map_err(internal_error)?;
    Ok((
        [(axum::http::header::CONTENT_TYPE, "application/json")],
        body,
    )
        .into_response())
}

async fn core_version(
    state: State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    core_json(state, "/version").await
}
async fn core_proxies(state: State<AppState>) -> Result<axum::response::Response, ApiError> {
    let types: Vec<_> = state
        .config
        .read()
        .await
        .proxies
        .iter()
        .flatten()
        .filter(|p| crate::compat::kind(&p.proxy_type))
        .map(|p| {
            (
                p.name.clone(),
                match p.proxy_type.as_str() {
                    "tuic" => "TUIC",
                    "ssr" => "ShadowsocksR",
                    _ => "Hysteria",
                },
            )
        })
        .collect();
    if !types.is_empty() {
        let Json(mut value) = core_json(state, "/proxies").await?;
        for (name, ty) in types {
            if let Some(proxy) = value["proxies"].get_mut(&name) {
                proxy["type"] = ty.into();
            }
        }
        return Ok(Json(value).into_response());
    }
    forward_snapshot(state, "/proxies").await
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
async fn core_connections(state: State<AppState>) -> Result<axum::response::Response, ApiError> {
    forward_snapshot(state, "/connections").await
}
async fn core_traffic(
    state: State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    core_json(state, "/traffic").await
}
async fn core_rules(state: State<AppState>) -> Result<axum::response::Response, ApiError> {
    forward_snapshot(state, "/rules").await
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

#[derive(Deserialize, serde::Serialize)]
struct GroupSelection {
    now: String,
    fixed: Option<String>,
}

// Only send the chosen member and pin back to the node picker. Other groups,
// histories and large provider lists do not change on a manual selection.
async fn group_selection(
    State(state): State<AppState>,
    AxumPath(name): AxumPath<String>,
) -> Result<Json<GroupSelection>, ApiError> {
    let path = format!("/proxies/{}", encode_proxy_name(&name));
    let response = controller_request(&state, reqwest::Method::GET, &path)
        .await?
        .send()
        .await
        .map_err(internal_error)?;
    if !response.status().is_success() {
        return Err((response.status(), "无法读取策略组".into()));
    }
    let mut selection = response
        .json::<GroupSelection>()
        .await
        .map_err(internal_error)?;
    // Meow spells automatic selection as an empty pin, the UI uses null.
    selection.fixed = selection.fixed.filter(|name| !name.is_empty());
    Ok(Json(selection))
}

async fn select_core_proxy(
    State(state): State<AppState>,
    AxumPath(name): AxumPath<String>,
    Json(body): Json<SelectProxy>,
) -> Result<StatusCode, (StatusCode, String)> {
    state.privacy.check_idle()?;
    if body.name == crate::app_routing::GAME
        && crate::app_routing::Routing::load(&state.config_path)
            .map_err(internal_error)?
            .dedicated_exit()
    {
        return Err((StatusCode::BAD_REQUEST, "游戏出口仅供游戏分流使用".into()));
    }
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

// Register both single tests and batches before opening a controller request.
// A change invalidates these receivers even if the node name stays the same.
// Simultaneous registrations are readers. The guard only spans registration,
// so no network round trip can delay a pending configuration write.
async fn probe_session(state: &AppState) -> Result<tokio::sync::watch::Receiver<()>, ApiError> {
    let _guard = state
        .config_change
        .try_read()
        .map_err(|_| (StatusCode::CONFLICT, "正在应用配置，请稍后再操作".into()))?;
    state.privacy.check_idle()?;
    Ok(state.meow.lock().await.probe_session())
}

#[tokio::test]
async fn simultaneous_probes_are_readers_and_configuration_writes_cancel_them() {
    let dir = tempfile::tempdir().unwrap();
    let state = ApiServer::new(
        "127.0.0.1",
        0,
        Default::default(),
        dir.path().join("config.yaml"),
        "",
    )
    .app_state();
    let registering = state.config_change.read().await;
    let mut first = probe_session(&state).await.unwrap();
    let mut second = probe_session(&state).await.unwrap();
    assert!(state.config_change.try_write().is_err());
    drop(registering);
    let change = state.config_change.try_write().unwrap();
    assert_eq!(
        probe_session(&state).await.unwrap_err().0,
        StatusCode::CONFLICT
    );
    state.meow.lock().await.cancel_probes();
    drop(change);
    assert!(first.has_changed().unwrap() && second.has_changed().unwrap());
    first.changed().await.unwrap();
    second.changed().await.unwrap();
    assert!(!probe_session(&state).await.unwrap().has_changed().unwrap());
}

async fn core_proxy_delay(
    State(state): State<AppState>,
    AxumPath(name): AxumPath<String>,
    Query(q): Query<DelayQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let mut session = probe_session(&state).await?;
    let encoded = encode_proxy_name(&name);
    let timeout = q.timeout.unwrap_or(5000);
    let url = q
        .url
        .unwrap_or_else(|| "https://www.gstatic.com/generate_204".into());
    let url = transport::source(&url)
        .map_err(|_| (StatusCode::BAD_REQUEST, "外部测速仅支持 HTTPS".to_owned()))?
        .to_string();
    let request = controller_request(
        &state,
        reqwest::Method::GET,
        &format!("/proxies/{encoded}/delay"),
    )
    .await?;
    tokio::select! {
        biased;
        _ = session.changed() => Err((StatusCode::CONFLICT, "测速配置已变更".into())),
        sample = measure_delay(request, &url, timeout, q.expected) => sample,
    }
}

async fn measure_delay(
    request: reqwest::RequestBuilder,
    url: &str,
    timeout: u64,
    expected: Option<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let mut request = request
        .timeout(Duration::from_millis(timeout.saturating_add(1000)))
        .query(&[("url", url), ("timeout", &timeout.to_string())]);
    if let Some(expected) = expected {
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

pub(crate) const BATCH_WIDTH: usize = 8;

// One browser connection for a whole page of results. The response body owns
// the futures, so disconnection drops queued and in-flight requests together.
async fn batch_delays(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(names): Json<Vec<String>>,
) -> Result<impl IntoResponse, ApiError> {
    use futures_util::{stream, StreamExt};
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(BATCH_WIDTH);
    if !privacy::local_origin(&headers, state.manager_port) {
        return Err((StatusCode::FORBIDDEN, "Invalid origin".into()));
    }
    if names.is_empty()
        || names.len() > 512
        || names
            .iter()
            .any(|name| matches!(name.as_str(), "" | "." | ".."))
        || names.iter().collect::<std::collections::HashSet<_>>().len() != names.len()
    {
        return Err((StatusCode::BAD_REQUEST, "Invalid batch".into()));
    }
    let mut session = probe_session(&state).await?;
    let state = Arc::new(state);
    let results = stream::iter(names.into_iter().enumerate())
        .map(move |(index, name)| {
            let state = Arc::clone(&state);
            async move {
                let _permit = SLOTS.acquire().await.expect("static probe limiter");
                // A failed node also returns HTTP 503. Only a lost controller
                // or a protection transition should stop the entire stream.
                let ended = |_| std::io::Error::other("probe session ended");
                state.privacy.check_idle().map_err(ended)?;
                let path = format!("/proxies/{}/delay", encode_proxy_name(&name));
                let request = controller_request(&state, reqwest::Method::GET, &path)
                    .await
                    .map_err(ended)?;
                let result = measure_delay(
                    request,
                    "https://cp.cloudflare.com/generate_204",
                    8000,
                    None,
                )
                .await;
                // Preserve the first two fields for older clients. A rejected
                // connection is different from an elapsed probe deadline.
                let row = match result {
                    Ok(Json(sample)) => format!("[{index},{}]\n", sample["delay"]),
                    Err((StatusCode::REQUEST_TIMEOUT | StatusCode::GATEWAY_TIMEOUT, _)) => {
                        format!("[{index},0]\n")
                    }
                    Err(_) => format!("[{index},0,\"failed\"]\n"),
                };
                Ok::<_, std::io::Error>(row)
            }
        })
        .buffer_unordered(BATCH_WIDTH)
        .take_until(async move {
            let _ = session.changed().await;
        });
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, "application/x-ndjson"),
            (axum::http::header::CACHE_CONTROL, "no-store"),
        ],
        axum::body::Body::from_stream(results),
    ))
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

async fn get_proxy_chain(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, ApiError> {
    // The chain file is published atomically. A page read must not queue behind Wintun.
    let chain = crate::proxy_chain::Chain::load(&state.config_path).map_err(internal_error)?;
    let config = state.config.read().await;
    Ok(Json(preview::view(&chain, &config)))
}

// Verify the ordered route before restoring system integration. A missing or
// shortened relay is a startup failure, even if the controller is reachable.
async fn verify_proxy_chain(state: &AppState) -> Result<(), ApiError> {
    let chain = crate::proxy_chain::Chain::load(&state.config_path).map_err(internal_error)?;
    let check = check_relay(state, &chain).await;
    if check.is_err() {
        state
            .meow
            .lock()
            .await
            .stop()
            .await
            .map_err(internal_error)?;
    }
    check
}

async fn check_relay(state: &AppState, chain: &crate::proxy_chain::Chain) -> Result<(), ApiError> {
    if !chain.enabled {
        return Ok(());
    }
    let snapshot = core_json(State(state.clone()), "/proxies").await?;
    let relay = &snapshot["proxies"][crate::proxy_chain::TARGET];
    let ordered = relay["all"].as_array().is_some_and(|v| {
        v.iter()
            .map(|p| p.as_str().or_else(|| p["name"].as_str()))
            .eq(chain.hops.iter().map(|name| Some(name.as_str())))
    });
    if !ordered
        || !relay["type"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case("relay"))
    {
        return Err((StatusCode::BAD_GATEWAY, "内核未加载完整链路".into()));
    }
    Ok(())
}

async fn update_proxy_chain(
    State(state): State<AppState>,
    Json(next): Json<crate::proxy_chain::Chain>,
) -> Result<Json<serde_json::Value>, ApiError> {
    // Finish rollback even if the WebView navigates away mid-restart.
    tokio::spawn(async move {
        let _guard = state.config_change.write().await;
        state.privacy.check_idle()?;
        let previous =
            crate::proxy_chain::Chain::load(&state.config_path).map_err(internal_error)?;
        let view = {
            let config = state.config.read().await;
            if next.enabled || next.hops != previous.hops {
                next.validate(&config)
                    .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
            }
            preview::view(&next, &config)
        };
        if previous == next {
            return Ok(Json(view));
        }
        let reload = (next.enabled || previous.enabled)
            && state.meow.lock().await.status() == Status::Running;
        if reload {
            let config = state.config.read().await.clone();
            if let Some(prepared) = live_reload::Prepared::new(&state, config, &next).await? {
                prepared
                    .apply(&state, &next, || {
                        next.save(&state.config_path).map_err(|e| e.to_string())
                    })
                    .await?;
                return Ok(Json(view));
            }
        }
        let tun = reload && tun_enabled(&state).await?;
        next.save(&state.config_path).map_err(internal_error)?;
        if reload {
            if let Err((code, _)) = launch_core_locked(&state, true).await {
                previous.save(&state.config_path).map_err(internal_error)?;
                let _ = launch_core_locked(&state, true)
                    .await
                    .map_err(|_| internal_error("链路设置已撤销，恢复内核失败"))?;
                if tun && !tun_enabled(&state).await? {
                    set_tun(&state, true).await?;
                }
                return Err((code, "链路未生效，已恢复上次设置，请检查节点配置".into()));
            }
        }
        Ok(Json(view))
    })
    .await
    .map_err(internal_error)?
}

async fn get_custom_rules(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let _guard = state.config_change.read().await;
    let routing = crate::app_routing::Routing::load(&state.config_path).map_err(internal_error)?;
    let chain = crate::proxy_chain::Chain::load(&state.config_path).map_err(internal_error)?;
    let config = state.config.read().await;
    let targets: Vec<_> = crate::app_routing::custom::targets(&config).collect();
    Ok(Json(
        serde_json::json!({"rules": routing.custom, "targets": targets,
            "active": !chain.enabled && config.mode.eq_ignore_ascii_case("rule")}),
    ))
}

async fn update_custom_rules(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(mut rules): Json<Vec<crate::app_routing::custom::Rule>>,
) -> Result<StatusCode, ApiError> {
    if !privacy::local_origin(&headers, state.manager_port) {
        return Err((StatusCode::FORBIDDEN, "请从本机设置页面操作".into()));
    }
    let _guard = state.config_change.write().await;
    state.privacy.check_idle()?;
    let previous = crate::app_routing::Routing::load(&state.config_path).map_err(internal_error)?;
    crate::app_routing::custom::validate(&mut rules)
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    if rules == previous.custom {
        return Ok(StatusCode::NO_CONTENT);
    }
    let changed = {
        let config = state.config.read().await;
        crate::app_routing::custom::changed(&config, &previous.custom, &rules)
            .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?
    };
    let next = crate::app_routing::Routing {
        custom: rules,
        ..previous.clone()
    };
    save_routing(&state, previous, &next, changed).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_app_routing(
    State(state): State<AppState>,
) -> Result<Json<crate::app_routing::Routing>, ApiError> {
    // The preferences file is published with an atomic rename.
    let mut routing =
        crate::app_routing::Routing::load(&state.config_path).map_err(internal_error)?;
    routing.custom.clear();
    Ok(Json(routing))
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
    let _guard = state.config_change.write().await;
    state.privacy.check_idle()?;
    let previous = crate::app_routing::Routing::load(&state.config_path).map_err(internal_error)?;
    next.custom = previous.custom.clone();
    if previous == next {
        next.custom.clear();
        return Ok(Json(next));
    }
    if next.mode == crate::app_routing::Mode::Games {
        if state.accelerator.snapshot().mode != accelerator::Mode::Off {
            return Err((StatusCode::CONFLICT, "请先在概览关闭加速器优先".into()));
        }
        next.check_exit(&*state.config.read().await)
            .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
        if let Some(crate::app_routing::GameExit::Adapter(name)) = &next.exit {
            if !accelerator::adapters(State(state.clone()))
                .await?
                .0
                .contains(name)
            {
                return Err((StatusCode::BAD_REQUEST, "请选择有效的加速器网卡".into()));
            }
        }
    }
    save_routing(&state, previous, &next, false).await?;
    next.custom.clear();
    Ok(Json(next))
}

async fn save_routing(
    state: &AppState,
    previous: crate::app_routing::Routing,
    next: &crate::app_routing::Routing,
    custom: bool,
) -> Result<(), ApiError> {
    let apps = !next.same_policy(&previous) && (next.has_policy() || previous.has_policy());
    let chain = if (apps || custom) && state.meow.lock().await.status() == Status::Running {
        Some(crate::proxy_chain::Chain::load(&state.config_path).map_err(internal_error)?)
    } else {
        None
    };
    let reload = if let Some(chain) = &chain {
        let config = state.config.read().await;
        (apps
            && (chain.enabled
                || previous.needs_rules(&config.mode)
                || next.needs_rules(&config.mode)))
            || (custom && !chain.enabled && config.mode.eq_ignore_ascii_case("rule"))
    } else {
        false
    };
    if reload {
        let config = state.config.read().await.clone();
        let chain = chain.expect("reload has a chain snapshot");
        if let Some(prepared) =
            live_reload::Prepared::with_routing(state, config, &chain, next.clone()).await?
        {
            prepared
                .apply(state, &chain, || {
                    next.save(&state.config_path).map_err(|e| e.to_string())
                })
                .await?;
            return Ok(());
        }
    }
    let tun = reload && tun_enabled(state).await?;
    next.save(&state.config_path).map_err(internal_error)?;
    if reload {
        if let Err((code, reason)) = launch_core_locked(state, true).await {
            previous.save(&state.config_path).map_err(internal_error)?;
            let _ = launch_core_locked(state, true)
                .await
                .map_err(|(_, e)| internal_error(format!("分流设置已撤销，恢复内核失败：{e}")))?;
            if tun && !tun_enabled(state).await? {
                set_tun(state, true).await?;
            }
            return Err((code, format!("应用分流未生效，已恢复上次设置。{reason}")));
        }
    }
    Ok(())
}
