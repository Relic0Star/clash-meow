//! Only the gateway is exposed to the desktop. Never pass the privileged
//! controller's credentials, config file path or a generic command to a peer.
use super::*;
use crate::config::Config;
use axum::{
    body::Bytes,
    http::{HeaderMap, Method, Uri},
    response::Response,
};
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use tokio::net::windows::named_pipe::NamedPipeServer;

fn token() -> Result<String> {
    let mut key = [0; 32];
    getrandom::fill(&mut key).map_err(|_| anyhow::anyhow!("random unavailable"))?;
    Ok(URL_SAFE_NO_PAD.encode(key))
}
pub(super) fn validate(c: &Config) -> Result<()> {
    ensure!(
        !c.allow_lan
            && c.core_path.is_none()
            && c.proxy_providers.is_none()
            && c.rule_providers.is_none()
            && c.sub_rules.is_none()
            && c.redir_port == 0
            && c.tunnel_port == 0
    );
    ensure!(c.tun.as_ref().is_some_and(|t| t.device.starts_with("Meow")
        && t.device.len() <= 32
        && t.device
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')));
    ensure!(matches!(c.mode.as_str(), "rule" | "global" | "direct"));
    for p in c.proxies.iter().flatten() {
        ensure!(matches!(
            p.proxy_type.as_str(),
            "ss" | "ssr"
                | "vless"
                | "vmess"
                | "trojan"
                | "http"
                | "socks5"
                | "hysteria"
                | "hysteria2"
                | "tuic"
                | "anytls"
                | "snell"
                | "direct"
                | "reject"
                | "wireguard"
        ));
        for (key, v) in &p.details {
            ensure!(matches!(
                key.as_str(),
                "server"
                    | "port"
                    | "password"
                    | "uuid"
                    | "cipher"
                    | "udp"
                    | "tls"
                    | "skip-cert-verify"
                    | "sni"
                    | "servername"
                    | "network"
                    | "alpn"
                    | "alterId"
                    | "alter-id"
                    | "flow"
                    | "client-fingerprint"
                    | "congestion-controller"
                    | "udp-relay-mode"
                    | "up"
                    | "down"
                    | "tfo"
                    | "ip-version"
                    | "token"
                    | "username"
                    | "auth-str"
                    | "auth"
                    | "protocol"
                    | "protocol-param"
                    | "obfs"
                    | "obfs-param"
                    | "obfs-password"
                    | "version"
                    | "packet-encoding"
                    | "udp-over-tcp"
                    | "xudp"
                    | "fast-open"
                    | "reduce-rtt"
                    | "disable-sni"
                    | "heartbeat-interval"
                    | "ports"
                    | "hop-interval"
                    | "encryption"
                    | "dialer-proxy"
                    | "udp-over-stream"
                    | "private-key"
                    | "public-key"
                    | "pre-shared-key"
                    | "ip"
                    | "ipv6"
                    | "reserved"
                    | "mtu"
                    | "allowed-ips"
                    | "remote-dns-resolve"
                    | "dns"
                    | "ws-opts"
                    | "grpc-opts"
                    | "http-opts"
                    | "h2-opts"
                    | "reality-opts"
                    | "plugin"
                    | "plugin-opts"
                    | "obfs-opts"
                    | "smux"
                    | "fingerprint"
                    | "headers"
            ));
            if key == "plugin" {
                ensure!(matches!(v.as_str(), Some("obfs" | "v2ray-plugin")))
            }
            if matches!(key.as_str(), "plugin-opts" | "obfs-opts") {
                ensure!(v.as_object().is_some_and(|map| map.keys().all(|k| matches!(
                    k.as_str(),
                    "mode" | "host" | "path" | "tls" | "mux" | "skip-cert-verify" | "headers"
                ))));
            }
        }
    }
    for g in c.proxy_groups.iter().flatten() {
        ensure!(g.options.keys().all(|k| matches!(
            k.as_str(),
            "lazy"
                | "timeout"
                | "tolerance"
                | "strategy"
                | "disable-udp"
                | "filter"
                | "expected-status"
                | "max-failed-times"
                | "hidden"
                | "icon"
                | "include-all"
                | "include-all-proxies"
                | "exclude-type"
                | "persistent"
                | "interface-name"
        )));
    }
    if let Some(d) = &c.dns {
        ensure!(d.options.keys().all(|k| matches!(
            k.as_str(),
            "ipv6"
                | "ipv6-timeout"
                | "default-nameserver"
                | "proxy-server-nameserver"
                | "direct-nameserver"
                | "nameserver-policy"
                | "proxy-server-nameserver-policy"
                | "use-hosts"
                | "use-system-hosts"
                | "respect-rules"
                | "fake-ip-range6"
                | "fake-ip-filter-mode"
                | "cache-algorithm"
                | "cache-size"
                | "prefer-h3"
                | "direct-nameserver-follow-policy"
        )));
    }
    Ok(())
}
fn normalize(c: &mut Config, addr: &str, key: &str) -> Result<()> {
    validate(c)?;
    c.secret = Some(key.into());
    c.external_controller = Some(addr.into());
    c.bind_address = "127.0.0.1".into();
    if let Some(d) = &mut c.dns {
        if let Some(s) = d.listen.as_mut().filter(|v| !v.is_empty()) {
            let port = s.parse::<std::net::SocketAddr>()?.port();
            *s = format!("127.0.0.1:{port}");
        }
    }
    c.tun.as_mut().unwrap().enable = true;
    Ok(())
}
fn document(c: &Config, processes: bool) -> Result<String> {
    let mut yaml = serde_yaml::to_string(c)?;
    if processes {
        yaml.insert_str(0, "find-process-mode: always\n")
    }
    Ok(yaml)
}
struct Target {
    client: reqwest::Client,
    addr: String,
    secret: String,
    auth: String,
    protected: bool,
    initial: Config,
}
impl Target {
    fn reload(&self, body: &[u8]) -> Result<Value> {
        ensure!(!self.protected);
        let b: Value = serde_json::from_slice(body)?;
        let bytes = STANDARD.decode(
            b["payload"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("payload"))?,
        )?;
        let mut c: Config = serde_yaml::from_slice(&bytes)?;
        normalize(&mut c, &self.addr, &self.secret)?;
        c.tun = self.initial.tun.clone();
        ensure!(live_reload::compatible(&self.initial, &c));
        Ok(
            json!({"payload":STANDARD.encode(document(&c,bytes.starts_with(b"find-process-mode: always\n"))?)}),
        )
    }
}
async fn route(
    State(t): State<Arc<Target>>,
    m: Method,
    uri: Uri,
    h: HeaderMap,
    body: Bytes,
) -> Result<Response, StatusCode> {
    if h.get("authorization").and_then(|v| v.to_str().ok()) != Some(t.auth.as_str()) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let p = uri.path();
    let member = p
        .strip_prefix("/proxies/")
        .filter(|s| !s.is_empty() && !s.contains('/') && !s.contains('\\'));
    let delay = p
        .strip_suffix("/delay")
        .and_then(|s| s.strip_prefix("/proxies/"))
        .is_some_and(|s| !s.is_empty() && !s.contains('/') && !s.contains('\\'));
    let url = reqwest::Url::parse(&format!(
        "http://{}{}",
        t.addr,
        uri.path_and_query()
            .ok_or(StatusCode::BAD_REQUEST)?
            .as_str()
    ))
    .map_err(|_| StatusCode::BAD_REQUEST)?;
    if url.path() != p {
        return Err(StatusCode::BAD_REQUEST);
    }
    let mut req = t.client.request(m.clone(), url).bearer_auth(&t.secret);
    match (m, p) {
        (
            Method::GET,
            "/version" | "/configs" | "/proxies" | "/rules" | "/traffic" | "/connections",
        ) => {}
        (Method::GET, _) if member.is_some() || delay && !t.protected => {}
        (Method::DELETE, "/connections") | (Method::POST, "/cache/dns/flush") => {}
        (Method::DELETE, _) if member.is_some() && !t.protected => {}
        (Method::PUT, _) if member.is_some() && !t.protected => {
            let b: Value = serde_json::from_slice(&body).map_err(|_| StatusCode::BAD_REQUEST)?;
            let name = b["name"].as_str().ok_or(StatusCode::BAD_REQUEST)?;
            req = req.json(&json!({"name":name}));
        }
        (Method::PATCH, "/configs") if !t.protected => {
            let b: Value = serde_json::from_slice(&body).map_err(|_| StatusCode::BAD_REQUEST)?;
            let mode = b["mode"]
                .as_str()
                .filter(|s| matches!(*s, "rule" | "global" | "direct"))
                .ok_or(StatusCode::BAD_REQUEST)?;
            req = req.json(&json!({"mode":mode}));
        }
        (Method::PUT, "/configs") if !t.protected => {
            req = req.json(&t.reload(&body).map_err(|_| StatusCode::BAD_REQUEST)?);
        }
        _ => return Err(StatusCode::FORBIDDEN),
    }
    for key in ["x-meow-snapshot", "x-meow-revision"] {
        if let Some(v) = h.get(key) {
            req = req.header(key, v)
        }
    }
    let response = req.send().await.map_err(|_| StatusCode::BAD_GATEWAY)?;
    let status = response.status();
    if !status.is_success() {
        return Ok(status.into_response());
    }
    let snapshot = response.headers().get("x-meow-snapshot").cloned();
    let bytes = response
        .bytes()
        .await
        .map_err(|_| StatusCode::BAD_GATEWAY)?;
    if p == "/configs" && !bytes.is_empty() {
        let c: Value = serde_json::from_slice(&bytes).map_err(|_| StatusCode::BAD_GATEWAY)?;
        return Ok(Json(
            json!({"mode":c["mode"],"tun":c["tun"],"ipv6":c["ipv6"],"allow-lan":c["allow-lan"]}),
        )
        .into_response());
    }
    let mut out = (status, bytes).into_response();
    if let Some(v) = snapshot {
        out.headers_mut().insert("x-meow-snapshot", v);
    }
    Ok(out)
}

async fn receive(pipe: &mut NamedPipeServer) -> Result<Start> {
    let len = pipe.read_u32().await? as usize;
    ensure!((1..=PROFILE_BODY_LIMIT).contains(&len));
    let mut data = vec![0; len];
    pipe.read_exact(&mut data).await?;
    Ok(serde_json::from_slice(&data)?)
}
pub(super) async fn serve(
    pipe: &mut NamedPipeServer,
    adapter: &Arc<crate::wintun::Reservation>,
) -> Result<()> {
    let Start {
        mut config,
        processes,
        protection,
    } = tokio::time::timeout(Duration::from_secs(10), receive(pipe)).await??;
    let addr = std::net::TcpListener::bind("127.0.0.1:0")?
        .local_addr()?
        .to_string();
    let secret = token()?;
    normalize(&mut config, &addr, &secret)?;
    let dir = std::env::current_exe()?.parent().unwrap().to_path_buf();
    let exe = dir.join("meow.exe");
    let tun = config.tun.as_mut().unwrap();
    ensure!(protection.is_none() || tun.auto_route);
    let index = adapter
        .ensure(tun.device.clone(), dir.join("wintun.dll"))
        .await
        .ok_or_else(|| anyhow::anyhow!("adapter"))?;
    crate::tun_state::choose_address(tun, config.dns.as_ref(), Some(index));
    let private = tempfile::tempdir_in(&dir)?;
    let path = private.path().join("config.yaml");
    let protected = protection.is_some();
    let (yaml, _filters) = if let Some(policy) = protection {
        let (yaml, guard) = privacy::service_policy(&config, policy, index, &exe, &path)?;
        (yaml, Some(guard))
    } else {
        (document(&config, processes)?, None)
    };
    let mut core = MeowCore::new();
    core.start(&config, &path, Some(&yaml)).await?;
    let job = platform::job(core.child().unwrap())?;
    let pid = core.child().unwrap().id();
    let port = addr.parse::<std::net::SocketAddr>()?.port();
    let ready = async {
        for _ in 0..300 {
            if core.status() != Status::Running {
                return false;
            }
            if platform::owns_listener(pid, port) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        false
    };
    let bound = tokio::select! {_=pipe.read_u8()=>return Ok(()),ok=ready=>ok};
    // If the protected kernel failed, keep the dynamic filters leased until
    // the user explicitly releases them. The gateway returns no healthy status.
    ensure!(bound || protected);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let reply = Gateway {
        port: listener.local_addr()?.port(),
        key: token()?,
    };
    let target = Target {
        client: reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(45))
            .build()?,
        addr,
        secret,
        auth: format!("Bearer {}", reply.key),
        initial: config,
        protected,
    };
    let target = Arc::new(target);
    let app = Router::new().fallback(route).with_state(target.clone());
    let data = serde_json::to_vec(&reply)?;
    pipe.write_u32(data.len() as u32).await?;
    pipe.write_all(&data).await?;
    if bound {
        let died = async {
            while core.status() == Status::Running {
                tokio::time::sleep(Duration::from_millis(600)).await;
            }
        };
        let released = tokio::select! {_=axum::serve(listener,app).into_future()=>false,_=pipe.read_u8()=>true,_=died=>false};
        if !released && protected {
            let _ = pipe.read_u8().await;
        }
        if core.status() == Status::Running && platform::owns_listener(pid, port) {
            let _ = target
                .client
                .patch(format!("http://{}/configs", target.addr))
                .bearer_auth(&target.secret)
                .timeout(Duration::from_secs(3))
                .json(&json!({"tun":{"enable":false}}))
                .send()
                .await;
        }
    } else {
        let _ = pipe.read_u8().await;
    }
    core.stop().await?;
    drop(job);
    drop(_filters);
    pipe.write_u8(1).await?;
    Ok(())
}
use std::future::IntoFuture;

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Config {
        let mut c: Config =
            serde_yaml::from_str(include_str!("../../../defaults/config.yaml")).unwrap();
        crate::normalize_core_config(&mut c);
        c
    }
    #[test]
    fn rebuild_private_controller_and_refuse_external_resources() {
        let mut c = fixture();
        c.secret = Some("client".into());
        normalize(&mut c, "127.0.0.1:12345", "server-only").unwrap();
        let yaml = document(&c, true).unwrap();
        assert!(!yaml.contains("client"));
        assert!(yaml.contains("server-only"));
        assert!(yaml.contains("find-process-mode: always"));
        assert!(c.tun.as_ref().unwrap().enable);
        for extra in [
            json!({"core-path":"other.exe"}),
            json!({"allow-lan":true}),
            json!({"proxy-providers":{"x":{"path":"external"}}}),
            json!({"rule-providers":{"x":{"url":"https://example.invalid"}}}),
            json!({"proxies":[{"name":"x","type":"ss","plugin":"external"}]}),
            json!({"tun":{"device":"unowned"}}),
        ] {
            let mut v = serde_json::to_value(&c).unwrap();
            for (k, value) in extra.as_object().unwrap() {
                v[k] = value.clone();
            }
            assert!(validate(&serde_json::from_value(v).unwrap()).is_err())
        }
    }
    #[tokio::test]
    async fn authenticated_gateway_filters_control_api() {
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = socket.local_addr().unwrap();
        assert!(platform::owns_listener(std::process::id(), addr.port()));
        assert!(!platform::owns_listener(0, addr.port()));
        let mock=Router::new().route("/configs",get(|h:HeaderMap|async move{
       assert_eq!(h["authorization"],"Bearer private");
       Json(json!({"mode":"rule","secret":"private","tun":{"enable":true},"ipv6":true,"allow-lan":false}))
    }));
        let worker = tokio::spawn(async move { axum::serve(socket, mock).await.unwrap() });
        let mut initial = fixture();
        normalize(&mut initial, &addr.to_string(), "private").unwrap();
        let mut t = Target {
            initial,
            addr: addr.to_string(),
            client: reqwest::Client::builder().no_proxy().build().unwrap(),
            secret: "private".into(),
            auth: "Bearer public".into(),
            protected: false,
        };
        let payload = serde_json::to_vec(
            &json!({"payload":STANDARD.encode(document(&fixture(),false).unwrap())}),
        )
        .unwrap();
        assert!(t.reload(&payload).is_ok());
        assert!(t.reload(br#"{"path":"external.yaml"}"#).is_err());
        t.protected = true;
        assert!(t.reload(&payload).is_err());
        let t = Arc::new(t);
        let call = |method, p: &'static str, h| {
            route(
                State(t.clone()),
                method,
                Uri::from_static(p),
                h,
                Bytes::new(),
            )
        };
        assert_eq!(
            call(Method::GET, "/configs", HeaderMap::new())
                .await
                .unwrap_err(),
            StatusCode::UNAUTHORIZED
        );
        let mut headers = HeaderMap::new();
        headers.insert("authorization", "Bearer public".parse().unwrap());
        for (m, p) in [
            (Method::PUT, "/configs"),
            (Method::PATCH, "/configs"),
            (Method::POST, "/restart"),
            (Method::GET, "/providers/proxies"),
            (Method::GET, "/proxies/example/delay"),
        ] {
            assert_eq!(
                call(m, p, headers.clone()).await.unwrap_err(),
                StatusCode::FORBIDDEN
            );
        }
        let r = call(Method::GET, "/configs", headers).await.unwrap();
        let bytes = axum::body::to_bytes(r.into_body(), 4096).await.unwrap();
        let c: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(c["tun"]["enable"], true);
        assert!(c.get("secret").is_none());
        worker.abort();
    }
    #[tokio::test]
    async fn pipe_checks_server_identity_bounds_and_disconnect() {
        let name = format!(r"\\.\pipe\Meow-test-{}", token().unwrap());
        let sid = platform::owner().unwrap();
        assert!(platform::server("S-1-5-12;", &name).is_err());
        let pipe = platform::server(&sid, &name).unwrap();
        assert!(platform::connect(&name, 0).is_err());
        pipe.connect().await.unwrap();
        pipe.disconnect().unwrap();
        drop(pipe);
        let mut pipe = next_pipe(&sid, &name).await.unwrap();
        let pid = std::process::id();
        let mut client = platform::connect(&name, pid).unwrap();
        pipe.connect().await.unwrap();
        client.write_u32(u32::MAX).await.unwrap();
        assert!(receive(&mut pipe).await.is_err());
        let lease = Lease {
            pipe: client,
            gateway: Gateway {
                port: 1,
                key: String::new(),
            },
            pid,
        };
        assert!(lease.alive());
        drop(lease);
        let result = tokio::time::timeout(Duration::from_secs(2), pipe.read_u8())
            .await
            .unwrap();
        assert!(result.is_err());
    }
    #[test]
    #[ignore = "Offline profile check with the bundled kernel. Never starts listeners or TUN."]
    fn service_real_profile() {
        use std::os::windows::process::CommandExt;
        let file = std::env::var("MEOW_CHECK_PROFILE").unwrap();
        let mut c: Config = serde_yaml::from_slice(&std::fs::read(file).unwrap()).unwrap();
        crate::normalize_core_config(&mut c);
        normalize(&mut c, "127.0.0.1:33073", "test-only").unwrap();
        let yaml = document(&c, false).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let file = crate::app_routing::RuntimeFile::create(&dir.path().join("config.yaml"), &yaml)
            .unwrap();
        let out = std::process::Command::new(
            std::env::current_dir()
                .unwrap()
                .join("release-windows/meow.exe"),
        )
        .args(["-t", "-f"])
        .arg(&file.path)
        .current_dir(dir.path())
        .creation_flags(0x08000000)
        .output()
        .unwrap();
        assert!(out.status.success());
    }
}
