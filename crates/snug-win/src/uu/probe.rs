//! Win32、UIA、TCP 与日志的只读 UU 探测实现。

use snug_core::session::ControllerTable;

use super::gpu_encoding::sample_video_encode;
use super::{ControllerDiagnosis, TcpRow, UuProbe, is_streamer_log_name, parse_tcp_rows};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, TCP_TABLE_OWNER_PID_ALL};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible,
};
use windows::core::{BOOL, PWSTR};

use crate::wide::from_wide;

/// 真机只读探测。
pub struct WinProbe;

fn process_image_path(pid: i32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid as u32).ok()?;
        let mut buffer = [0u16; 1024];
        let mut length = buffer.len() as u32;
        let result = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_FORMAT(0),
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        );
        let _ = CloseHandle(handle);
        result.ok()?;
        Some(from_wide(&buffer[..length as usize]))
    }
}

/// `EnumWindows` 回调收集某个 pid 的可见窗口；`large_only` 时要求大于 10×10。
unsafe extern "system" fn collect_windows(window: HWND, lparam: LPARAM) -> BOOL {
    let context = unsafe { &mut *(lparam.0 as *mut WindowSearch) };
    if !unsafe { IsWindowVisible(window).as_bool() } {
        return BOOL(1);
    }
    let mut owner = 0u32;
    unsafe { GetWindowThreadProcessId(window, Some(&mut owner)) };
    if owner as i32 != context.pid {
        return BOOL(1);
    }
    if context.large_only {
        let mut rect = windows::Win32::Foundation::RECT::default();
        let ok = unsafe { GetWindowRect(window, &mut rect) }.is_ok();
        if !ok || rect.right - rect.left <= 10 || rect.bottom - rect.top <= 10 {
            return BOOL(1);
        }
    }
    context.handles.push(window.0 as usize as u64);
    BOOL(1)
}

struct WindowSearch {
    pid: i32,
    large_only: bool,
    handles: Vec<u64>,
}

fn search_windows(pid: i32, large_only: bool) -> Vec<u64> {
    let mut context = WindowSearch {
        pid,
        large_only,
        handles: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(
            Some(collect_windows),
            LPARAM(&mut context as *mut WindowSearch as isize),
        );
    }
    context.handles
}

/// 已知文件夹（Program Files）。
fn known_program_files() -> Option<String> {
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None).ok()?;
        if path.is_null() {
            return None;
        }
        let mut length = 0usize;
        while *path.0.add(length) != 0 {
            length += 1;
        }
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(path.0, length));
        windows::Win32::System::Com::CoTaskMemFree(Some(path.0 as *const core::ffi::c_void));
        Some(text)
    }
}

impl UuProbe for WinProbe {
    fn process_pid(&self, name: &str) -> Option<i32> {
        use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
        let mut own = 0;
        unsafe { ProcessIdToSessionId(std::process::id(), &mut own) }.ok()?;
        let mut candidates = crate::process::snapshot()
            .into_iter()
            .filter_map(|(pid, exe)| {
                if !crate::apps::exe_stem(&exe).eq_ignore_ascii_case(name) {
                    return None;
                }
                let mut session = 0;
                unsafe { ProcessIdToSessionId(pid as u32, &mut session) }.ok()?;
                (own == session).then_some(pid)
            });
        let pid = candidates.next()?;
        candidates.next().is_none().then_some(pid)
    }

    fn has_visible_window(&self, pid: i32) -> bool {
        !search_windows(pid, true).is_empty()
    }

    fn video_encoding(&self, pid: i32) -> bool {
        sample_video_encode(pid)
    }

    fn visible_windows(&self, pid: i32) -> Vec<u64> {
        search_windows(pid, false)
    }

    fn controllers(&self, handles: &[u64]) -> (ControllerTable, Option<ControllerDiagnosis>) {
        match crate::uia::with_thread_uia(|uia| uia.read_controllers(handles)) {
            Some(table) => {
                if table.readable {
                    (table, None)
                } else {
                    (table, Some(ControllerDiagnosis::UiaUnreadable))
                }
            }
            None => (
                ControllerTable::unreadable(),
                Some(ControllerDiagnosis::ComFailed),
            ),
        }
    }

    fn tcp_rows(&self) -> Option<Vec<TcpRow>> {
        const AF_INET: u32 = 2;
        const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
        let mut size = 0u32;
        unsafe {
            GetExtendedTcpTable(None, &mut size, false, AF_INET, TCP_TABLE_OWNER_PID_ALL, 0);
            if size == 0 {
                return None;
            }
            for _ in 0..3 {
                let mut buffer = vec![0u8; size as usize];
                let status = GetExtendedTcpTable(
                    Some(buffer.as_mut_ptr() as *mut core::ffi::c_void),
                    &mut size,
                    false,
                    AF_INET,
                    TCP_TABLE_OWNER_PID_ALL,
                    0,
                );
                if status == 0 {
                    return Some(parse_tcp_rows(&buffer));
                }
                if status != ERROR_INSUFFICIENT_BUFFER {
                    return None;
                }
            }
        }
        None
    }

    fn server_log_dir(&self, server_pid: i32) -> Option<String> {
        let mut candidates = Vec::new();
        if let Some(exe) = process_image_path(server_pid)
            && let Some(dir) = std::path::Path::new(&exe).parent()
        {
            candidates.push(dir.join("log"));
            if let Some(parent) = dir.parent() {
                candidates.push(parent.join("log").join("server").join("log"));
                candidates.push(parent.join("log"));
            }
        }
        if let Some(program_files) = known_program_files() {
            candidates.push(
                std::path::Path::new(&program_files)
                    .join("Netease")
                    .join("GameViewer")
                    .join("log")
                    .join("server")
                    .join("log"),
            );
        }
        // C# 里三条硬编码兜底（机器上常见安装位置）。
        candidates.push(r"C:\Program Files\Netease\GameViewer\log\server\log".into());
        candidates.push(r"D:\Program Files\Netease\GameViewer\log\server\log".into());
        candidates.push(r"D:\GameViewer\log\server\log".into());

        candidates
            .into_iter()
            .find(|candidate| candidate.is_dir())
            .and_then(|candidate| candidate.to_str().map(str::to_string))
    }

    fn log_files(&self, dir: &str, server_pid: i32) -> Option<Vec<(String, u64)>> {
        let entries = std::fs::read_dir(dir).ok()?;
        let mut files = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name();
            if !is_streamer_log_name(&name.to_string_lossy(), server_pid) {
                continue;
            }
            let path = entry.path();
            if let Ok(metadata) = entry.metadata()
                && let Some(text) = path.to_str()
            {
                files.push((text.to_string(), metadata.len()));
            }
        }
        Some(files)
    }

    fn read_tail(&self, path: &str, max: usize) -> Option<String> {
        use std::io::{Read, Seek, SeekFrom};
        let mut file = std::fs::File::open(path).ok()?;
        let length = file.metadata().ok()?.len();
        if length > max as u64 {
            file.seek(SeekFrom::Start(length - max as u64)).ok()?;
        }
        let mut bytes = Vec::new();
        file.take(max as u64).read_to_end(&mut bytes).ok()?;
        Some(String::from_utf8_lossy(&bytes).to_string())
    }
}
