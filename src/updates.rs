//! The desktop app and the bundled Meow kernel have independent versions.
use axum::{http::StatusCode, Json};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
mod package;
mod transfer;
pub use transfer::{
    cleanup_previous, download, install, on_exit, register_exit, resume_proxy, status,
};

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const API: &str = "https://api.github.com/repos/Relic0Star/clash-meow/releases/latest";
const REPO: &str = "https://github.com/Relic0Star/clash-meow";
const DOWNLOADS: &str = "https://github.com/Relic0Star/clash-meow/releases/latest";
type Error = (StatusCode, &'static str);
const INVALID: Error = (StatusCode::BAD_GATEWAY, "无法识别 GitHub 上的正式版本");

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: Option<u64>,
    digest: Option<String>,
    state: String,
}

#[derive(Serialize, Debug)]
pub struct Update {
    current: &'static str,
    latest: String,
    available: bool,
    downloadable: bool,
}

fn compare(current: &'static str, release: &Release) -> Result<Update, Error> {
    let tag = release.tag_name.trim();
    let version = tag.strip_prefix(['v', 'V']).unwrap_or(tag);
    let latest = Version::parse(version).map_err(|_| INVALID)?;
    if release.draft || release.prerelease || !latest.pre.is_empty() {
        return Err(INVALID);
    }
    let installed = Version::parse(current).map_err(|_| INVALID)?;
    let available = latest.cmp_precedence(&installed).is_gt();
    Ok(Update {
        current,
        latest: latest.to_string(),
        available,
        downloadable: available && transfer::asset(release, version).is_some(),
    })
}

fn network_error(error: reqwest::Error) -> Error {
    if error.is_timeout() {
        (StatusCode::GATEWAY_TIMEOUT, "检查更新超时，请稍后重试")
    } else {
        (StatusCode::BAD_GATEWAY, "无法连接 GitHub，请检查网络后重试")
    }
}

async fn fetch_release(client: &reqwest::Client, endpoint: &str) -> Result<Release, Error> {
    let response = client
        .get(endpoint)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await
        .map_err(network_error)?;
    match response.status() {
        StatusCode::OK => {}
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => {
            return Err((
                StatusCode::TOO_MANY_REQUESTS,
                "GitHub 暂时限制了请求，请稍后再试",
            ));
        }
        StatusCode::NOT_FOUND => return Err((StatusCode::NOT_FOUND, "暂未找到正式发布的版本")),
        _ => return Err((StatusCode::BAD_GATEWAY, "GitHub 暂时不可用，请稍后再试")),
    }
    let body = read_body(response, 1024 * 1024).await?;
    serde_json::from_slice(&body).map_err(|_| INVALID)
}

async fn read_body(mut response: reqwest::Response, limit: usize) -> Result<Vec<u8>, Error> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network_error)? {
        if body.len() + chunk.len() > limit {
            return Err(INVALID);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

// GitHub's latest asset redirect pins the checksum file to one exact release.
fn manifest_version(location: &str) -> Result<&str, Error> {
    let version = location
        .strip_prefix(&format!("{REPO}/releases/download/v"))
        .and_then(|path| path.strip_suffix("/SHA256SUMS.txt"))
        .ok_or(INVALID)?;
    if !version.bytes().all(|b| b.is_ascii_digit() || b == b'.') || Version::parse(version).is_err()
    {
        return Err(INVALID);
    }
    Ok(version)
}

fn manifest_release(version: &str, body: &[u8]) -> Result<Release, Error> {
    let name = format!("Clash-Meow-{version}-windows-x64.zip");
    let mut matches = std::str::from_utf8(body)
        .map_err(|_| INVALID)?
        .lines()
        .filter_map(|line| line.split_once("  "))
        .filter(|(_, file)| *file == name);
    let (digest, _) = matches.next().ok_or(INVALID)?;
    if matches.next().is_some()
        || digest.len() != 64
        || !digest.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(INVALID);
    }
    Ok(Release {
        tag_name: format!("v{version}"),
        draft: false,
        prerelease: false,
        assets: vec![Asset {
            name,
            state: "uploaded".into(),
            size: None,
            digest: Some(format!("sha256:{digest}")),
        }],
    })
}

async fn from_downloads(client: &reqwest::Client) -> Result<Release, Error> {
    let response = client
        .get(format!("{DOWNLOADS}/download/SHA256SUMS.txt"))
        .send()
        .await
        .map_err(network_error)?;
    if !response.status().is_redirection() {
        return Err(INVALID);
    }
    let location = response
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|h| h.to_str().ok())
        .ok_or(INVALID)?;
    let version = manifest_version(location)?;
    let response = transfer::get_asset(
        client,
        location.parse().map_err(|_| INVALID)?,
        Duration::from_secs(12),
        0,
    )
    .await?;
    manifest_release(version, &read_body(response, 16 * 1024).await?)
}

// Closing the WebView does not discard a successful check. Serialize concurrent checks.
type Cache = tokio::sync::Mutex<Option<(Instant, Arc<Release>)>>;
static LATEST: Cache = Cache::const_new(None);

async fn latest(
    client: &reqwest::Client,
    cache: &Cache,
    endpoint: &str,
    download: Option<&str>,
) -> Result<Arc<Release>, Error> {
    let mut cached = cache.lock().await;
    if let Some((at, release)) = cached.as_ref() {
        let fresh = match download {
            Some(version) => {
                at.elapsed() < Duration::from_secs(600)
                    && transfer::asset(release, version).is_some()
            }
            None => at.elapsed() < Duration::from_secs(60),
        };
        if fresh {
            return Ok(release.clone());
        }
    }
    let release = match fetch_release(client, endpoint).await {
        Ok(release) => release,
        Err(error) if error.0 == StatusCode::TOO_MANY_REQUESTS => {
            from_downloads(client).await.map_err(|_| error)?
        }
        Err(error) => return Err(error),
    };
    compare(CURRENT, &release)?;
    let release = Arc::new(release);
    *cached = Some((Instant::now(), release.clone()));
    Ok(release)
}

// Require a JSON request from the local UI. Never accept a URL or a program
// name from the caller, a profile or the remote release metadata.
fn client() -> Result<reqwest::Client, Error> {
    let mut builder = reqwest::Client::builder()
        .https_only(true)
        .min_tls_version(reqwest::tls::Version::TLS_1_2)
        .referer(false)
        .user_agent(concat!("Clash-Meow/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(5))
        .read_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::none());
    if let Ok(proxy) = crate::system_proxy::status() {
        if proxy.managed {
            if let Some(server) = proxy.server {
                builder = builder.proxy(
                    reqwest::Proxy::https(format!("http://{server}")).map_err(network_error)?,
                );
            }
        }
    }
    builder.build().map_err(network_error)
}

pub async fn check(Json(()): Json<()>) -> Result<Json<Update>, Error> {
    let release = latest(&client()?, &LATEST, API, None).await?;
    compare(CURRENT, &release).map(Json)
}

pub async fn open_release(Json(()): Json<()>) -> Result<StatusCode, Error> {
    launch_browser(DOWNLOADS).await
}

pub async fn open_repo(Json(()): Json<()>) -> Result<StatusCode, Error> {
    launch_browser(REPO).await
}

async fn launch_browser(target: &'static str) -> Result<StatusCode, Error> {
    let failed = (
        StatusCode::INTERNAL_SERVER_ERROR,
        "无法打开默认浏览器，请在 GitHub 查看发布页",
    );
    tokio::task::spawn_blocking(move || open::that(target))
        .await
        .map_err(|_| failed)?
        .map_err(|_| failed)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stable(tag: &str) -> Release {
        Release {
            tag_name: tag.into(),
            draft: false,
            prerelease: false,
            assets: vec![],
        }
    }

    #[test]
    fn compares_app_versions_by_precedence() {
        for (installed, tag, expected) in [
            ("0.1.0", "v0.1.1", true),
            ("0.1.9", "v0.1.10", true),
            ("0.9.9", "1.0.0", true),
            ("0.1.1", "v0.1.1", false),
            ("0.1.1", "V0.1.0", false),
            ("0.1.1", "0.1.1+build.2", false),
        ] {
            assert_eq!(
                compare(installed, &stable(tag)).unwrap().available,
                expected
            );
        }
    }

    #[test]
    fn ignores_unpublished_and_invalid_versions() {
        for tag in [
            "v1.0.0-beta.1",
            "latest",
            "v1.0",
            "v1.0.0/other",
            "v1.0.0<script>",
        ] {
            assert!(compare("0.1.0", &stable(tag)).is_err());
        }
        assert!(compare(
            "0.1.0",
            &Release {
                draft: true,
                ..stable("v1.0.0")
            }
        )
        .is_err());
        assert!(compare(
            "0.1.0",
            &Release {
                prerelease: true,
                ..stable("v1.0.0")
            }
        )
        .is_err());
    }

    #[tokio::test]
    async fn download_reuses_only_matching_unexpired_release() {
        let release = Arc::new(
            manifest_release(
                "9.1.2",
                format!("{}  Clash-Meow-9.1.2-windows-x64.zip", "a".repeat(64)).as_bytes(),
            )
            .unwrap(),
        );
        let cache = Cache::new(Some((
            Instant::now() - Duration::from_secs(120),
            release.clone(),
        )));
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let cached = latest(&client, &cache, "invalid", Some("9.1.2"))
            .await
            .unwrap();
        assert!(Arc::ptr_eq(&release, &cached));
        assert!(latest(&client, &cache, "invalid", None).await.is_err());
        assert!(latest(&client, &cache, "invalid", Some("9.1.3"))
            .await
            .is_err());
        cache.lock().await.as_mut().unwrap().0 = Instant::now() - Duration::from_secs(601);
        assert!(latest(&client, &cache, "invalid", Some("9.1.2"))
            .await
            .is_err());
    }

    #[test]
    fn checksums_must_match_the_exact_release_and_zip() {
        let location = format!("{REPO}/releases/download/v1.2.3/SHA256SUMS.txt");
        assert_eq!(manifest_version(&location).unwrap(), "1.2.3");
        for bad in [
            location.replace("github.com", "github.com.example.net"),
            location.replace("1.2.3", "1.2.3-beta"),
            location.replace("1.2.3", "../1.2.3"),
            location.replace("clash-meow", "other"),
        ] {
            assert!(manifest_version(&bad).is_err());
        }
        let entry = format!("{}  Clash-Meow-1.2.3-windows-x64.zip\r\n", "A".repeat(64));
        let release = manifest_release("1.2.3", entry.as_bytes()).unwrap();
        assert!(compare("1.0.0", &release).unwrap().downloadable);
        assert!(manifest_release("1.2.4", entry.as_bytes()).is_err());
        assert!(manifest_release("1.2.3", entry.repeat(2).as_bytes()).is_err());
        assert!(manifest_release("1.2.3", entry.replace('A', "X").as_bytes()).is_err());
        assert!(manifest_release("1.2.3", entry.replace(".zip", ".exe").as_bytes()).is_err());
    }

    #[tokio::test]
    async fn github_response_and_error_handling() {
        use axum::{routing::get, Router};
        let app = Router::new()
            .route(
                "/latest",
                get(|| async {
                    Json(serde_json::json!({
                        "tag_name":"v0.1.10","draft":false,"prerelease":false,
                        "html_url":"https://example.invalid/"
                    }))
                }),
            )
            .route("/limit", get(|| async { StatusCode::TOO_MANY_REQUESTS }))
            .route("/forbidden", get(|| async { StatusCode::FORBIDDEN }))
            .route("/broken", get(|| async { "{}" }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let release = fetch_release(&client, &format!("{origin}/latest"))
            .await
            .unwrap();
        assert!(compare("0.1.1", &release).unwrap().available);
        for (path, status) in [
            ("limit", StatusCode::TOO_MANY_REQUESTS),
            ("forbidden", StatusCode::TOO_MANY_REQUESTS),
            ("broken", StatusCode::BAD_GATEWAY),
        ] {
            let error = fetch_release(&client, &format!("{origin}/{path}"))
                .await
                .err()
                .unwrap();
            assert_eq!(error.0, status);
        }
        server.abort();
    }
}
