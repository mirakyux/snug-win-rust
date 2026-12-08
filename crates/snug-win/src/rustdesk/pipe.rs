use super::{HostIdentity, SessionSample, ipc};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::{
    ffi::OsStringExt,
    fs::OpenOptionsExt,
    io::{AsRawHandle, FromRawHandle, OwnedHandle},
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_IO_PENDING, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_OVERLAPPED, FILE_GENERIC_READ, FILE_WRITE_DATA, ReadFile, SECURITY_IDENTIFICATION,
    WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{GetNamedPipeServerProcessId, GetNamedPipeServerSessionId};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW, WaitForSingleObject,
};
use windows::core::PWSTR;

const CLIENT_ACCESS: u32 = FILE_GENERIC_READ.0 | FILE_WRITE_DATA.0;
const IO_TIMEOUT: Duration = Duration::from_millis(300);

pub(super) fn sample(expected: &Path) -> io::Result<SessionSample> {
    let mut pipe = connect(r"\\.\pipe\RustDesk\query_snug_viewport", expected)?;
    let pid = pipe.server_pid;
    let generation = process_generation(pid)?;
    let result = ipc::request(
        &mut pipe,
        HostIdentity {
            pid,
            created: generation,
        },
    )?;
    if process_generation(pid)? != generation {
        return Err(rejected("RustDesk IPC process generation changed"));
    }
    Ok(result)
}

pub(super) fn connections(expected: &Path) -> io::Result<(u32, u32, u64)> {
    let mut pipe = connect(r"\\.\pipe\RustDesk\query", expected)?;
    let pid = pipe.server_pid;
    let generation = process_generation(pid)?;
    let count = ipc::connections(&mut pipe)?;
    if process_generation(pid)? != generation {
        return Err(rejected("RustDesk IPC process generation changed"));
    }
    Ok((count, pid, generation))
}

fn process_generation(pid: u32) -> io::Result<u64> {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::GetProcessTimes;
    let process =
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.map_err(win_error)?;
    let _owner = unsafe { OwnedHandle::from_raw_handle(process.0) };
    let (mut created, mut exited, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) }
        .map_err(win_error)?;
    if exited.dwHighDateTime != 0 || exited.dwLowDateTime != 0 {
        return Err(rejected("RustDesk IPC process exited"));
    }
    Ok((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
}

fn connect(name: &str, expected: &Path) -> io::Result<Pipe> {
    let expected = std::fs::canonicalize(expected)?;
    if !expected
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("rustdesk.exe"))
    {
        return Err(rejected("expected executable is not RustDesk"));
    }
    let file = OpenOptions::new()
        .access_mode(CLIENT_ACCESS)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OVERLAPPED.0)
        .security_qos_flags(SECURITY_IDENTIFICATION.0)
        .open(name)?;
    let pipe = HANDLE(file.as_raw_handle());
    let server_pid = authenticate(pipe, &expected)?;
    Ok(Pipe {
        file,
        server_pid,
        deadline: Instant::now() + IO_TIMEOUT,
    })
}

fn authenticate(pipe: HANDLE, expected: &Path) -> io::Result<u32> {
    let (mut pid, mut peer_session, mut local_session) = (0, 0, 0);
    unsafe {
        GetNamedPipeServerProcessId(pipe, &mut pid).map_err(win_error)?;
        GetNamedPipeServerSessionId(pipe, &mut peer_session).map_err(win_error)?;
        ProcessIdToSessionId(GetCurrentProcessId(), &mut local_session).map_err(win_error)?;
    }
    if pid == 0 || peer_session != local_session {
        return Err(rejected("RustDesk IPC belongs to another Windows session"));
    }
    // Fail closed when SYSTEM image queries are denied. We deliberately do not
    // trust a process name or a broad service-owned pipe ACL as an image identity.
    let actual = std::fs::canonicalize(process_image(pid)?)?;
    if !actual
        .as_os_str()
        .eq_ignore_ascii_case(expected.as_os_str())
    {
        return Err(rejected(
            "RustDesk IPC executable does not match the installation",
        ));
    }
    let mut verified_pid = 0;
    unsafe { GetNamedPipeServerProcessId(pipe, &mut verified_pid).map_err(win_error)? };
    if verified_pid != pid {
        return Err(rejected("RustDesk IPC process changed"));
    }
    Ok(pid)
}

pub(super) fn process_image(pid: u32) -> io::Result<PathBuf> {
    let process =
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.map_err(win_error)?;
    let _owner = unsafe { OwnedHandle::from_raw_handle(process.0) };
    let mut path = vec![0u16; 32768];
    let mut len = path.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut len,
        )
        .map_err(win_error)?;
    }
    Ok(PathBuf::from(std::ffi::OsString::from_wide(
        &path[..len as usize],
    )))
}

fn rejected(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}

fn win_error(error: windows::core::Error) -> io::Error {
    io::Error::from_raw_os_error((error.code().0 as u32 & 0xffff) as i32)
}

struct Pipe {
    file: File,
    server_pid: u32,
    deadline: Instant,
}

impl Pipe {
    fn transfer(
        &self,
        start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> windows::core::Result<()>,
    ) -> io::Result<usize> {
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "RustDesk IPC deadline expired",
            ));
        }
        let event = unsafe { CreateEventW(None, true, false, None) }.map_err(win_error)?;
        let _event = unsafe { OwnedHandle::from_raw_handle(event.0) };
        let mut overlapped = OVERLAPPED {
            hEvent: event,
            ..Default::default()
        };
        let pipe = HANDLE(self.file.as_raw_handle());
        match start(pipe, &mut overlapped) {
            Ok(()) => {}
            Err(error) if error.code() == ERROR_IO_PENDING.to_hresult() => {
                let timeout = remaining.as_millis().max(1).min(u128::from(u32::MAX - 1)) as u32;
                let wait = unsafe { WaitForSingleObject(event, timeout) };
                if wait != WAIT_OBJECT_0 {
                    let error = if wait == WAIT_TIMEOUT {
                        io::Error::new(io::ErrorKind::TimedOut, "RustDesk IPC deadline expired")
                    } else {
                        io::Error::last_os_error()
                    };
                    // Cancellation is asynchronous: drain it before the buffer,
                    // OVERLAPPED and event leave this scope, even on a cancel race.
                    unsafe {
                        let _ = CancelIoEx(pipe, Some(&overlapped));
                        let mut count = 0;
                        let _ = GetOverlappedResult(pipe, &overlapped, &mut count, true);
                    }
                    return Err(error);
                }
            }
            Err(error) => return Err(win_error(error)),
        }
        let mut count = 0;
        unsafe { GetOverlappedResult(pipe, &overlapped, &mut count, false) }.map_err(win_error)?;
        Ok(count as usize)
    }
}

impl Read for Pipe {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        self.transfer(|pipe, overlapped| unsafe {
            ReadFile(pipe, Some(buffer), None, Some(overlapped))
        })
    }
}

impl Write for Pipe {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        self.transfer(|pipe, overlapped| unsafe {
            WriteFile(pipe, Some(buffer), None, Some(overlapped))
        })
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
