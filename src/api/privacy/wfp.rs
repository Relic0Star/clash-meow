//! One dynamic WFP session owned by the manager, independent of the Meow child.
//! All filters live in a private sublayer and become visible in one transaction.
use anyhow::{ensure, Result};
use std::{net::IpAddr, path::Path};
use windows::{
    core::{GUID, HSTRING, PCWSTR, PWSTR},
    Win32::{
        Foundation::HANDLE,
        NetworkManagement::{
            IpHelper::ConvertInterfaceIndexToLuid, Ndis::NET_LUID_LH, WindowsFilteringPlatform::*,
        },
        Security::PSECURITY_DESCRIPTOR,
        System::Rpc::RPC_C_AUTHN_WINNT,
    },
};

pub(super) struct Session(usize);
impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            FwpmEngineClose0(self.handle());
        }
    }
}

struct App(*mut FWP_BYTE_BLOB);
impl Drop for App {
    fn drop(&mut self) {
        unsafe {
            FwpmFreeMemory0((&mut self.0 as *mut *mut FWP_BYTE_BLOB).cast());
        }
    }
}

fn check(code: u32) -> Result<()> {
    ensure!(code == 0, "Windows WFP 0x{code:08X}");
    Ok(())
}

fn eq(key: GUID, ty: FWP_DATA_TYPE, value: FWP_CONDITION_VALUE0_0) -> FWPM_FILTER_CONDITION0 {
    FWPM_FILTER_CONDITION0 {
        fieldKey: key,
        matchType: FWP_MATCH_EQUAL,
        conditionValue: FWP_CONDITION_VALUE0 {
            r#type: ty,
            Anonymous: value,
        },
    }
}

fn display(name: &mut [u16]) -> FWPM_DISPLAY_DATA0 {
    FWPM_DISPLAY_DATA0 {
        name: PWSTR(name.as_mut_ptr()),
        ..Default::default()
    }
}

impl Session {
    fn handle(&self) -> HANDLE {
        HANDLE(self.0 as *mut _)
    }

    fn add(
        &self,
        sublayer: GUID,
        layer: GUID,
        permit: bool,
        conditions: &mut [FWPM_FILTER_CONDITION0],
    ) -> Result<()> {
        let mut name: Vec<u16> = "Clash Meow · Session protection\0".encode_utf16().collect();
        let mut weight = if permit { 10u64 } else { 1u64 };
        let filter = FWPM_FILTER0 {
            displayData: display(&mut name),
            layerKey: layer,
            subLayerKey: sublayer,
            weight: FWP_VALUE0 {
                r#type: FWP_UINT64,
                Anonymous: FWP_VALUE0_0 {
                    uint64: &mut weight,
                },
            },
            action: FWPM_ACTION0 {
                r#type: if permit {
                    FWP_ACTION_PERMIT
                } else {
                    FWP_ACTION_BLOCK
                },
                ..Default::default()
            },
            numFilterConditions: conditions.len() as u32,
            filterCondition: if conditions.is_empty() {
                std::ptr::null_mut()
            } else {
                conditions.as_mut_ptr()
            },
            ..Default::default()
        };
        // WFP copies all condition values, including the blob and IP, during Add.
        check(unsafe {
            FwpmFilterAdd0(
                self.handle(),
                &filter,
                PSECURITY_DESCRIPTOR::default(),
                None,
            )
        })
    }

    fn stage(index: u32, exe: &Path, node: super::Endpoint, dns: IpAddr) -> Result<Self> {
        let mut luid = NET_LUID_LH::default();
        unsafe {
            ConvertInterfaceIndexToLuid(index, &mut luid).ok()?;
        }
        let mut interface = unsafe { luid.Value };
        let mut blob = std::ptr::null_mut();
        let exe = HSTRING::from(exe.as_os_str());
        check(unsafe { FwpmGetAppIdFromFileName0(&exe, &mut blob) })?;
        let app = App(blob);
        let options = FWPM_SESSION0 {
            flags: FWPM_SESSION_FLAG_DYNAMIC,
            txnWaitTimeoutInMSec: 3000,
            ..Default::default()
        };
        let mut handle = HANDLE::default();
        check(unsafe {
            FwpmEngineOpen0(
                PCWSTR::null(),
                RPC_C_AUTHN_WINNT,
                None,
                Some(&options),
                &mut handle,
            )
        })?;
        let session = Self(handle.0 as usize);
        // Closing this dynamic session also rolls back an incomplete transaction.
        check(unsafe { FwpmTransactionBegin0(handle, 0) })?;
        let key = GUID::new()?;
        let mut name: Vec<u16> = "Clash Meow · Privacy\0".encode_utf16().collect();
        let sub = FWPM_SUBLAYER0 {
            subLayerKey: key,
            displayData: display(&mut name),
            weight: 0x7000,
            ..Default::default()
        };
        check(unsafe { FwpmSubLayerAdd0(handle, &sub, PSECURITY_DESCRIPTOR::default()) })?;
        for layer in [
            FWPM_LAYER_ALE_AUTH_CONNECT_V4,
            FWPM_LAYER_ALE_AUTH_CONNECT_V6,
        ] {
            let mut loopback = eq(
                FWPM_CONDITION_FLAGS,
                FWP_UINT32,
                FWP_CONDITION_VALUE0_0 {
                    uint32: FWP_CONDITION_FLAG_IS_LOOPBACK,
                },
            );
            loopback.matchType = FWP_MATCH_FLAGS_ALL_SET;
            session.add(key, layer, true, &mut [loopback])?;
            session.add(
                key,
                layer,
                true,
                &mut [eq(
                    FWPM_CONDITION_IP_LOCAL_INTERFACE,
                    FWP_UINT64,
                    FWP_CONDITION_VALUE0_0 {
                        uint64: &mut interface,
                    },
                )],
            )?;
            // This sublayer never authorizes arbitrary physical-interface traffic
            // from the kernel. Only a validated node and the DoH endpoint qualify.
            for (ip, port, protocol) in node
                .protocols
                .iter()
                .map(|&protocol| (node.ip, node.port, protocol))
                .chain([(dns, 443, 6)])
            {
                if ip.is_ipv4() != (layer == FWPM_LAYER_ALE_AUTH_CONNECT_V4) {
                    continue;
                }
                let mut bytes;
                let remote = match ip {
                    IpAddr::V4(a) => eq(
                        FWPM_CONDITION_IP_REMOTE_ADDRESS,
                        FWP_UINT32,
                        FWP_CONDITION_VALUE0_0 { uint32: a.into() },
                    ),
                    IpAddr::V6(a) => {
                        bytes = FWP_BYTE_ARRAY16 {
                            byteArray16: a.octets(),
                        };
                        eq(
                            FWPM_CONDITION_IP_REMOTE_ADDRESS,
                            FWP_BYTE_ARRAY16_TYPE,
                            FWP_CONDITION_VALUE0_0 {
                                byteArray16: &mut bytes,
                            },
                        )
                    }
                };
                session.add(
                    key,
                    layer,
                    true,
                    &mut [
                        eq(
                            FWPM_CONDITION_ALE_APP_ID,
                            FWP_BYTE_BLOB_TYPE,
                            FWP_CONDITION_VALUE0_0 { byteBlob: app.0 },
                        ),
                        remote,
                        eq(
                            FWPM_CONDITION_IP_REMOTE_PORT,
                            FWP_UINT16,
                            FWP_CONDITION_VALUE0_0 { uint16: port },
                        ),
                        eq(
                            FWPM_CONDITION_IP_PROTOCOL,
                            FWP_UINT8,
                            FWP_CONDITION_VALUE0_0 { uint8: protocol },
                        ),
                    ],
                )?;
            }
            session.add(key, layer, false, &mut [])?;
        }
        Ok(session)
    }

    pub(super) fn install(
        index: u32,
        exe: &Path,
        node: super::Endpoint,
        dns: IpAddr,
    ) -> Result<Self> {
        let session = Self::stage(index, exe, node, dns)?;
        check(unsafe { FwpmTransactionCommit0(session.handle()) })?;
        Ok(session)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Requires Windows administrator. Stages filters, always aborts, never commits."]
    fn wfp_stage_and_abort() {
        for ip in ["192.0.2.7", "2001:db8::7"] {
            let session = Session::stage(
                1,
                &std::env::current_exe().unwrap(),
                super::super::Endpoint {
                    ip: ip.parse().unwrap(),
                    port: 8443,
                    protocols: &[6, 17],
                },
                "1.1.1.1".parse().unwrap(),
            )
            .unwrap();
            check(unsafe { FwpmTransactionAbort0(session.handle()) }).unwrap();
            // The handle remains open with zero filters. Exercise the
            // manager's failed-child state without committing a host policy.
            let guard = super::super::Guard::default();
            *guard.session.lock().unwrap() = Some(super::super::Active {
                _session: Some(session),
                node: "test".into(),
                ready: false,
                blocked: 0,
                block_http: false,
            });
            assert!(guard.active());
            assert_eq!(
                guard.check_idle().unwrap_err().0,
                axum::http::StatusCode::CONFLICT
            );
            guard.session.lock().unwrap().take();
            assert!(guard.check_idle().is_ok());
        }
    }
}
