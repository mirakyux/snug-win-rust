//! Shared read-only process probes for remote desktop hosts in this Windows session.

use std::os::windows::io::{FromRawHandle, OwnedHandle};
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

use crate::wide::{from_wide, to_wide};

/// Each client keeps its own public status type and role checks.
pub(crate) struct HostProbe<A> {
    pub images: [&'static str; 2],
    pub active: A,
    pub idle: A,
    pub absent: A,
    pub unknown: A,
}

type Classify<A> = fn(Option<&str>, Option<&str>, Option<&str>) -> A;

impl<A: Copy + Eq> HostProbe<A> {
    pub fn is_host_image(&self, name: &str) -> bool {
        self.images
            .iter()
            .any(|image| image.eq_ignore_ascii_case(name))
    }

    pub fn sample(&self, classify: Classify<A>) -> A {
        // Avoid WMI when the client is absent. A failed snapshot is inconclusive.
        match self.has_host_image() {
            Ok(false) => return self.absent,
            Err(_) => return self.unknown,
            Ok(true) => {}
        }
        let Ok(_com) = crate::vdd_task::Com::enter() else {
            return self.unknown;
        };
        self.query(classify).unwrap_or(self.unknown)
    }

    fn has_host_image(&self) -> windows::core::Result<bool> {
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }?;
        let _owner = unsafe { OwnedHandle::from_raw_handle(snapshot.0) };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        unsafe { Process32FirstW(snapshot, &mut entry) }?;
        loop {
            if self.is_host_image(&from_wide(&entry.szExeFile)) {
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

    fn query(&self, classify: Classify<A>) -> windows::core::Result<A> {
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
        let [main, alternate] = self.images;
        let filter = format!(
            "SELECT ExecutablePath,CommandLine,Name FROM Win32_Process WHERE SessionId={session} \
         AND (Name='{main}' OR Name='{alternate}')"
        );
        let rows = unsafe {
            service.ExecQuery(
                &BSTR::from("WQL"),
                &BSTR::from(filter),
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )
        }?;
        let mut found = self.absent;
        loop {
            let mut row = [None];
            let mut count = 0;
            let remaining = deadline
                .saturating_duration_since(Instant::now())
                .as_millis() as i32;
            if remaining == 0 {
                return Ok(self.unknown);
            }
            let status = unsafe { rows.Next(remaining, &mut row, &mut count) };
            status.ok()?;
            if status.0 == WBEM_S_TIMEDOUT.0 {
                return Ok(self.unknown);
            }
            if count == 0 {
                return Ok(found);
            }
            let Some(process) = row[0].as_ref() else {
                return Ok(self.unknown);
            };
            let name = string_property(process, w!("Name"));
            let path = string_property(process, w!("ExecutablePath"));
            let command = string_property(process, w!("CommandLine"));
            let activity = classify(name.as_deref(), path.as_deref(), command.as_deref());
            if activity == self.active {
                return Ok(activity);
            }
            if activity == self.unknown || (found == self.absent && activity == self.idle) {
                found = activity;
            }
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

pub(crate) fn arguments(command: Option<&str>) -> Option<Vec<String>> {
    let command = command.filter(|c| !c.is_empty() && !c.contains('\0'))?;
    let wide = to_wide(command);
    let mut count = 0;
    let argv = unsafe { CommandLineToArgvW(PCWSTR(wide.as_ptr()), &mut count) };
    if argv.is_null() {
        return None;
    }
    let args = unsafe { std::slice::from_raw_parts(argv, count as usize) }
        .iter()
        .skip(1)
        .map(|argument| String::from_utf16_lossy(unsafe { argument.as_wide() }))
        .collect::<Vec<_>>();
    unsafe { LocalFree(Some(HLOCAL(argv.cast()))) };
    Some(args)
}
