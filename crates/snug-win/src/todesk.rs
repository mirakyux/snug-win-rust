//! Detect Windows ToDesk desktop-sharing sessions in Snug's interactive session.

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

const MAIN_IMAGE: &str = "ToDesk.exe";
const LEGACY_SESSION_IMAGE: &str = "ToDesk_Session.exe";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToDeskActivity {
    Active,
    Idle,
    Absent,
    Unknown,
}

/// A video-session process is the only Windows ToDesk signal used to establish presence.
/// Capture logs and ordinary ToDesk processes do not create a session.
pub fn sample() -> ToDeskActivity {
    match has_host_image() {
        Ok(false) => return ToDeskActivity::Absent,
        Err(_) => return ToDeskActivity::Unknown,
        Ok(true) => {}
    }
    let Ok(_com) = crate::vdd_task::Com::enter() else {
        return ToDeskActivity::Unknown;
    };
    query().unwrap_or(ToDeskActivity::Unknown)
}

fn is_host_image(name: &str) -> bool {
    name.eq_ignore_ascii_case(MAIN_IMAGE) || name.eq_ignore_ascii_case(LEGACY_SESSION_IMAGE)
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

fn query() -> windows::core::Result<ToDeskActivity> {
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
        "SELECT ExecutablePath,CommandLine,Name FROM Win32_Process WHERE SessionId={session} \
         AND (Name='{MAIN_IMAGE}' OR Name='{LEGACY_SESSION_IMAGE}')"
    );
    let rows = unsafe {
        service.ExecQuery(
            &BSTR::from("WQL"),
            &BSTR::from(filter),
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        )
    }?;
    let mut found = ToDeskActivity::Absent;
    loop {
        let mut row = [None];
        let mut count = 0;
        let remaining = deadline
            .saturating_duration_since(Instant::now())
            .as_millis() as i32;
        if remaining == 0 {
            return Ok(ToDeskActivity::Unknown);
        }
        let status = unsafe { rows.Next(remaining, &mut row, &mut count) };
        status.ok()?;
        if status.0 == WBEM_S_TIMEDOUT.0 {
            return Ok(ToDeskActivity::Unknown);
        }
        if count == 0 {
            return Ok(found);
        }
        let Some(process) = row[0].as_ref() else {
            return Ok(ToDeskActivity::Unknown);
        };
        let name = string_property(process, w!("Name"));
        let path = string_property(process, w!("ExecutablePath"));
        let command = string_property(process, w!("CommandLine"));
        match host_activity(name.as_deref(), path.as_deref(), command.as_deref()) {
            ToDeskActivity::Active => return Ok(ToDeskActivity::Active),
            ToDeskActivity::Unknown => found = ToDeskActivity::Unknown,
            ToDeskActivity::Idle if found == ToDeskActivity::Absent => found = ToDeskActivity::Idle,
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

fn host_activity(name: Option<&str>, path: Option<&str>, command: Option<&str>) -> ToDeskActivity {
    let Some(name) = name else {
        return ToDeskActivity::Unknown;
    };
    if !is_host_image(name) {
        return ToDeskActivity::Absent;
    }
    let Some(path) = path else {
        return ToDeskActivity::Unknown;
    };
    let path = Path::new(path);
    if !path.is_absolute()
        || !path
            .file_name()
            .and_then(|file| file.to_str())
            .is_some_and(is_host_image)
    {
        return ToDeskActivity::Unknown;
    }
    let Some(command) = command.filter(|c| !c.is_empty() && !c.contains('\0')) else {
        return ToDeskActivity::Unknown;
    };
    let wide: Vec<u16> = command.encode_utf16().chain([0]).collect();
    let mut count = 0;
    let argv = unsafe { CommandLineToArgvW(PCWSTR(wide.as_ptr()), &mut count) };
    if argv.is_null() {
        return ToDeskActivity::Unknown;
    }
    let args = unsafe { std::slice::from_raw_parts(argv, count as usize) }
        .iter()
        .skip(1)
        .map(|argument| String::from_utf16_lossy(unsafe { argument.as_wide() }))
        .collect::<Vec<_>>();
    unsafe { LocalFree(Some(HLOCAL(argv.cast()))) };

    let has_non_video_session = args.iter().any(|argument| {
        let name = argument
            .split_once('=')
            .map_or(argument.as_str(), |(name, _)| name);
        ["--isCameraSession", "--isMcpToolsSession"]
            .iter()
            .any(|flag| name.eq_ignore_ascii_case(flag))
    });
    if has_non_video_session {
        return ToDeskActivity::Idle;
    }
    let video_session = args.iter().find(|argument| {
        let name = argument
            .split_once('=')
            .map_or(argument.as_str(), |(name, _)| name);
        name.eq_ignore_ascii_case("--isVideoSession")
    });
    match video_session {
        Some(argument) if argument.eq_ignore_ascii_case("--isvideosession") => {
            ToDeskActivity::Active
        }
        Some(argument) => match argument.split_once('=').map(|(_, value)| value) {
            Some(value) if value.eq_ignore_ascii_case("true") || value == "1" => {
                ToDeskActivity::Active
            }
            Some(value) if value.eq_ignore_ascii_case("false") || value == "0" => {
                ToDeskActivity::Idle
            }
            _ => ToDeskActivity::Unknown,
        },
        None if name.eq_ignore_ascii_case(LEGACY_SESSION_IMAGE) => ToDeskActivity::Active,
        None => ToDeskActivity::Idle,
    }
}

#[cfg(test)]
mod tests {
    use super::{ToDeskActivity::*, host_activity};

    #[test]
    fn video_session_requires_a_known_image_and_exact_session_role() {
        let path = Some(r"C:\Program Files\ToDesk\ToDesk.exe");
        assert_eq!(
            host_activity(
                Some("ToDesk.exe"),
                path,
                Some(r#""C:\Program Files\ToDesk\ToDesk.exe" --isVideoSession=true"#)
            ),
            Active
        );
        assert_eq!(
            host_activity(
                Some("ToDesk.exe"),
                path,
                Some("ToDesk.exe --isVideoSession")
            ),
            Active
        );
        assert_eq!(
            host_activity(
                Some("ToDesk_Session.exe"),
                Some(r"C:\Program Files\ToDesk\ToDesk_Session.exe"),
                Some("ToDesk_Session.exe --run-session"),
            ),
            Active
        );
    }

    #[test]
    fn ordinary_and_non_video_processes_are_idle() {
        let path = Some(r"C:\Program Files\ToDesk\ToDesk.exe");
        for command in [
            "ToDesk.exe",
            "ToDesk.exe --runservice",
            "ToDesk.exe --isVideoSession=false",
            "ToDesk.exe --isVideoSession=0",
            "ToDesk.exe --isCameraSession=true",
            "ToDesk.exe --isMcpToolsSession=true",
            "ToDesk.exe --note=--isVideoSession=true",
            "ToDesk.exe --isVideoSession-extra=true",
        ] {
            assert_eq!(host_activity(Some("ToDesk.exe"), path, Some(command)), Idle);
        }
        assert_eq!(
            host_activity(
                Some("ToDesk_Session.exe"),
                Some(r"C:\Program Files\ToDesk\ToDesk_Session.exe"),
                Some("ToDesk_Session.exe --isVideoSession=false"),
            ),
            Idle
        );
    }

    #[test]
    fn unreadable_or_mismatched_process_identity_is_unknown() {
        assert_eq!(
            host_activity(None, None, Some("ToDesk.exe --isVideoSession=true")),
            Unknown
        );
        assert_eq!(
            host_activity(Some("ToDesk.exe"), None, Some("--isVideoSession=true")),
            Unknown
        );
        assert_eq!(
            host_activity(
                Some("ToDesk.exe"),
                Some("ToDesk.exe"),
                Some("--isVideoSession=true")
            ),
            Unknown
        );
        assert_eq!(
            host_activity(Some("ToDesk.exe"), Some(r"C:\ToDesk\ToDesk.exe"), None),
            Unknown
        );
        assert_eq!(
            host_activity(
                Some("ToDesk.exe"),
                Some(r"C:\ToDesk\ToDesk.exe"),
                Some("ToDesk.exe --isVideoSession=maybe")
            ),
            Unknown
        );
        assert_eq!(
            host_activity(
                Some("other.exe"),
                Some(r"C:\ToDesk\ToDesk.exe"),
                Some("--isVideoSession=true")
            ),
            Absent
        );
    }
}
