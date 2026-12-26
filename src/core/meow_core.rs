use crate::config::Config;
use anyhow::{Error, Result};
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

const MAX_LOG_LINES: usize = 2000;
const MAX_LOG_BYTES: u64 = 8192;

// The supervisor also owns cleanup. TerminateProcess, service cancellation
// and startup failures can bypass the listener's Drop implementation.
#[cfg(windows)]
pub(crate) fn recover_dns(pid: Option<u32>) {
    if let Err(error) = crate::dns_recovery::recover(pid) {
        eprintln!("Clash Meow: DNS 恢复尚未完成，保留原配置以便重试：{error}");
    }
}

// A live controller alone does not prove that Meow bound its proxy listeners.
// The kernel can continue with a failed listener. Check local TCP endpoints
// before spawning it and never use another process's controller as readiness.
pub(crate) fn check_listeners(config: &Config, running: Option<&Config>) -> Result<()> {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
    fn endpoints(c: &Config) -> Result<Vec<SocketAddr>> {
        let addr = if !c.allow_lan {
            IpAddr::V4(Ipv4Addr::LOCALHOST)
        } else {
            match c.bind_address.trim() {
                "*" | "" => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
                "localhost" => IpAddr::V4(Ipv4Addr::LOCALHOST),
                ip => ip
                    .trim_matches(['[', ']'])
                    .parse()
                    .map_err(|_| anyhow::anyhow!("监听地址无效"))?,
            }
        };
        let mut result: Vec<_> = [c.port, c.socks_port, c.mixed_port.unwrap_or(0)]
            .into_iter()
            .filter(|&p| p != 0)
            .map(|p| SocketAddr::new(addr, p))
            .collect();
        if let Some(controller) = &c.external_controller {
            let host = controller
                .trim()
                .trim_start_matches("http://")
                .trim_start_matches("https://")
                .trim_end_matches('/');
            let address = if let Some(port) = host.strip_prefix("localhost:") {
                format!("127.0.0.1:{port}")
            } else {
                host.to_owned()
            };
            if let Ok(socket) = address.parse::<SocketAddr>() {
                result.push(socket);
            }
        }
        Ok(result)
    }
    let previous = running.map(endpoints).transpose()?.unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    for socket in endpoints(config)? {
        if !seen.insert(socket.port()) {
            anyhow::bail!("本地监听端口不能重复");
        }
        // An unchanged port can still belong to our old instance. Check it
        // again after the old child exits, including a change of bind address.
        if previous.iter().any(|s| s.port() == socket.port()) {
            continue;
        }
        TcpListener::bind(socket)
            .map_err(|_| anyhow::anyhow!("端口 {} 已被占用或无法监听", socket.port()))?;
    }
    Ok(())
}

pub struct LogSnapshot {
    pub revision: u64,
    pub append: bool,
    pub retained: usize,
    pub lines: Option<Vec<String>>,
}

#[derive(Default)]
struct LogBuffer {
    revision: u64,
    lines: VecDeque<String>,
}

impl LogBuffer {
    fn push(&mut self, line: String) {
        if self.lines.len() >= MAX_LOG_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
        self.revision = self.revision.wrapping_add(1);
    }

    fn clear(&mut self) {
        self.lines.clear();
        self.revision = self.revision.wrapping_add(1);
    }
}

/// Clash Meow 对真实 meow-rs 运行时的生命周期边界。
/// meow-app 以 `meow.exe -f config.yaml` 进程形式提供内核。
pub struct MeowCore {
    state: Status,
    path: Option<PathBuf>,
    child: Option<Child>,
    bridge: Option<crate::compat::Bridge>,
    #[cfg(windows)]
    lease: Option<crate::api::service::Lease>,
    // Never reuse a socket across different child processes, even at the same address.
    controller: Option<reqwest::Client>,
    // A batch may outlive the WebView or be started by another local window.
    // Wake its stream as soon as a different route table or process takes over.
    probes: tokio::sync::watch::Sender<()>,
    pub(crate) overview: Arc<crate::api::OverviewSample>,
    runtime_file: Option<crate::app_routing::RuntimeFile>,
    last_error: Option<String>,
    logs: Arc<Mutex<LogBuffer>>,
}

impl MeowCore {
    pub fn new() -> Self {
        Self {
            state: Status::Stopped,
            path: None,
            child: None,
            bridge: None,
            #[cfg(windows)]
            lease: None,
            controller: None,
            probes: tokio::sync::watch::channel(()).0,
            overview: Default::default(),
            runtime_file: None,
            last_error: None,
            logs: Arc::new(Mutex::new(LogBuffer::default())),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_test_controller() -> Self {
        let mut core = Self::new();
        core.state = Status::Running;
        core.controller = Some(reqwest::Client::builder().no_proxy().build().unwrap());
        core
    }

    #[cfg(windows)]
    pub(crate) fn attach(
        &mut self,
        lease: crate::api::service::Lease,
        bridge: Option<crate::compat::Bridge>,
    ) -> Result<()> {
        self.cancel_probes();
        self.controller = Some(
            reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(std::time::Duration::from_secs(5))
                .build()?,
        );
        self.lease = Some(lease);
        self.bridge = bridge;
        self.overview = Default::default();
        self.last_error = None;
        self.state = Status::Running;
        Ok(())
    }
    #[cfg(windows)]
    pub(crate) fn lease(&self) -> Option<&crate::api::service::Lease> {
        self.lease.as_ref()
    }
    #[cfg(windows)]
    pub(crate) fn managed(&self) -> bool {
        self.lease.is_some()
    }
    #[cfg(windows)]
    pub(crate) fn child(&self) -> Option<&Child> {
        self.child.as_ref()
    }
    pub(crate) fn bridge(&self) -> Option<crate::compat::Bridge> {
        self.bridge.clone()
    }
    pub(crate) fn install_bridge(
        &mut self,
        next: Option<crate::compat::Bridge>,
    ) -> Option<crate::compat::Bridge> {
        std::mem::replace(&mut self.bridge, next)
    }
    pub async fn start(
        &mut self,
        config: &Config,
        config_path: &Path,
        private_yaml: Option<&str>,
    ) -> Result<(), Error> {
        #[cfg(windows)]
        if self.managed() {
            if self.status() == Status::Running {
                return Ok(());
            }
            self.stop().await?;
        }
        if let Some(child) = self.child.as_mut() {
            if child.try_wait()?.is_none() {
                self.state = Status::Running;
                return Ok(());
            }
            #[cfg(windows)]
            recover_dns(Some(child.id()));
            self.child = None;
        }
        self.cancel_probes();
        self.controller = None;
        if let Err(error) = check_listeners(config, None) {
            self.state = Status::Error;
            self.last_error = Some(error.to_string());
            return Err(error);
        }
        let controller = reqwest::Client::builder()
            .no_proxy()
            .pool_max_idle_per_host(crate::api::BATCH_WIDTH)
            .pool_idle_timeout(std::time::Duration::from_secs(12))
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(4))
            .build()?;
        let path = config
            .core_path
            .clone()
            .map(PathBuf::from)
            .or_else(|| {
                std::env::current_exe()
                    .ok()
                    .and_then(|p| p.parent().map(|d| d.join("meow.exe")))
            })
            .ok_or_else(|| anyhow::anyhow!("未找到 meow.exe"))?;
        let path = if path.is_absolute() {
            path
        } else {
            config_path
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .join(path)
        };
        if !path.is_file() {
            self.state = Status::Error;
            self.last_error = Some(format!("meow 内核文件不存在：{}", path.display()));
            return Err(anyhow::anyhow!(self.last_error.clone().unwrap()));
        }
        let workdir = config_path.parent().unwrap_or_else(|| Path::new("."));
        self.runtime_file = None;
        self.bridge = None;
        // Private documents (network protection, previews and service workers)
        // have already selected their exact outbounds. Never add other nodes.
        let (runtime_file, bridge) = if private_yaml.is_none() && crate::compat::needed(config) {
            let mut runtime = config.clone();
            let path = config_path.to_path_buf();
            let (yaml, bridge) = tokio::task::spawn_blocking(move || {
                let processes = crate::app_routing::apply_runtime(
                    &mut runtime,
                    &crate::proxy_chain::Chain::load(&path)?,
                    &crate::app_routing::Routing::load(&path)?,
                )?;
                let bridge = crate::compat::Bridge::prepare(&mut runtime, None)?;
                Ok::<_, Error>((crate::app_routing::document(&runtime, processes)?, bridge))
            })
            .await??;
            (
                Some(crate::app_routing::RuntimeFile::create(config_path, &yaml)?),
                bridge,
            )
        } else {
            let file = match private_yaml {
                Some(yaml) => Some(crate::app_routing::RuntimeFile::create(config_path, yaml)?),
                None => crate::app_routing::RuntimeFile::prepare(config, config_path)?,
            };
            (file, None)
        };
        let launch_path = runtime_file
            .as_ref()
            .map_or(config_path, |f| f.path.as_path());
        let mut command = Command::new(&path);
        #[cfg(windows)]
        command.creation_flags(CREATE_NO_WINDOW);
        let mut child = command
            .arg("-f")
            .arg(launch_path)
            .env(
                "MEOW_VISION_PRECONNECT",
                if config.vision_preconnect { "1" } else { "0" },
            )
            .current_dir(workdir)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| {
                self.state = Status::Error;
                self.last_error = Some(format!("无法启动 {}：{error}", path.display()));
                error
            })?;
        let logs = Arc::clone(&self.logs);
        if let Some(stdout) = child.stdout.take() {
            spawn_log_reader("stdout", stdout, Arc::clone(&logs), on_core_exit(&child));
        }
        if let Some(stderr) = child.stderr.take() {
            spawn_log_reader("stderr", stderr, logs, || {});
        }
        self.path = Some(path);
        self.child = Some(child);
        self.controller = Some(controller);
        self.overview = Default::default();
        self.runtime_file = runtime_file;
        self.bridge = bridge;
        self.last_error = None;
        self.state = Status::Running;
        Ok(())
    }

    pub async fn stop(&mut self) -> Result<(), Error> {
        self.cancel_probes();
        #[cfg(windows)]
        if let Some(lease) = self.lease.take() {
            lease.close().await;
        }
        if let Some(child) = self.child.as_mut() {
            if child.try_wait()?.is_none() {
                child
                    .kill()
                    .map_err(|e| anyhow::anyhow!("停止 meow 失败：{e}"))?;
                child
                    .wait()
                    .map_err(|e| anyhow::anyhow!("等待 meow 退出失败：{e}"))?;
            }
            #[cfg(windows)]
            recover_dns(Some(child.id()));
            self.child = None;
        }
        self.last_error = None;
        self.runtime_file = None;
        self.bridge = None;
        self.controller = None;
        self.state = Status::Stopped;
        Ok(())
    }

    pub fn status(&mut self) -> Status {
        #[cfg(windows)]
        if self.lease.as_ref().is_some_and(|lease| !lease.alive()) {
            self.state = Status::Error;
            self.last_error = Some("TUN 服务连接已断开，请检查网络保护状态".into());
        }
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(None) => Status::Running,
                Ok(Some(exit)) => {
                    #[cfg(windows)]
                    recover_dns(Some(child.id()));
                    self.child = None;
                    self.controller = None;
                    self.runtime_file = None;
                    self.bridge = None;
                    self.state = Status::Error;
                    self.last_error = Some(format!("meow 内核已退出：{exit}"));
                    self.state.clone()
                }
                Err(error) => {
                    self.state = Status::Error;
                    self.last_error = Some(error.to_string());
                    self.state.clone()
                }
            }
        } else {
            self.state.clone()
        }
    }

    pub(crate) fn probe_session(&self) -> tokio::sync::watch::Receiver<()> {
        self.probes.subscribe()
    }

    pub(crate) fn cancel_probes(&self) {
        self.probes.send_replace(());
    }

    pub fn controller(&mut self) -> Option<reqwest::Client> {
        if self.status() != Status::Running {
            return None;
        }
        self.controller.clone()
    }

    pub fn error(&self) -> Option<String> {
        self.last_error.clone()
    }
    pub fn path(&self) -> Option<PathBuf> {
        self.path.clone()
    }
    pub fn logs(&self) -> Vec<String> {
        self.log_snapshot(None).lines.unwrap_or_default()
    }
    pub fn log_snapshot(&self, since: Option<u64>) -> LogSnapshot {
        let buffer = self.logs.lock().unwrap_or_else(|e| e.into_inner());
        let retained = buffer.lines.len();
        // A clear increments revision too, so a cursor predating it cannot fall
        // within the retained suffix. Lagging clients receive a fresh snapshot.
        let delta = since
            .and_then(|cursor| buffer.revision.checked_sub(cursor))
            .filter(|&n| n <= retained as u64);
        let start = retained - delta.unwrap_or(retained as u64) as usize;
        LogSnapshot {
            revision: buffer.revision,
            append: delta.is_some(),
            retained,
            lines: (delta != Some(0)).then(|| buffer.lines.range(start..).cloned().collect()),
        }
    }
    pub fn clear_logs(&self) {
        if let Ok(mut logs) = self.logs.lock() {
            logs.clear();
        }
    }
}

fn read_log_line(reader: &mut impl BufRead, pending: &mut Vec<u8>) -> std::io::Result<usize> {
    use std::io::Read;
    pending.clear();
    let n = reader
        .by_ref()
        .take(MAX_LOG_BYTES)
        .read_until(b'\n', pending)?;
    if n as u64 == MAX_LOG_BYTES && pending.last() != Some(&b'\n') {
        reader.skip_until(b'\n')?;
        pending.extend_from_slice(b" ...");
    }
    Ok(n)
}

// The tray can run without WebView polling status. Reuse the stdout reader
// after EOF, and verify process termination before touching its DNS records.
fn on_core_exit(_child: &Child) -> impl FnOnce() + Send + 'static {
    #[cfg(windows)]
    let process = {
        use std::os::windows::io::AsHandle;
        (_child.id(), _child.as_handle().try_clone_to_owned())
    };
    move || {
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::{
                Foundation::WAIT_OBJECT_0,
                System::Threading::{WaitForSingleObject, INFINITE},
            };
            if let (pid, Ok(handle)) = process {
                // SAFETY: the cloned process handle stays owned for the wait.
                if unsafe { WaitForSingleObject(handle.as_raw_handle(), INFINITE) } == WAIT_OBJECT_0
                {
                    recover_dns(Some(pid));
                }
            }
        }
    }
}

fn spawn_log_reader<R: std::io::Read + Send + 'static>(
    stream: &'static str,
    reader: R,
    logs: Arc<Mutex<LogBuffer>>,
    on_end: impl FnOnce() + Send + 'static,
) {
    thread::spawn(move || {
        let mut reader = BufReader::new(reader);
        let mut pending = Vec::new();
        loop {
            match read_log_line(&mut reader, &mut pending) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    while matches!(pending.last(), Some(b'\n' | b'\r')) {
                        pending.pop();
                    }
                    let line = String::from_utf8_lossy(&pending);
                    if let Ok(mut buffer) = logs.lock() {
                        buffer.push(format!("[{stream}] {line}"));
                    }
                }
            }
        }
        on_end();
    });
}

impl Default for MeowCore {
    fn default() -> Self {
        Self::new()
    }
}
impl Drop for MeowCore {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
            #[cfg(windows)]
            recover_dns(Some(child.id()));
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Stopped,
    Running,
    Error,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "Requires administrator access and the pinned wintun.dll beside the test executable"]
    async fn dns_recovery_on_disposable_adapter() {
        use crate::dns_recovery::{journal, recover, Adapter};
        use windows::Win32::NetworkManagement::IpHelper::{
            ConvertInterfaceIndexToLuid, ConvertInterfaceLuidToGuid,
        };
        let reservation = Arc::new(crate::wintun::Reservation::default());
        let name = format!("MeowDnsTest{}", std::process::id());
        let exe = std::env::current_exe().unwrap();
        let index = reservation
            .ensure(name.clone(), exe.with_file_name("wintun.dll"))
            .await
            .unwrap();
        let mut luid = Default::default();
        let mut guid = Default::default();
        unsafe {
            ConvertInterfaceIndexToLuid(index, &mut luid).ok().unwrap();
            ConvertInterfaceLuidToGuid(&luid, &mut guid).ok().unwrap();
        }
        assert_eq!(reservation.owned_index(&name), Some(index));
        let v4 = Adapter {
            id: guid.to_u128(),
            v6: false,
        };
        let v6 = Adapter { v6: true, ..v4 };
        let key = journal().unwrap();
        for adapter in [v4, v6] {
            assert!(key.get_raw_value(adapter.name()).is_err());
        }
        struct Cleanup([Adapter; 2]);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                for a in self.0 {
                    let _ = journal().unwrap().delete_value(a.name());
                }
            }
        }
        let cleanup = Cleanup([v4, v6]);
        for (original, external_edit) in [("", false), ("192.0.2.1,192.0.2.2", false), ("", true)] {
            let mut core = MeowCore::new();
            // An isolated idle child gives the supervisor a real Windows process handle.
            core.child = Some(
                Command::new("powershell.exe")
                    .args([
                        "-NoProfile",
                        "-NonInteractive",
                        "-Command",
                        "Start-Sleep -Seconds 60",
                    ])
                    .creation_flags(CREATE_NO_WINDOW)
                    .stdout(Stdio::piped())
                    .spawn()
                    .unwrap(),
            );
            let pid = core.child.as_ref().unwrap().id();
            v4.write(original).unwrap();
            v6.write("2001:db8::1").unwrap();
            for adapter in [v4, v6] {
                let previous = adapter.read().unwrap();
                key.set_value(adapter.name(), &format!("{pid}:0|{previous}"))
                    .unwrap();
                adapter.write(adapter.loopback()).unwrap();
            }
            recover(Some(pid)).unwrap();
            assert_eq!(v4.read().unwrap(), v4.loopback());
            assert_eq!(v6.read().unwrap(), v6.loopback());
            if external_edit {
                v4.write("192.0.2.3").unwrap();
            }
            if original.is_empty() && !external_edit {
                let child = core.child.as_mut().unwrap();
                let output = child.stdout.take().unwrap();
                spawn_log_reader(
                    "stdout",
                    output,
                    Arc::clone(&core.logs),
                    on_core_exit(child),
                );
                child.kill().unwrap();
                // No status(), stop() or UI calls while waiting for recovery.
                for _ in 0..100 {
                    if key.get_raw_value(v4.name()).is_err()
                        && key.get_raw_value(v6.name()).is_err()
                    {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
            } else {
                core.stop().await.unwrap();
            }
            assert_eq!(
                v4.read().unwrap(),
                if external_edit { "192.0.2.3" } else { original }
            );
            assert_eq!(v6.read().unwrap(), "2001:db8::1");
            for adapter in [v4, v6] {
                assert!(key.get_raw_value(adapter.name()).is_err());
            }
        }
        drop(cleanup);
        reservation.release().await;
    }

    #[test]
    fn long_lines_are_bounded_without_losing_the_next_entry() {
        let input = format!("{}\nnext\n", "x".repeat(100_000));
        let mut reader = input.as_bytes();
        let mut line = Vec::new();
        read_log_line(&mut reader, &mut line).unwrap();
        assert_eq!(line.len(), MAX_LOG_BYTES as usize + 4);
        read_log_line(&mut reader, &mut line).unwrap();
        assert_eq!(line, b"next\n");
    }

    #[test]
    fn log_cursor_handles_updates_clear_and_overflow() {
        let core = MeowCore::new();
        let push = |line: &str| core.logs.lock().unwrap().push(line.into());
        push("one");
        let initial = core.log_snapshot(None);
        assert_eq!(initial.lines.unwrap(), ["one"]);
        assert!(core.log_snapshot(Some(initial.revision)).lines.is_none());
        push("two");
        let next = core.log_snapshot(Some(initial.revision));
        assert!(next.append);
        assert_eq!(next.lines.unwrap(), ["two"]);
        core.clear_logs();
        push("three");
        let reset = core.log_snapshot(Some(next.revision));
        assert!(!reset.append);
        assert_eq!(reset.lines.unwrap(), ["three"]);
        for _ in 0..=MAX_LOG_LINES {
            push("new");
        }
        let stale = core.log_snapshot(Some(reset.revision));
        assert!(!stale.append);
        assert_eq!(stale.lines.unwrap().len(), MAX_LOG_LINES);
        assert_eq!(core.logs().len(), MAX_LOG_LINES);
    }
}
