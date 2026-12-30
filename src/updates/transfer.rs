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
const TRANSIENT: Error = (StatusCode::SERVICE_UNAVAILABLE, FAILED.1);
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

fn response_error(response: &reqwest::Response) -> Error {
    if matches!(
        response.status(),
        StatusCode::REQUEST_TIMEOUT
            | StatusCode::INTERNAL_SERVER_ERROR
            | StatusCode::BAD_GATEWAY
            | StatusCode::SERVICE_UNAVAILABLE
            | StatusCode::GATEWAY_TIMEOUT
    ) && !response
        .headers()
        .contains_key(reqwest::header::RETRY_AFTER)
    {
        TRANSIENT
    } else {
        FAILED
    }
}

pub(super) async fn get_asset(
    client: &reqwest::Client,
    mut url: url::Url,
    timeout: Duration,
    offset: u64,
) -> Result<reqwest::Response, Error> {
    for _ in 0..4 {
        if !allowed(&url) {
            return Err(CORRUPT);
        }
        let mut request = client.get(url.clone()).timeout(timeout);
        if offset > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={offset}-"));
        }
        let response = request.send().await.map_err(|e| {
            if e.is_request() || e.is_timeout() || e.is_connect() {
                TRANSIENT
            } else {
                FAILED
            }
        })?;
        if response.status() == StatusCode::OK
            || (offset > 0 && response.status() == StatusCode::PARTIAL_CONTENT)
        {
            return Ok(response);
        }
        if !response.status().is_redirection() {
            return Err(response_error(&response));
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

async fn receive<F: std::future::Future<Output = Result<reqwest::Response, Error>>>(
    mut open: impl FnMut(u64) -> F,
    mut size: Option<u64>,
    digest: &str,
    root: &Path,
) -> Result<std::fs::File, Error> {
    use tokio::io::AsyncWriteExt;
    let create = || -> Result<_, Error> {
        Ok(tokio::io::BufWriter::with_capacity(
            256 * 1024,
            tokio::fs::File::from_std(tempfile::tempfile_in(root).map_err(|_| DISK)?),
        ))
    };
    let mut file = create()?;
    let mut hash = Sha256::new();
    let mut received = 0;
    // One retry budget for the entire archive, including the first GET.
    // Reopen the canonical release URL, never a cached signed redirect.
    'attempt: for retry in [false, true] {
        if retry {
            tokio::time::sleep(Duration::from_millis(350)).await;
        }
        let mut response = match open(received).await {
            Err(TRANSIENT) if !retry => continue,
            result => result?,
        };
        let total = size
            .or_else(|| response.content_length())
            .filter(|n| (1..=LIMIT).contains(n))
            .ok_or(CORRUPT)?;
        size = Some(total);
        let ranges = response.headers().get_all(reqwest::header::CONTENT_RANGE);
        if response.status() == StatusCode::PARTIAL_CONTENT {
            let expected = format!("bytes {received}-{}/{total}", total - 1);
            let mut values = ranges.iter();
            if received == 0
                || received >= total
                || values.next().map(|v| v.as_bytes()) != Some(expected.as_bytes())
                || values.next().is_some()
            {
                return Err(CORRUPT);
            }
        } else if response.status() != StatusCode::OK || ranges.iter().next().is_some() {
            return Err(CORRUPT);
        } else if received != 0 {
            // Range was ignored. Never append a full response to the prefix.
            file = create()?;
            hash = Sha256::new();
            received = 0;
        }
        if response
            .content_length()
            .is_some_and(|n| n != total - received)
        {
            return Err(CORRUPT);
        }
        {
            let mut job = JOB.lock().unwrap();
            job.progress.total = total;
            job.progress.received = received;
        }
        loop {
            let chunk = match response.chunk().await {
                Ok(Some(chunk)) => chunk,
                Ok(None) if received == total => break 'attempt,
                Ok(None) | Err(_) if !retry && received < total => continue 'attempt,
                _ => return Err(FAILED),
            };
            received += chunk.len() as u64;
            if received > total {
                return Err(CORRUPT);
            }
            hash.update(&chunk);
            file.write_all(&chunk).await.map_err(|_| DISK)?;
            JOB.lock().unwrap().progress.received = received;
        }
    }
    JOB.lock().unwrap().progress.phase = Phase::Verifying;
    if Some(received) != size || !format!("{:x}", hash.finalize()).eq_ignore_ascii_case(digest) {
        return Err(CORRUPT);
    }
    file.flush().await.map_err(|_| DISK)?;
    let mut zip = file.into_inner().into_std().await;
    zip.rewind().map_err(|_| DISK)?;
    Ok(zip)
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
    let url: url::Url = format!("{REPO}/releases/download/v{version}/{}", asset.name)
        .parse()
        .map_err(|_| INVALID)?;
    let timeout = Duration::from_secs(300);
    let zip = tokio::time::timeout(
        timeout,
        receive(
            |offset| get_asset(client, url.clone(), timeout, offset),
            asset.size,
            digest,
            &root,
        ),
    )
    .await
    .map_err(|_| FAILED)??;
    tokio::task::spawn_blocking(move || package::unpack(&root, zip))
        .await
        .map_err(|_| DISK)?
        .map_err(|_| CORRUPT)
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
        let tmp = tempfile::tempdir().unwrap();
        let mut opens = 0;
        let open = |_| {
            opens += 1;
            std::future::ready(Ok(reqwest::Response::from(axum::http::Response::new(
                "invalid",
            ))))
        };
        assert!(matches!(
            receive(open, Some(7), &"0".repeat(64), tmp.path()).await,
            Err(CORRUPT)
        ));
        assert_eq!(opens, 1);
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
    async fn zip_retry_is_bounded_and_respects_server_backoff() {
        for (status, backoff, expected) in [
            (408, false, TRANSIENT),
            (500, false, TRANSIENT),
            (502, false, TRANSIENT),
            (503, false, TRANSIENT),
            (504, false, TRANSIENT),
            (403, false, FAILED),
            (404, false, FAILED),
            (429, false, FAILED),
            (503, true, FAILED),
        ] {
            let mut builder = axum::http::Response::builder().status(status);
            if backoff {
                builder = builder.header("retry-after", "120");
            }
            let response = reqwest::Response::from(builder.body("").unwrap());
            assert_eq!(response_error(&response), expected);
        }
        let tmp = tempfile::tempdir().unwrap();
        let digest = format!("{:x}", Sha256::digest(b"abc"));
        for (cause, recover, attempts) in [
            (TRANSIENT, true, 2),
            (TRANSIENT, false, 2),
            (FAILED, false, 1),
            (CORRUPT, false, 1),
            (DISK, false, 1),
        ] {
            let mut count = 0;
            let open = |offset| {
                assert_eq!(offset, 0);
                count += 1;
                std::future::ready(if recover && count == 2 {
                    Ok(reqwest::Response::from(axum::http::Response::new("abc")))
                } else {
                    Err(cause)
                })
            };
            let result = receive(open, Some(3), &digest, tmp.path()).await;
            assert_eq!(count, attempts);
            assert_eq!(result.is_ok(), recover);
            drop(result);
            assert_eq!(tmp.path().read_dir().unwrap().count(), 0);
        }
    }

    #[tokio::test]
    async fn interrupted_zip_resumes_only_at_the_verified_offset() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        // Serve a real truncated response. The first three bytes must be
        // kept for a 206 and discarded if the server ignores Range.
        for resume in [
            "bytes 3-9/10",
            "full",
            "bytes 2-9/10",
            "bytes 3-9/11",
            "bad digest",
            "short body",
        ] {
            let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let endpoint = format!("http://{}/archive", socket.local_addr().unwrap());
            let writer = tokio::spawn(async move {
                let (mut stream, _) = socket.accept().await.unwrap();
                let mut buf = [0u8; 2048];
                assert!(stream.read(&mut buf).await.unwrap() > 0);
                stream
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\nabc",
                    )
                    .await
                    .unwrap();
                stream.shutdown().await.unwrap();
            });
            let http = reqwest::Client::builder().no_proxy().build().unwrap();
            let tmp = tempfile::tempdir().unwrap();
            let digest = format!("{:x}", Sha256::digest(b"abcdefghij"));
            let mut offsets = vec![];
            let mut first = Some(http.get(&endpoint).send().await.unwrap());
            let open = |offset| {
                offsets.push(offset);
                std::future::ready(match offsets.len() {
                    1 => Ok(first.take().unwrap()),
                    2 if resume == "full" => Ok(reqwest::Response::from(
                        axum::http::Response::new("abcdefghij"),
                    )),
                    2 => {
                        let (range, body) = match resume {
                            "bad digest" => ("bytes 3-9/10", "defghiX"),
                            "short body" => ("bytes 3-9/10", "def"),
                            _ => (resume, "defghij"),
                        };
                        Ok(reqwest::Response::from(
                            axum::http::Response::builder()
                                .status(206)
                                .header("content-range", range)
                                .body(body)
                                .unwrap(),
                        ))
                    }
                    _ => panic!("too many requests"),
                })
            };
            let result = receive(open, None, &digest, tmp.path()).await;
            writer.await.unwrap();
            assert_eq!(offsets, [0, 3]);
            if matches!(resume, "full" | "bytes 3-9/10") {
                let mut bytes = vec![];
                std::io::Read::read_to_end(&mut result.unwrap(), &mut bytes).unwrap();
                assert_eq!(bytes, b"abcdefghij");
            } else {
                assert!(matches!(result, Err(CORRUPT)));
            }
            assert_eq!(tmp.path().read_dir().unwrap().count(), 0);
        }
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
    #[ignore = "Requests the last 32 KiB of a public GitHub release without executing it"]
    async fn live_github_range() {
        let client = client().unwrap();
        let release = latest(&client, &LATEST, API, None).await.unwrap();
        let version = compare(CURRENT, &release).unwrap().latest;
        let (asset, _) = asset(&release, &version).unwrap();
        let url: url::Url = format!("{REPO}/releases/download/v{version}/{}", asset.name)
            .parse()
            .unwrap();
        let timeout = Duration::from_secs(30);
        let total = match asset.size {
            Some(n) => n,
            None => get_asset(&client, url.clone(), timeout, 0)
                .await
                .unwrap()
                .content_length()
                .unwrap(),
        };
        assert!((32769..=LIMIT).contains(&total));
        let offset = total - 32768;
        let mut r = get_asset(&client, url, timeout, offset).await.unwrap();
        if r.status() == StatusCode::OK {
            assert_eq!(r.content_length(), Some(total));
            println!("Server returned a full ZIP for Range, restart required");
            return;
        }
        assert_eq!(r.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            r.headers()["content-range"],
            format!("bytes {offset}-{}/{total}", total - 1)
        );
        let mut received = 0;
        while let Some(chunk) = r.chunk().await.unwrap() {
            received += chunk.len();
            assert!(received <= 32768);
        }
        assert_eq!(received, 32768);
        println!("HTTP 206, 32 KiB suffix verified v{version}, no execution");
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
