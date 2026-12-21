//! The desktop app and the bundled Meow kernel have independent versions.
use axum::{http::StatusCode, Json};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::time::Duration;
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
    size: u64,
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
    let mut response = client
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
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network_error)? {
        if body.len() + chunk.len() > 1024 * 1024 {
            return Err(INVALID);
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).map_err(|_| INVALID)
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
    let release = fetch_release(&client()?, API).await?;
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
