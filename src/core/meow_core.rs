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

/// Clash Meow 对真实 meow-rs 运行时的生命周期边界。
/// meow-app 以 `meow.exe -f config.yaml` 进程形式提供内核。
pub struct MeowCore {
    state: Status,
    path: Option<PathBuf>,
    child: Option<Child>,
    runtime_file: Option<crate::app_routing::RuntimeFile>,
    last_error: Option<String>,
    logs: Arc<Mutex<VecDeque<String>>>,
}

impl MeowCore {
    pub fn new() -> Self {
        Self {
            state: Status::Stopped,
            path: None,
            child: None,
            runtime_file: None,
            last_error: None,
            logs: Arc::new(Mutex::new(VecDeque::new())),
        }
    }

    pub async fn start(&mut self, config: &Config, config_path: &Path) -> Result<(), Error> {
        if let Some(child) = self.child.as_mut() {
            if child.try_wait()?.is_none() {
                self.state = Status::Running;
                return Ok(());
            }
            self.child = None;
        }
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
        let runtime_file = crate::app_routing::RuntimeFile::prepare(config, config_path)?;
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
            spawn_log_reader("stdout", stdout, Arc::clone(&logs));
        }
        if let Some(stderr) = child.stderr.take() {
            spawn_log_reader("stderr", stderr, logs);
        }
        self.path = Some(path);
        self.child = Some(child);
        self.runtime_file = runtime_file;
        self.last_error = None;
        self.state = Status::Running;
        Ok(())
    }

    pub async fn stop(&mut self) -> Result<(), Error> {
        if let Some(child) = self.child.as_mut() {
            if child.try_wait()?.is_none() {
                child
                    .kill()
                    .map_err(|e| anyhow::anyhow!("停止 meow 失败：{e}"))?;
                child
                    .wait()
                    .map_err(|e| anyhow::anyhow!("等待 meow 退出失败：{e}"))?;
            }
            self.child = None;
        }
        self.last_error = None;
        self.runtime_file = None;
        self.state = Status::Stopped;
        Ok(())
    }

    pub fn status(&mut self) -> Status {
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(None) => Status::Running,
                Ok(Some(exit)) => {
                    self.child = None;
                    self.runtime_file = None;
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

    pub fn error(&self) -> Option<String> {
        self.last_error.clone()
    }
    pub fn path(&self) -> Option<PathBuf> {
        self.path.clone()
    }
    pub fn logs(&self) -> Vec<String> {
        self.logs
            .lock()
            .map(|v| v.iter().cloned().collect())
            .unwrap_or_default()
    }
    pub fn clear_logs(&self) {
        if let Ok(mut logs) = self.logs.lock() {
            logs.clear();
        }
    }
}

fn spawn_log_reader<R: std::io::Read + Send + 'static>(
    stream: &'static str,
    reader: R,
    logs: Arc<Mutex<VecDeque<String>>>,
) {
    thread::spawn(move || {
        let mut reader = BufReader::new(reader);
        let mut pending = Vec::new();
        loop {
            pending.clear();
            match reader.read_until(b'\n', &mut pending) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    while matches!(pending.last(), Some(b'\n' | b'\r')) {
                        pending.pop();
                    }
                    let line = String::from_utf8_lossy(&pending);
                    if let Ok(mut buffer) = logs.lock() {
                        buffer.push_back(format!("[{stream}] {line}"));
                        while buffer.len() > MAX_LOG_LINES {
                            buffer.pop_front();
                        }
                    }
                }
            }
        }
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
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Stopped,
    Running,
    Error,
}
