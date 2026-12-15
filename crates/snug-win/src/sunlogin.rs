//! Read the desktop host in Snug's interactive Windows session through local WMI.

use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::Path;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_NO_MORE_FILES, HLOCAL, LocalFree};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoSetProxyBlanket, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
    RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Variant::{VARIANT, VT_BSTR};
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemLocator, WBEM_FLAG_CONNECT_USE_MAX_WAIT, WBEM_FLAG_FORWARD_ONLY,
    WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_S_TIMEDOUT, WbemLocator,
};
use windows::Win32::UI::Shell::CommandLineToArgvW;
use windows::core::{BSTR, PCWSTR, w};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum SunloginActivity {
    Active,
    Idle,
    Absent,
    Unknown,
}

pub fn sample() -> SunloginActivity {
    // A local process-name snapshot avoids invoking WMI in the common no-client case.
    match has_host_image() {
        Ok(false) => return SunloginActivity::Absent,
        Err(_) => return SunloginActivity::Unknown,
        Ok(true) => {}
    }
    let Ok(_com) = crate::vdd_task::Com::enter() else {
        return SunloginActivity::Unknown;
    };
    query().unwrap_or(SunloginActivity::Unknown)
}

fn is_host_image(name: &str) -> bool {
    ["SunloginClient.exe", "AweSun.exe"]
        .iter()
        .any(|host| host.eq_ignore_ascii_case(name))
}

fn has_host_image() -> windows::core::Result<bool> {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }?;
    let _owner = unsafe { OwnedHandle::from_raw_handle(snapshot.0) };
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    unsafe { Process32FirstW(snapshot, &mut entry) }?;
    loop {
        let length = entry
            .szExeFile
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(entry.szExeFile.len());
        if is_host_image(&String::from_utf16_lossy(&entry.szExeFile[..length])) {
            return Ok(true);
        }
        if let Err(error) = unsafe { Process32NextW(snapshot, &mut entry) } {
            return if error.code() == ERROR_NO_MORE_FILES.to_hresult() {
                Ok(false)
            } else {
                Err(error)
            };
        }
    }
}

fn query() -> windows::core::Result<SunloginActivity> {
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut session = 0;
    unsafe { ProcessIdToSessionId(std::process::id(), &mut session) }?;
    let locator: IWbemLocator =
        unsafe { CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER) }?;
    let empty = BSTR::default();
    let service = unsafe {
        locator.ConnectServer(
            &BSTR::from(r"ROOT\CIMV2"),
            &empty,
            &empty,
            &empty,
            WBEM_FLAG_CONNECT_USE_MAX_WAIT.0,
            &empty,
            None,
        )
    }?;
    // Standard local WMI client settings (RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE).
    unsafe {
        CoSetProxyBlanket(
            &service,
            10,
            0,
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )
    }?;
    let filter = format!(
        "SELECT ExecutablePath,CommandLine FROM Win32_Process WHERE SessionId={session} \
         AND (Name='SunloginClient.exe' OR Name='AweSun.exe')"
    );
    let rows = unsafe {
        service.ExecQuery(
            &BSTR::from("WQL"),
            &BSTR::from(filter),
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        )
    }?;
    let mut found = SunloginActivity::Absent;
    loop {
        let mut row = [None];
        let mut count = 0;
        let remaining = deadline
            .saturating_duration_since(Instant::now())
            .as_millis() as i32;
        if remaining == 0 {
            return Ok(SunloginActivity::Unknown);
        }
        let status = unsafe { rows.Next(remaining, &mut row, &mut count) };
        status.ok()?;
        if status.0 == WBEM_S_TIMEDOUT.0 {
            return Ok(SunloginActivity::Unknown);
        }
        if count == 0 {
            return Ok(found);
        }
        let Some(process) = row[0].as_ref() else {
            return Ok(SunloginActivity::Unknown);
        };
        let path = string_property(process, w!("ExecutablePath"));
        let command = string_property(process, w!("CommandLine"));
        match host_activity(path.as_deref(), command.as_deref()) {
            SunloginActivity::Active => return Ok(SunloginActivity::Active),
            SunloginActivity::Unknown => found = SunloginActivity::Unknown,
            SunloginActivity::Idle if found == SunloginActivity::Absent => {
                found = SunloginActivity::Idle
            }
            _ => {}
        }
    }
}

fn string_property(row: &IWbemClassObject, name: PCWSTR) -> Option<String> {
    let mut property = VARIANT::default();
    unsafe { row.Get(name, 0, &mut property, None, None) }.ok()?;
    if property.vt() != VT_BSTR {
        return None;
    }
    // The checked VT_BSTR stays owned by the VARIANT for this entire copy.
    let value = unsafe {
        property
            .Anonymous
            .Anonymous
            .Anonymous
            .bstrVal
            .display()
            .to_string()
    };
    (!value.is_empty()).then_some(value)
}

fn host_activity(path: Option<&str>, command: Option<&str>) -> SunloginActivity {
    let Some(path) = path else {
        return SunloginActivity::Unknown;
    };
    let path = Path::new(path);
    if !path.is_absolute() {
        return SunloginActivity::Unknown;
    }
    if !path
        .file_name()
        .and_then(|file| file.to_str())
        .is_some_and(is_host_image)
    {
        return SunloginActivity::Absent;
    }
    let Some(command) = command.filter(|c| !c.is_empty() && !c.contains('\0')) else {
        return SunloginActivity::Unknown;
    };
    let wide: Vec<u16> = command.encode_utf16().chain([0]).collect();
    let mut count = 0;
    let argv = unsafe { CommandLineToArgvW(PCWSTR(wide.as_ptr()), &mut count) };
    if argv.is_null() {
        return SunloginActivity::Unknown;
    }
    let marker: Vec<u16> = "--mod=desktopagent".encode_utf16().collect();
    let active = unsafe { std::slice::from_raw_parts(argv, count as usize) }
        .iter()
        .skip(1)
        .any(|argument| unsafe { argument.as_wide() } == marker);
    unsafe { LocalFree(Some(HLOCAL(argv.cast()))) };
    if active {
        SunloginActivity::Active
    } else {
        SunloginActivity::Idle
    }
}

#[cfg(test)]
mod tests {
    use super::{SunloginActivity::*, host_activity};

    #[test]
    fn desktop_role_requires_host_image_and_exact_argument() {
        let path = Some(r"C:\Program Files\Oray\AweSun.exe");
        assert_eq!(
            host_activity(
                path,
                Some(r#""C:\Program Files\Oray\AweSun.exe" "--mod=desktopagent""#)
            ),
            Active
        );
        assert_eq!(
            host_activity(
                Some(r"C:\Oray\SunloginClient.exe"),
                Some("client --mod=desktopagent")
            ),
            Active
        );
        for command in [
            "client",
            "client --mod=controller",
            "client --mod=desktopagent2",
            "client --note=--mod=desktopagent",
            r#"client -c "echo --mod=desktopagent""#,
        ] {
            assert_eq!(host_activity(path, Some(command)), Idle);
        }
        assert_eq!(
            host_activity(
                Some(r"C:\Windows\powershell.exe"),
                Some("AweSun.exe --mod=desktopagent")
            ),
            Absent
        );
        assert_eq!(host_activity(path, None), Unknown);
        assert_eq!(
            host_activity(Some("AweSun.exe"), Some("AweSun.exe --mod=desktopagent")),
            Unknown
        );
        assert_eq!(host_activity(None, Some("a --mod=desktopagent")), Unknown);
    }
}
