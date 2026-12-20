//! Reload a routing document through the existing local Meow controller.
//! Caller holds config_change. The saved files remain the rollback source
//! until the controller confirms both the relay order and the adapter state.
use super::*;
use crate::{app_routing::Routing, config::Config, proxy_chain::Chain};
use base64::{engine::general_purpose::STANDARD, Engine};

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

fn local_controller(config: &Config) -> bool {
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
    live: &serde_json::Value,
) -> anyhow::Result<String> {
    let tun = config.tun.get_or_insert_with(Default::default);
    tun.enable = live["enable"]
        .as_bool()
        .ok_or_else(|| anyhow::anyhow!("无法读取 TUN 状态"))?;
    // A fallback address chosen at enable time belongs to our own adapter.
    // Re-probing the Windows address table would treat it as a conflict.
    if tun.enable && tun.inet4_address.is_none() && live["inet4-address"].is_string() {
        tun.inet4_address = Some(live["inet4-address"].clone());
    }
    match crate::app_routing::overlay_yaml(&config, chain, routing)? {
        Some(yaml) => Ok(yaml),
        None => Ok(serde_yaml::to_string(&config)?),
    }
}

pub(super) struct Prepared {
    payload: String,
    tun: bool,
}

impl Prepared {
    pub(super) async fn new(
        state: &AppState,
        config: &Config,
        chain: &Chain,
    ) -> Result<Option<Self>, ApiError> {
        if !local_controller(config) {
            return Ok(None);
        }
        let live = core_json(State(state.clone()), "/configs").await?;
        let tun = live["tun"]["enable"]
            .as_bool()
            .ok_or_else(|| internal_error("无法读取 TUN 状态"))?;
        let routing = Routing::load(&state.config_path).map_err(internal_error)?;
        let base = config.clone();
        let selection = chain.clone();
        let payload = tokio::task::spawn_blocking(move || {
            runtime_yaml(base, &selection, &routing, &live["tun"]).map(|yaml| STANDARD.encode(yaml))
        })
        .await
        .map_err(internal_error)?
        .map_err(internal_error)?;
        // Leave room for the JSON envelope under the controller's body limit.
        Ok((payload.len() + 64 < 2 * 1024 * 1024).then_some(Self { payload, tun }))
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
            .json(&serde_json::json!({"payload": self.payload}));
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
                        .and_then(|v| {
                            v["message"].as_str().map(|s| {
                                s.starts_with("dns.listen ") && s.contains(" bind failed:")
                            })
                        })
                        .unwrap_or(false);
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
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
            let _done = state.config_change.lock().await;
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
        let yaml = runtime_yaml(config.clone(), &chain, &Routing::default(), &tun).unwrap();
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
