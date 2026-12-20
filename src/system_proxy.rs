use serde::Serialize;

#[derive(Serialize)]
pub struct SystemProxyStatus {
    pub enabled: bool,
    pub managed: bool,
    pub server: Option<String>,
    pub pac: bool,
}

impl SystemProxyStatus {
    #[cfg(any(windows, test))]
    fn may_restore(&self) -> bool {
        self.managed || (!self.enabled && !self.pac)
    }
}

#[cfg(test)]
#[test]
fn automatic_restore_respects_other_proxies_and_pac() {
    let mut status = SystemProxyStatus {
        enabled: false,
        managed: false,
        server: None,
        pac: false,
    };
    assert!(status.may_restore());
    status.pac = true;
    assert!(!status.may_restore());
    status.enabled = true;
    assert!(!status.may_restore());
    status.pac = false;
    assert!(!status.may_restore());
    status.managed = true;
    assert!(status.may_restore());
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::io::{self, ErrorKind};
    use std::sync::Mutex;
    use winreg::{enums::*, RegKey, RegValue};

    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
    #[link(name = "wininet")]
    extern "system" {
        fn InternetSetOptionW(
            handle: *mut std::ffi::c_void,
            option: u32,
            data: *mut std::ffi::c_void,
            len: u32,
        ) -> i32;
    }

    struct Lease {
        server: String,
        previous: Vec<(&'static str, Option<RegValue<'static>>)>,
    }
    static SESSION: Mutex<Option<Lease>> = Mutex::new(None);

    fn notify() -> io::Result<()> {
        // INTERNET_OPTION_SETTINGS_CHANGED and INTERNET_OPTION_REFRESH.
        for option in [39, 37] {
            if unsafe { InternetSetOptionW(std::ptr::null_mut(), option, std::ptr::null_mut(), 0) }
                == 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }
    fn optional<T>(value: io::Result<T>) -> io::Result<Option<T>> {
        match value {
            Ok(v) => Ok(Some(v)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }
    fn read(key: &RegKey, lease: &Option<Lease>) -> io::Result<SystemProxyStatus> {
        let enabled = optional(key.get_value::<u32, _>("ProxyEnable"))?.unwrap_or(0) != 0;
        let server = optional(key.get_value::<String, _>("ProxyServer"))?;
        let pac =
            optional(key.get_value::<String, _>("AutoConfigURL"))?.is_some_and(|s| !s.is_empty());
        let managed = enabled
            && !pac
            && lease
                .as_ref()
                .is_some_and(|l| Some(&l.server) == server.as_ref());
        Ok(SystemProxyStatus {
            enabled,
            managed,
            server,
            pac,
        })
    }
    fn restore(key: &RegKey, lease: &Lease) -> io::Result<()> {
        for (name, value) in &lease.previous {
            if let Some(v) = value {
                key.set_raw_value(*name, v)?;
            } else {
                optional(key.delete_value(*name))?;
            }
        }
        notify()
    }
    pub fn status() -> io::Result<SystemProxyStatus> {
        let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey(KEY)?;
        let mut lease = SESSION.lock().unwrap();
        let state = read(&key, &lease)?;
        if !state.managed {
            *lease = None;
        }
        Ok(state)
    }
    pub fn enable(port: u16, take_over: bool) -> io::Result<SystemProxyStatus> {
        let key = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(KEY, KEY_QUERY_VALUE | KEY_SET_VALUE)?;
        let mut lease = SESSION.lock().unwrap();
        let state = read(&key, &lease)?;
        // Background restores must never take the proxy back from another app.
        if !take_over && !state.may_restore() {
            return Ok(state);
        }
        let server = format!("127.0.0.1:{port}");
        if state.managed && state.server.as_ref() == Some(&server) {
            return Ok(state);
        }
        if !state.managed {
            let previous = ["ProxyServer", "AutoConfigURL", "ProxyEnable"]
                .into_iter()
                .map(|name| Ok((name, optional(key.get_raw_value(name))?)))
                .collect::<io::Result<Vec<_>>>()?;
            *lease = Some(Lease {
                server: server.clone(),
                previous,
            });
        }
        lease.as_mut().unwrap().server = server.clone();
        let result = (|| {
            key.set_value("ProxyServer", &server)?;
            if state.pac {
                key.delete_value("AutoConfigURL")?;
            }
            key.set_value("ProxyEnable", &1u32)?;
            notify()?;
            let current = read(&key, &lease)?;
            if !current.managed {
                return Err(io::Error::other("Windows 代理设置已被其他程序更改"));
            }
            Ok(current)
        })();
        if result.is_err() {
            restore(&key, lease.as_ref().unwrap())?;
            *lease = None;
        }
        result
    }
    pub fn disable() -> io::Result<SystemProxyStatus> {
        let mut lease = SESSION.lock().unwrap();
        if lease.is_none() {
            return read(&RegKey::predef(HKEY_CURRENT_USER).open_subkey(KEY)?, &lease);
        }
        let key = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(KEY, KEY_QUERY_VALUE | KEY_SET_VALUE)?;
        if read(&key, &lease)?.managed {
            restore(&key, lease.as_ref().unwrap())?;
        }
        *lease = None;
        read(&key, &lease)
    }
}
#[cfg(windows)]
pub use platform::*;
#[cfg(not(windows))]
pub fn status() -> std::io::Result<SystemProxyStatus> {
    Ok(SystemProxyStatus {
        enabled: false,
        managed: false,
        server: None,
        pac: false,
    })
}
#[cfg(not(windows))]
pub fn enable(_: u16, _: bool) -> std::io::Result<SystemProxyStatus> {
    Err(std::io::Error::other("仅支持 Windows 系统代理"))
}
#[cfg(not(windows))]
pub fn disable() -> std::io::Result<SystemProxyStatus> {
    status()
}
