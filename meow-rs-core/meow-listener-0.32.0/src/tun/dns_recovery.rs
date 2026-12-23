//! Windows DNS journal shared by the TUN listener and its process supervisor.
//! Only a privileged writer can create records. No paths or commands are read
//! from a subscription, temporary directory, or network interface alias.
use libloading::os::windows::{Library, LOAD_LIBRARY_SEARCH_SYSTEM32};
use std::{io, net::IpAddr, ptr};
use windows_sys::{
    core::GUID,
    Win32::{
        Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0},
        NetworkManagement::IpHelper::{
            DNS_INTERFACE_SETTINGS, DNS_INTERFACE_SETTINGS_VERSION1, DNS_SETTING_IPV6,
            DNS_SETTING_NAMESERVER,
        },
        System::Threading::{
            CreateMutexW, OpenProcess, ReleaseMutex, WaitForSingleObject, PROCESS_SYNCHRONIZE,
        },
    },
};
use winreg::{enums::*, RegKey};

const JOURNAL: &str = r"SOFTWARE\Clash Meow\DnsRecoveryV1";

struct Lock(HANDLE);
impl Drop for Lock {
    fn drop(&mut self) {
        // SAFETY: acquired and released on the same synchronous thread.
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}

pub(crate) fn locked<T>(f: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    let name: Vec<_> = "Global\\ClashMeowDnsRecoveryV1\0".encode_utf16().collect();
    // SAFETY: the name outlives the call; the handle is closed on all paths.
    unsafe {
        let h = CreateMutexW(ptr::null(), 0, name.as_ptr());
        if h.is_null() {
            return Err(io::Error::last_os_error());
        }
        if !matches!(WaitForSingleObject(h, 5000), WAIT_OBJECT_0 | WAIT_ABANDONED) {
            CloseHandle(h);
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Windows DNS is busy",
            ));
        }
        let _guard = Lock(h);
        f()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Adapter {
    pub id: u128,
    pub v6: bool,
}

impl Adapter {
    pub fn loopback(self) -> &'static str {
        if self.v6 {
            "::1"
        } else {
            "127.0.0.1"
        }
    }
    pub fn name(self) -> String {
        format!("{:032x}-{}", self.id, if self.v6 { 6 } else { 4 })
    }
    fn parse(name: &str) -> Option<Self> {
        let (id, family) = name.split_once('-')?;
        if id.len() != 32 || !matches!(family, "4" | "6") {
            return None;
        }
        let adapter = Self {
            id: u128::from_str_radix(id, 16).ok()?,
            v6: family == "6",
        };
        (adapter.name() == name).then_some(adapter)
    }
    // Read the static override, not the DNS assigned by the current DHCP lease.
    pub fn read(self) -> io::Result<String> {
        let id = format!("{:032x}", self.id);
        let service = if self.v6 { "Tcpip6" } else { "Tcpip" };
        let path = format!(
            r"SYSTEM\CurrentControlSet\Services\{}\Parameters\Interfaces\{{{}-{}-{}-{}-{}}}",
            service,
            &id[..8],
            &id[8..12],
            &id[12..16],
            &id[16..20],
            &id[20..]
        );
        let key = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(path)?;
        let raw: String = match key.get_value("NameServer") {
            Ok(s) => s,
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e),
        };
        self.normalize(&raw)
    }
    pub fn normalize(self, raw: &str) -> io::Result<String> {
        let mut out = Vec::new();
        for token in raw.split([',', ';', ' ', '\t']).filter(|s| !s.is_empty()) {
            let ip = token.parse::<IpAddr>().map_err(io::Error::other)?;
            if ip.is_ipv6() != self.v6 {
                return Err(io::Error::other("DNS family mismatch"));
            }
            out.push(ip.to_string());
        }
        Ok(out.join(","))
    }
    pub fn write(self, servers: &str) -> io::Result<()> {
        type SetDns = unsafe extern "system" fn(GUID, *const DNS_INTERFACE_SETTINGS) -> u32;
        let mut value: Vec<_> = servers.encode_utf16().chain(Some(0)).collect();
        let settings = DNS_INTERFACE_SETTINGS {
            Version: DNS_INTERFACE_SETTINGS_VERSION1,
            Flags: u64::from(DNS_SETTING_NAMESERVER | if self.v6 { DNS_SETTING_IPV6 } else { 0 }),
            NameServer: value.as_mut_ptr(),
            ..Default::default()
        };
        // Resolve at runtime so a Windows build without this API can still
        // launch the client. Never fall back to resetting both families.
        // SAFETY: documented v1 ABI, system DLL and live NUL-terminated buffer.
        let result = unsafe {
            let dll = Library::load_with_flags("iphlpapi.dll", LOAD_LIBRARY_SEARCH_SYSTEM32)
                .map_err(io::Error::other)?;
            let set = dll
                .get::<SetDns>(b"SetInterfaceDnsSettings\0")
                .map_err(io::Error::other)?;
            set(GUID::from_u128(self.id), &settings)
        };
        if result != 0 {
            return Err(io::Error::from_raw_os_error(result as i32));
        }
        if self.read()? != servers {
            return Err(io::Error::other("Windows DNS readback mismatch"));
        }
        Ok(())
    }
}

pub(crate) fn flush() {
    // SAFETY: DnsFlushResolverCache takes no arguments and returns BOOL.
    unsafe {
        if let Ok(dll) = Library::load_with_flags("dnsapi.dll", LOAD_LIBRARY_SEARCH_SYSTEM32) {
            if let Ok(flush) =
                dll.get::<unsafe extern "system" fn() -> i32>(b"DnsFlushResolverCache\0")
            {
                flush();
            }
        }
    }
}

fn dead(pid: u32) -> bool {
    // A live owner, including one we cannot inspect, must keep its settings.
    // SAFETY: the process handle is only queried and then closed.
    unsafe {
        let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if h.is_null() {
            return io::Error::last_os_error().raw_os_error()
                == Some(ERROR_INVALID_PARAMETER as i32);
        }
        let exited = WaitForSingleObject(h, 0) == WAIT_OBJECT_0;
        CloseHandle(h);
        exited
    }
}

pub(crate) fn journal() -> io::Result<RegKey> {
    Ok(RegKey::predef(HKEY_LOCAL_MACHINE).create_subkey(JOURNAL)?.0)
}

// The original mode is encoded by an empty list (automatic) or the ordered
// static servers. Only undo a value still pointing exclusively to our listener.
fn restore_one(
    adapter: Adapter,
    saved: &str,
    current: io::Result<String>,
    write: impl FnOnce(&str) -> io::Result<()>,
) -> io::Result<()> {
    let saved = adapter.normalize(saved)?;
    if current? == adapter.loopback() && saved != adapter.loopback() {
        write(&saved)?;
    }
    Ok(())
}

pub(crate) fn restore(key: &RegKey, owner: &str) -> io::Result<()> {
    let mut failure = None;
    // Snapshot before deleting. Deletion during enumeration skips later entries.
    let entries = key.enum_values().collect::<io::Result<Vec<_>>>()?;
    for (name, _) in entries {
        let Some(adapter) = Adapter::parse(&name) else {
            continue;
        };
        let record: String = key.get_value(&name)?;
        let Some((token, saved)) = record.split_once('|') else {
            continue;
        };
        if token != owner {
            continue;
        }
        let attempt = || restore_one(adapter, saved, adapter.read(), |old| adapter.write(old));
        let result = attempt()
            .or_else(|_| {
                // Refresh the current value before retrying a transient failure.
                std::thread::sleep(std::time::Duration::from_millis(80));
                attempt()
            })
            .and_then(|()| key.delete_value(&name));
        if let Err(e) = result {
            // Keep unresolved records even if the adapter is currently absent.
            failure = Some(e);
        }
    }
    flush();
    failure.map_or(Ok(()), Err)
}

/// Called after a child exits and at privileged startup. Only recover sessions
/// whose kernel has exited. An ordinary launch with no journal does no writes.
pub(crate) fn recover(child: Option<u32>) -> io::Result<()> {
    let key = match RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(JOURNAL) {
        Ok(k) => k,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if key.enum_values().next().is_none() {
        return Ok(());
    }
    locked(|| {
        let mut owners = std::collections::BTreeSet::new();
        for row in key.enum_values() {
            let (name, _) = row?;
            let value: String = key.get_value(name)?;
            let Some((owner, _)) = value.split_once('|') else {
                continue;
            };
            let Some(pid) = owner
                .split_once(':')
                .and_then(|(n, _)| n.parse::<u32>().ok())
            else {
                continue;
            };
            if pid != 0 && child.is_none_or(|expected| pid == expected) && dead(pid) {
                owners.insert(owner.to_owned());
            }
        }
        let mut failure = None;
        for owner in owners {
            if let Err(e) = restore(&journal()?, &owner) {
                failure = Some(e);
            }
        }
        failure.map_or(Ok(()), Err)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dns_journal_auto_static_and_external_changes() {
        for v6 in [false, true] {
            let a = Adapter { id: 42, v6 };
            assert_eq!(Adapter::parse(&a.name()), Some(a));
            let list = if v6 {
                "2001:db8::2,2001:db8::1"
            } else {
                "192.0.2.2,192.0.2.1"
            };
            for saved in ["", list] {
                let mut writes = Vec::new();
                restore_one(a, saved, Ok(a.loopback().into()), |s| {
                    writes.push(s.to_owned());
                    Ok(())
                })
                .unwrap();
                assert_eq!(writes, [saved]);
                restore_one(a, saved, Ok(list.into()), |_| panic!("external edit")).unwrap();
                restore_one(a, a.loopback(), Ok(a.loopback().into()), |_| {
                    panic!("user loopback")
                })
                .unwrap();
            }
            assert!(restore_one(a, list, Err(io::Error::other("missing")), |_| panic!()).is_err());
            assert!(
                restore_one(a, list, Ok(a.loopback().into()), |_| Err(io::Error::other(
                    "failed"
                )))
                .is_err()
            );
            assert!(restore_one(a, "invalid", Ok(a.loopback().into()), |_| panic!()).is_err());
        }
        assert!(!dead(std::process::id()));
    }
}
