//! Reload a routing document through the existing local Meow controller.
//! Caller holds config_change. The saved files remain the rollback source
//! until the controller confirms both the relay order and the adapter state.
use super::*;
use crate::compat::Bridge;
use crate::{app_routing::Routing, config::Config, proxy_chain::Chain};
use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};

// Keep a fingerprint, not another copy of the subscription. A mode-only
// update may reuse bytes only if they are the exact normalized document
// previously published by the manager. Any external edit falls back to serde.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct SavedYaml {
    size: usize,
    digest: [u8; 32],
}

impl SavedYaml {
    pub(super) fn new(yaml: &str) -> Option<Self> {
        (yaml.len() >= 64 * 1024).then(|| Self {
            size: yaml.len(),
            digest: Sha256::digest(yaml.as_bytes()).into(),
        })
    }

    pub(super) fn with_mode(self, path: &std::path::Path, mode: &str) -> Option<String> {
        use std::io::Read;
        if !matches!(mode, "rule" | "direct" | "global") {
            return None;
        }
        let file = std::fs::File::open(path).ok()?;
        let meta = file.metadata().ok()?;
        if !meta.is_file() || meta.len() != self.size as u64 {
            return None;
        }
        let mut yaml = String::with_capacity(self.size + 8);
        file.take(self.size as u64 + 1)
            .read_to_string(&mut yaml)
            .ok()?;
        if Self::new(&yaml) != Some(self) {
            return None;
        }
        const KEY: &str = "\nmode: ";
        let start = yaml.find(KEY)? + KEY.len();
        let end = start + yaml[start..].find('\n')?;
        if !matches!(&yaml[start..end], "rule" | "direct" | "global") {
            return None;
        }
        yaml.replace_range(start..end, mode);
        Some(yaml)
    }
}

pub(super) fn compatible(old: &Config, next: &Config) -> bool {
    old.port == next.port
        && old.socks_port == next.socks_port
        && old.mixed_port.unwrap_or_default() == next.mixed_port.unwrap_or_default()
        && old.tunnel_port == next.tunnel_port
        && old.allow_lan == next.allow_lan
        && (!old.allow_lan || old.bind_address == next.bind_address)
        && old.authentication == next.authentication
        && old.external_controller == next.external_controller
        && old.secret.as_deref().unwrap_or_default() == next.secret.as_deref().unwrap_or_default()
        && old.vision_preconnect == next.vision_preconnect
        && old.tun == next.tun
        && old.log_level == next.log_level
}

pub(super) fn local_controller(config: &Config) -> bool {
    let host = config
        .external_controller
        .as_deref()
        .unwrap_or("")
        .trim()
        .trim_end_matches('/');
    let host = host
        .strip_prefix("http://")
        .or_else(|| host.strip_prefix("https://"))
        .unwrap_or(host);
    host.parse::<std::net::SocketAddr>()
        .is_ok_and(|addr| addr.ip().is_loopback() || addr.ip().is_unspecified())
        || host
            .strip_prefix("localhost:")
            .is_some_and(|p| p.parse::<u16>().is_ok())
}

fn runtime_yaml(
    mut config: Config,
    chain: &Chain,
    routing: &Routing,
    live: LiveTun,
    previous: Option<&Bridge>,
) -> anyhow::Result<(String, Option<Bridge>)> {
    let tun = config.tun.get_or_insert_with(Default::default);
    tun.enable = live.enable;
    // A fallback address chosen at enable time belongs to our own adapter.
    // Re-probing the Windows address table would treat it as a conflict.
    if tun.enable && tun.inet4_address.is_none() {
        tun.inet4_address = live.address.filter(|v| v.is_string() || v.is_array());
    }
    let processes = crate::app_routing::apply_runtime(&mut config, chain, routing)?;
    let bridge = Bridge::prepare(&mut config, previous)?;
    Ok((crate::app_routing::document(&config, processes)?, bridge))
}

// PATCH changes only the mode on Meow's live tunnel. Existing connections,
// TUN sessions and selector choices do not have to be rebuilt.
async fn set_mode(state: &AppState, mode: &str) -> Result<(), ApiError> {
    let response = controller_request(state, reqwest::Method::PATCH, "/configs")
        .await?
        .json(&serde_json::json!({"mode":mode}))
        .send()
        .await
        .map_err(internal_error)?;
    if !response.status().is_success() {
        return Err((response.status(), "内核未能切换代理模式".into()));
    }
    let live = core_json(State(state.clone()), "/configs").await?;
    if !live["mode"]
        .as_str()
        .is_some_and(|actual| actual.eq_ignore_ascii_case(mode))
    {
        return Err((StatusCode::BAD_GATEWAY, "内核未能切换代理模式".into()));
    }
    Ok(())
}

pub(super) async fn apply_mode(state: &AppState, mode: &str, yaml: &str) -> Result<(), ApiError> {
    let previous = state.config.read().await.mode.clone();
    let change = set_mode(state, mode).await.and_then(|()| {
        ProfileStore::write_atomic(&state.config_path, yaml.as_bytes()).map_err(internal_error)
    });
    if let Err(error) = change {
        // A timeout can happen after the controller has already committed.
        if set_mode(state, &previous).await.is_err() {
            return Err(internal_error("无法恢复上次配置，请检查端口并重启内核"));
        }
        return Err(error);
    }
    Ok(())
}

// Meow accepts up to 16 MiB of YAML. Its HTTP extractor has a separate
// 2 MiB limit on the base64 JSON envelope, including encoding overhead.
pub(super) const MAX_DOCUMENT: usize = 16 * 1024 * 1024;
const INLINE_LIMIT: usize = 2 * 1024 * 1024;

pub(super) fn dns_conflict(error: &serde_json::Value) -> bool {
    error["code"] == "dns_bind_conflict"
        || error["message"]
            .as_str()
            .is_some_and(|s| s.starts_with("dns.listen ") && s.contains(" bind failed:"))
}

#[derive(serde::Serialize)]
#[serde(untagged)]
pub(super) enum Document {
    Inline {
        payload: String,
    },
    File {
        path: String,
        #[serde(skip)]
        _hold: crate::app_routing::RuntimeFile,
    },
}

pub(super) enum Destination {
    Local(PathBuf),
    Service,
    InlineOnly,
}

impl Destination {
    // A managed worker owns a different directory. Do not send it a path.
    fn current(core: &MeowCore, config: &Config, path: &std::path::Path) -> Self {
        if let Some(lease) = core.lease() {
            return if lease.large_reload() {
                Self::Service
            } else {
                Self::InlineOnly
            };
        }
        if core.child().is_some() && config.core_path.is_none() && Self::local_home() {
            Self::Local(path.to_owned())
        } else {
            Self::InlineOnly
        }
    }

    // The bundled kernel uses ./meow in its working directory unless one of
    // these overrides is present. Never stage a profile in an external home.
    pub(super) fn local_home() -> bool {
        std::env::var_os("XDG_CONFIG_HOME").is_none() && std::env::var_os("HOME").is_none()
    }

    fn inline(len: usize) -> bool {
        base64::encoded_len(len, true).is_some_and(|n| n < INLINE_LIMIT - 64)
    }

    pub(super) fn prepare(&self, yaml: &str) -> Option<Document> {
        if yaml.len() > MAX_DOCUMENT {
            return None;
        }
        if Self::inline(yaml.len()) || matches!(self, Self::Service) {
            return Some(Document::Inline {
                payload: STANDARD.encode(yaml),
            });
        }
        let Self::Local(config_path) = self else {
            return None;
        };
        let hold = crate::app_routing::RuntimeFile::for_reload(config_path, yaml).ok()?;
        Some(Document::File {
            path: hold.path.file_name()?.to_str()?.to_owned(),
            _hold: hold,
        })
    }
}

pub(super) struct Prepared {
    document: Document,
    tun: bool,
    bridge: Option<Bridge>,
}

impl Prepared {
    // A compatible profile already has normalized, serialized YAML ready for
    // disk. Reuse it only if no runtime-only override would change that file.
    pub(super) async fn from_saved(
        state: &AppState,
        config: &Config,
        yaml: &str,
        chain: &Chain,
        routing: Routing,
    ) -> Result<Option<Self>, ApiError> {
        if !local_controller(config) {
            return Ok(None);
        }
        let live = live_tun(state).await?;
        if !live.enable
            && config.tun.as_ref().is_some_and(|tun| !tun.enable)
            && !chain.enabled
            && !routing.needs_rules(&config.mode)
            && !crate::compat::needed(config)
        {
            if Destination::inline(yaml.len()) {
                return Ok(Self::from_yaml(&Destination::InlineOnly, yaml, false, None));
            }
            let destination =
                Destination::current(&*state.meow.lock().await, config, &state.config_path);
            let yaml = yaml.to_owned();
            return tokio::task::spawn_blocking(move || {
                Self::from_yaml(&destination, &yaml, false, None)
            })
            .await
            .map_err(internal_error);
        }
        Self::encode(state, config.clone(), chain, routing, live).await
    }

    pub(super) async fn new(
        state: &AppState,
        config: Config,
        chain: &Chain,
    ) -> Result<Option<Self>, ApiError> {
        let routing = Routing::load(&state.config_path).map_err(internal_error)?;
        Self::with_routing(state, config, chain, routing).await
    }

    pub(super) async fn with_routing(
        state: &AppState,
        config: Config,
        chain: &Chain,
        routing: Routing,
    ) -> Result<Option<Self>, ApiError> {
        if !local_controller(&config) {
            return Ok(None);
        }
        let live = live_tun(state).await?;
        Self::encode(state, config, chain, routing, live).await
    }

    async fn encode(
        state: &AppState,
        config: Config,
        chain: &Chain,
        routing: Routing,
        live: LiveTun,
    ) -> Result<Option<Self>, ApiError> {
        let tun = live.enable;
        let selection = chain.clone();
        let (previous, destination) = {
            let core = state.meow.lock().await;
            (
                core.bridge(),
                Destination::current(&core, &config, &state.config_path),
            )
        };
        tokio::task::spawn_blocking(move || {
            runtime_yaml(config, &selection, &routing, live, previous.as_ref())
                .map(|(yaml, bridge)| Self::from_yaml(&destination, &yaml, tun, bridge))
        })
        .await
        .map_err(internal_error)?
        .map_err(internal_error)
    }

    fn from_yaml(
        destination: &Destination,
        yaml: &str,
        tun: bool,
        bridge: Option<Bridge>,
    ) -> Option<Self> {
        Some(Self {
            document: destination.prepare(yaml)?,
            tun,
            bridge,
        })
    }

    pub(super) async fn apply(
        self,
        state: &AppState,
        chain: &Chain,
        commit: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), ApiError> {
        let request = controller_request(state, reqwest::Method::PUT, "/configs")
            .await?
            .timeout(Duration::from_secs(45))
            .json(&self.document);
        state.meow.lock().await.cancel_probes();
        let mut rejected = false;
        let result = async {
            let response = request.send().await.map_err(internal_error)?;
            let status = response.status();
            if !status.is_success() {
                // PUT without force rejects invalid input before publishing it.
                rejected = status.is_client_error();
                if status == StatusCode::SERVICE_UNAVAILABLE {
                    // Meow binds standalone DNS before publishing routes or
                    // touching Wintun. A bind conflict leaves the old core intact.
                    let dns_busy = response
                        .json::<serde_json::Value>()
                        .await
                        .ok()
                        .is_some_and(|v| dns_conflict(&v));
                    if dns_busy {
                        rejected = true;
                        return Err((status, "DNS 监听端口被占用，已保留原配置".into()));
                    }
                }
                return Err((status, String::new()));
            }
            check_relay(state, chain).await?;
            if tun_enabled(state).await? != self.tun {
                return Err(internal_error("TUN 状态与设置不一致"));
            }
            if let Some(warning) = self.bridge.as_ref().and_then(Bridge::warning) {
                return Err(internal_error(warning));
            }
            commit().map_err(internal_error)
        }
        .await;
        if let Err((code, reason)) = result {
            if rejected && !reason.is_empty() {
                return Err((code, reason));
            }
            // A lost reply, failed verification or disk error leaves the new
            // generation uncertain. Rebuild from the last committed files.
            if !rejected {
                let restored = async {
                    suspend_tun(state).await?;
                    start_and_verify(state, true).await?;
                    if self.tun {
                        set_tun(state, true).await?;
                    }
                    Ok::<(), ApiError>(())
                }
                .await;
                if restored.is_err() {
                    return Err(internal_error("无法恢复上次配置，请检查端口并重启内核"));
                }
            }
            return Err((
                code,
                "新配置未生效，已恢复上次配置，请检查端口和节点设置".into(),
            ));
        }
        // Only publish the replacement after all checks and persistence.
        // Release the old process outside of the controller lock.
        let old = state.meow.lock().await.install_bridge(self.bridge);
        drop(old);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mode_only_reuses_exact_normalized_documents_and_preserves_nested_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yaml");
        let mut c = Config {
            rules: Some(vec!["DOMAIN,example.invalid,DIRECT".into(); 4000]),
            authentication: Some(vec!["user:pass\nmode: direct\n".into()]),
            ..Default::default()
        };
        assert!(SavedYaml::new("mode: rule\n").is_none());
        for mode in ["global", "direct", "rule"] {
            let yaml = serde_yaml::to_string(&c).unwrap();
            let stamp = SavedYaml::new(&yaml).unwrap();
            std::fs::write(&path, &yaml).unwrap();
            c.mode = mode.into();
            assert_eq!(
                stamp.with_mode(&path, mode).unwrap(),
                serde_yaml::to_string(&c).unwrap()
            );
            assert!(stamp.with_mode(&path, "rule\nport: 1").is_none());
            std::fs::write(&path, yaml.replacen("example", "changed", 1)).unwrap();
            assert!(stamp.with_mode(&path, mode).is_none());
            std::fs::write(&path, "mode: rule\n").unwrap();
            assert!(stamp.with_mode(&path, mode).is_none());
        }
    }

    #[test]
    fn oversized_reload_is_scoped_to_the_owned_kernel_and_removed_on_drop() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yaml");
        std::fs::write(&path, "original").unwrap();
        let local = Destination::Local(path.clone());
        let small = local.prepare("mode: rule").unwrap();
        assert_eq!(
            serde_json::to_value(small).unwrap(),
            serde_json::json!({"payload": STANDARD.encode("mode: rule")})
        );
        assert!(!dir.path().join("meow").exists());
        let large = "a".repeat(2 * 1024 * 1024);
        assert!(Destination::InlineOnly.prepare(&large).is_none());
        let service = Destination::Service.prepare(&large).unwrap();
        assert!(matches!(service, Document::Inline { .. }));
        let staged = local.prepare(&large).unwrap();
        let wire = serde_json::to_value(&staged).unwrap();
        assert!(wire.get("payload").is_none());
        let name = wire["path"].as_str().unwrap();
        assert!(name.starts_with(".meow-reload-") && !name.contains(['/', '\\']));
        let file = dir.path().join("meow").join(name);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), large);
        let another = local.prepare(&large).unwrap();
        assert_ne!(serde_json::to_value(&another).unwrap(), wire);
        drop(staged);
        assert!(!file.exists());
        drop(another);
        assert_eq!(
            std::fs::read_dir(dir.path().join("meow")).unwrap().count(),
            0
        );
        assert_eq!(std::fs::read_to_string(path).unwrap(), "original");
        assert!(local.prepare(&"a".repeat(MAX_DOCUMENT + 1)).is_none());
    }

    #[test]
    fn unavailable_staging_directory_uses_the_existing_fallback() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("meow"), "unrelated").unwrap();
        let local = Destination::Local(dir.path().join("config.yaml"));
        assert!(local.prepare(&"a".repeat(2 * 1024 * 1024)).is_none());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("meow")).unwrap(),
            "unrelated"
        );
    }

    #[tokio::test]
    async fn tun_status_retries_when_old_controller_replies_after_switch() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            external_controller: Some(socket.local_addr().unwrap().to_string()),
            ..Default::default()
        };
        let state =
            ApiServer::new("127.0.0.1", 0, config, dir.path().join("config.yaml"), "").app_state();
        *state.meow.lock().await = MeowCore::with_test_controller();
        let progress = state.tun.clone();
        let requests = Arc::new(AtomicUsize::new(0));
        let count = requests.clone();
        let router = Router::new().route(
            "/configs",
            get(move || {
                let stale = count.fetch_add(1, Ordering::Relaxed) == 0;
                if stale {
                    progress.begin(true);
                    progress.finish(None);
                }
                async move { Json(serde_json::json!({"tun":{"enable":!stale}})) }
            }),
        );
        let server = tokio::spawn(async move { axum::serve(socket, router).await.unwrap() });
        let status = tokio::time::timeout(Duration::from_secs(2), tun_status(State(state)))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(status["enable"], true);
        assert!(status["pending"].is_null());
        assert_eq!(requests.load(Ordering::Relaxed), 2);
        server.abort();
    }

    #[tokio::test]
    async fn failed_mode_changes_restore_live_memory_and_disk() {
        use serde_json::{json, Value};
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let live = Arc::new(std::sync::Mutex::new(String::from("rule")));
        let calls = Arc::new(AtomicUsize::new(0));
        let get_live = live.clone();
        let set_live = live.clone();
        let count = calls.clone();
        let router = Router::new().route(
            "/configs",
            get(move || async move { Json(json!({"mode":get_live.lock().unwrap().clone()})) })
                .patch(move |Json(body): Json<Value>| async move {
                    let i = count.fetch_add(1, SeqCst);
                    // First fail after applying the patch, then acknowledge a no-op.
                    if i != 2 {
                        *set_live.lock().unwrap() = body["mode"].as_str().unwrap().to_owned();
                    }
                    if i == 0 {
                        StatusCode::SERVICE_UNAVAILABLE
                    } else {
                        StatusCode::NO_CONTENT
                    }
                }),
        );
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yaml");
        let mut config = Config {
            external_controller: Some(addr.to_string()),
            ..Default::default()
        };
        normalize_core_config(&mut config);
        let yaml = serde_yaml::to_string(&config).unwrap();
        std::fs::write(&path, &yaml).unwrap();
        let state = ApiServer::new("127.0.0.1", 0, config.clone(), path.clone(), &yaml).app_state();
        *state.meow.lock().await = MeowCore::with_test_controller();
        config.mode = "direct".into();
        for (index, expected) in [
            StatusCode::SERVICE_UNAVAILABLE,
            StatusCode::BAD_GATEWAY,
            StatusCode::INTERNAL_SERVER_ERROR,
        ]
        .into_iter()
        .enumerate()
        {
            // A directory in place of the destination forces the atomic rename to fail.
            if index == 2 {
                std::fs::rename(&path, dir.path().join("saved")).unwrap();
                std::fs::create_dir(&path).unwrap();
            }
            let err = apply_config(&state, config.clone(), ConfigSource::Mode)
                .await
                .unwrap_err();
            assert_eq!(err.0, expected);
            assert_eq!(*live.lock().unwrap(), "rule");
            assert_eq!(state.config.read().await.mode, "rule");
            if index == 2 {
                std::fs::remove_dir(&path).unwrap();
                std::fs::rename(dir.path().join("saved"), &path).unwrap();
            }
            assert_eq!(std::fs::read_to_string(&path).unwrap(), yaml);
        }
        assert_eq!(calls.load(SeqCst), 6);
        // An empty blacklist must still use PATCH with this PATCH-only controller.
        Routing {
            mode: crate::app_routing::Mode::Blacklist,
            ..Default::default()
        }
        .save(&path)
        .unwrap();
        assert!(!apply_config(&state, config, ConfigSource::Mode)
            .await
            .unwrap());
        assert_eq!(*live.lock().unwrap(), "direct");
        assert_eq!(state.config.read().await.mode, "direct");
        assert!(std::fs::read_to_string(path)
            .unwrap()
            .contains("mode: direct"));
        server.abort();
    }

    #[tokio::test]
    async fn active_tun_survives_profile_and_chain_without_driver_calls() {
        use serde_json::{json, Value};
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let live = Arc::new(AtomicBool::new(true));
        let writes = Arc::new(AtomicUsize::new(0));
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let get_live = live.clone();
        let count = writes.clone();
        let started = entered.clone();
        let unblock = release.clone();
        let router = Router::new().route("/configs", get(move || async move {
            Json(json!({"tun":{"enable":get_live.load(SeqCst),"inet4-address":"198.18.0.5/30"}}))
        }).put(move |Json(body): Json<Value>| async move {
            let yaml = STANDARD.decode(body["payload"].as_str().unwrap()).unwrap();
            let doc: serde_yaml::Value = serde_yaml::from_slice(&yaml).unwrap();
            assert_eq!(doc["tun"]["enable"], true);
            assert_eq!(doc["tun"]["inet4-address"], "198.18.0.5/30");
            let index = count.fetch_add(1, SeqCst);
            assert_eq!(doc["strict"].as_bool().unwrap_or(false), index == 1);
            StatusCode::NO_CONTENT
        }).patch(move |Json(body): Json<Value>| async move {
            assert_eq!(body["tun"]["enable"], false);
            started.notify_one();
            unblock.notified().await;
            live.store(false, SeqCst);
            StatusCode::NO_CONTENT
        })).route("/proxies", get(|| async {
            Json(json!({"proxies":{"MEOW-CHAIN":{"type":"Relay","all":["B","A"]}}}))
        }));
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let dir =
            std::env::temp_dir().join(format!("meow-live-{}-{}", std::process::id(), addr.port()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("config.yaml");
        let mut config: Config = serde_yaml::from_str("mixed-port: 7890\nproxies:\n - {name: A, type: http, server: a.test, port: 80}\n - {name: B, type: http, server: b.test, port: 80}").unwrap();
        config.external_controller = Some(addr.to_string());
        normalize_core_config(&mut config);
        let yaml = serde_yaml::to_string(&config).unwrap();
        std::fs::write(&path, &yaml).unwrap();
        let state = ApiServer::new("127.0.0.1", 0, config.clone(), path.clone(), &yaml).app_state();
        *state.meow.lock().await = MeowCore::with_test_controller();
        config.rules = Some(vec!["MATCH,REJECT".into()]);
        let roundtrip = async {
            apply_config(&state, config, ConfigSource::Profile)
                .await
                .unwrap();
            let chain = Chain {
                enabled: true,
                hops: vec!["B".into(), "A".into()],
            };
            let _ = update_proxy_chain(State(state.clone()), Json(chain))
                .await
                .unwrap();
            assert_eq!(writes.load(SeqCst), 2);
            assert!(tun_enabled(&state).await.unwrap());
            let persisted: Config = serde_yaml::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert!(!persisted.tun.unwrap().enable);
            let response = toggle_tun(
                State(state.clone()),
                Json(TunToggle {
                    enable: false,
                    background: true,
                }),
            )
            .await
            .unwrap();
            assert_eq!(response["pending"], false);
            assert_eq!(response["enable"], true);
            entered.notified().await;
            // Pending driver work cannot block page reads or accept duplicate mutations.
            {
                let _busy_core = state.meow.lock().await;
                let pending = tokio::time::timeout(
                    Duration::from_millis(500),
                    tun_status(State(state.clone())),
                )
                .await
                .expect("pending status should not wait for the process lock")
                .unwrap();
                assert_eq!(pending["enable"], true);
                assert_eq!(pending["pending"], false);
            }
            let _ = get_proxy_chain(State(state.clone())).await.unwrap();
            assert_eq!(
                toggle_tun(
                    State(state.clone()),
                    Json(TunToggle {
                        enable: false,
                        background: true
                    })
                )
                .await
                .unwrap_err()
                .0,
                StatusCode::CONFLICT
            );
            release.notify_one();
            let _done = state.config_change.write().await;
            assert!(!tun_enabled(&state).await.unwrap());
            assert!(state.tun.snapshot().pending.is_none());
        };
        tokio::time::timeout(Duration::from_secs(5), roundtrip)
            .await
            .unwrap();
        server.abort();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reload_keeps_live_adapter_and_never_persists_it() {
        let mut config: Config = serde_yaml::from_str("mixed-port: 7890\nproxies:\n - {name: A, type: http, server: a.test, port: 80}\n - {name: B, type: http, server: b.test, port: 80}").unwrap();
        normalize_core_config(&mut config);
        let chain = Chain {
            enabled: true,
            hops: vec!["B".into(), "A".into()],
        };
        let tun = serde_json::json!({"enable":true, "inet4-address":"198.18.0.5/30"});
        let (yaml, bridge) = runtime_yaml(
            config.clone(),
            &chain,
            &Routing::default(),
            serde_json::from_value(tun).unwrap(),
            None,
        )
        .unwrap();
        assert!(bridge.is_none());
        let raw: serde_yaml::Value = serde_yaml::from_str(&yaml).unwrap();
        assert_eq!(raw["tun"]["enable"], true);
        assert_eq!(raw["tun"]["inet4-address"], "198.18.0.5/30");
        assert_eq!(raw["strict"], true);
        assert_eq!(raw["proxy-groups"][0]["proxies"][0], "B");
        assert!(!config.tun.as_ref().unwrap().enable);
        assert!(config.tun.as_ref().unwrap().inet4_address.is_none());
        let mut other = config.clone();
        assert!(compatible(&config, &other));
        other.mixed_port = Some(9999);
        assert!(!compatible(&config, &other));
        other = config.clone();
        other.secret = Some("changed".into());
        assert!(!compatible(&config, &other));
        other.external_controller = Some("192.0.2.1:9091".into());
        assert!(!local_controller(&other));
    }
}
