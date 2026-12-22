//! A local user choice, separate from downloaded YAML and temporary shutdowns.
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Mutex,
};

#[derive(Default, Serialize, Deserialize)]
struct Preference {
    enabled: bool,
}

#[derive(Default, Clone, Serialize)]
pub struct Progress {
    #[serde(skip)]
    pub revision: u64,
    pub saved: bool,
    pub pending: Option<bool>,
    pub error: Option<String>,
}

pub struct TunState {
    #[cfg(windows)]
    pub adapter: std::sync::Arc<crate::wintun::Reservation>,
    path: PathBuf,
    progress: Mutex<Progress>,
}

impl TunState {
    pub fn load(config: &Path) -> Self {
        let path = config.with_file_name("data").join("tun-preference.json");
        let saved = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Preference>(&bytes).ok())
            .is_some_and(|p| p.enabled);
        Self {
            #[cfg(windows)]
            adapter: Default::default(),
            path,
            progress: Mutex::new(Progress {
                saved,
                ..Progress::default()
            }),
        }
    }

    #[cfg(windows)]
    pub fn previously_used(&self) -> bool {
        self.path.is_file()
    }

    pub fn snapshot(&self) -> Progress {
        self.progress.lock().unwrap().clone()
    }

    pub fn begin(&self, enable: bool) {
        let mut p = self.progress.lock().unwrap();
        p.revision = p.revision.wrapping_add(1);
        p.pending = Some(enable);
        p.error = None;
    }

    pub fn finish(&self, error: Option<String>) {
        let mut p = self.progress.lock().unwrap();
        p.revision = p.revision.wrapping_add(1);
        p.pending = None;
        p.error = error;
    }

    pub fn remember(&self, enabled: bool) -> io::Result<()> {
        if self.snapshot().saved == enabled {
            return Ok(());
        }
        fs::create_dir_all(self.path.parent().unwrap())?;
        let temp = self.path.with_extension("json.tmp");
        fs::write(&temp, serde_json::to_vec(&Preference { enabled })?)?;
        fs::rename(temp, &self.path)?;
        self.progress.lock().unwrap().saved = enabled;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_user_choice_survives_exit() {
        let dir = std::env::temp_dir().join(format!("meow-tun-pref-{}", std::process::id()));
        let config = dir.join("config.yaml");
        let s = TunState::load(&config);
        assert!(!s.snapshot().saved);
        s.begin(true);
        s.finish(Some("failed".into()));
        assert!(!TunState::load(&config).snapshot().saved);
        s.remember(true).unwrap();
        s.begin(false);
        s.finish(None);
        assert!(TunState::load(&config).snapshot().saved);
        s.remember(false).unwrap();
        assert!(!TunState::load(&config).snapshot().saved);
        fs::remove_file(s.path).unwrap();
        fs::remove_dir(dir.join("data")).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
// Meow normally retries a conflicting IPv4 address twice, creating a new
// Windows device each time. Pick its fallback before starting the driver.
#[cfg(windows)]
pub fn choose_address(
    tun: &mut crate::config::TunConfig,
    dns: Option<&crate::config::DnsConfig>,
    owned: Option<u32>,
) {
    if tun.inet4_address.is_some() {
        return;
    }
    let range = dns.and_then(|d| d.fake_ip_range.as_deref());
    let fake_ip = dns.is_some_and(|d| {
        d.enabled
            && d.enhanced_mode
                .as_deref()
                .is_some_and(|m| m.eq_ignore_ascii_case("fake-ip"))
    });
    let explicit = tun.address.as_ref().and_then(|a| {
        a.iter().find(|s| {
            s.split_once('/')
                .is_some_and(|(ip, _)| ip.parse::<std::net::Ipv4Addr>().is_ok())
        })
    });
    let addresses = local_v4(owned);
    if let Some(cidr) = select_v4(range, fake_ip, explicit.map(String::as_str), &addresses) {
        tun.inet4_address = Some(serde_json::Value::String(cidr));
    }
}

#[cfg(any(windows, test))]
fn select_v4(
    range: Option<&str>,
    fake_ip: bool,
    explicit: Option<&str>,
    local: &[std::net::Ipv4Addr],
) -> Option<String> {
    use std::net::Ipv4Addr;
    let gateway = range
        .and_then(|cidr| {
            let (addr, prefix) = cidr.split_once('/')?;
            let bits = prefix.parse::<u32>().ok()?;
            if bits > 29 {
                return None;
            }
            let ip = u32::from(addr.parse::<Ipv4Addr>().ok()?);
            let mask = u32::MAX.checked_shl(32 - bits).unwrap_or(0);
            Some(Ipv4Addr::from((ip & mask) + 1))
        })
        .unwrap_or(Ipv4Addr::new(198, 18, 0, 1));
    if let Some(custom) = explicit {
        if custom.split_once('/')?.0.parse::<Ipv4Addr>().ok()? != gateway
            || !local.contains(&gateway)
        {
            return Some(custom.to_owned());
        }
    }
    if !local.contains(&gateway) {
        return None;
    }
    // The first four addresses are reserved by the fake-IP pool. Never
    // choose one of the addresses which may be handed out to a domain.
    let base = u32::from(gateway);
    if fake_ip {
        let spare = Ipv4Addr::from(base + 1);
        return (!local.contains(&spare)).then(|| format!("{spare}/30"));
    }
    for step in 1..=4 {
        let candidate = base.checked_add(step * 4)?;
        if !local.iter().any(|ip| u32::from(*ip) >> 2 == candidate >> 2) {
            return Some(format!("{}/30", Ipv4Addr::from(candidate)));
        }
    }
    None
}

#[cfg(windows)]
fn local_v4(owned: Option<u32>) -> Vec<std::net::Ipv4Addr> {
    use std::mem::{offset_of, size_of};
    use windows::Win32::NetworkManagement::IpHelper::{
        GetIpAddrTable, MIB_IPADDRROW_XP, MIB_IPADDRTABLE,
    };
    // Allocate a DWORD-aligned buffer for the variable-length Win32 table.
    let mut size = 0u32;
    unsafe {
        GetIpAddrTable(None, &mut size, false);
    }
    let offset = offset_of!(MIB_IPADDRTABLE, table);
    for _ in 0..2 {
        if size < size_of::<MIB_IPADDRTABLE>() as u32 {
            break;
        }
        let mut buf = vec![0u32; (size as usize).div_ceil(4)];
        let ptr = buf.as_mut_ptr().cast::<MIB_IPADDRTABLE>();
        if unsafe { GetIpAddrTable(Some(ptr), &mut size, false) } != 0 {
            continue;
        }
        let count = buf[0] as usize;
        if count > (buf.len() * 4 - offset) / size_of::<MIB_IPADDRROW_XP>() {
            break;
        }
        // The header count has been checked against the allocated byte length.
        let rows = unsafe {
            std::slice::from_raw_parts(
                buf.as_ptr()
                    .cast::<u8>()
                    .add(offset)
                    .cast::<MIB_IPADDRROW_XP>(),
                count,
            )
        };
        return rows
            .iter()
            .filter(|r| Some(r.dwIndex) != owned)
            .map(|r| std::net::Ipv4Addr::from(r.dwAddr.to_ne_bytes()))
            .collect();
    }
    vec![]
}

#[cfg(test)]
#[test]
fn selects_free_address_within_pool_constraints() {
    use std::net::Ipv4Addr;
    let used = [Ipv4Addr::new(198, 18, 0, 1)];
    assert_eq!(select_v4(None, false, None, &[]), None);
    assert_eq!(
        select_v4(None, false, None, &used).as_deref(),
        Some("198.18.0.5/30")
    );
    assert_eq!(
        select_v4(Some("198.18.0.1/16"), true, None, &used).as_deref(),
        Some("198.18.0.2/30")
    );
    assert_eq!(
        select_v4(None, true, Some("198.18.246.1/30"), &used).as_deref(),
        Some("198.18.246.1/30")
    );
    assert_eq!(
        select_v4(None, true, None, &[used[0], Ipv4Addr::new(198, 18, 0, 2)]),
        None
    );
}
