use snug_core::{tr, trf};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{E_FAIL, FILETIME, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Security::{
    EqualSid, GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_USER, TokenElevation,
    TokenUser,
};
use windows::Win32::System::RestartManager::{
    CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RM_UNIQUE_PROCESS, RmEndSession, RmGetList, RmMainWindow,
    RmOtherWindow, RmRegisterResources, RmShutdown, RmStartSession,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetShellWindow, GetWindowThreadProcessId,
};
use windows::core::{PCWSTR, PWSTR, w};

use super::{
    CrossDeskActivity, CrossDeskReading, CrossDeskSensor, crossdesk_process, process_identity,
};
use crate::apps::{AppSystem, WinSystem};

fn candidate(
    rows: &[(u32, u32)],
    mut watcher: impl FnMut(u32, u32) -> bool,
) -> Result<Option<u32>, ()> {
    let mut host = None;
    for &(pid, parent) in rows {
        if watcher(pid, parent) {
            // A watcher without its owning GUI may be relaunching it.
            if !rows.iter().any(|r| r.0 == parent) {
                return Err(());
            }
        } else if host.replace(pid).is_some() {
            return Err(());
        }
    }
    if host.is_none() && !rows.is_empty() {
        return Err(());
    }
    Ok(host)
}

pub(super) fn interactive_candidate(rows: &[(u32, u32)]) -> windows::core::Result<Option<u32>> {
    candidate(rows, |pid, parent| {
        // v1.7.7's watcher owns a hidden top-level window titled with its owner's
        // decimal PID; both images must come from the same installation.
        let title = crate::wide::to_wide(&parent.to_string());
        let Ok(window) = (unsafe { FindWindowW(w!("CrossDesk.RuntimeDaemon"), PCWSTR(title.as_ptr())) }) else { return false };
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut owner)) };
        if owner != pid { return false; }
        if !rows.iter().any(|r| r.0 == parent) { return true; }
        matches!((process_identity(pid), process_identity(parent)), (Some((a, _)), Some((b, _))) if a == b)
    }).map_err(|()| windows::core::Error::from_hresult(E_FAIL))
}

fn locally_idle(reading: &CrossDeskReading, expected: &(u32, String)) -> Result<(), String> {
    if reading.host.as_ref() != Some(expected) {
        return Err(tr!(
            "CrossDesk 主机已更换或存在多个候选进程",
            "The CrossDesk host changed or multiple processes match",
            "CrossDesk ホストが変わったか、候補のプロセスが複数あります"
        ).into());
    }
    if reading.activity != CrossDeskActivity::Inactive || reading.slots.is_none() {
        return Err(
            tr!(
                "未能确认本地 CrossDesk 被控端空闲；若界面附着于后台服务，请在 CrossDesk 内管理服务",
                "Cannot confirm the local CrossDesk host is idle. If it runs as a background service, manage it in CrossDesk.",
                "この PC の CrossDesk ホストが待機中か確認できません。バックグラウンドサービスを使用している場合は、CrossDesk でサービスを管理してください。"
            )
                .into(),
        );
    }
    Ok(())
}

fn process_handle(pid: u32) -> Result<OwnedHandle, String> {
    let handle = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            false,
            pid,
        )
    }
    .map_err(|e| trf!(
        "无法打开 CrossDesk 进程：{e}",
        "Could not open the CrossDesk process: {e}",
        "CrossDesk プロセスを開けません：{e}"
    ))?;
    Ok(unsafe { OwnedHandle::from_raw_handle(handle.0) })
}

// Keep the aligned token buffer alive until EqualSid has consumed its embedded pointer.
fn ordinary_user(process: HANDLE) -> windows::core::Result<Vec<usize>> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(process, TOKEN_QUERY, &mut token)?;
        let _token = OwnedHandle::from_raw_handle(token.0);
        let mut size = 0;
        let mut elevation = TOKEN_ELEVATION::default();
        GetTokenInformation(
            token,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            std::mem::size_of_val(&elevation) as u32,
            &mut size,
        )?;
        if elevation.TokenIsElevated != 0 {
            return Err(windows::core::Error::from_hresult(E_FAIL));
        }
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut size);
        let mut user = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
        if (size as usize) < size_of::<TOKEN_USER>() {
            return Err(windows::core::Error::from_hresult(E_FAIL));
        }
        GetTokenInformation(
            token,
            TokenUser,
            Some(user.as_mut_ptr().cast()),
            size,
            &mut size,
        )?;
        Ok(user)
    }
}

fn verify_desktop_user(process: HANDLE) -> Result<(), String> {
    let mut shell_pid = 0;
    unsafe { GetWindowThreadProcessId(GetShellWindow(), Some(&mut shell_pid)) };
    let shell = process_handle(shell_pid)?;
    let reason = |_| tr!(
        "CrossDesk 与 Windows 桌面必须属于同一个普通权限用户",
        "CrossDesk and the Windows desktop must run under the same user without administrator rights",
        "CrossDesk と Windows デスクトップは、同じユーザーの標準権限で実行してください"
    ).to_string();
    let host = ordinary_user(process).map_err(reason)?;
    let explorer = ordinary_user(HANDLE(shell.as_raw_handle())).map_err(reason)?;
    unsafe {
        EqualSid(
            (*(host.as_ptr().cast::<TOKEN_USER>())).User.Sid,
            (*(explorer.as_ptr().cast::<TOKEN_USER>())).User.Sid,
        )
    }
    .map_err(reason)
}

struct RestartSession(u32);
impl Drop for RestartSession {
    fn drop(&mut self) {
        let _ = unsafe { RmEndSession(self.0) };
    }
}

impl RestartSession {
    fn for_process(target: RM_UNIQUE_PROCESS) -> Result<Self, String> {
        let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
        let mut session = 0;
        unsafe { RmStartSession(&mut session, None, PWSTR(key.as_mut_ptr())) }
            .ok()
            .map_err(|e| e.to_string())?;
        let session = Self(session);
        unsafe { RmRegisterResources(session.0, None, Some(&[target]), None) }
            .ok()
            .map_err(|e| e.to_string())?;
        let mut app = RM_PROCESS_INFO::default();
        let (mut needed, mut count, mut reboot) = (0, 1, 0);
        unsafe {
            RmGetList(
                session.0,
                &mut needed,
                &mut count,
                Some(&mut app),
                &mut reboot,
            )
        }
        .ok()
        .map_err(|e| trf!(
            "无法确认 CrossDesk 重启影响范围：{e}",
            "Cannot determine what restarting CrossDesk would affect: {e}",
            "CrossDesk の再起動による影響範囲を確認できません：{e}"
        ))?;
        if count != 1
            || reboot != 0
            || app.Process != target
            || (app.ApplicationType != RmMainWindow && app.ApplicationType != RmOtherWindow)
        {
            return Err(tr!(
                "Windows 未确认唯一可单独关闭的 CrossDesk 桌面进程",
                "Windows could not identify a single CrossDesk process that can be closed independently",
                "Windows で個別に終了できる CrossDesk のデスクトッププロセスを特定できませんでした"
            ).into());
        }
        Ok(session)
    }
}

/// Restart one independently observed interactive host. Service-hosted and
/// other users' sessions have a separate lifecycle.
pub fn restart_idle_host(expected: &(u32, String)) -> Result<(), String> {
    let sensor = CrossDeskSensor::new();
    locally_idle(&sensor.read(), expected)?;
    let guard = process_handle(expected.0)?;
    let handle = HANDLE(guard.as_raw_handle());
    let (path, generation) = process_identity(expected.0).ok_or(tr!(
        "CrossDesk 进程身份已失效",
        "The CrossDesk process is no longer valid",
        "CrossDesk のプロセス情報が無効です"
    ))?;
    if generation != expected.1 {
        return Err(tr!(
            "CrossDesk 进程代次已变化",
            "The CrossDesk process was replaced",
            "CrossDesk のプロセスが入れ替わりました"
        ).into());
    }
    let image = path
        .to_str()
        .filter(|_| path.is_absolute())
        .ok_or(tr!(
            "无法解析 CrossDesk 可执行文件路径",
            "Could not find the CrossDesk executable path",
            "CrossDesk の実行ファイルのパスを特定できません"
        ))?;
    verify_desktop_user(handle)?;
    let mut created = FILETIME::default();
    let mut exited = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe { GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) }
        .map_err(|e| e.to_string())?;
    let session = RestartSession::for_process(RM_UNIQUE_PROCESS {
        dwProcessId: expected.0,
        ProcessStartTime: created,
    })?;
    locally_idle(&sensor.read(), expected)?;
    let status = unsafe { RmShutdown(session.0, 0, None) };
    if unsafe { WaitForSingleObject(handle, 2000) } != WAIT_OBJECT_0 {
        return Err(trf!(
            "CrossDesk 尚未正常退出（Windows {}）",
            "CrossDesk has not exited normally (Windows {})",
            "CrossDesk が正常に終了していません（Windows {}）",
            status.0
        ));
    }
    drop(session);
    // A crash supervisor can relaunch its owner. Prefer that generation when
    // present; CrossDesk's own watcher schedules its launch after one second.
    let started = Instant::now();
    let mut submitted = false;
    while started.elapsed() < Duration::from_secs(12) {
        match crossdesk_process() {
            Ok(Some(pid)) => {
                if let Some((new_path, stamp)) = process_identity(pid) {
                    if new_path != path {
                        return Err(tr!(
                            "出现其他 CrossDesk 安装的进程，已停止启动操作",
                            "Another installation of CrossDesk is running. Relaunch canceled.",
                            "別の場所にインストールされた CrossDesk が動作しているため、起動を中止しました。"
                        ).into());
                    }
                    if (pid, stamp) != *expected {
                        return Ok(());
                    }
                }
            }
            Ok(None) if !submitted && started.elapsed() >= Duration::from_millis(1500) => {
                WinSystem::new()
                    .start(image, None, path.parent().and_then(|p| p.to_str()))
                    .ok_or(tr!(
                        "CrossDesk 已退出，Windows 桌面未接受重新启动请求",
                        "CrossDesk closed, but the Windows desktop rejected the relaunch request",
                        "CrossDesk は終了しましたが、Windows デスクトップが再起動要求を受け付けませんでした"
                    ))?;
                submitted = true;
            }
            _ => {}
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err(tr!(
        "CrossDesk 已退出，但尚未确认同一安装的新进程",
        "CrossDesk closed, but Snug could not confirm that the same installation restarted",
        "CrossDesk は終了しましたが、同じ場所から再起動したことを確認できませんでした"
    ).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watcher_must_belong_to_the_unique_gui_generation() {
        assert_eq!(
            candidate(&[(11, 3), (15, 11)], |p, _| p == 15),
            Ok(Some(11))
        );
        assert_eq!(candidate(&[(15, 11)], |p, _| p == 15), Err(()));
        assert_eq!(candidate(&[(11, 3), (15, 11)], |_, _| false), Err(()));
        assert_eq!(candidate(&[], |_, _| false), Ok(None));
    }

    #[test]
    fn actionable_idle_requires_current_local_host() {
        let host = (12, "generation".into());
        let mut reading = CrossDeskReading {
            host: Some(host.clone()),
            activity: CrossDeskActivity::Inactive,
            slots: Some(vec![]),
        };
        assert!(locally_idle(&reading, &host).is_ok());
        assert!(locally_idle(&reading, &(12, "previous".into())).is_err());
        reading.activity = CrossDeskActivity::Active;
        assert!(locally_idle(&reading, &host).is_err());
        reading.activity = CrossDeskActivity::Unknown;
        assert!(locally_idle(&reading, &host).is_err());
        reading.activity = CrossDeskActivity::Inactive;
        reading.slots = None;
        assert!(locally_idle(&reading, &host).is_err());
    }
}
