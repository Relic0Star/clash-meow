//! On-demand HTTPS comparison for an unapplied two-hop draft. The short-lived
//! kernel exposes only its authenticated loopback controller and no proxy ports.
use super::*;
use crate::config::{Config, ProxyConfig};
use crate::proxy_chain::{Chain, TARGET};
use serde_json::{json, Value};

const PROBE: &str = "https://cp.cloudflare.com/generate_204";
const BAD: &str = "请选择两个不同的兼容加密节点";
const FAILED: &str = "无法试测该链路，当前连接未更改";
static PREVIEW: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub(super) fn view(chain: &Chain, base: &Config) -> Value {
    let mut data = chain.view(base);
    data["encrypted"] = json!(base
        .proxies
        .iter()
        .flatten()
        .filter(|n| privacy::eligible(n))
        .map(|n| &n.name)
        .collect::<Vec<_>>());
    data
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    hops: [String; 2],
}

fn pair(base: &Config, hops: [String; 2]) -> anyhow::Result<[ProxyConfig; 2]> {
    Chain {
        enabled: true,
        hops: hops.to_vec(),
    }
    .validate(base)?;
    let find = |name: &str| -> anyhow::Result<ProxyConfig> {
        let mut matches = base.proxies.iter().flatten().filter(|n| n.name == name);
        let n = matches.next().ok_or_else(|| anyhow::anyhow!(BAD))?;
        anyhow::ensure!(matches.next().is_none() && privacy::eligible(n), BAD);
        Ok(n.clone())
    };
    let [mut a, mut b] = [find(&hops[0])?, find(&hops[1])?];
    anyhow::ensure!(
        a.details["server"] != b.details["server"] || a.details["port"] != b.details["port"],
        BAD
    );
    a.name = "PREVIEW-IN".into();
    b.name = "PREVIEW-OUT".into();
    Ok([a, b])
}

async fn sample(
    client: &reqwest::Client,
    root: &str,
    key: &str,
    name: &str,
    url: &str,
) -> Option<u64> {
    let value = client
        .get(format!("{root}/proxies/{name}/delay"))
        .bearer_auth(key)
        .timeout(Duration::from_millis(5300))
        .query(&[("url", url), ("expected", "204"), ("timeout", "4500")])
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json::<Value>()
        .await
        .ok()?;
    value["delay"].as_u64().filter(|v| *v > 0)
}

async fn run(nodes: [ProxyConfig; 2], exe: PathBuf, url: &str) -> anyhow::Result<Value> {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    let dir = tempfile::tempdir()?;
    let addr = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?;
    let mut random = [0; 32];
    getrandom::fill(&mut random).map_err(|_| anyhow::anyhow!(FAILED))?;
    let key = URL_SAFE_NO_PAD.encode(random);
    let root = format!("http://{addr}");
    let names = ["PREVIEW-IN", "PREVIEW-OUT"];
    let config = Config {
        port: 0,
        socks_port: 0,
        redir_port: 0,
        external_controller: Some(addr.to_string()),
        vision_preconnect: false,
        core_path: Some(exe.to_string_lossy().into_owned()),
        ..Default::default()
    };
    // Never inherit listeners, provider refreshes, custom commands, selector
    // state, or routing from the subscription. Only validated leaves enter.
    let yaml = serde_yaml::to_string(&json!({
        "strict":true,"unified-delay":false,"allow-lan":false,"log-level":"error","mode":"rule","ipv6":true,
        "external-controller":addr.to_string(),"secret":key,"tun":{"enable":false,"auto-route":false},
        "proxies":nodes,"proxy-groups":[{"name":TARGET,"type":"relay","proxies":names}],
        "rules":["MATCH,REJECT"]
    }))?;
    let mut core = MeowCore::new();
    core.start(&config, &dir.path().join("config.yaml"), Some(&yaml))
        .await?;
    let client = core.controller().ok_or_else(|| anyhow::anyhow!(FAILED))?;
    // Do not send test traffic unless the kernel built the complete chain.
    let mut ready = false;
    for _ in 0..60 {
        anyhow::ensure!(core.status() == Status::Running, FAILED);
        if let Ok(res) = client
            .get(format!("{root}/proxies/{TARGET}"))
            .bearer_auth(&key)
            .timeout(Duration::from_millis(250))
            .send()
            .await
        {
            let v = res.error_for_status()?.json::<Value>().await?;
            anyhow::ensure!(
                v["type"]
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case("relay"))
                    && v["all"].as_array().is_some_and(|a| a
                        .iter()
                        .map(|p| p.as_str().or_else(|| p["name"].as_str()))
                        .eq(names.map(Some))),
                FAILED
            );
            ready = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    anyhow::ensure!(ready, FAILED);
    let (single, chain) = tokio::join!(
        sample(&client, &root, &key, names[1], url),
        sample(&client, &root, &key, TARGET, url)
    );
    core.stop().await?;
    Ok(json!({"single":single,"chain":chain}))
}

pub(super) async fn compare(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(input): Json<Request>,
) -> Result<Json<Value>, ApiError> {
    if !privacy::local_origin(&headers, state.manager_port) {
        return Err((StatusCode::FORBIDDEN, FAILED.into()));
    }
    let _guard = PREVIEW
        .try_lock()
        .map_err(|_| (StatusCode::CONFLICT, "正在测速".to_string()))?;
    state.privacy.check_idle()?;
    let nodes = {
        let base = state.config.read().await;
        pair(&base, input.hops).map_err(|_| (StatusCode::BAD_REQUEST, BAD.to_owned()))?
    };
    let [entry, exit] = nodes;
    let dns = state.privacy.resolver();
    let (entry, exit) = tokio::try_join!(
        privacy::preview_node(entry, dns),
        privacy::preview_node(exit, dns)
    )?;
    let nodes = [entry, exit];
    if nodes[0].details["server"] == nodes[1].details["server"]
        && nodes[0].details["port"] == nodes[1].details["port"]
    {
        return Err((StatusCode::BAD_REQUEST, BAD.to_owned()));
    }
    state.privacy.check_idle()?;
    let exe = std::env::current_exe()
        .map_err(internal_error)?
        .with_file_name("meow.exe");
    tokio::time::timeout(Duration::from_secs(9), run(nodes, exe, PROBE))
        .await
        .ok()
        .and_then(Result::ok)
        .map(Json)
        .ok_or_else(|| (StatusCode::BAD_GATEWAY, FAILED.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    fn node(name: &str, port: u16) -> ProxyConfig {
        serde_json::from_value(
            json!({"name":name,"type":"ss","server":"192.0.2.1","port":port,
        "cipher":"aes-256-gcm","password":"local-fixture-only"}),
        )
        .unwrap()
    }

    #[test]
    fn only_two_unique_encrypted_static_leaves() {
        let mut base = Config {
            proxies: Some(vec![node("a", 4401), node("b", 4402)]),
            ..Default::default()
        };
        let check = |base: &Config| pair(base, ["a".into(), "b".into()]);
        assert!(check(&base).is_ok());
        assert!(pair(&base, ["a".into(), "a".into()]).is_err());
        base.proxies.as_mut().unwrap()[1] = node("b", 4401);
        assert!(check(&base).is_err());
        base.proxies.as_mut().unwrap()[1] = node("b", 4402);
        base.proxies.as_mut().unwrap()[1].proxy_type = "http".into();
        assert!(check(&base).is_err());
        base.proxies.as_mut().unwrap().push(node("b", 4403));
        assert!(check(&base).is_err());
    }

    #[tokio::test]
    #[ignore = "Uses packaged Meow, local encrypted listeners and loopback only"]
    async fn encrypted_loopback_preview() {
        let exe = std::env::current_dir()
            .unwrap()
            .join("release-windows/meow.exe");
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = server.local_addr().unwrap().port();
        let task = tokio::spawn(async move {
            while let Ok((mut stream, _)) = server.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0; 4096];
                    if stream.read(&mut buf).await.unwrap_or(0) > 0 {
                        let _ = stream
                            .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                            .await;
                    }
                });
            }
        });
        let free = || {
            std::net::TcpListener::bind("127.0.0.1:0")
                .unwrap()
                .local_addr()
                .unwrap()
                .port()
        };
        let (a, b) = (free(), free());
        let mut pair = [node("PREVIEW-IN", a), node("PREVIEW-OUT", b)];
        for p in &mut pair {
            p.details.insert("server".into(), json!("127.0.0.1"));
        }
        let listeners:Vec<_>=pair.iter().map(|n|json!({"name":n.name,"type":"shadowsocks","listen":"127.0.0.1",
            "port":n.details["port"],"cipher":"aes-256-gcm","password":"local-fixture-only","udp":false})).collect();
        let dir = tempfile::tempdir().unwrap();
        let mut server = MeowCore::new();
        let config = Config {
            port: 0,
            socks_port: 0,
            redir_port: 0,
            core_path: Some(exe.to_string_lossy().into_owned()),
            ..Default::default()
        };
        let yaml = json!({"listeners":listeners,"rules":[format!("DST-PORT,{b},DIRECT"),format!("DST-PORT,{port},DIRECT"),"MATCH,REJECT"]});
        server
            .start(
                &config,
                &dir.path().join("config.yaml"),
                Some(&yaml.to_string()),
            )
            .await
            .unwrap();
        for _ in 0..80 {
            if tokio::net::TcpStream::connect(("127.0.0.1", b))
                .await
                .is_ok()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(35)).await;
        }
        let url = format!("http://127.0.0.1:{port}/");
        let both = run(pair.clone(), exe.clone(), &url).await.unwrap();
        assert!(
            both["single"].is_number() && both["chain"].is_number(),
            "{both}"
        );
        pair[0].details.insert("port".into(), json!(free()));
        let broken = run(pair, exe, &url).await.unwrap();
        assert!(
            broken["single"].is_number() && broken["chain"].is_null(),
            "{broken}"
        );
        server.stop().await.unwrap();
        task.abort();
    }
}
