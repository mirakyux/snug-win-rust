//! Observe CrossDesk desktop sharing without changing the remote application.

pub mod restart;

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use windows::Win32::Foundation::{CloseHandle, ERROR_NO_MORE_FILES, FILETIME, HANDLE, SYSTEMTIME};
use windows::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    GetCurrentProcessId, GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::core::PWSTR;

const LOG_FILES: [&str; 4] = [
    "crossdesk.log",
    "crossdesk.1.log",
    "crossdesk.2.log",
    "crossdesk.3.log",
];
const LOG_TAIL_BYTES: u64 = 128 * 1024;
const SHARING_STARTED: &str =
    "Requested display and system idle-sleep inhibition for screen sharing";
const SHARING_STOPPED: &str = "Released screen sharing power inhibitors";
const LAST_CONTROLLER_LEFT: &str = "Last remote controller disconnected;";
const HOST_ATTACHED: &str = "GUI attached to persistent host; no second signaling login";

/// Experimental observation of the desktop host in Snug's Windows session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrossDeskActivity {
    Inactive,
    Active,
    Unknown,
}

/// Process presence is independent of whether its desktop log says it is sharing.
#[derive(Clone)]
pub struct CrossDeskReading {
    pub host: Option<(u32, String)>,
    pub activity: CrossDeskActivity,
    pub slots: Option<Vec<String>>,
}

#[derive(Default)]
pub struct CrossDeskSensor {
    observation: Mutex<Observation>,
}

#[derive(Default)]
struct Observation {
    process: Option<(u32, String)>,
    logs: Vec<LogTail>,
}

impl CrossDeskSensor {
    pub fn new() -> Self {
        Self::default()
    }

    /// CrossDesk v1.7.7+ records its sharing transitions in the desktop log. The Windows
    /// power-request list requires elevation, whereas the desktop log is read-only and
    /// available in the interactive session. Missing or ambiguous logs yield Unknown.
    pub fn sample(&self) -> CrossDeskActivity {
        self.read().activity
    }

    pub fn read(&self) -> CrossDeskReading {
        let unknown = CrossDeskReading { host: None, activity: CrossDeskActivity::Unknown, slots: None };
        let Ok(mut observation) = self.observation.lock() else {
            return unknown;
        };
        let process = match crossdesk_process() {
            Ok(Some(process)) => process,
            Ok(None) => {
                *observation = Observation::default();
                return CrossDeskReading { host: None, activity: CrossDeskActivity::Inactive, slots: None };
            }
            Err(_) => return unknown,
        };
        let Some((executable, started_at)) = process_identity(process) else {
            return unknown;
        };

        let generation = (process, started_at);
        if observation.process.as_ref() != Some(&generation) {
            let installed = host_log_directory(process);
            let portable = executable.parent().map(|path| path.join("logs"));
            observation.logs = installed
                .into_iter()
                .chain(portable)
                .map(LogTail::new)
                .collect();
            observation.process = Some(generation.clone());
        }
        let activity = observation.activity(&generation.1);
        let mut sources = observation.logs.iter().filter_map(|log| log.cursor.as_ref()?.history.registered());
        let slots = sources.next().filter(|first| sources.all(|other| other == *first));
        CrossDeskReading { host: Some(generation), activity, slots }
    }
}

impl Observation {
    fn activity(&mut self, started_at: &str) -> CrossDeskActivity {
        let mut readings = self
            .logs
            .iter_mut()
            .filter_map(|log| log.activity(started_at));
        let Some(mut latest) = readings.next() else {
            return CrossDeskActivity::Unknown;
        };
        for reading in readings {
            if reading.stamp == latest.stamp && reading.activity != latest.activity {
                return CrossDeskActivity::Unknown;
            }
            if reading.stamp > latest.stamp {
                latest = reading;
            }
        }
        latest.activity
    }
}

fn crossdesk_process() -> windows::core::Result<Option<u32>> {
    let mut our_session = 0;
    unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut our_session) }?;
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }?;
    let result = (|| {
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut candidates = Vec::new();
        unsafe { Process32FirstW(snapshot, &mut entry) }?;
        loop {
            let end = entry
                .szExeFile
                .iter()
                .position(|&unit| unit == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
            if name.eq_ignore_ascii_case("CrossDesk.exe") {
                let mut session = 0;
                unsafe { ProcessIdToSessionId(entry.th32ProcessID, &mut session) }?;
                if session == our_session {
                    candidates.push((entry.th32ProcessID, entry.th32ParentProcessID));
                }
            }
            if let Err(error) = unsafe { Process32NextW(snapshot, &mut entry) } {
                if error.code() != ERROR_NO_MORE_FILES.to_hresult() { return Err(error); }
                return restart::interactive_candidate(&candidates);
            }
        }
    })();
    let _ = unsafe { CloseHandle(snapshot) };
    result
}

fn host_log_directory(pid: u32) -> Option<PathBuf> {
    use windows::Win32::Security::TOKEN_QUERY;
    use windows::Win32::System::Threading::OpenProcessToken;
    use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    use windows::Win32::System::Com::CoTaskMemFree;
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut token = HANDLE::default();
    let opened = unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) };
    let _ = unsafe { CloseHandle(process) };
    opened.ok()?;
    let folder = unsafe { SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, Some(token)) };
    let _ = unsafe { CloseHandle(token) };
    let folder = folder.ok()?;
    let local = unsafe { folder.to_string() };
    unsafe { CoTaskMemFree(Some(folder.0.cast())) };
    Some(PathBuf::from(local.ok()?).join("CrossDesk").join("logs"))
}

fn process_identity(process_id: u32) -> Option<(PathBuf, String)> {
    let process =
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id) }.ok()?;
    let result = (|| {
        let mut image = vec![0u16; 32_768];
        let mut len = image.len() as u32;
        let mut created = FILETIME::default();
        let mut exited = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        unsafe {
            QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_WIN32,
                PWSTR(image.as_mut_ptr()),
                &mut len,
            )
            .ok()?;
            GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user).ok()?;
        }
        if exited.dwHighDateTime != 0 || exited.dwLowDateTime != 0 {
            return None;
        }
        let mut utc = SYSTEMTIME::default();
        let mut local = SYSTEMTIME::default();
        unsafe {
            FileTimeToSystemTime(&created, &mut utc).ok()?;
            SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).ok()?;
        }
        use std::os::windows::ffi::OsStringExt;
        let executable = PathBuf::from(std::ffi::OsString::from_wide(&image[..len as usize]));
        // The snapshot PID could have been reused before OpenProcess. Recheck the
        // image and the session while its process handle is still open.
        let mut session = 0;
        let mut ours = 0;
        unsafe {
            ProcessIdToSessionId(process_id, &mut session).ok()?;
            ProcessIdToSessionId(GetCurrentProcessId(), &mut ours).ok()?;
        }
        if session != ours || !executable.file_name()?.to_str()?.eq_ignore_ascii_case("CrossDesk.exe") {
            return None;
        }
        let stamp = format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
            local.wYear,
            local.wMonth,
            local.wDay,
            local.wHour,
            local.wMinute,
            local.wSecond,
            local.wMilliseconds
        );
        Some((executable, stamp))
    })();
    let _ = unsafe { CloseHandle(process) };
    result
}

#[derive(Clone)]
struct LogReport {
    stamp: String,
    activity: CrossDeskActivity,
}

#[derive(Default, Clone)]
struct LogHistory {
    report: Option<LogReport>,
    // CrossDesk writes its initial enumeration and subsequent slot updates.
    // A late attach or a truncated startup log cannot prove the complete list.
    slots: std::collections::BTreeMap<u32, (String, bool)>,
    rollback_slots: Option<std::collections::BTreeMap<u32, (String, bool)>>,
    started: bool,
    rejected_gui: bool,
}

impl LogHistory {
    fn take(&mut self, line: &[u8], generation: &str) {
        let Some((stamp, message)) = log_message(line, generation) else { return };
        if message == "Logger initialized" {
            if self.started && !self.rejected_gui && !self.slots.is_empty() {
                self.rollback_slots = Some(self.slots.clone());
            }
            self.slots.clear();
            self.started = true;
            self.rejected_gui = false;
        } else if message == HOST_ATTACHED {
            // A GUI advertises its own fresh list before attaching. It cannot prove
            // that the persistent host registered those newer displays.
            self.slots = self.rollback_slots.clone().unwrap_or_default();
            self.started = self.rollback_slots.is_some();
            self.rejected_gui = true;
        } else if !self.rejected_gui
            && let Some((id, name, available)) = display_slot(message)
        {
            if id == 0 {
                // CrossDesk 1.7.8 re-enumerates on a new connection without a new
                // Logger initialized. Slot zero starts a complete fresh list;
                // obsolete higher slots must not survive a shorter enumeration.
                self.slots.clear();
                self.started = true;
            }
            if self.started {
                self.slots.insert(id, (name, available));
            }
        }
        if let Some(activity) = message_activity(message) {
            self.report = Some(LogReport { stamp: stamp.to_owned(), activity });
        }
    }

    fn registered(&self) -> Option<Vec<String>> {
        if !self.started || self.slots.is_empty() { return None; }
        let mut names: Vec<_> = self.slots.values().filter(|(_, available)| *available)
            .map(|(name, _)| name.to_ascii_uppercase()).collect();
        names.sort();
        names.dedup();
        Some(names)
    }
}

fn display_slot(message: &str) -> Option<(u32, String, bool)> {
    let (id, name, available) = if let Some(slot) = message.strip_prefix("DXGI: session display slot=") {
        let (id, rest) = slot.split_once(" name='")?;
        let (name, rest) = rest.split_once("' available=")?;
        let (available, _) = rest.split_once(" bounds=(")?;
        (id.trim().parse().ok()?, name, available.parse().ok()?)
    } else {
        let rest = message.strip_prefix("index:")?;
        let (id, rest) = rest.split_once(", display name:")?;
        let (name, _) = rest.split_once(", is primary:")?;
        (id.trim().parse().ok()?, name.trim(), true)
    };
    let normalized = name.strip_prefix(r"\\.\").unwrap_or(name).to_ascii_uppercase();
    let suffix = normalized.strip_prefix("DISPLAY")?;
    if suffix.is_empty() || !suffix.bytes().all(|c| c.is_ascii_digit()) { return None; }
    Some((id, normalized, available))
}

/// Test CrossDesk's cached slot names against a fresh complete active topology.
pub fn any_unreachable(slots: &[String], online: &[crate::display::MonitorSnapshot], ready: &[(String, u32)]) -> Option<bool> {
    use std::collections::HashSet;
    if ready.is_empty() { return Some(false); }
    let mut online_names = HashSet::new();
    let mut missing = 0;
    for monitor in online {
        let name = monitor.device_name.strip_prefix(r"\\.\")?.to_ascii_uppercase();
        let number = name.strip_prefix("DISPLAY")?;
        if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) || !online_names.insert(name.clone()) {
            return None;
        }
        if ready.iter().any(|(_, id)| monitor.stable_id == *id) && !slots.contains(&name) {
            missing += 1;
        }
    }
    if ready.iter().any(|(_, id)| online.iter().filter(|m| m.stable_id == *id).count() != 1) {
        return None;
    }
    let vacant = slots.iter().filter(|name| !online_names.contains(*name)).count();
    Some(missing > vacant)
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FileIdentity {
    volume: u32,
    index: u64,
}

struct LogFile {
    file: File,
    id: FileIdentity,
    len: u64,
}

impl LogFile {
    fn open(path: &Path) -> std::io::Result<Self> {
        let file = File::open(path)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }?;
        Ok(Self {
            file,
            id: FileIdentity {
                volume: info.dwVolumeSerialNumber,
                index: (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
            },
            len: (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow),
        })
    }

    fn scan(
        &mut self,
        start: u64,
        skip_partial: bool,
        started_at: &str,
        history: &mut LogHistory,
    ) -> Option<u64> {
        let len = usize::try_from(self.len.checked_sub(start)?).ok()?;
        if len > LOG_TAIL_BYTES as usize {
            return None;
        }
        let mut bytes = vec![0; len];
        self.file.seek(SeekFrom::Start(start)).ok()?;
        self.file.read_exact(&mut bytes).ok()?;
        // A writer can finish an incomplete last line before the next sample.
        let complete = bytes
            .iter()
            .rposition(|&byte| byte == b'\n')
            .map_or(0, |index| index + 1);
        let mut lines = bytes[..complete].split_inclusive(|&byte| byte == b'\n');
        if skip_partial {
            lines.next();
        }
        for line in lines { history.take(line, started_at); }
        Some(start + complete as u64)
    }

    fn checkpoint(&mut self, offset: u64) -> Option<Vec<u8>> {
        if offset > self.len {
            return None;
        }
        let start = offset.saturating_sub(64);
        let mut bytes = vec![0; (offset - start) as usize];
        self.file.seek(SeekFrom::Start(start)).ok()?;
        self.file.read_exact(&mut bytes).ok()?;
        Some(bytes)
    }

    fn continue_from(
        &mut self,
        cursor: &LogCursor,
        started_at: &str,
    ) -> Option<(u64, LogHistory)> {
        if self.id != cursor.id || self.checkpoint(cursor.offset)? != cursor.checkpoint {
            return None;
        }
        let mut history = cursor.history.clone();
        let offset = self.scan(cursor.offset, false, started_at, &mut history)?;
        Some((offset, history))
    }
}

struct LogCursor {
    id: FileIdentity,
    offset: u64,
    checkpoint: Vec<u8>,
    history: LogHistory,
}

impl LogCursor {
    fn record(log: &mut LogFile, offset: u64, history: LogHistory) -> Option<Self> {
        Some(Self {
            id: log.id,
            offset,
            checkpoint: log.checkpoint(offset)?,
            history,
        })
    }
}

struct LogTail {
    directory: PathBuf,
    cursor: Option<LogCursor>,
}

impl LogTail {
    fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            cursor: None,
        }
    }

    fn activity(&mut self, started_at: &str) -> Option<LogReport> {
        let previous = self.cursor.take();
        let mut log = LogFile::open(&self.directory.join(LOG_FILES[0])).ok()?;
        let incremental = previous.as_ref().and_then(|cursor| {
            if cursor.id == log.id { return log.continue_from(cursor, started_at); }
            let mut rotated = LogFile::open(&self.directory.join(LOG_FILES[1])).ok()?;
            let (_, mut history) = rotated.continue_from(cursor, started_at)?;
            let offset = log.scan(0, false, started_at, &mut history)?;
            Some((offset, history))
        });
        let (offset, history) = match incremental {
            Some(latest) => latest,
            None => {
                let mut history = LogHistory::default();
                let mut rotated = Vec::new();
                for name in &LOG_FILES[1..] {
                    let Ok(file) = LogFile::open(&self.directory.join(name)) else { break };
                    rotated.push(file);
                }
                for file in rotated.iter_mut().rev() {
                    let start = file.len.saturating_sub(LOG_TAIL_BYTES);
                    if start != 0 { history = LogHistory::default(); }
                    file.scan(start, start != 0, started_at, &mut history)?;
                }
                let start = log.len.saturating_sub(LOG_TAIL_BYTES);
                if start != 0 { history = LogHistory::default(); }
                let offset = log.scan(start, start != 0, started_at, &mut history)?;
                (offset, history)
            }
        };
        self.remember(&mut log, offset, history)
    }

    fn remember(&mut self, log: &mut LogFile, offset: u64, history: LogHistory) -> Option<LogReport> {
        let report = history.report.clone();
        self.cursor = LogCursor::record(log, offset, history);
        report
    }
}

fn log_message<'a>(line: &'a [u8], started_at: &str) -> Option<(&'a str, &'a str)> {
    let line = std::str::from_utf8(line.strip_suffix(b"\n")?)
        .ok()?
        .trim_end_matches('\r');
    let (stamp, message) = line
        .strip_prefix('[')?
        .split_once("] [crossdesk] [info] ")?;
    if stamp.len() != 23 || stamp < started_at {
        return None;
    }
    let message = if let Some(source) = message.strip_prefix('[') {
        let (location, message) = source.split_once("] ")?;
        let (file, line) = location.rsplit_once(':')?;
        if file.is_empty() || line.is_empty() || !line.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        message
    } else {
        message
    };
    Some((stamp, message))
}

/// Bounded diagnostic readers may inspect rotated logs after the desktop host exits.
pub fn history_files() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(Some(pid)) = crossdesk_process() {
        dirs.extend(host_log_directory(pid));
        if let Some((exe, _)) = process_identity(pid) {
            dirs.extend(exe.parent().map(|p| p.join("logs")));
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(local).join("CrossDesk/logs"));
    }
    dirs.sort();
    dirs.dedup();
    dirs.into_iter().flat_map(|dir| LOG_FILES.map(|name| dir.join(name))).collect()
}

#[derive(Debug)]
pub enum HistoryEvent {
    Sharing(CrossDeskActivity),
    Registered(String, bool),
    CaptureTarget(u32),
}

pub fn history_event(line: &[u8]) -> Option<(i64, HistoryEvent)> {
    use windows::Win32::System::Time::{SystemTimeToFileTime, TzSpecificLocalTimeToSystemTimeEx};
    let (stamp, message) = log_message(line, "")?;
    let event = if let Some((_, name, available)) = display_slot(message) {
        HistoryEvent::Registered(name, available)
    } else if let Some(slot) = selected_slot(message) {
        HistoryEvent::CaptureTarget(slot)
    } else {
        HistoryEvent::Sharing(message_activity(message)?)
    };
    let number = |a, b| stamp.get(a..b)?.parse::<u16>().ok();
    let local = SYSTEMTIME { wYear: number(0,4)?, wMonth: number(5,7)?, wDay: number(8,10)?,
        wHour: number(11,13)?, wMinute: number(14,16)?, wSecond: number(17,19)?,
        wMilliseconds: number(20,23)?, ..Default::default() };
    let mut utc = SYSTEMTIME::default();
    let mut time = FILETIME::default();
    unsafe {
        TzSpecificLocalTimeToSystemTimeEx(None, &local, &mut utc).ok()?;
        SystemTimeToFileTime(&utc, &mut time).ok()?;
    }
    let ticks = (i64::from(time.dwHighDateTime) << 32) | i64::from(time.dwLowDateTime);
    Some((ticks / 10_000 - 11_644_473_600_000, event))
}

fn selected_slot(message: &str) -> Option<u32> {
    // v1.7.7 Windows DXGI/WGC capturers only; the peer's advertised list can include
    // monitors that are never captured. Keep only the numeric index from the log.
    ["DXGI: switched to monitor ", "Switching to monitor ", "Default on monitor ", "Reset to initial monitor "]
        .into_iter().find_map(|prefix| message.strip_prefix(prefix))?
        .split_once(':')?.0.parse().ok()
}

fn message_activity(message: &str) -> Option<CrossDeskActivity> {
    let activity = match message {
        SHARING_STARTED => CrossDeskActivity::Active,
        SHARING_STOPPED | "Logger initialized" => CrossDeskActivity::Inactive,
        HOST_ATTACHED => CrossDeskActivity::Unknown,
        _ if message.starts_with(LAST_CONTROLLER_LEFT) => CrossDeskActivity::Inactive,
        _ if message.starts_with("Privacy: ")
            && message.ends_with(", reason=Enabling privacy on connection") =>
        {
            CrossDeskActivity::Active
        }
        "System audio capture started" => CrossDeskActivity::Active,
        _ if message
            .strip_prefix("System audio capture started (attempt ")
            .and_then(|attempt| attempt.strip_suffix(')'))
            .is_some_and(|attempt| {
                !attempt.is_empty() && attempt.bytes().all(|byte| byte.is_ascii_digit())
            }) =>
        {
            CrossDeskActivity::Active
        }
        // Both the viewer and host advertise their local displays.
        _ => return None,
    };
    Some(activity)
}

#[cfg(test)]
fn report_line<'a>(line: &'a [u8], started_at: &str) -> Option<(&'a str, CrossDeskActivity)> {
    let (stamp, message) = log_message(line, started_at)?;
    Some((stamp, message_activity(message)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn slot_updates_require_a_complete_list_and_reject_attached_gui_inventory() {
        let stamp = "2026-12-01 01:02:03.456";
        let mut h = LogHistory::default();
        let line = |msg: &str| format!("[{stamp}] [crossdesk] [info] {msg}\n");
        let slot = r"DXGI: session display slot=0 name='\\.\DISPLAY2' available=true bounds=(0,0,1920,1080)";
        h.take(line(&slot.replace("slot=0", "slot=1")).as_bytes(), stamp);
        assert_eq!(h.registered(), None);
        h.take(line("Logger initialized").as_bytes(), stamp);
        h.take(line(slot).as_bytes(), stamp);
        assert_eq!(h.registered(), Some(vec!["DISPLAY2".into()]));
        h.take(line(&slot.replace("=true", "=false")).as_bytes(), stamp);
        assert_eq!(h.registered(), Some(Vec::new()));
        h.take(line(HOST_ATTACHED).as_bytes(), stamp);
        assert_eq!(h.registered(), None);
    }

    #[test]
    fn slot_zero_replaces_the_previous_178_connection_inventory() {
        let stamp = "2026-12-06 01:02:03.456";
        let mut h = LogHistory::default();
        let mut take = |slot, display| {
            let line = format!(
                "[{stamp}] [crossdesk] [info] [screen_capturer_dxgi.cpp:223] DXGI: session display slot={slot} name='DISPLAY{display}' available=true bounds=(0,0;540,950), selected=false\n"
            );
            h.take(line.as_bytes(), stamp);
        };
        // A 1.7.8 connection re-list is sufficient even when startup rotated out.
        take(0, 1);
        take(1, 57);
        take(2, 58);
        take(0, 1);
        take(1, 59);
        assert_eq!(
            h.registered(),
            Some(vec!["DISPLAY1".into(), "DISPLAY59".into()])
        );
    }

    #[test]
    fn gui_attach_rolls_back_to_host_inventory_and_ignores_its_later_slots() {
        let stamp = "2026-12-06 01:02:03.456";
        let mut h = LogHistory::default();
        let line = |message: &str| format!("[{stamp}] [crossdesk] [info] {message}\n");
        let slot = |id, display| {
            format!(
                "DXGI: session display slot={id} name='DISPLAY{display}' available=true bounds=(0,0;540,950), selected=false"
            )
        };
        for message in [
            "Logger initialized".into(),
            slot(0, 1),
            slot(1, 57),
            "Logger initialized".into(),
            slot(0, 1),
            slot(1, 58),
            slot(0, 1),
            slot(1, 59),
            HOST_ATTACHED.into(),
            slot(0, 99),
        ] {
            h.take(line(&message).as_bytes(), stamp);
        }
        assert_eq!(
            h.registered(),
            Some(vec!["DISPLAY1".into(), "DISPLAY57".into()])
        );
    }

    #[test]
    fn preserves_log_evidence_across_append_and_reads_stop_in_rotated_file() {
        static ID: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "snug-crossdesk-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed),
        ));
        fs::create_dir(&dir).unwrap();
        let active = dir.join(LOG_FILES[0]);
        let rotated = dir.join(LOG_FILES[1]);
        let start = "2026-11-24 13:00:02.033";
        let log = |stamp: &str, message: &str| format!("[{stamp}] [crossdesk] [info] {message}\n");
        fs::write(&active, log(start, SHARING_STARTED)).unwrap();
        let mut tail = LogTail::new(dir.clone());
        let activity = |reader: &mut LogTail| reader.activity(start).map(|report| report.activity);
        assert_eq!(activity(&mut tail), Some(CrossDeskActivity::Active));
        for _ in 0..3 {
            OpenOptions::new()
                .append(true)
                .open(&active)
                .unwrap()
                .write_all(b"another log message\n".repeat(3200).as_slice())
                .unwrap();
            assert_eq!(activity(&mut tail), Some(CrossDeskActivity::Active));
        }
        assert!(fs::metadata(&active).unwrap().len() > LOG_TAIL_BYTES);
        OpenOptions::new()
            .append(true)
            .open(&active)
            .unwrap()
            .write_all(log("2026-11-24 13:02:02.038", SHARING_STOPPED).as_bytes())
            .unwrap();
        fs::rename(&active, &rotated).unwrap();
        fs::write(&active, "new log file\n").unwrap();
        assert_eq!(activity(&mut tail), Some(CrossDeskActivity::Inactive));

        fs::remove_file(active).unwrap();
        fs::remove_file(rotated).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn recognizes_only_complete_lifecycle_lines_in_this_process_generation() {
        let start = "2026-11-24 13:00:02.033";
        let report = |stamp: &str, message: &str| {
            let line = format!("[{stamp}] [crossdesk] [info] {message}\r\n");
            report_line(line.as_bytes(), start).map(|(_, activity)| activity)
        };
        assert_eq!(report("2026-11-24 13:00:02.032", SHARING_STARTED), None);
        assert_eq!(
            report(start, "Logger initialized"),
            Some(CrossDeskActivity::Inactive)
        );
        assert_eq!(
            report(start, SHARING_STARTED),
            Some(CrossDeskActivity::Active)
        );
        assert_eq!(
            report(start, SHARING_STOPPED),
            Some(CrossDeskActivity::Inactive)
        );
        assert_eq!(report(start, "Start screen capturer"), None);
        let partial = format!("[{start}] [crossdesk] [info] {SHARING_STARTED}");
        assert_eq!(report_line(partial.as_bytes(), start), None);
    }

    #[test]
    fn recognizes_windows_177_host_logs_with_a_source_location() {
        let start = "2026-11-24 13:00:02.033";
        let report = |location: &str, message: &str| {
            let line = format!("[{start}] [crossdesk] [info] [{location}] {message}\r\n");
            report_line(line.as_bytes(), start).map(|(_, activity)| activity)
        };
        assert_eq!(
            report(
                "privacy_controller.cpp:64",
                "Privacy: state=2, overlay=false, input_blocked=false, reason=Enabling privacy on connection"
            ),
            Some(CrossDeskActivity::Active)
        );
        assert_eq!(
            report(
                "speaker_capture_controller.cpp:122",
                "System audio capture started (attempt 1)"
            ),
            Some(CrossDeskActivity::Active)
        );
        assert_eq!(
            report(
                "connection_runtime.cpp:246",
                "Last remote controller disconnected; recovering privacy, reason=connection_closed"
            ),
            Some(CrossDeskActivity::Inactive)
        );
        assert_eq!(
            report("gui_runtime.cpp:388", HOST_ATTACHED),
            Some(CrossDeskActivity::Unknown)
        );
        assert_eq!(
            report("peer_event_handler.cpp:665", "Local display [1:DISPLAY1]"),
            None
        );
        assert_eq!(
            report(
                "privacy_controller.cpp:64",
                "Privacy: state=5, overlay=false, input_blocked=false, reason=A visible window may overlap privacy coverage"
            ),
            None
        );
        assert_eq!(
            report(
                "speaker_capture_controller.cpp:122",
                "System audio capture started (attempt failed)"
            ),
            None
        );
        assert_eq!(report("screen_sharing_power.cpp:no-line", SHARING_STARTED), None);
    }
}
