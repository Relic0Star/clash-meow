use crate::config::Config;
use std::{path::{Path, PathBuf}, process::{Child, Command, Stdio}, sync::{Arc, Mutex}};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Clone)]
pub struct CoreSupervisor { inner: Arc<Mutex<CoreState>> }
struct CoreState { path: Option<PathBuf>, child: Option<Child>, last_error: Option<String> }

impl CoreSupervisor {
    pub fn new(config: &Config, config_path: &Path) -> Self {
        let path = config.core_path.clone().map(PathBuf::from).or_else(|| std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("meow.exe"))).filter(|p| p.is_file()));
        let _ = config_path;
        Self { inner: Arc::new(Mutex::new(CoreState { path, child: None, last_error: None })) }
    }
    pub fn configured_path(&self) -> Option<PathBuf> { self.inner.lock().ok().and_then(|s| s.path.clone()) }
    pub fn configure_path(&self, path: Option<PathBuf>) {
        if let Ok(mut state) = self.inner.lock() { if state.child.is_none() { state.path = path; } }
    }
    pub fn start(&self, config_path: &Path) -> Result<String, String> {
        let mut state = self.inner.lock().map_err(|_| "核心状态锁损坏".to_owned())?;
        if let Some(child) = state.child.as_mut() { match child.try_wait() { Ok(None) => return Ok("核心已在运行".into()), Ok(Some(_)) => state.child = None, Err(e) => return Err(e.to_string()) } }
        let path = state.path.clone().ok_or_else(|| "未找到 meow.exe；请在配置中填写 core-path".to_owned())?;
        if !path.is_file() { return Err(format!("核心文件不存在：{}", path.display())); }
        let workdir = config_path.parent().unwrap_or_else(|| Path::new("."));
        let mut command = Command::new(&path);
        #[cfg(windows)]
        command.creation_flags(CREATE_NO_WINDOW);
        let child = command.arg("-f").arg(config_path).current_dir(workdir).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| format!("启动核心失败：{e}"))?;
        let pid = child.id(); state.child = Some(child); state.last_error = None; Ok(format!("meow-rs 已启动（PID {pid}）"))
    }
    pub fn stop(&self) -> Result<String, String> { let mut state=self.inner.lock().map_err(|_|"核心状态锁损坏".to_owned())?; if let Some(mut child)=state.child.take(){child.kill().map_err(|e|format!("停止核心失败：{e}"))?;let _=child.wait();Ok("meow-rs 已停止".into())}else{Ok("核心未运行".into())} }
    pub fn status(&self) -> (String, Option<String>) {
        let Ok(mut state)=self.inner.lock() else{return ("error".into(),Some("核心状态锁损坏".into()));};
        if let Some(child)=state.child.as_mut(){match child.try_wait(){Ok(None)=>("running".into(),None),Ok(Some(status))=>{state.child=None;("stopped".into(),Some(format!("核心已退出：{status}")))},Err(e)=>("error".into(),Some(e.to_string()))}}else if state.path.is_some(){("stopped".into(),state.last_error.clone())}else{("missing".to_owned(),Some("未配置 meow.exe".to_owned()))}
    }
}
impl Drop for CoreSupervisor { fn drop(&mut self){if Arc::strong_count(&self.inner)==1{let _=self.stop();}} }
