//! Resolve the exact monitor interface reported by CCD to a present PnP device container.

use std::mem::{size_of, size_of_val};

use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_PropertyW, CM_Get_Device_Interface_PropertyW, CM_LOCATE_DEVNODE_NORMAL,
    CM_Locate_DevNodeW, CR_SUCCESS, MAX_DEVICE_ID_LEN,
};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_ContainerId, DEVPKEY_Device_InstanceId, DEVPROP_TYPE_GUID, DEVPROP_TYPE_STRING,
    DEVPROPTYPE,
};
use windows::core::{GUID, PCWSTR};

/// Snug's driver assigns a fresh container to every native monitor arrival.
/// Resolve the OS interface as given, keeping the connector and GDI name out of this lookup.
pub(super) fn monitor_container_id(interface_path: &str) -> Option<String> {
    if interface_path.is_empty() || interface_path.contains('\0') {
        return None;
    }
    let path = super::to_wide(interface_path);
    let mut instance = [0u16; MAX_DEVICE_ID_LEN as usize];
    let mut bytes = size_of_val(&instance) as u32;
    let mut kind = DEVPROPTYPE::default();
    let status = unsafe {
        CM_Get_Device_Interface_PropertyW(
            PCWSTR(path.as_ptr()),
            &DEVPKEY_Device_InstanceId,
            &mut kind,
            Some(instance.as_mut_ptr().cast()),
            &mut bytes,
            0,
        )
    };
    if status != CR_SUCCESS || kind != DEVPROP_TYPE_STRING || bytes % 2 != 0 {
        return None;
    }
    let instance = instance.get(..bytes as usize / 2)?;
    let id = instance.strip_suffix(&[0])?;
    if id.is_empty() || id.contains(&0) {
        return None;
    }
    let mut node = 0;
    if unsafe {
        CM_Locate_DevNodeW(
            &mut node,
            PCWSTR(instance.as_ptr()),
            CM_LOCATE_DEVNODE_NORMAL,
        )
    } != CR_SUCCESS
    {
        return None;
    }
    let mut guid = GUID::zeroed();
    bytes = size_of::<GUID>() as u32;
    let status = unsafe {
        CM_Get_DevNode_PropertyW(
            node,
            &DEVPKEY_Device_ContainerId,
            &mut kind,
            Some(std::ptr::from_mut(&mut guid).cast()),
            &mut bytes,
            0,
        )
    };
    if status != CR_SUCCESS || kind != DEVPROP_TYPE_GUID || bytes != size_of::<GUID>() as u32 {
        return None;
    }
    distinct_container(guid)
}

fn distinct_container(guid: GUID) -> Option<String> {
    // Windows groups integrated devices under this shared computer container.
    const COMPUTER_CONTAINER: u128 = 0x00000000_0000_0000_ffff_ffffffffffff;
    let id = guid.to_u128();
    (id != 0 && id != COMPUTER_CONTAINER).then(|| format!("{id:032x}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_identity_requires_a_distinct_device_container() {
        assert_eq!(distinct_container(GUID::zeroed()), None);
        assert_eq!(
            distinct_container(GUID::from_u128(0xffff_ffffffffffff)),
            None
        );
        let guid = GUID::from_u128(0x12345678_abcd_4abc_8abc_123456789abc);
        assert_eq!(
            distinct_container(guid).as_deref(),
            Some("12345678abcd4abc8abc123456789abc")
        );
        assert_eq!(monitor_container_id(""), None);
        assert_eq!(monitor_container_id("MONITOR\0OTHER"), None);
        assert_eq!(monitor_container_id("no-such-monitor-interface"), None);
    }
}
