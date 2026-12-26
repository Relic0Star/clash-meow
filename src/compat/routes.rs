//! Keep compatibility sockets on an active uplink when Windows switches
//! networks. A route notification is only a hint. Recheck the physical
//! default before replacing a live connection.
use serde_json::Value;
use std::{
    net::IpAddr,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    sync::Arc,
};
use windows_sys::Win32::{
    Foundation::HANDLE,
    NetworkManagement::IpHelper::{
        CancelMibChangeNotify2, NotifyRouteChange2, MIB_IPFORWARD_ROW2, MIB_NOTIFICATION_TYPE,
    },
    Networking::WinSock::AF_UNSPEC,
    System::Threading::{CreateEventW, SetEvent},
};

#[derive(Clone, Copy)]
enum Family {
    Local,
    V4,
    V6,
    Prefer4,
    Prefer6,
}

impl Family {
    fn of(v: &Value) -> Self {
        let host = v.get("ip").unwrap_or(&v["server"]).as_str().unwrap_or("");
        match host.parse::<IpAddr>() {
            Ok(ip) if ip.is_loopback() => Self::Local,
            Ok(IpAddr::V4(_)) => Self::V4,
            Ok(IpAddr::V6(_)) => Self::V6,
            _ if host.trim_end_matches('.').eq_ignore_ascii_case("localhost") => Self::Local,
            _ => match v["ip-version"].as_str() {
                Some("ipv6") => Self::V6,
                Some("ipv4") => Self::V4,
                Some("ipv6-prefer") => Self::Prefer6,
                _ => Self::Prefer4,
            },
        }
    }

    fn adapter(self, routes: &[Option<String>; 2]) -> Option<&str> {
        let [v4, v6] = routes;
        match self {
            Self::Local => None,
            Self::V4 => v4.as_deref(),
            Self::V6 => v6.as_deref(),
            Self::Prefer4 => v4.as_deref().or(v6.as_deref()),
            Self::Prefer6 => v6.as_deref().or(v4.as_deref()),
        }
    }
}

pub(super) struct Routes {
    families: Vec<Family>,
    // Option per effective family, not per node. An empty table during a
    // network handoff must never clear a working binding or select the TUN.
    current: [Option<String>; 5],
}
impl Routes {
    pub fn new(doc: &Value) -> Self {
        Self {
            families: doc["proxies"]
                .as_array()
                .into_iter()
                .flatten()
                .map(Family::of)
                .collect(),
            current: Default::default(),
        }
    }
    pub fn external(&self) -> bool {
        self.families.iter().any(|f| !matches!(f, Family::Local))
    }
    pub fn initialize(&mut self, doc: &mut Value) {
        if self.external() {
            self.current = self.next([super::default_adapter(false), super::default_adapter(true)]);
            self.write(doc, &self.current);
        }
    }
    pub fn refresh(&mut self, data: &mut Arc<Vec<u8>>) -> bool {
        self.apply(
            data,
            [super::default_adapter(false), super::default_adapter(true)],
        )
    }
    fn next(&self, routes: [Option<String>; 2]) -> [Option<String>; 5] {
        let mut next = self.current.clone();
        for f in [Family::V4, Family::V6, Family::Prefer4, Family::Prefer6] {
            if let Some(name) = f.adapter(&routes) {
                next[f as usize] = Some(name.to_owned());
            }
        }
        next
    }
    fn write(&self, doc: &mut Value, next: &[Option<String>; 5]) -> bool {
        let Some(nodes) = doc["proxies"].as_array_mut() else {
            return false;
        };
        if nodes.len() != self.families.len() {
            return false;
        }
        for (node, &family) in nodes.iter_mut().zip(&self.families) {
            if let Some(name) = &next[family as usize] {
                node["interface-name"] = Value::String(name.clone());
            }
        }
        true
    }
    fn apply(&mut self, data: &mut Arc<Vec<u8>>, routes: [Option<String>; 2]) -> bool {
        let next = self.next(routes);
        if !self
            .families
            .iter()
            .any(|&f| next[f as usize] != self.current[f as usize])
        {
            return false;
        }
        let Ok(mut doc) = serde_json::from_slice::<Value>(data) else {
            return false;
        };
        if !self.write(&mut doc, &next) {
            return false;
        }
        let Ok(bytes) = serde_json::to_vec(&doc) else {
            return false;
        };
        *data = Arc::new(bytes);
        self.current = next;
        true
    }
}

// The callback never touches Rust-owned memory. Windows owns the route row
// during this call, and the event is closed only after cancellation completes.
unsafe extern "system" fn changed(
    context: *const std::ffi::c_void,
    row: *const MIB_IPFORWARD_ROW2,
    _: MIB_NOTIFICATION_TYPE,
) {
    if row.is_null() || unsafe { (*row).DestinationPrefix.PrefixLength == 0 } {
        unsafe {
            SetEvent(context.cast_mut());
        }
    }
}

pub(super) struct Watch {
    event: Option<OwnedHandle>,
    registration: usize,
}
impl Watch {
    pub fn subscribe() -> Option<Self> {
        // The auto-reset event also coalesces a burst of route notifications.
        let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
        if event.is_null() {
            return None;
        }
        let event = unsafe { OwnedHandle::from_raw_handle(event) };
        let mut token = std::ptr::null_mut();
        if unsafe {
            NotifyRouteChange2(
                AF_UNSPEC,
                Some(changed),
                event.as_raw_handle(),
                true,
                &mut token,
            )
        } != 0
        {
            return None;
        }
        Some(Self {
            event: Some(event),
            registration: token as usize,
        })
    }
    pub fn handle(&self) -> HANDLE {
        self.event.as_ref().unwrap().as_raw_handle()
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        if unsafe { CancelMibChangeNotify2(self.registration as HANDLE) } != 0 {
            // A remaining callback must never signal a recycled kernel handle.
            std::mem::forget(self.event.take());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn rebind_only_when_an_effective_adapter_changes() {
        let doc = json!({"listeners":[{"password":"fixed","port":42244}],"proxies":[
            {"server":"127.0.0.1"},{"server":"localhost."},{"server":"::1"},
            {"server":"192.0.2.5"},{"server":"2001:db8::5"},
            {"server":"proxy.example"},{"server":"proxy.example","ip-version":"ipv6-prefer"},
            {"server":"proxy.example","ip":"127.0.0.1"}
        ]});
        let mut data = Arc::new(serde_json::to_vec(&doc).unwrap());
        let mut routes = Routes::new(&doc);
        let a = Some("Ethernet".to_owned());
        let b = Some("WLAN".to_owned());
        assert!(routes.external());
        assert!(routes.apply(&mut data, [a.clone(), a.clone()]));
        let original = data.clone();
        assert!(!routes.apply(&mut data, [a.clone(), a.clone()]));
        assert!(!routes.apply(&mut data, [None, None]));
        assert!(Arc::ptr_eq(&data, &original));
        assert!(routes.apply(&mut data, [b.clone(), a.clone()]));
        let second: Value = serde_json::from_slice(&data).unwrap();
        for i in [0, 1, 2, 7] {
            assert!(second["proxies"][i].get("interface-name").is_none());
        }
        for i in [3, 5] {
            assert_eq!(second["proxies"][i]["interface-name"], "WLAN");
        }
        for i in [4, 6] {
            assert_eq!(second["proxies"][i]["interface-name"], "Ethernet");
        }
        assert_eq!(second["listeners"], doc["listeners"]);
        assert!(routes.apply(&mut data, [b, None]));
        let third: Value = serde_json::from_slice(&data).unwrap();
        assert_eq!(third["proxies"][6]["interface-name"], "WLAN");
        assert_eq!(third["proxies"][4]["interface-name"], "Ethernet");
        assert!(!Routes::new(&json!({"proxies":[{"server":"127.0.0.1"}]})).external());
    }

    #[test]
    fn windows_routes_subscribe_and_cancel_without_editing_the_table() {
        use windows_sys::Win32::{
            Foundation::WAIT_OBJECT_0, System::Threading::WaitForSingleObject,
        };
        let watch = Watch::subscribe().expect("route notifications");
        assert_eq!(
            unsafe { WaitForSingleObject(watch.handle(), 3000) },
            WAIT_OBJECT_0
        );
    }
}
