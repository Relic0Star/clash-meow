//! Windows service registration and local IPC security.
use super::NAME;
use anyhow::{ensure, Result};
use sha2::{Digest, Sha256};
use std::{
    ffi::{OsStr, OsString},
    fs, io,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};
use windows_service::{
    service::*,
    service_manager::{ServiceManager, ServiceManagerAccess as Access},
};
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization::*, *},
    Storage::FileSystem::*,
    System::{JobObjects::*, Pipes::*, Threading::*},
    UI::Shell::*,
};

const KERNEL: &str = "71DD5B267AD592CD344639B7B6B365DC26BB2F4ED1882A59DAA616106B256BE1";
const DRIVER: &str = "E5DA8447DC2C320EDC0FC52FA01885C103DE8C118481F683643CACC3220DAFCE";
const HOST: &str = "ClashMeowService.exe";

pub(crate) fn matches_bundle(pair: &str) -> bool {
    pair.split_once(':') == Some((KERNEL, DRIVER))
}

#[test]
fn package_check_requires_both_compiled_service_pins() {
    assert!(matches_bundle(&format!("{KERNEL}:{DRIVER}")));
    for wrong in [
        format!("{KERNEL}:{KERNEL}"),
        format!("{DRIVER}:{DRIVER}"),
        format!("{DRIVER}:{KERNEL}"),
        format!("{KERNEL}:{DRIVER}:extra"),
        KERNEL.to_owned(),
    ] {
        assert!(!matches_bundle(&wrong));
    }
}

fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}
fn check(b: i32) -> io::Result<()> {
    if b == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
fn root() -> Result<PathBuf> {
    let mut buf = [0u16; 260];
    ensure!(
        unsafe {
            SHGetFolderPathW(
                null_mut(),
                CSIDL_PROGRAM_FILES as i32,
                null_mut(),
                0,
                buf.as_mut_ptr(),
            )
        } == 0
    );
    let path = PathBuf::from(OsString::from_wide(
        &buf[..buf.iter().position(|c| *c == 0).unwrap()],
    ));
    ensure!(path.is_absolute());
    Ok(path.join("Clash Meow TUN Service"))
}
pub(super) fn owner() -> Result<String> {
    unsafe {
        let mut handle = null_mut();
        check(OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY,
            &mut handle,
        ))?;
        let token = OwnedHandle::from_raw_handle(handle);
        let mut data = [0usize; 128];
        let mut size = 0;
        check(GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            data.as_mut_ptr().cast(),
            std::mem::size_of_val(&data) as u32,
            &mut size,
        ))?;
        let sid = (*(data.as_ptr() as *const TOKEN_USER)).User.Sid;
        let mut p = null_mut();
        check(ConvertSidToStringSidW(sid, &mut p))?;
        let result = windows::core::PCWSTR(p).to_string();
        LocalFree(p.cast());
        Ok(result?)
    }
}
fn valid_sid(s: &str) -> bool {
    s.starts_with("S-1-")
        && s.len() < 185
        && s[4..]
            .split('-')
            .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}
struct Security(SECURITY_ATTRIBUTES);
impl Security {
    fn new(descriptor: &str) -> Result<Self> {
        let mut sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as _,
            ..Default::default()
        };
        unsafe {
            check(ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide(descriptor).as_ptr(),
                1,
                &mut sa.lpSecurityDescriptor,
                null_mut(),
            ))?;
        }
        Ok(Self(sa))
    }
}
impl Drop for Security {
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0.lpSecurityDescriptor);
        }
    }
}

pub(super) fn server(sid: &str, pipe: &str) -> Result<NamedPipeServer> {
    ensure!(valid_sid(sid));
    // Only one instance, created by this service before it announces readiness.
    // Clients cannot add another instance, remote connections are refused.
    let mut sa = Security::new(&format!("D:P(A;;GA;;;SY)(A;;GRGW;;;{sid})"))?;
    Ok(unsafe {
        ServerOptions::new()
            .first_pipe_instance(true)
            .max_instances(1)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(
                pipe,
                (&mut sa.0 as *mut SECURITY_ATTRIBUTES).cast(),
            )?
    })
}
pub(super) fn connect(pipe: &str, pid: u32) -> Result<NamedPipeClient> {
    let client = ClientOptions::new()
        .security_qos_flags(SECURITY_IDENTIFICATION | SECURITY_SQOS_PRESENT)
        .open(pipe)?;
    let mut server = 0;
    unsafe {
        check(GetNamedPipeServerProcessId(
            client.as_raw_handle(),
            &mut server,
        ))?;
    }
    ensure!(pid != 0 && server == pid);
    Ok(client)
}
pub(super) fn state() -> Option<ServiceStatus> {
    let manager = ServiceManager::local_computer(None::<&str>, Access::CONNECT).ok()?;
    manager
        .open_service(NAME, ServiceAccess::QUERY_STATUS)
        .ok()?
        .query_status()
        .ok()
}
pub(super) fn pid() -> Option<u32> {
    state()
        .filter(|s| s.current_state == ServiceState::Running)?
        .process_id
}
fn elevate(install: bool, sid: &str) -> Result<()> {
    let exe = wide(std::env::current_exe()?);
    let params = wide(format!(
        "--service-action {} --service-owner {sid}",
        if install { "install" } else { "remove" }
    ));
    let verb = wide("runas");
    unsafe {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as _,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            lpVerb: verb.as_ptr(),
            lpFile: exe.as_ptr(),
            lpParameters: params.as_ptr(),
            nShow: 0,
            ..Default::default()
        };
        check(ShellExecuteExW(&mut info))?;
        ensure!(!info.hProcess.is_null());
        let process = OwnedHandle::from_raw_handle(info.hProcess);
        ensure!(WaitForSingleObject(process.as_raw_handle(), 90000) == WAIT_OBJECT_0);
        let mut code = 1;
        check(GetExitCodeProcess(process.as_raw_handle(), &mut code))?;
        ensure!(code == 0);
    }
    Ok(())
}
fn wait(service: &Service, state: ServiceState) -> Result<()> {
    let until = Instant::now() + Duration::from_secs(18);
    while service.query_status()?.current_state != state {
        ensure!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(120));
    }
    Ok(())
}
fn pinned(path: &Path, expected: &str) -> Result<Vec<u8>> {
    let bytes = fs::read(path)?;
    ensure!(
        format!("{:X}", Sha256::digest(&bytes)) == expected,
        "安装包中的内核或驱动与当前版本不一致"
    );
    Ok(bytes)
}
pub(super) fn verify_worker() -> Result<()> {
    let dir = root()?;
    ensure!(std::env::current_exe()? == dir.join(HOST));
    pinned(&dir.join("meow.exe"), KERNEL)?;
    pinned(&dir.join("wintun.dll"), DRIVER)?;
    Ok(())
}
pub(crate) fn manage(install: bool, owner_arg: Option<String>) -> Result<()> {
    let sid = if super::elevated() {
        owner_arg.unwrap_or(owner()?)
    } else {
        owner()?
    };
    ensure!(valid_sid(&sid));
    if !super::elevated() {
        return elevate(install, &sid);
    }
    let root = root()?;
    let host = root.join(HOST);
    let manager =
        ServiceManager::local_computer(None::<&str>, Access::CONNECT | Access::CREATE_SERVICE)?;
    let rights = ServiceAccess::QUERY_STATUS
        | ServiceAccess::QUERY_CONFIG
        | ServiceAccess::START
        | ServiceAccess::STOP
        | ServiceAccess::DELETE
        | ServiceAccess::CHANGE_CONFIG;
    let source = std::env::current_exe()?;
    let files = if install {
        Some([
            fs::read(&source)?,
            pinned(&source.with_file_name("meow.exe"), KERNEL)?,
            pinned(&source.with_file_name("wintun.dll"), DRIVER)?,
        ])
    } else {
        None
    };
    let service = match manager.open_service(NAME, rights) {
        Ok(service) => {
            let config = service.query_config()?;
            let cmd = config.executable_path.to_string_lossy();
            ensure!(cmd.starts_with(&format!("\"{}\" --tun-worker ", host.display())));
            ensure!(fs::symlink_metadata(&root)?.is_dir());
            if service.query_status()?.current_state != ServiceState::Stopped {
                service.stop()?;
                wait(&service, ServiceState::Stopped)?;
            }
            Some(service)
        }
        Err(windows_service::Error::Winapi(e))
            if e.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32) =>
        {
            None
        }
        Err(e) => return Err(e.into()),
    };
    let names = [HOST, "meow.exe", "wintun.dll"];
    let Some(files) = files else {
        if let Some(service) = service {
            service.delete()?;
            drop(service);
            for name in names {
                let file = root.join(name);
                if file.is_file() {
                    fs::remove_file(file)?;
                }
            }
            // Never recursively delete an installation path.
            let _ = fs::remove_dir(&root);
        }
        return Ok(());
    };
    if service.is_none() {
        let sa = Security::new("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)")?;
        unsafe {
            check(CreateDirectoryW(wide(&root).as_ptr(), &sa.0))?;
        }
    }
    let result = (|| -> Result<()> {
        for (name, bytes) in names.iter().zip(files) {
            let file = root.join(name);
            if file.exists() {
                ensure!(fs::symlink_metadata(&file)?.is_file());
            }
            crate::profile_store::ProfileStore::write_atomic(&file, &bytes)
                .map_err(anyhow::Error::msg)?;
        }
        let info = ServiceInfo {
            name: NAME.into(),
            display_name: "Clash Meow TUN Service".into(),
            service_type: ServiceType::OWN_PROCESS,
            start_type: ServiceStartType::AutoStart,
            error_control: ServiceErrorControl::Normal,
            executable_path: host,
            launch_arguments: vec!["--tun-worker".into(), sid.into()],
            dependencies: vec![],
            account_name: None,
            account_password: None,
        };
        let installed = match &service {
            Some(s) => {
                s.change_config(&info)?;
                None
            }
            None => Some(manager.create_service(&info, rights)?),
        };
        let svc = service.as_ref().or(installed.as_ref()).unwrap();
        svc.set_description("Clash Meow virtual network adapter and session protection")?;
        if let Err(e) = svc
            .start::<&str>(&[])
            .map_err(anyhow::Error::from)
            .and_then(|_| wait(svc, ServiceState::Running))
        {
            if installed.is_some() {
                let _ = svc.delete();
            }
            return Err(e);
        }
        Ok(())
    })();
    if result.is_err() && service.is_none() && state().is_none() {
        for name in names {
            let _ = fs::remove_file(root.join(name));
        }
        let _ = fs::remove_dir(&root);
    }
    result
}

// A service crash must not leave an orphaned privileged kernel or adapter.
pub(crate) fn job(child: &std::process::Child) -> Result<OwnedHandle> {
    unsafe {
        let raw = CreateJobObjectW(null(), null());
        ensure!(!raw.is_null());
        let handle = OwnedHandle::from_raw_handle(raw);
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        check(SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&info) as u32,
        ))?;
        check(AssignProcessToJobObject(raw, child.as_raw_handle()))?;
        Ok(handle)
    }
}

// Ensure a different local listener cannot collect a privileged bearer token.
pub(crate) fn owns_listener(pid: u32, port: u16) -> bool {
    use windows::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
    };
    let mut size = 0;
    unsafe {
        GetExtendedTcpTable(None, &mut size, false, 2, TCP_TABLE_OWNER_PID_LISTENER, 0);
    }
    if !(4..=32 * 1024 * 1024).contains(&size) {
        return false;
    }
    let mut buffer = vec![0u32; (size as usize).div_ceil(4)];
    if unsafe {
        GetExtendedTcpTable(
            Some(buffer.as_mut_ptr().cast()),
            &mut size,
            false,
            2,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    } != 0
    {
        return false;
    }
    let count = buffer[0] as usize;
    if count > (buffer.len() * 4 - 4) / std::mem::size_of::<MIB_TCPROW_OWNER_PID>() {
        return false;
    }
    // The variable-length table contains one DWORD followed by DWORD-aligned rows.
    let rows = unsafe {
        std::slice::from_raw_parts(buffer.as_ptr().add(1).cast::<MIB_TCPROW_OWNER_PID>(), count)
    };
    rows.iter().any(|r| {
        r.dwOwningPid == pid
            && r.dwLocalAddr == u32::from_ne_bytes([127, 0, 0, 1])
            && u16::from_be(r.dwLocalPort as u16) == port
    })
}
