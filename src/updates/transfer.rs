use super::*;
use axum::http::HeaderMap;
use sha2::{Digest, Sha256};
use std::{
    io::Seek,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        LazyLock, Mutex, OnceLock,
    },
};

const LIMIT: u64 = 96 * 1024 * 1024;
const CORRUPT: Error = (StatusCode::BAD_GATEWAY, "更新包校验失败，未更改现有版本");
const DISK: Error = (
    StatusCode::INTERNAL_SERVER_ERROR,
    "无法准备更新，请检查目录权限和磁盘空间",
);
const BUSY: Error = (StatusCode::CONFLICT, "更新状态已变化，请重新检查");
const FAILED: Error = (StatusCode::BAD_GATEWAY, "下载失败，请检查网络后重试");
const RESTART: Error = (StatusCode::CONFLICT, "请在桌面客户端中安装更新");
const RESUME: &str = "CLASH_MEOW_RESTORE_PROXY";
const CLEANUP: &str = "CLASH_MEOW_OLD_IMAGE";
static EXIT: OnceLock<Box<dyn Fn() -> bool + Send + Sync>> = OnceLock::new();
static JOB: LazyLock<Mutex<Job>> = LazyLock::new(|| Mutex::new(Job::default()));

#[derive(Default)]
struct Job {
    progress: Progress,
    stage: Option<package::Stage>,
}

#[derive(Clone, Serialize, Default)]
pub struct Progress {
    phase: Phase,
    version: String,
    received: u64,
    total: u64,
    error: Option<&'static str>,
}

#[derive(Clone, Copy, PartialEq, Serialize, Default)]
#[serde(rename_all = "lowercase")]
enum Phase {
    #[default]
    Idle,
    Downloading,
    Verifying,
    Ready,
    Installing,
    Failed,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    version: String,
}

pub(super) fn asset<'a>(release: &'a Release, version: &str) -> Option<(&'a Asset, &'a str)> {
    if release.tag_name != format!("v{version}")
        || !version.bytes().all(|c| c.is_ascii_digit() || c == b'.')
    {
        return None;
    }
    let name = format!("Clash-Meow-{version}-windows-x64.zip");
    let asset = release.assets.iter().find(|a| {
        a.name == name && a.state == "uploaded" && a.size.is_none_or(|n| (1..=LIMIT).contains(&n))
    })?;
    let digest = asset.digest.as_deref()?.strip_prefix("sha256:")?;
    (digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit())).then_some((asset, digest))
}

fn allowed(url: &url::Url) -> bool {
    url.scheme() == "https"
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.host_str(),
            Some(
                "github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
                    | "github-releases.githubusercontent.com"
            )
        )
}

pub(super) async fn get_asset(
    client: &reqwest::Client,
    mut url: url::Url,
    timeout: Duration,
) -> Result<reqwest::Response, Error> {
    for _ in 0..4 {
        if !allowed(&url) {
            return Err(CORRUPT);
        }
        let response = client
            .get(url.clone())
            .timeout(timeout)
            .send()
            .await
            .map_err(|_| FAILED)?;
        if response.status() == StatusCode::OK {
            return Ok(response);
        }
        if !response.status().is_redirection() {
            return Err(FAILED);
        }
        let next = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .ok_or(FAILED)?;
        url = url.join(next).map_err(|_| CORRUPT)?;
    }
    Err(FAILED)
}

fn root() -> Result<PathBuf, Error> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .ok_or(DISK)
}

async fn receive(
    mut response: reqwest::Response,
    size: u64,
    digest: &str,
    root: PathBuf,
) -> Result<package::Stage, Error> {
    if response.content_length().is_some_and(|n| n != size) {
        return Err(CORRUPT);
    }
    use tokio::io::AsyncWriteExt;
    let mut file = tokio::io::BufWriter::with_capacity(
        256 * 1024,
        tokio::fs::File::from_std(tempfile::tempfile_in(&root).map_err(|_| DISK)?),
    );
    let mut hash = Sha256::new();
    let mut received = 0;
    while let Some(chunk) = response.chunk().await.map_err(|_| FAILED)? {
        received += chunk.len() as u64;
        if received > size {
            return Err(CORRUPT);
        }
        hash.update(&chunk);
        file.write_all(&chunk).await.map_err(|_| DISK)?;
        JOB.lock().unwrap().progress.received = received;
    }
    JOB.lock().unwrap().progress.phase = Phase::Verifying;
    if received != size || !format!("{:x}", hash.finalize()).eq_ignore_ascii_case(digest) {
        return Err(CORRUPT);
    }
    file.flush().await.map_err(|_| DISK)?;
    let mut zip = file.into_inner().into_std().await;
    zip.rewind().map_err(|_| DISK)?;
    tokio::task::spawn_blocking(move || package::unpack(&root, zip))
        .await
        .map_err(|_| DISK)?
        .map_err(|_| CORRUPT)
}

async fn prepare(version: &str) -> Result<package::Stage, Error> {
    let client = client()?;
    let release = latest(&client, &LATEST, API, Some(version)).await?;
    let info = compare(CURRENT, &release)?;
    if !info.available || info.latest != version {
        return Err(BUSY);
    }
    download_package(&client, &release, version, root()?).await
}

async fn download_package(
    client: &reqwest::Client,
    release: &Release,
    version: &str,
    root: PathBuf,
) -> Result<package::Stage, Error> {
    let (asset, digest) = asset(release, version).ok_or(CORRUPT)?;
    let url = format!("{REPO}/releases/download/v{version}/{}", asset.name)
        .parse()
        .map_err(|_| INVALID)?;
    let response = get_asset(client, url, Duration::from_secs(300)).await?;
    let size = asset
        .size
        .or_else(|| response.content_length())
        .filter(|n| (1..=LIMIT).contains(n))
        .ok_or(CORRUPT)?;
    JOB.lock().unwrap().progress.total = size;
    receive(response, size, digest, root).await
}

pub async fn status() -> Json<Progress> {
    Json(JOB.lock().unwrap().progress.clone())
}

pub async fn download(Json(target): Json<Target>) -> Result<Json<Progress>, Error> {
    let version = Version::parse(&target.version).map_err(|_| INVALID)?;
    if !version.pre.is_empty()
        || !version.build.is_empty()
        || !version
            .cmp_precedence(&Version::parse(CURRENT).map_err(|_| INVALID)?)
            .is_gt()
    {
        return Err(BUSY);
    }
    let mut job = JOB.lock().unwrap();
    if !matches!(job.progress.phase, Phase::Idle | Phase::Failed) {
        return Err(BUSY);
    }
    job.progress = Progress {
        version: target.version.clone(),
        phase: Phase::Downloading,
        ..Default::default()
    };
    tokio::spawn(async move {
        let result = prepare(&target.version).await;
        let mut job = JOB.lock().unwrap();
        match result {
            Ok(stage) => {
                job.stage = Some(stage);
                job.progress.phase = Phase::Ready;
            }
            Err((_, message)) => {
                job.progress.phase = Phase::Failed;
                job.progress.error = Some(message);
            }
        }
    });
    Ok(Json(job.progress.clone()))
}

pub fn register_exit(f: impl Fn() -> bool + Send + Sync + 'static) {
    let _ = EXIT.set(Box::new(f));
}

pub async fn install(headers: HeaderMap, Json(target): Json<Target>) -> Result<StatusCode, Error> {
    if headers.get("origin").and_then(|v| v.to_str().ok()) != Some("http://127.0.0.1:9090") {
        return Err(RESTART);
    }
    let quit = EXIT.get().ok_or(RESTART)?;
    let mut job = JOB.lock().unwrap();
    if job.progress.phase != Phase::Ready
        || job.progress.version != target.version
        || job.stage.is_none()
    {
        return Err(BUSY);
    }
    job.progress.phase = Phase::Installing;
    if !quit() {
        job.progress.phase = Phase::Ready;
        return Err(RESTART);
    }
    Ok(StatusCode::ACCEPTED)
}

static RESUMED: AtomicBool = AtomicBool::new(false);
pub fn resume_proxy() -> bool {
    std::env::var_os(RESUME).is_some() && !RESUMED.swap(true, Ordering::AcqRel)
}

pub fn cleanup_previous() {
    let Some(name) = std::env::var_os(CLEANUP) else {
        return;
    };
    let Some(name) = name.to_str() else { return };
    if !name
        .strip_prefix(package::PREFIX)
        .is_some_and(|s| s.len() == 6 && s.bytes().all(|c| c.is_ascii_alphanumeric()))
    {
        return;
    }
    let name = name.to_owned();
    let Ok(root) = root() else { return };
    std::thread::spawn(move || {
        let dir = root.join(name);
        std::thread::sleep(Duration::from_secs(4));
        // The old process normally cleans everything except its mapped image.
        for _ in 0..12 {
            std::thread::sleep(Duration::from_millis(500));
            if !dir.exists() {
                break;
            }
            if dir.symlink_metadata().is_ok_and(|m| m.is_dir())
                && dir.join("old").symlink_metadata().is_ok_and(|m| m.is_dir())
            {
                let _ = std::fs::remove_file(dir.join("old/clash-meow.exe"));
                let _ = std::fs::remove_dir(dir.join("old"));
            }
            let _ = std::fs::remove_dir(&dir);
        }
    });
}

pub fn on_exit(managed: bool) -> anyhow::Result<()> {
    let (phase, stage) = {
        let mut job = JOB.lock().unwrap();
        (job.progress.phase, job.stage.take())
    };
    if phase != Phase::Installing {
        return Ok(());
    }
    let stage = stage.ok_or_else(|| anyhow::anyhow!("missing update"))?;
    let dir = std::env::current_exe()?.parent().unwrap().to_owned();
    let old = stage.dir.path().file_name().unwrap().to_owned();
    let launch = |updated: bool| -> anyhow::Result<()> {
        let mut cmd = Command::new(dir.join("clash-meow.exe"));
        cmd.args(std::env::args_os().skip(1))
            .env_remove(RESUME)
            .env_remove(CLEANUP);
        if managed {
            cmd.env(RESUME, "1");
        }
        if updated {
            cmd.env(CLEANUP, &old);
        }
        let mut child = cmd.spawn()?;
        // Catch immediate startup failures while all backups are still available.
        if updated {
            for _ in 0..15 {
                std::thread::sleep(Duration::from_millis(100));
                if child.try_wait()?.is_some() {
                    anyhow::bail!("update exited before startup");
                }
            }
        }
        Ok(())
    };
    if stage.replace(&dir, || launch(true)).is_err() {
        #[cfg(windows)]
        unsafe {
            use windows::{
                core::w,
                Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK},
            };
            let _=MessageBoxW(None,w!("更新失败，请检查文件占用和目录权限。\nUpdate failed. Check file locks and directory permissions."),w!("Clash Meow"),MB_OK|MB_ICONERROR);
        }
        launch(false)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_github_release_hosts_and_declared_package() {
        for url in [
            "http://github.com/a",
            "https://github.com.example.com/a",
            "https://example.com/a",
            "https://github.com:444/a",
        ] {
            assert!(!allowed(&url.parse().unwrap()));
        }
        assert!(allowed(
            &"https://release-assets.githubusercontent.com/file"
                .parse()
                .unwrap()
        ));
        let mut r:Release=serde_json::from_value(serde_json::json!({
      "tag_name":"v9.9.9","draft":false,"prerelease":false,
      "assets":[{"name":"Clash-Meow-9.9.9-windows-x64.zip","state":"uploaded","size":20,"digest":format!("sha256:{}","a".repeat(64))}]
    })).unwrap();
        assert!(asset(&r, "9.9.9").is_some());
        assert!(asset(&r, "9.9.8").is_none());
        r.assets[0].size = Some(LIMIT + 1);
        assert!(asset(&r, "9.9.9").is_none());
        r.assets[0].size = Some(20);
        r.assets[0].digest = None;
        assert!(asset(&r, "9.9.9").is_none());
    }

    #[tokio::test]
    async fn refuses_wrong_digest_and_downgrade() {
        let response = reqwest::Response::from(axum::http::Response::new("invalid"));
        let tmp = tempfile::tempdir().unwrap();
        assert!(matches!(
            receive(response, 7, &"0".repeat(64), tmp.path().to_owned()).await,
            Err(CORRUPT)
        ));
        assert_eq!(tmp.path().read_dir().unwrap().count(), 0);
        assert!(download(Json(Target {
            version: "0.1.0".into()
        }))
        .await
        .is_err());
        assert!(install(
            HeaderMap::new(),
            Json(Target {
                version: "9.9.9".into()
            })
        )
        .await
        .is_err());
    }

    #[tokio::test]
    #[ignore = "Simulates HTTP 429 and validates the public GitHub ZIP in a temporary directory"]
    async fn live_rate_limit_fallback() {
        use axum::{routing::get, Router};
        let app = Router::new().route("/limit", get(|| async { StatusCode::TOO_MANY_REQUESTS }));
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/limit", socket.local_addr().unwrap());
        let task = tokio::spawn(async move { axum::serve(socket, app).await.unwrap() });
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(15))
            .user_agent("Clash-Meow-test")
            .build()
            .unwrap();
        let cache = Cache::new(None);
        let release = latest(&http, &cache, &endpoint, None).await.unwrap();
        task.abort();
        let version = compare("0.1.29", &release).unwrap().latest;
        assert!(asset(&release, &version).unwrap().0.size.is_none());
        let release = latest(&http, &cache, &endpoint, Some(&version))
            .await
            .unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let stage = download_package(
            &client().unwrap(),
            &release,
            &version,
            tmp.path().to_owned(),
        )
        .await
        .unwrap();
        assert!(stage.dir.path().join("clash-meow.exe").is_file());
        assert!(!stage.dir.path().join("config.yaml").exists());
        println!("HTTP 429 fallback verified v{version}, no execution");
    }

    #[tokio::test]
    #[ignore = "Downloads the public release to a temporary directory without running it"]
    async fn verify_live_github_package() {
        let client = client().unwrap();
        let release = latest(&client, &LATEST, API, None).await.unwrap();
        let version = compare(CURRENT, &release).unwrap().latest;
        let tmp = tempfile::tempdir().unwrap();
        let stage = download_package(&client, &release, &version, tmp.path().to_owned())
            .await
            .unwrap();
        assert!(stage.dir.path().join("clash-meow.exe").is_file());
        assert!(!stage.dir.path().join("config.yaml").exists());
        println!("Validated v{version}, no execution");
    }
}
