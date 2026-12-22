//! Own only the adapter. Meow owns every packet session, address and route.
//! Reopening a named Wintun interface avoids Windows device installation on
//! each toggle and when Meow has to rebuild its Fake-IP stack.
use libloading::Library;
use sha2::{Digest, Sha256};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use windows::{
    core::PCWSTR,
    Win32::NetworkManagement::{
        IpHelper::{ConvertInterfaceAliasToLuid, ConvertInterfaceLuidToIndex},
        Ndis::NET_LUID_LH,
    },
};

type Create = unsafe extern "system" fn(*const u16, *const u16, *const std::ffi::c_void) -> usize;
type Close = unsafe extern "system" fn(usize);
type GetLuid = unsafe extern "system" fn(usize, *mut NET_LUID_LH);

struct OwnedAdapter {
    _dll: Library,
    handle: usize,
    close: Close,
    name: String,
    luid: u64,
    index: u32,
}
impl Drop for OwnedAdapter {
    fn drop(&mut self) {
        // Only the creating handle can remove this adapter. Never retain an
        // adapter opened by name, which could belong to a different process.
        unsafe { (self.close)(self.handle) };
    }
}
fn index(name: &[u16], expected_luid: Option<u64>) -> Option<u32> {
    let mut luid = NET_LUID_LH::default();
    let mut index = 0;
    unsafe {
        ConvertInterfaceAliasToLuid(PCWSTR(name.as_ptr()), &mut luid)
            .ok()
            .ok()?;
        if expected_luid.is_some_and(|expected| expected != luid.Value) {
            return None;
        }
        ConvertInterfaceLuidToIndex(&luid, &mut index).ok().ok()?;
    }
    (index != 0).then_some(index)
}

// Windows can keep publishing the old alias after WintunCloseAdapter, or
// briefly hide a newly created interface. Only wait on the blocking worker,
// and never treat a different interface as our own.
fn settle_index(
    mut lookup: impl FnMut() -> Option<u32>,
    stale: Option<u32>,
    mut wait: impl FnMut(Duration),
) -> Option<u32> {
    let mut current = lookup();
    for ms in [8, 16, 32, 64, 100, 100, 100] {
        if current != stale {
            break;
        }
        wait(Duration::from_millis(ms));
        current = lookup();
    }
    current
}
impl OwnedAdapter {
    fn create(name: &str, wide: &[u16], path: &Path) -> Option<Self> {
        if name.is_empty() || name.contains('\0') || wide.len() > 128 {
            return None;
        }
        if let Some(occupied) = index(wide, None) {
            if settle_index(|| index(wide, None), Some(occupied), std::thread::sleep).is_some() {
                return None;
            }
        }
        // The manager only loads the project's pinned x64 driver, even when
        // the user's kernel path points to a custom distribution.
        let dll = std::env::current_exe().ok()?.with_file_name("wintun.dll");
        if path != dll
            || format!("{:X}", Sha256::digest(std::fs::read(&dll).ok()?))
                != "E5DA8447DC2C320EDC0FC52FA01885C103DE8C118481F683643CACC3220DAFCE"
        {
            return None;
        }
        // Signatures follow the Wintun 0.14 SDK. Both UTF-16 strings are
        // terminated and the library remains loaded for the handle's lifetime.
        unsafe {
            let lib = Library::new(dll).ok()?;
            let create = *lib.get::<Create>(b"WintunCreateAdapter\0").ok()?;
            let close = *lib.get::<Close>(b"WintunCloseAdapter\0").ok()?;
            let get_luid = *lib.get::<GetLuid>(b"WintunGetAdapterLUID\0").ok()?;
            let handle = create(wide.as_ptr(), wide.as_ptr(), std::ptr::null());
            if handle == 0 {
                return None;
            }
            let mut id = NET_LUID_LH::default();
            get_luid(handle, &mut id);
            let luid = id.Value;
            let Some(index) = settle_index(|| index(wide, Some(luid)), None, std::thread::sleep)
            else {
                close(handle);
                return None;
            };
            Some(Self {
                _dll: lib,
                handle,
                close,
                name: name.into(),
                luid,
                index,
            })
        }
    }
}

#[derive(Default)]
pub struct Reservation(Mutex<Option<OwnedAdapter>>);
impl Reservation {
    // Only grant an exception for the adapter we created and still own.
    pub fn owned_index(&self, name: &str) -> Option<u32> {
        let slot = self.0.lock().ok()?;
        let adapter = slot.as_ref()?;
        let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
        (adapter.name == name && index(&wide, Some(adapter.luid)) == Some(adapter.index))
            .then_some(adapter.index)
    }

    pub async fn ensure(self: &Arc<Self>, name: String, path: std::path::PathBuf) -> Option<u32> {
        let this = self.clone();
        tokio::task::spawn_blocking(move || {
            let mut slot = this.0.lock().ok()?;
            let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
            if let Some(old) = slot.as_ref() {
                if old.name == name
                    && settle_index(|| index(&wide, Some(old.luid)), None, std::thread::sleep)
                        == Some(old.index)
                {
                    return Some(old.index);
                }
            }
            drop(slot.take());
            *slot = OwnedAdapter::create(&name, &wide, &path);
            slot.as_ref().map(|a| a.index)
        })
        .await
        .ok()
        .flatten()
    }
    pub async fn release(self: &Arc<Self>) {
        let this = self.clone();
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(mut slot) = this.0.lock() {
                drop(slot.take());
            }
        })
        .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alias_publication_and_removal_are_bounded() {
        for (old, new) in [(None, Some(7)), (Some(7), None), (Some(7), Some(8))] {
            let mut values = [old, old, new].into_iter();
            let mut delays = 0;
            assert_eq!(
                settle_index(|| values.next().unwrap(), old, |_| delays += 1),
                new
            );
            assert_eq!(delays, 2);
            assert_eq!(settle_index(|| new, old, |_| panic!("ready")), new);
        }
        let mut elapsed = Duration::ZERO;
        assert_eq!(settle_index(|| Some(7), Some(7), |t| elapsed += t), Some(7));
        assert!(elapsed > Duration::ZERO && elapsed < Duration::from_millis(500));
    }
}
