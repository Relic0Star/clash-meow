//! Called by Setup's temporary copy, before config loading or proxy initialization.
//! Older desktop releases map a close request to "hide"; their tray Quit command
//! restores proxy settings, releases TUN and reaps their own Meow child.
use std::{
    ffi::OsString,
    fs,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use windows::{
    core::{w, PWSTR},
    Win32::{
        Foundation::{CloseHandle, HWND, LPARAM, WAIT_OBJECT_0, WPARAM},
        System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject, PROCESS_NAME_WIN32,
            PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        },
        UI::WindowsAndMessaging::{
            FindWindowExW, GetWindowThreadProcessId, PostMessageW, WM_COMMAND,
        },
    },
};

const DENIED: i32 = 5;
const BUSY: i32 = 32;
fn image(pid: u32) -> Option<PathBuf> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 32768];
        let mut size = buf.len() as u32;
        let result = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut size,
        );
        let _ = CloseHandle(handle);
        result.ok()?;
        fs::canonicalize(OsString::from_wide(&buf[..size as usize])).ok()
    }
}
fn request_quit(hwnd: HWND, pid: u32) -> i32 {
    unsafe {
        let Ok(process) = OpenProcess(
            PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            pid,
        ) else {
            return DENIED;
        };
        let mut owner = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut owner));
        let result = if owner != pid {
            BUSY
        } else if PostMessageW(hwnd, WM_COMMAND, WPARAM(1002), LPARAM(0)).is_err() {
            DENIED
        } else if WaitForSingleObject(process, 45000) == WAIT_OBJECT_0 {
            0
        } else {
            BUSY
        };
        let _ = CloseHandle(process);
        result
    }
}
fn find_tray(expected: &Path) -> Option<(HWND, u32)> {
    let mut previous = HWND::default();
    while let Ok(hwnd) = unsafe {
        FindWindowExW(
            None,
            previous,
            w!("ClashMeowTrayWindow"),
            w!("ClashMeowTrayWindow"),
        )
    } {
        previous = hwnd;
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        if pid == 0 || pid == std::process::id() {
            continue;
        }
        if image(pid).is_some_and(|p| p.as_os_str().eq_ignore_ascii_case(expected.as_os_str())) {
            return Some((hwnd, pid));
        }
    }
    None
}

pub fn show_existing() -> bool {
    let Ok(exe) = std::env::current_exe().and_then(fs::canonicalize) else {
        return false;
    };
    let Some((hwnd, _)) = find_tray(&exe) else {
        return false;
    };
    unsafe { PostMessageW(hwnd, WM_COMMAND, WPARAM(1001), LPARAM(0)).is_ok() }
}

pub fn close_for_setup(target: &Path) -> i32 {
    let manager = target.join("clash-meow.exe");
    let Ok(expected) = fs::canonicalize(&manager) else {
        return if manager.exists() { DENIED } else { 0 };
    };
    if let Some((hwnd, pid)) = find_tray(&expected) {
        let code = request_quit(hwnd, pid);
        if code != 0 {
            return code;
        }
    }
    // Never terminate a process by filename. Wait for any final file locks,
    // including the child image, and stop Setup before copying if still busy.
    let until = Instant::now() + Duration::from_secs(4);
    for path in [manager, target.join("meow.exe"), target.join("wintun.dll")] {
        while path.exists() {
            match fs::OpenOptions::new().write(true).open(&path) {
                Ok(_) => break,
                Err(e) if e.raw_os_error() == Some(5) && Instant::now() >= until => return DENIED,
                Err(_) if Instant::now() >= until => return BUSY,
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        }
    }
    0
}
