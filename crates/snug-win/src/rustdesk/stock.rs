//! Ordinary RustDesk: authenticated VideoConnCount, then one attributed host log.
use super::{HostIdentity, SessionIdentity, SessionSample, pipe};
use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{FILETIME, HLOCAL, LocalFree};
use windows::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoSetProxyBlanket, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
    RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::Variant::{VARIANT, VT_BSTR, VT_I4, VT_UI4};
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemLocator, WBEM_FLAG_CONNECT_USE_MAX_WAIT, WBEM_FLAG_FORWARD_ONLY,
    WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_S_TIMEDOUT, WbemLocator,
};
use windows::Win32::UI::Shell::{
    CommandLineToArgvW, FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
};
use windows::core::{BSTR, PCWSTR, w};

const MAX_LOG: u64 = 128 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Host {
    pid: u32,
    created: u64,
    log: PathBuf,
    server: bool,
}

#[derive(Default)]
pub(super) struct StockSensor {
    host: Option<Host>,
    suppressed: bool,
    retry_at: Option<Instant>,
    log: Log,
}

impl StockSensor {
    pub(super) fn sample(&mut self, expected: &Path) -> SessionSample {
        let now = Instant::now();
        let mut rejected = false;
        // A successfully authenticated count does not need command-line/WMI
        // privileges. Only the log fallback requires proving a unique host role.
        if !self.suppressed && self.retry_at.is_none_or(|at| now >= at) {
            match pipe::connections(expected) {
                Ok((count, pid, created)) => {
                    self.retry_at = None;
                    return if count == 0 {
                        SessionSample::Idle
                    } else {
                        SessionSample::Active {
                            session_id: SessionIdentity {
                                host: HostIdentity { pid, created },
                                controller: None,
                            },
                            viewport: None,
                        }
                    };
                }
                Err(error) => {
                    rejected = matches!(
                        error.kind(),
                        io::ErrorKind::PermissionDenied
                            | io::ErrorKind::UnexpectedEof
                            | io::ErrorKind::BrokenPipe
                    );
                    self.retry_at = Some(now + Duration::from_secs(16));
                }
            }
        }
        // A failed pipe is never evidence of zero connections. Bind suppression
        // and logs to the exact host PID plus creation time, not an oldest PID.
        let host = match find_host(expected) {
            Ok(Some(host)) => host,
            Ok(None) => {
                *self = Self::default();
                return SessionSample::Idle;
            }
            Err(_) => {
                self.host = None;
                self.log = Log::default();
                self.suppressed = false;
                return SessionSample::Unavailable;
            }
        };
        if self.host.as_ref() != Some(&host) {
            self.host = Some(host.clone());
            self.log = Log::default();
            self.suppressed = false;
            if !rejected {
                self.retry_at = None;
            }
        }
        self.suppressed |= rejected;
        match self.log.sample(&host) {
            Ok(Some(true)) => active(&host),
            Ok(Some(false)) => SessionSample::Idle,
            _ => SessionSample::Unavailable,
        }
    }
}

fn active(host: &Host) -> SessionSample {
    // Stock has no controller session ID or canvas. This identity tracks only
    // the controlled-host process generation, with no invented controller ID.
    SessionSample::Active {
        session_id: SessionIdentity {
            host: HostIdentity {
                pid: host.pid,
                created: host.created,
            },
            controller: None,
        },
        viewport: None,
    }
}

/// Select the explicit --server when present; otherwise a sole default GUI host.
/// Multiple candidate hosts or an unreadable command line are ambiguous. Count
/// all Windows sessions so another login cannot write the same role's log.
fn find_host(expected: &Path) -> io::Result<Option<Host>> {
    let _com = crate::vdd_task::Com::enter()?;
    let deadline = Instant::now() + Duration::from_secs(2);
    let locator: IWbemLocator =
        unsafe { CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER) }
            .map_err(io::Error::other)?;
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
    }
    .map_err(io::Error::other)?;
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
    }
    .map_err(io::Error::other)?;
    let rows = unsafe {
        service.ExecQuery(&BSTR::from("WQL"), &BSTR::from(
        "SELECT ProcessId,SessionId,CommandLine FROM Win32_Process WHERE Name='rustdesk.exe'"),
        WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY, None)
    }
    .map_err(io::Error::other)?;
    let mut candidates = Vec::new();
    loop {
        let mut row = [None];
        let mut count = 0;
        let remaining = deadline
            .saturating_duration_since(Instant::now())
            .as_millis() as i32;
        if remaining == 0 {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "RustDesk process query timed out",
            ));
        }
        let result = unsafe { rows.Next(remaining, &mut row, &mut count) };
        result.ok().map_err(io::Error::other)?;
        if result.0 == WBEM_S_TIMEDOUT.0 {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "RustDesk process query timed out",
            ));
        }
        if count == 0 {
            break;
        }
        let row = row[0].as_ref().ok_or_else(ambiguous)?;
        let pid = number(row, w!("ProcessId")).ok_or_else(ambiguous)?;
        let session = number(row, w!("SessionId")).ok_or_else(ambiguous)?;
        let command = string(row, w!("CommandLine")).ok_or_else(ambiguous)?;
        if let Some(server) = host_role(&command)? {
            candidates.push((pid, session, server));
        }
    }
    if candidates.iter().any(|c| c.2) {
        candidates.retain(|c| c.2);
    }
    if candidates.is_empty() {
        return Ok(None);
    }
    if candidates.len() != 1 {
        return Err(ambiguous());
    }
    let (pid, session, server) = candidates[0];
    let mut ours = 0;
    unsafe { ProcessIdToSessionId(std::process::id(), &mut ours) }.map_err(io::Error::other)?;
    if session != ours {
        return Err(ambiguous());
    }
    let image = std::fs::canonicalize(pipe::process_image(pid)?)?;
    let expected = std::fs::canonicalize(expected)?;
    if !image.as_os_str().eq_ignore_ascii_case(expected.as_os_str()) {
        return Err(ambiguous());
    }
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
        .map_err(io::Error::other)?;
    let _process = unsafe { OwnedHandle::from_raw_handle(process.0) };
    let (mut created, mut exited, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) }
        .map_err(io::Error::other)?;
    if exited.dwHighDateTime != 0 || exited.dwLowDateTime != 0 {
        return Err(ambiguous());
    }
    let mut token = windows::Win32::Foundation::HANDLE::default();
    unsafe { OpenProcessToken(process, windows::Win32::Security::TOKEN_QUERY, &mut token) }
        .map_err(io::Error::other)?;
    let _token = unsafe { OwnedHandle::from_raw_handle(token.0) };
    let folder =
        unsafe { SHGetKnownFolderPath(&FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, Some(token)) }
            .map_err(io::Error::other)?;
    let value = unsafe { folder.to_string() };
    unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(folder.0.cast())) };
    let mut log = PathBuf::from(value.map_err(io::Error::other)?)
        .join("RustDesk")
        .join("log");
    if server {
        log.push("server");
    }
    log.push("RustDesk_rCURRENT.log");
    let created = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    Ok(Some(Host {
        pid,
        created,
        log,
        server,
    }))
}

fn string(row: &IWbemClassObject, name: PCWSTR) -> Option<String> {
    let mut value = VARIANT::default();
    unsafe { row.Get(name, 0, &mut value, None, None) }.ok()?;
    (value.vt() == VT_BSTR)
        .then(|| unsafe { value.Anonymous.Anonymous.Anonymous.bstrVal.display().to_string() })
}

fn number(row: &IWbemClassObject, name: PCWSTR) -> Option<u32> {
    let mut value = VARIANT::default();
    unsafe { row.Get(name, 0, &mut value, None, None) }.ok()?;
    match value.vt() {
        VT_I4 => u32::try_from(unsafe { value.Anonymous.Anonymous.Anonymous.lVal }).ok(),
        VT_UI4 => Some(unsafe { value.Anonymous.Anonymous.Anonymous.ulVal }),
        _ => None,
    }
}

fn host_role(command: &str) -> io::Result<Option<bool>> {
    if command.is_empty() || command.contains('\0') {
        return Err(ambiguous());
    }
    let command = crate::wide::to_wide(command);
    let mut count = 0;
    let argv = unsafe { CommandLineToArgvW(PCWSTR(command.as_ptr()), &mut count) };
    if argv.is_null() {
        return Err(ambiguous());
    }
    let args: Vec<String> = unsafe { std::slice::from_raw_parts(argv, count as usize) }
        .iter()
        .map(|p| unsafe { p.to_string() }.unwrap_or_default())
        .collect();
    unsafe { LocalFree(Some(HLOCAL(argv.cast()))) };
    Ok(if args.len() == 1 {
        Some(false)
    } else if args.get(1).is_some_and(|a| a == "--server") {
        Some(true)
    } else {
        None
    })
}

fn ambiguous() -> io::Error {
    io::Error::other("RustDesk host identity is ambiguous")
}

#[derive(Default)]
struct Log {
    identity: Option<(u32, u32, u32)>,
    streams: HashSet<u32>,
    initialized: bool,
    attributed: bool,
    position: u64,
    pending: Vec<u8>,
}

impl Log {
    fn sample(&mut self, host: &Host) -> io::Result<Option<bool>> {
        // A role-specific startup marker is available only for --server. GUI
        // hosts remain usable through authenticated IPC; their log alone cannot
        // establish a process generation.
        if !host.server {
            return Ok(None);
        }
        // Follow just this file in bounded chunks. A missing rotation segment
        // cannot prove all streams stopped; do not infer idle from an empty tail.
        let mut file = File::open(&host.log)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        unsafe {
            GetFileInformationByHandle(
                windows::Win32::Foundation::HANDLE(file.as_raw_handle()),
                &mut info,
            )
        }
        .map_err(io::Error::other)?;
        let identity = (
            info.dwVolumeSerialNumber,
            info.nFileIndexHigh,
            info.nFileIndexLow,
        );
        let length = file.metadata()?.len();
        if self.identity != Some(identity) || length < self.position {
            *self = Self {
                identity: Some(identity),
                attributed: self.attributed,
                ..Default::default()
            };
        }
        file.seek(SeekFrom::Start(self.position))?;
        let mut data = Vec::new();
        file.by_ref().take(MAX_LOG).read_to_end(&mut data)?;
        self.position += data.len() as u64;
        self.consume(host, &data)?;
        if self.position < file.metadata()?.len() {
            return Ok(None);
        }
        Ok(self.activity())
    }

    fn consume(&mut self, host: &Host, data: &[u8]) -> io::Result<()> {
        self.pending.extend_from_slice(data);
        let complete = self
            .pending
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |at| at + 1);
        let text = std::str::from_utf8(&self.pending[..complete]).map_err(io::Error::other)?;
        let start = (host.created / 10_000) as i64 - 11_644_473_600_000;
        // Require the role's own startup marker within this exact process's
        // creation window. Old log tails do not establish a new host generation.
        for raw in text.split_inclusive('\n') {
            if !raw.ends_with('\n') {
                break;
            }
            let Some((stamp, body)) = parse_line(raw) else {
                continue;
            };
            if stamp < start - 2000 {
                continue;
            }
            if body.contains("start --server with user ") && (stamp - start).abs() <= 2000 {
                self.initialized = true;
                self.attributed = true;
                self.streams.clear();
            }
            if self.attributed {
                if let Some((started, monitor)) = stream_event(body) {
                    if started {
                        self.streams.insert(monitor);
                    } else {
                        self.streams.remove(&monitor);
                    }
                }
            }
        }
        self.pending.drain(..complete);
        if self.pending.len() > 8192 {
            *self = Self::default();
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "RustDesk log line too long",
            ));
        }
        Ok(())
    }

    fn activity(&self) -> Option<bool> {
        if !self.streams.is_empty() {
            Some(true)
        } else {
            self.initialized.then_some(false)
        }
    }
}

fn stream_event(body: &str) -> Option<(bool, u32)> {
    for (marker, started) in [
        ("new video service: monitor", true),
        ("stop video service: monitor", false),
    ] {
        if let Some((_, rest)) = body.split_once(marker) {
            let length = rest.bytes().take_while(u8::is_ascii_digit).count();
            if length == 0
                || rest
                    .as_bytes()
                    .get(length)
                    .is_some_and(u8::is_ascii_alphanumeric)
            {
                return None;
            }
            return Some((started, rest[..length].parse().ok()?));
        }
    }
    None
}

fn parse_line(line: &str) -> Option<(i64, &str)> {
    let (date, body) = line.strip_prefix('[')?.split_once(']')?;
    Some((timestamp(date)?, body))
}

/// RustDesk's timestamp includes its numeric timezone. Parse it without a new
/// dependency and compare UTC milliseconds against the Win32 creation FILETIME.
fn timestamp(date: &str) -> Option<i64> {
    let parts: Vec<_> = date.split(' ').collect();
    if parts.len() != 3 {
        return None;
    }
    let ymd: Vec<i64> = parts[0]
        .split('-')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    let (hms, fraction) = parts[1].split_once('.')?;
    let hms: Vec<i64> = hms
        .split(':')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    let offset = parts[2];
    if ymd.len() != 3
        || hms.len() != 3
        || !offset.is_ascii()
        || offset.len() != 6
        || &offset[3..4] != ":"
        || !matches!(offset.as_bytes()[0], b'+' | b'-')
    {
        return None;
    }
    let (year, month, day) = (ymd[0], ymd[1], ymd[2]);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if !(1..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=days[(month - 1) as usize]).contains(&day)
        || !(0..=23).contains(&hms[0])
        || !(0..=59).contains(&hms[1])
        || !(0..=59).contains(&hms[2])
        || fraction.is_empty()
        || fraction.len() > 9
        || !fraction.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let hours: i64 = offset[1..3].parse().ok()?;
    let minutes: i64 = offset[4..6].parse().ok()?;
    if hours > 14 || minutes > 59 || (hours == 14 && minutes != 0) {
        return None;
    }
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let month = month + if month > 2 { -3 } else { 9 };
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + (153 * month + 2) / 5 + day - 1;
    let days = era * 146097 + doe - 719468;
    let offset = (hours * 60 + minutes) * 60 * if offset.starts_with('-') { -1 } else { 1 };
    let millis: i64 = format!("{fraction:0<3}")[..3].parse().ok()?;
    Some((days * 86400 + hms[0] * 3600 + hms[1] * 60 + hms[2] - offset) * 1000 + millis)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exact_controlled_host_roles_are_candidates() {
        assert_eq!(
            host_role(r#""C:\Program Files\RustDesk\rustdesk.exe" --server"#).unwrap(),
            Some(true)
        );
        assert_eq!(
            host_role(r#""C:\Program Files\RustDesk\rustdesk.exe""#).unwrap(),
            Some(false)
        );
        for command in [
            "rustdesk --service",
            "rustdesk --cm",
            "rustdesk --serverx",
            "rustdesk --note=--server",
        ] {
            assert_eq!(host_role(command).unwrap(), None);
        }
        assert!(host_role("").is_err());
    }

    #[test]
    fn stream_events_require_a_complete_monitor_number() {
        assert_eq!(
            stream_event("INFO new video service: monitor0"),
            Some((true, 0))
        );
        assert_eq!(
            stream_event("INFO stop video service: monitor12, done"),
            Some((false, 12))
        );
        assert_eq!(stream_event("INFO new video service: monitor0oops"), None);
        assert_eq!(stream_event("INFO new video service: monitor-1"), None);
    }

    #[test]
    fn timestamps_validate_calendar_and_normalize_the_offset() {
        assert_eq!(timestamp("1970-01-01 00:00:00.000 +00:00"), Some(0));
        assert_eq!(timestamp("1970-01-01 08:00:00.123 +08:00"), Some(123));
        assert_eq!(timestamp("1969-12-31 19:00:00.123 -05:00"), Some(123));
        assert_eq!(timestamp("2026-02-29 08:00:00.000 +08:00"), None);
        assert_eq!(timestamp("2024-02-29 08:00:00.000 +14:01"), None);
        assert_eq!(timestamp("2024-02-29 08:00:00.000 +é:01"), None);
    }

    #[test]
    fn logs_need_the_same_host_startup_and_never_combine_partial_or_old_events() {
        let at = timestamp("2026-12-08 08:00:00.000 +08:00").unwrap();
        let host = Host {
            pid: 42,
            created: ((at + 11_644_473_600_000) as u64) * 10_000,
            log: PathBuf::new(),
            server: true,
        };
        let mut log = Log::default();
        log.consume(&host, b"[2026-12-07 08:00:00.000 +08:00] start --server with user old\n[2026-12-08 08:00:01.000 +08:00] new video service: monitor0\n").unwrap();
        assert_eq!(
            log.activity(),
            None,
            "old generation cannot authorize a new stream"
        );
        log.consume(&host, b"[2026-12-08 08:00:00.100 +08:00] start --server with user user\n[2026-12-08 08:00:02.000 +08:00] new video service: monitor").unwrap();
        assert_eq!(log.activity(), Some(false), "partial line is not an event");
        log.consume(&host, b"0\n").unwrap();
        assert_eq!(log.activity(), Some(true));
        log.consume(
            &host,
            b"[2026-12-08 08:00:03.000 +08:00] stop video service: monitor0\n",
        )
        .unwrap();
        assert_eq!(log.activity(), Some(false));
        let next = Host {
            created: host.created + 10_000_000,
            ..host.clone()
        };
        let mut replaced = Log::default();
        replaced
            .consume(
                &next,
                b"[2026-12-08 08:00:03.000 +08:00] new video service: monitor0\n",
            )
            .unwrap();
        assert_eq!(
            replaced.activity(),
            None,
            "a process replacement must prove its own startup"
        );
    }
}
