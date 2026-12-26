//! A dynamic WFP session belongs to RustBox, independently of the sidecar.
//! Closing the session removes only our filters, even on abnormal app exit.
use crate::{
    config,
    model::{Action, Data, Result},
    windows,
};
use std::{
    os::windows::ffi::OsStrExt,
    path::Path,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::HANDLE,
        NetworkManagement::{
            IpHelper::ConvertInterfaceAliasToLuid, Ndis::NET_LUID_LH, WindowsFilteringPlatform::*,
        },
        System::Rpc::RPC_C_AUTHN_WINNT,
    },
    core::GUID,
};

pub struct Guard(HANDLE);
// A private BFE session can be closed on a different thread. Access to the
// owning Core is serialized, and no filter borrows memory after FilterAdd.
unsafe impl Send for Guard {}

impl Drop for Guard {
    fn drop(&mut self) {
        unsafe {
            FwpmEngineClose0(self.0);
        }
    }
}

fn check(status: u32) -> Result<()> {
    if status == 0 {
        Ok(())
    } else {
        Err(format!("Smart Kill Switch · Windows 0x{status:08X}"))
    }
}

fn condition(
    key: GUID,
    kind: FWP_DATA_TYPE,
    value: FWP_CONDITION_VALUE0_0,
) -> FWPM_FILTER_CONDITION0 {
    FWPM_FILTER_CONDITION0 {
        fieldKey: key,
        matchType: FWP_MATCH_EQUAL,
        conditionValue: FWP_CONDITION_VALUE0 {
            r#type: kind,
            Anonymous: value,
        },
    }
}

impl Guard {
    pub fn install(data: &Data, tun: bool) -> Result<Self> {
        if !windows::elevated()? {
            return Err("Smart Kill Switch требует запуска от имени администратора".into());
        }
        let mut handle = null_mut();
        let session = FWPM_SESSION0 {
            flags: FWPM_SESSION_FLAG_DYNAMIC,
            ..Default::default()
        };
        unsafe {
            check(FwpmEngineOpen0(
                null(),
                RPC_C_AUTHN_WINNT,
                null(),
                &session,
                &mut handle,
            ))?
        };
        let guard = Self(handle);
        let mut name: Vec<u16> = "RustBox · Smart Kill Switch\0".encode_utf16().collect();
        let display = FWPM_DISPLAY_DATA0 {
            name: name.as_mut_ptr(),
            description: null_mut(),
        };
        let sub = FWPM_SUBLAYER0 {
            subLayerKey: GUID::from_u128(uuid::Uuid::new_v4().as_u128()),
            displayData: display,
            weight: 0x7000,
            ..Default::default()
        };
        let mut luid = NET_LUID_LH::default();
        if tun {
            unsafe {
                check(ConvertInterfaceAliasToLuid(
                    windows_sys::w!("RustBox"),
                    &mut luid,
                ))?
            };
        }
        unsafe {
            check(FwpmTransactionBegin0(handle, 0))?;
            check(FwpmSubLayerAdd0(handle, &sub, null_mut()))?;
        }
        for layer in [
            FWPM_LAYER_ALE_AUTH_CONNECT_V4,
            FWPM_LAYER_ALE_AUTH_CONNECT_V6,
        ] {
            let add = |mut conditions: Vec<FWPM_FILTER_CONDITION0>| {
                let permit = !conditions.is_empty();
                let filter = FWPM_FILTER0 {
                    displayData: display,
                    layerKey: layer,
                    subLayerKey: sub.subLayerKey,
                    weight: FWP_VALUE0 {
                        r#type: FWP_UINT8,
                        Anonymous: FWP_VALUE0_0 {
                            uint8: if permit { 15 } else { 0 },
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
                    filterCondition: if permit {
                        conditions.as_mut_ptr()
                    } else {
                        null_mut()
                    },
                    ..Default::default()
                };
                unsafe { check(FwpmFilterAdd0(handle, &filter, null_mut(), null_mut())) }
            };
            let mut local = condition(
                FWPM_CONDITION_FLAGS,
                FWP_UINT32,
                FWP_CONDITION_VALUE0_0 {
                    uint32: FWP_CONDITION_FLAG_IS_LOOPBACK,
                },
            );
            local.matchType = FWP_MATCH_FLAGS_ALL_SET;
            add(vec![local])?;
            if tun {
                add(vec![condition(
                    FWPM_CONDITION_IP_LOCAL_INTERFACE,
                    FWP_UINT64,
                    FWP_CONDITION_VALUE0_0 {
                        uint64: unsafe { &mut luid.Value },
                    },
                )])?;
            }
            let binary = config::binary()?;
            let direct = data
                .rules
                .iter()
                .filter(|r| r.action == Action::Direct)
                .map(|r| Path::new(&r.target))
                .filter(|p| p.is_absolute() && p.is_file());
            for path in std::iter::once(binary.as_path()).chain(direct) {
                let wide = path
                    .as_os_str()
                    .encode_wide()
                    .chain(Some(0))
                    .collect::<Vec<_>>();
                let mut blob = null_mut();
                unsafe { check(FwpmGetAppIdFromFileName0(wide.as_ptr(), &mut blob))? };
                let result = add(vec![condition(
                    FWPM_CONDITION_ALE_APP_ID,
                    FWP_BYTE_BLOB_TYPE,
                    FWP_CONDITION_VALUE0_0 { byteBlob: blob },
                )]);
                unsafe { FwpmFreeMemory0((&mut blob as *mut *mut FWP_BYTE_BLOB).cast()) };
                result?;
            }
            add(vec![])?;
        }
        unsafe { check(FwpmTransactionCommit0(handle))? };
        Ok(guard)
    }
}
