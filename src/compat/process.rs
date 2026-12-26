//! One supervised helper per active set of outbounds. Wait for Windows
//! process, route and stop notifications without polling healthy sessions.
use super::{
    routes::{Routes, Watch},
    BAD,
};
use crate::api::service::platform;
use anyhow::{ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::{
    io::{Cursor, Write},
    net::{TcpListener, UdpSocket},
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::Threading::{
        CreateEventW, SetEvent, WaitForMultipleObjects, WaitForSingleObject, INFINITE,
    },
};

const ARCHIVE: &[u8] = include_bytes!("../../target/compat/mihomo-windows-amd64-v1-v1.19.35.zip");
const HASH: &str = "91252A65F22B21FE9185872F38B58E793C994BD2A3749DF2327612C827EEF292";

pub(super) struct Image {
    // Keep a read-only share until every process using this image has exited.
    _locked: std::fs::File,
    dir: tempfile::TempDir,
}
impl Image {
    pub fn extract() -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let exe = dir.path().join("meow-compat.exe");
        let mut archive = zip::ZipArchive::new(Cursor::new(ARCHIVE))?;
        let mut entry = archive.by_name("mihomo-windows-amd64-v1.exe")?;
        ensure!(entry.size() == 61241856, BAD);
        let mut file = std::fs::File::create_new(&exe)?;
        std::io::copy(&mut entry, &mut file)?;
        drop(file);
        let mut image = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&exe)?;
        let mut hash = Sha256::new();
        std::io::copy(&mut image, &mut hash)?;
        ensure!(format!("{:X}", hash.finalize()) == HASH, BAD);
        Ok(Self {
            _locked: image,
            dir,
        })
    }
}

type Sockets = (TcpListener, UdpSocket);
pub(super) fn reserve() -> Result<Sockets> {
    // TCP and UDP have separate ephemeral port allocators on Windows.
    for _ in 0..16 {
        let tcp = TcpListener::bind(("127.0.0.1", 0))?;
        if let Ok(udp) = UdpSocket::bind(tcp.local_addr()?) {
            return Ok((tcp, udp));
        }
    }
    anyhow::bail!("无法为兼容节点分配本地端口")
}

fn owns_udp(pid: u32, port: u16) -> bool {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedUdpTable, MIB_UDPROW_OWNER_PID, UDP_TABLE_OWNER_PID,
    };
    let mut size = 0;
    // SAFETY: the first call only requests the buffer length. The second call
    // fills a DWORD-aligned buffer, with a DWORD count followed by DWORD rows.
    unsafe {
        GetExtendedUdpTable(
            std::ptr::null_mut(),
            &mut size,
            0,
            2,
            UDP_TABLE_OWNER_PID,
            0,
        )
    };
    if !(4..=32 * 1024 * 1024).contains(&size) {
        return false;
    }
    let mut buf = vec![0u32; (size as usize).div_ceil(4)];
    if unsafe {
        GetExtendedUdpTable(
            buf.as_mut_ptr().cast(),
            &mut size,
            0,
            2,
            UDP_TABLE_OWNER_PID,
            0,
        )
    } != 0
    {
        return false;
    }
    let count = buf[0] as usize;
    if count > (buf.len() * 4 - 4) / std::mem::size_of::<MIB_UDPROW_OWNER_PID>() {
        return false;
    }
    let rows = unsafe {
        std::slice::from_raw_parts(buf.as_ptr().add(1).cast::<MIB_UDPROW_OWNER_PID>(), count)
    };
    rows.iter().any(|row| {
        row.dwOwningPid == pid
            && row.dwLocalAddr == u32::from_ne_bytes([127, 0, 0, 1])
            && u16::from_be(row.dwLocalPort as u16) == port
    })
}

struct Running {
    child: Child,
    _job: OwnedHandle,
}
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Launch {
    image: Arc<Image>,
    work: tempfile::TempDir,
    data: Arc<Vec<u8>>,
    port: u16,
    stop: Arc<OwnedHandle>,
    state: Arc<AtomicU8>,
    routes: Routes,
}
const READY: u8 = 0;
const RETRY: u8 = 1;
const FAILED: u8 = 2;
impl Launch {
    fn stopping(&self, ms: u32) -> bool {
        // SAFETY: the manual reset event is held for the lifetime of the worker.
        unsafe { WaitForSingleObject(self.stop.as_raw_handle(), ms) != WAIT_TIMEOUT }
    }
    fn spawn(&self, sockets: Sockets) -> Result<Running> {
        let exe = self.image.dir.path().join("meow-compat.exe");
        let mut cmd = Command::new(exe);
        cmd.current_dir(self.work.path())
            .arg("-d")
            .arg(self.work.path())
            .args(["-f", "-"])
            .creation_flags(0x08000000)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for k in [
            "SystemRoot",
            "WINDIR",
            "TEMP",
            "TMP",
            "USERPROFILE",
            "LOCALAPPDATA",
            "ProgramData",
        ] {
            if let Some(v) = std::env::var_os(k) {
                cmd.env(k, v);
            }
        }
        drop(sockets);
        let mut child = cmd.spawn().context(BAD)?;
        let job = match platform::job(&child) {
            Ok(job) => job,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
        };
        let mut running = Running { child, _job: job };
        let mut input = running.child.stdin.take().context(BAD)?;
        let data = self.data.clone();
        // A stuck child must not hold up shutdown while writing a large profile.
        let writer = thread::Builder::new()
            .name("compat-input".into())
            .spawn(move || input.write_all(&data))?;
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            ensure!(
                running.child.try_wait()?.is_none() && Instant::now() < deadline,
                BAD
            );
            let pid = running.child.id();
            if writer.is_finished()
                && platform::owns_listener(pid, self.port)
                && owns_udp(pid, self.port)
            {
                writer
                    .join()
                    .map_err(|_| anyhow::anyhow!(BAD))?
                    .context(BAD)?;
                return Ok(running);
            }
            ensure!(!self.stopping(10), BAD);
        }
    }
    fn restart(&self) -> Result<Running> {
        let addr = ("127.0.0.1", self.port);
        self.spawn((TcpListener::bind(addr)?, UdpSocket::bind(addr)?))
    }
    fn monitor(mut self, mut child: Running) {
        let mut retries = 0;
        let network = self.routes.external().then(Watch::subscribe).flatten();
        let mut started = Instant::now();
        loop {
            let handles = [
                self.stop.as_raw_handle(),
                child.child.as_raw_handle(),
                network.as_ref().map_or(std::ptr::null_mut(), Watch::handle),
            ];
            let count = if network.is_some() { 3 } else { 2 };
            // SAFETY: all handles remain owned throughout the wait. Stop has
            // priority when a planned shutdown races with the process exit.
            let reason = unsafe { WaitForMultipleObjects(count, handles.as_ptr(), 0, INFINITE) };
            let rebind = reason == WAIT_OBJECT_0 + 2;
            if rebind {
                // Let transient route withdrawals settle. Recreating a TUN or
                // changing an unrelated route normally needs no action at all.
                if self.stopping(150) {
                    return;
                }
                if !self.routes.refresh(&mut self.data) {
                    continue;
                }
            } else if reason != WAIT_OBJECT_0 + 1 {
                if reason != WAIT_OBJECT_0 {
                    self.state.store(FAILED, Ordering::Release);
                }
                return;
            }
            self.state.store(RETRY, Ordering::Release);
            drop(child);
            if rebind {
                if let Ok(next) = self.restart() {
                    child = next;
                    started = Instant::now();
                    self.state.store(READY, Ordering::Release);
                    continue;
                }
            }
            if started.elapsed() >= Duration::from_secs(60) {
                retries = 0
            }
            loop {
                // Preserve port and identities so Meow need not restart or
                // touch the TUN adapter. Bound retries for persistent failures.
                let Some(&delay) = [60, 180, 500, 1500, 4000, 10000].get(retries) else {
                    self.state.store(FAILED, Ordering::Release);
                    return;
                };
                if self.stopping(delay) {
                    return;
                }
                retries += 1;
                if let Ok(next) = self.restart() {
                    child = next;
                    started = Instant::now();
                    self.state.store(READY, Ordering::Release);
                    break;
                }
            }
        }
    }
}

pub(super) struct Worker {
    stop: Arc<OwnedHandle>,
    state: Arc<AtomicU8>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Worker {
    pub fn start(image: Arc<Image>, mut doc: serde_json::Value, sockets: Sockets) -> Result<Self> {
        // SAFETY: an anonymous event owned by the manager, never inherited.
        let handle = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        ensure!(!handle.is_null(), BAD);
        let stop = Arc::new(unsafe { OwnedHandle::from_raw_handle(handle) });
        let state = Arc::new(AtomicU8::new(READY));
        let mut routes = Routes::new(&doc);
        routes.initialize(&mut doc);
        let data = Arc::new(serde_json::to_vec(&doc)?);
        drop(doc);
        let launch = Launch {
            image,
            work: tempfile::tempdir()?,
            port: sockets.0.local_addr()?.port(),
            data,
            routes,
            stop: stop.clone(),
            state: state.clone(),
        };
        let running = launch.spawn(sockets)?;
        let thread = thread::Builder::new()
            .name("compat-monitor".into())
            .spawn(move || launch.monitor(running))?;
        Ok(Self {
            stop,
            state,
            thread: Some(thread),
        })
    }
    pub fn warning(&self) -> Option<&'static str> {
        match self.state.load(Ordering::Acquire) {
            READY if self.thread.as_ref().is_some_and(|t| !t.is_finished()) => None,
            RETRY => Some("正在恢复 TUIC、SSR 和 Hysteria 1 节点"),
            _ => Some("兼容进程未能恢复，请重启内核"),
        }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        // SAFETY: stop remains alive until after the monitor and child exit.
        unsafe {
            SetEvent(self.stop.as_raw_handle());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
