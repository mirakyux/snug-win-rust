//! 应用库、窗口查询和远控探测共用的只读进程信息。

use crate::wide::{from_wide, to_wide};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::{PCWSTR, PWSTR, w};

pub(crate) fn snapshot() -> Vec<(i32, String)> {
    let mut result = Vec::new();
    unsafe {
        use windows::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        };
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return result;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                result.push((entry.th32ProcessID as i32, from_wide(&entry.szExeFile)));
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
    }
    result
}

/// `OpenProcess` + `QueryFullProcessImageNameW`（C# `Win32.GetProcessImagePath`）。
pub(crate) fn image_path(pid: i32) -> Option<String> {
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

/// 读可执行文件的版本信息里的 `FileDescription`（C# `FileVersionInfo.FileDescription`）。
///
/// 拿不到（没有版本资源、文件被删）就返回 `None`，调用方退回文件名。
pub(crate) fn file_description(path: &str) -> Option<String> {
    let wide_path = to_wide(path);
    unsafe {
        let size = GetFileVersionInfoSizeW(PCWSTR(wide_path.as_ptr()), None);
        if size == 0 {
            return None;
        }
        let mut block = vec![0u8; size as usize];
        GetFileVersionInfoW(
            PCWSTR(wide_path.as_ptr()),
            None,
            size,
            block.as_mut_ptr() as *mut core::ffi::c_void,
        )
        .ok()?;

        let mut translation: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut translation_len = 0u32;
        if !VerQueryValueW(
            block.as_ptr() as *const core::ffi::c_void,
            w!("\\VarFileInfo\\Translation"),
            &mut translation,
            &mut translation_len,
        )
        .as_bool()
            || translation_len < 4
            || translation.is_null()
        {
            return None;
        }
        let language = *(translation as *const u16);
        let codepage = *((translation as *const u16).add(1));

        let query = format!("\\StringFileInfo\\{language:04x}{codepage:04x}\\FileDescription");
        let wide_query = to_wide(&query);
        let mut value: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut value_len = 0u32;
        if !VerQueryValueW(
            block.as_ptr() as *const core::ffi::c_void,
            PCWSTR(wide_query.as_ptr()),
            &mut value,
            &mut value_len,
        )
        .as_bool()
            || value.is_null()
            || value_len == 0
        {
            return None;
        }
        let units = std::slice::from_raw_parts(value as *const u16, value_len as usize);
        let text = from_wide(units).trim().to_string();
        if text.is_empty() { None } else { Some(text) }
    }
}

#[cfg(test)]
mod tests {
    use crate::apps::{AppSystem, WinSystem};
    use crate::window::{WinDesktop, WindowApi};

    #[test]
    fn app_and_window_metadata_preserve_their_pid_fallbacks() {
        let apps = WinSystem::new();
        let pid = std::process::id() as i32;
        let exe = std::env::current_exe().unwrap();
        assert_eq!(apps.image_path(pid).as_deref(), exe.to_str());
        assert_eq!(
            WinDesktop.process_meta(pid).app_id.as_deref(),
            exe.file_name().unwrap().to_str()
        );

        assert_eq!(apps.image_path(0), None);
        let unknown = WinDesktop.process_meta(0);
        assert_eq!(unknown.app_id, None);
        assert_eq!(unknown.name, "PID 0");
    }

    #[test]
    fn file_description_requires_a_version_resource() {
        let apps = WinSystem::new();
        let system = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        let cmd = system.join("System32").join("cmd.exe");
        let description = apps.file_description(cmd.to_str().unwrap()).unwrap();
        assert!(!description.trim().is_empty());
        assert_eq!(
            apps.file_description(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")),
            None
        );
    }
}
