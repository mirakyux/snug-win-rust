//! 经管理员同意后，为当前 Windows 账户注册高权限登录启动。
//! 任务使用受系统 ACL 保护的 Snug 副本，手动打开新版本时同步副本。

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use snug_core::update::{MINIMIZED_ARG, STARTUP_DELAY, TASK_NAME, build_task_xml};
use snug_core::{tr, trf};
use windows::Win32::Foundation::{E_ACCESSDENIED, HLOCAL, LocalFree, VARIANT_FALSE, VARIANT_TRUE};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{LookupAccountNameW, PSID, SID_NAME_USE};
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, HSTRING, Interface, PWSTR};

use crate::vdd_task::{
    Com, connect, current_identity, denied, install_protected_copy, path_text, scheduled_task,
    task_acl, verify_protected_copy, verify_task_acl, windows_error,
};

const LOGIN_EXE: &str = "snug.exe";
static STARTUP_CHANGE: Mutex<()> = Mutex::new(());

fn login_task_name(sid: &str) -> String {
    format!("{TASK_NAME}-{sid}")
}

fn login_executable(sid: &str) -> io::Result<PathBuf> {
    Ok(crate::system_paths::system_directory()?
        .join(login_task_name(sid))
        .join(LOGIN_EXE))
}

fn same_path(actual: &Path, expected: &Path) -> bool {
    actual
        .as_os_str()
        .eq_ignore_ascii_case(expected.as_os_str())
}

fn account_matches(account: &str, sid: &str) -> bool {
    if account.eq_ignore_ascii_case(sid) {
        return true;
    }
    if account.is_empty() || account.as_bytes().contains(&0) || account.starts_with("S-1-") {
        return false;
    }
    let name = HSTRING::from(account);
    let mut sid_storage = [0_usize; 68_usize.div_ceil(size_of::<usize>())];
    let mut sid_bytes = size_of_val(&sid_storage) as u32;
    let binary_sid = PSID(sid_storage.as_mut_ptr().cast());
    let mut domain = [0_u16; 256];
    let mut domain_len = domain.len() as u32;
    let mut account_type = SID_NAME_USE::default();
    let mut text = PWSTR::null();
    unsafe {
        if LookupAccountNameW(
            None,
            &name,
            Some(binary_sid),
            &mut sid_bytes,
            Some(PWSTR(domain.as_mut_ptr())),
            &mut domain_len,
            &mut account_type,
        )
        .is_err()
            || ConvertSidToStringSidW(binary_sid, &mut text).is_err()
        {
            return false;
        }
        let actual = text.to_string();
        let _ = LocalFree(Some(HLOCAL(text.0.cast())));
        actual.is_ok_and(|actual| actual.eq_ignore_ascii_case(sid))
    }
}

fn check_definition(
    definition: &ITaskDefinition,
    sid: &str,
    executable: Option<&Path>,
) -> io::Result<bool> {
    unsafe {
        let principal = definition.Principal().map_err(windows_error)?;
        let mut user = BSTR::new();
        let mut logon = TASK_LOGON_TYPE::default();
        let mut level = TASK_RUNLEVEL_TYPE::default();
        principal.UserId(&mut user).map_err(windows_error)?;
        principal.LogonType(&mut logon).map_err(windows_error)?;
        principal.RunLevel(&mut level).map_err(windows_error)?;
        if logon != TASK_LOGON_INTERACTIVE_TOKEN || !account_matches(&user.display().to_string(), sid) {
            return Ok(false);
        }

        let triggers = definition.Triggers().map_err(windows_error)?;
        let mut trigger_count = 0;
        triggers.Count(&mut trigger_count).map_err(windows_error)?;
        let actions = definition.Actions().map_err(windows_error)?;
        let mut action_count = 0;
        actions.Count(&mut action_count).map_err(windows_error)?;
        if trigger_count != 1 || action_count != 1 {
            return Ok(false);
        }
        let trigger = triggers.get_Item(1).map_err(windows_error)?;
        let mut trigger_type = TASK_TRIGGER_TYPE2::default();
        trigger.Type(&mut trigger_type).map_err(windows_error)?;
        if trigger_type != TASK_TRIGGER_LOGON {
            return Ok(false);
        }
        let trigger: ILogonTrigger = trigger.cast().map_err(windows_error)?;
        let mut trigger_user = BSTR::new();
        let mut delay = BSTR::new();
        trigger.UserId(&mut trigger_user).map_err(windows_error)?;
        trigger.Delay(&mut delay).map_err(windows_error)?;

        let action = actions.get_Item(1).map_err(windows_error)?;
        let mut action_type = TASK_ACTION_TYPE::default();
        action.Type(&mut action_type).map_err(windows_error)?;
        if action_type != TASK_ACTION_EXEC {
            return Ok(false);
        }
        let action: IExecAction = action.cast().map_err(windows_error)?;
        let mut path = BSTR::new();
        let mut arguments = BSTR::new();
        let mut working = BSTR::new();
        action.Path(&mut path).map_err(windows_error)?;
        action.Arguments(&mut arguments).map_err(windows_error)?;
        action
            .WorkingDirectory(&mut working)
            .map_err(windows_error)?;
        if arguments != MINIMIZED_ARG {
            return Ok(false);
        }

        if let Some(executable) = executable {
            return Ok(level == TASK_RUNLEVEL_HIGHEST
                && account_matches(&trigger_user.display().to_string(), sid)
                && delay == STARTUP_DELAY
                && path
                    .display()
                    .to_string()
                    .eq_ignore_ascii_case(path_text(executable)?)
                && working
                    .display()
                    .to_string()
                    .eq_ignore_ascii_case(path_text(executable.parent().unwrap())?));
        }
        // Legacy C# and Rust tasks both used an unrestricted logon trigger. The
        // principal still has to match the account that is performing migration.
        Ok(trigger_user.is_empty() || account_matches(&trigger_user.display().to_string(), sid))
    }
}

fn login_definition(
    service: &ITaskService,
    sid: &str,
    executable: &Path,
) -> io::Result<ITaskDefinition> {
    unsafe {
        let definition = service.NewTask(0).map_err(windows_error)?;
        let user = BSTR::from(sid);
        let principal = definition.Principal().map_err(windows_error)?;
        principal.SetUserId(&user).map_err(windows_error)?;
        principal
            .SetLogonType(TASK_LOGON_INTERACTIVE_TOKEN)
            .map_err(windows_error)?;
        principal
            .SetRunLevel(TASK_RUNLEVEL_HIGHEST)
            .map_err(windows_error)?;
        let trigger: ILogonTrigger = definition
            .Triggers()
            .map_err(windows_error)?
            .Create(TASK_TRIGGER_LOGON)
            .map_err(windows_error)?
            .cast()
            .map_err(windows_error)?;
        trigger.SetUserId(&user).map_err(windows_error)?;
        trigger
            .SetDelay(&BSTR::from(STARTUP_DELAY))
            .map_err(windows_error)?;
        let settings = definition.Settings().map_err(windows_error)?;
        settings.SetEnabled(VARIANT_FALSE).map_err(windows_error)?;
        settings
            .SetStartWhenAvailable(VARIANT_TRUE)
            .map_err(windows_error)?;
        settings
            .SetDisallowStartIfOnBatteries(VARIANT_FALSE)
            .map_err(windows_error)?;
        settings
            .SetStopIfGoingOnBatteries(VARIANT_FALSE)
            .map_err(windows_error)?;
        settings
            .SetExecutionTimeLimit(&BSTR::from("PT0S"))
            .map_err(windows_error)?;
        settings
            .SetMultipleInstances(TASK_INSTANCES_IGNORE_NEW)
            .map_err(windows_error)?;
        let action: IExecAction = definition
            .Actions()
            .map_err(windows_error)?
            .Create(TASK_ACTION_EXEC)
            .map_err(windows_error)?
            .cast()
            .map_err(windows_error)?;
        action
            .SetPath(&BSTR::from(path_text(executable)?))
            .map_err(windows_error)?;
        action
            .SetArguments(&BSTR::from(MINIMIZED_ARG))
            .map_err(windows_error)?;
        action
            .SetWorkingDirectory(&BSTR::from(path_text(executable.parent().unwrap())?))
            .map_err(windows_error)?;
        Ok(definition)
    }
}

fn current_task(
    folder: &ITaskFolder,
    sid: &str,
    executable: &Path,
) -> io::Result<Option<IRegisteredTask>> {
    let task = scheduled_task(folder, &BSTR::from(login_task_name(sid)))?;
    if let Some(task) = &task {
        verify_task_acl(task, sid)?;
        let definition = unsafe { task.Definition() }.map_err(windows_error)?;
        if !check_definition(&definition, sid, Some(executable))? {
            return Err(denied(tr!("登录启动任务的账户、触发器或启动命令不符",
                "The startup task's account, trigger or command doesn't match.",
                "ログオン時の起動タスクのアカウント、トリガー、またはコマンドが一致しません。")));
        }
    }
    Ok(task)
}

fn legacy_task(folder: &ITaskFolder, sid: &str) -> io::Result<Option<IRegisteredTask>> {
    let task = match scheduled_task(folder, &BSTR::from(TASK_NAME)) {
        Ok(Some(task)) => task,
        Ok(None) => return Ok(None),
        Err(error)
            if error
                .get_ref()
                .and_then(|source| source.downcast_ref::<windows::core::Error>())
                .is_some_and(|source| source.code() == E_ACCESSDENIED) =>
        {
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    let definition = unsafe { task.Definition() }.map_err(windows_error)?;
    Ok(check_definition(&definition, sid, None)?.then_some(task))
}

fn task_enabled(task: Option<&IRegisteredTask>) -> io::Result<bool> {
    task.map(|task| {
        unsafe { task.Enabled() }
            .map(|value| value.as_bool())
            .map_err(windows_error)
    })
    .unwrap_or(Ok(false))
}

fn managed_is_enabled() -> io::Result<bool> {
    let caller = current_identity()?;
    let sid = caller.sid();
    let _com = Com::enter()?;
    let (_, folder) = connect()?;
    let executable = login_executable(sid)?;
    let task = current_task(&folder, sid, &executable)?;
    if task_enabled(task.as_ref())? {
        if caller.elevated() {
            verify_protected_copy(&executable)?;
        }
        return Ok(true);
    }
    task_enabled(legacy_task(&folder, sid)?.as_ref())
}

fn change_managed(enabled: bool, refresh: bool) -> io::Result<bool> {
    let _guard = STARTUP_CHANGE
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let caller = current_identity()?;
    if !caller.elevated() || caller.session_id() == 0 {
        return Err(denied(tr!("请用当前登录账户的管理员权限修改登录启动设置",
            "To change startup settings, run as administrator using the signed-in account.",
            "自動起動の設定を変更するには、ログイン中のアカウントで管理者として実行してください。")));
    }
    let sid = caller.sid();
    let _com = Com::enter()?;
    let (service, folder) = connect()?;
    let name = BSTR::from(login_task_name(sid));
    let executable = login_executable(sid)?;
    let task = current_task(&folder, sid, &executable)?;
    let legacy = legacy_task(&folder, sid)?;
    let legacy_name = BSTR::from(TASK_NAME);

    if !enabled {
        unsafe {
            if legacy.is_some() {
                folder.DeleteTask(&legacy_name, 0).map_err(windows_error)?;
            }
            if task.is_some() {
                folder.DeleteTask(&name, 0).map_err(windows_error)?;
            }
        }
        // An instance started from the protected copy can remain running.
        return Ok(task.is_some() || legacy.is_some());
    }

    let already_enabled = task_enabled(task.as_ref())?;
    if refresh && !already_enabled && !task_enabled(legacy.as_ref())? {
        return Ok(false);
    }
    let copied = if same_path(&std::env::current_exe()?, &executable) {
        false
    } else {
        install_protected_copy(&executable)?
    };
    verify_protected_copy(&executable)?;
    let created = task.is_none();
    let task = match task {
        Some(task) => task,
        None => {
            let definition = login_definition(&service, sid, &executable)?;
            unsafe {
                folder.RegisterTaskDefinition(
                    &name,
                    &definition,
                    TASK_CREATE.0
                        | TASK_DONT_ADD_PRINCIPAL_ACE.0
                        | TASK_IGNORE_REGISTRATION_TRIGGERS.0,
                    &VARIANT::from(BSTR::from(sid)),
                    &VARIANT::default(),
                    TASK_LOGON_INTERACTIVE_TOKEN,
                    &VARIANT::from(BSTR::from(task_acl(sid))),
                )
            }
            .map_err(windows_error)?
        }
    };
    let result = (|| {
        if created && current_task(&folder, sid, &executable)?.is_none() {
            return Err(io::Error::other(tr!("未能确认登录启动任务已注册",
                "Couldn't verify startup task registration.", "起動タスクの登録を確認できませんでした。")));
        }
        if !already_enabled {
            unsafe { task.SetEnabled(VARIANT_TRUE) }.map_err(windows_error)?;
        }
        if legacy.is_some() {
            unsafe { folder.DeleteTask(&legacy_name, 0) }.map_err(windows_error)?;
        }
        Ok(copied || !already_enabled || legacy.is_some())
    })();
    if result.is_err() {
        if created {
            let _ = unsafe { folder.DeleteTask(&name, 0) };
        } else if !already_enabled {
            let _ = unsafe { task.SetEnabled(VARIANT_FALSE) };
        }
    }
    result
}

/// Detect the fixed protected image used for this account's elevated login startup.
pub fn is_elevated_login_executable() -> io::Result<bool> {
    let caller = current_identity()?;
    let executable = login_executable(caller.sid())?;
    if !caller.elevated() || !same_path(&std::env::current_exe()?, &executable) {
        return Ok(false);
    }
    verify_protected_copy(&executable)?;
    Ok(true)
}

/// 计划任务命令。
pub const SCHTASKS: &str = "schtasks.exe";

/// 跑外部命令的结果（对应 C# 里 `(int ExitCode, string Output)`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub code: i32,
    /// 优先 stderr，空则 stdout（C# 的取法）。
    pub output: String,
}

impl CommandOutput {
    pub fn new(code: i32, stdout: &str, stderr: &str) -> Self {
        let output = if stderr.trim().is_empty() { stdout } else { stderr };
        Self { code, output: output.trim().to_string() }
    }
}

/// 执行命令的抽象。真机是 [`SystemRunner`]，测试里是记录调用的假实现。
pub trait CommandRunner: Send + Sync {
    fn run(&self, program: &str, args: &[String]) -> std::io::Result<CommandOutput>;
}

/// 真机：起进程、抓输出、不闪黑框。
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemRunner;

impl CommandRunner for SystemRunner {
    fn run(&self, program: &str, args: &[String]) -> std::io::Result<CommandOutput> {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};

        /// 不弹命令行窗口。
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let executable = crate::system_paths::system_tool(program)?;
        let child = Command::new(executable)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;
        let output = child.wait_with_output()?;
        Ok(CommandOutput {
            code: output.status.code().unwrap_or(-1),
            output: {
                let stdout = String::from_utf8_lossy(&output.stdout).to_string();
                let stderr = String::from_utf8_lossy(&output.stderr).to_string();
                if stderr.trim().is_empty() { stdout.trim().to_string() } else { stderr.trim().to_string() }
            },
        })
    }
}

/// 自启相关的失败原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartupError {
    /// 找不到当前可执行文件，没法注册。
    ExeMissing(String),
    /// `/Create` 失败。
    CreateFailed { code: i32, output: String },
    /// `/Delete` 失败（而且任务还在）。
    DeleteFailed { output: String },
    /// 连进程都起不来。
    Spawn(String),
    /// 写临时 XML 失败。
    Io(String),
    /// 受保护的登录任务查询或修改失败。
    Managed(String),
}

impl fmt::Display for StartupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ExeMissing(path) => {
                f.write_str(&trf!("无法确定当前可执行文件路径（{path}）",
                    "Couldn't determine the current executable path ({path})", "実行ファイルのパスを確認できません（{path}）"))
            }
            Self::CreateFailed { code, output } => {
                f.write_str(&trf!("注册开机自启动任务失败（退出码 {code}）：{output}",
                    "Couldn't register the startup task (exit code {code}): {output}", "起動タスクの登録に失敗しました（終了コード {code}）：{output}"))
            }
            Self::DeleteFailed { output } => {
                f.write_str(&trf!("删除开机自启动任务失败：{output}",
                    "Couldn't remove the startup task: {output}", "起動タスクの削除に失敗しました：{output}"))
            }
            Self::Spawn(message) => f.write_str(&trf!("无法启动 schtasks.exe：{message}",
                "Couldn't start schtasks.exe: {message}", "schtasks.exe を起動できません：{message}")),
            Self::Io(message) => f.write_str(&trf!("读写自启动任务文件失败：{message}",
                "Couldn't read or write the startup task file: {message}", "起動タスクファイルを読み書きできません：{message}")),
            Self::Managed(message) => f.write_str(&trf!("更新受保护的登录启动任务失败：{message}",
                "Couldn't update the protected startup task: {message}", "保護された起動タスクを更新できません：{message}")),
        }
    }
}

impl std::error::Error for StartupError {}

// ---------------------------------------------------------------------------
// 命令行参数（纯逻辑，单测直接比对）
// ---------------------------------------------------------------------------

/// `schtasks /Query /TN <name>`。
pub fn query_args(task: &str) -> Vec<String> {
    vec!["/Query".to_string(), "/TN".to_string(), task.to_string()]
}

/// `schtasks /Query /TN <name> /XML`。
pub fn query_xml_args(task: &str) -> Vec<String> {
    vec!["/Query".to_string(), "/TN".to_string(), task.to_string(), "/XML".to_string()]
}

/// `schtasks /Create /TN <name> /XML <path> /F`。
pub fn create_args(task: &str, xml_path: &Path) -> Vec<String> {
    vec![
        "/Create".to_string(),
        "/TN".to_string(),
        task.to_string(),
        "/XML".to_string(),
        xml_path.to_string_lossy().to_string(),
        "/F".to_string(),
    ]
}

/// `schtasks /Delete /TN <name> /F`。
pub fn delete_args(task: &str) -> Vec<String> {
    vec!["/Delete".to_string(), "/TN".to_string(), task.to_string(), "/F".to_string()]
}

/// 从 `/Query /XML` 的输出里取 `<Command>`（C# 用正则 + `WebUtility.HtmlDecode`）。
pub fn parse_task_command(xml: &str) -> Option<String> {
    let start = xml.find("<Command>")? + "<Command>".len();
    let end = xml[start..].find("</Command>")? + start;
    let command = html_decode(xml[start..end].trim());
    if command.trim().is_empty() { None } else { Some(command.trim().to_string()) }
}

/// `WebUtility.HtmlDecode` 的等价物：命名实体 + 十进制/十六进制数字实体。
///
/// 只处理 XML 里会出现的这几个；不认识的实体原样保留。
pub fn html_decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;

    while let Some(index) = rest.find('&') {
        out.push_str(&rest[..index]);
        let tail = &rest[index..];
        let Some(semicolon) = tail.find(';') else {
            out.push_str(tail);
            return out;
        };
        let entity = &tail[1..semicolon];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            other => {
                if let Some(hex) = other.strip_prefix("#x").or_else(|| other.strip_prefix("#X")) {
                    u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
                } else if let Some(dec) = other.strip_prefix('#') {
                    dec.parse::<u32>().ok().and_then(char::from_u32)
                } else {
                    None
                }
            }
        };
        match decoded {
            Some(ch) => out.push(ch),
            None => out.push_str(&tail[..=semicolon]),
        }
        rest = &tail[semicolon + 1..];
    }
    out.push_str(rest);
    out
}

/// 已注册的路径和当前 exe 不一样（忽略大小写）就需要重新注册。
pub fn needs_refresh(registered: &str, exe_path: &str) -> bool {
    !registered.eq_ignore_ascii_case(exe_path)
}

/// 写计划任务 XML 用的字节：UTF-16LE + BOM（C# 用 `Encoding.Unicode`）。
pub fn utf16le_with_bom(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

// ---------------------------------------------------------------------------
// 服务本体
// ---------------------------------------------------------------------------

/// 自启任务服务（C# `StartupTaskService`，静态类 → 这里做成可注入的对象）。
pub struct StartupService<R: CommandRunner> {
    runner: R,
    task: String,
    /// 当前的 exe 路径。
    exe_path: PathBuf,
    /// 放临时 XML 的目录。
    temp_dir: PathBuf,
    managed: bool,
}

struct TaskXml {
    path: PathBuf,
}

impl Drop for TaskXml {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

impl StartupService<SystemRunner> {
    /// 用当前进程的可执行文件。
    pub fn for_current_exe() -> Self {
        let exe = std::env::current_exe().unwrap_or_default();
        let mut service = Self::new(SystemRunner, TASK_NAME, exe, std::env::temp_dir());
        service.managed = true;
        if let Ok(caller) = current_identity() {
            service.task = login_task_name(caller.sid());
        }
        service
    }
}

impl<R: CommandRunner> StartupService<R> {
    pub fn new(runner: R, task: &str, exe_path: impl Into<PathBuf>, temp_dir: impl Into<PathBuf>) -> Self {
        Self {
            runner,
            task: task.to_string(),
            exe_path: exe_path.into(),
            temp_dir: temp_dir.into(),
            managed: false,
        }
    }

    pub fn task_name(&self) -> &str {
        &self.task
    }

    /// 任务在不在（C# `IsEnabled`）。
    pub fn is_enabled(&self) -> bool {
        if self.managed {
            return managed_is_enabled().unwrap_or_else(|error| {
                crate::warn(&format!("无法读取登录启动任务：{error}"));
                false
            });
        }
        self.run(query_args(&self.task)).map(|out| out.code == 0).unwrap_or(false)
    }

    /// 开/关自启（C# `SetEnabled`）。
    pub fn set_enabled(&self, enabled: bool) -> Result<(), StartupError> {
        if self.managed {
            return change_managed(enabled, false)
                .map(|_| ())
                .map_err(|error| StartupError::Managed(error.to_string()));
        }
        if !enabled {
            let output = self.run(delete_args(&self.task))?;
            if output.code != 0 && self.is_enabled() {
                return Err(StartupError::DeleteFailed { output: output.output });
            }
            return Ok(());
        }

        let exe = self.exe_path.to_string_lossy().to_string();
        if exe.is_empty() || !self.exe_path.exists() {
            return Err(StartupError::ExeMissing(exe));
        }
        let working_directory = self
            .exe_path
            .parent()
            .map(|dir| dir.to_string_lossy().to_string());
        let xml = build_task_xml(&exe, working_directory.as_deref());

        let temporary = TaskXml { path: self.temp_xml_path() };
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temporary.path)
            .map_err(|error| StartupError::Io(error.to_string()))?;
        file.write_all(&utf16le_with_bom(&xml)).map_err(|error| StartupError::Io(error.to_string()))?;
        drop(file);

        let result = self.run(create_args(&self.task, &temporary.path));
        drop(temporary);

        let output = result?;
        if output.code != 0 {
            return Err(StartupError::CreateFailed { code: output.code, output: output.output });
        }
        Ok(())
    }

    /// 更新已启用任务的程序路径及登录触发设置。
    ///
    /// 返回 `true` 表示确实重新注册了。
    pub fn refresh_path_if_enabled(&self) -> bool {
        if self.managed {
            return crate::elevation::is_elevated() && change_managed(true, true).unwrap_or_else(|error| {
                crate::warn(&format!("无法更新已有的登录启动任务：{error}"));
                false
            });
        }
        let Ok(output) = self.run(query_xml_args(&self.task)) else {
            return false;
        };
        if output.code != 0 || output.output.trim().is_empty() {
            return false;
        }
        let Some(registered) = parse_task_command(&output.output) else {
            return false;
        };
        let exe = self.exe_path.to_string_lossy().to_string();
        let legacy_elevation = output.output.contains("<RunLevel>HighestAvailable</RunLevel>");
        let legacy_delay = output.output.contains("<LogonTrigger>")
            && !output.output.contains(&format!("<Delay>{STARTUP_DELAY}</Delay>"));
        if exe.is_empty() || (!needs_refresh(&registered, &exe) && !legacy_elevation && !legacy_delay) {
            return false;
        }
        match self.set_enabled(true) {
            Ok(()) => true,
            Err(error) => {
                crate::warn(&format!("无法更新已有的登录启动任务：{error}"));
                false
            }
        }
    }

    fn run(&self, args: Vec<String>) -> Result<CommandOutput, StartupError> {
        self.runner
            .run(SCHTASKS, &args)
            .map_err(|error| StartupError::Spawn(error.to_string()))
    }

    /// UTF-16 的临时文件（`.xml` 扩展名不变，schtasks 靠内容认）。
    fn temp_xml_path(&self) -> PathBuf {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0);
        self.temp_dir.join(format!("snugwin-autostart-{unique:032x}.xml"))
    }
}

/// 便于别处只想知道"能不能注册"（比如设置界面禁用开关）。
pub fn current_exe_usable() -> bool {
    std::env::current_exe().map(|path| path.exists()).unwrap_or(false)
}

/// 让调用方别在热路径里用系统时间做唯一名（测试与文档用）。
pub const TEMP_PREFIX: &str = "snugwin-autostart-";

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[test]
    fn elevated_login_definition_binds_account_and_protected_image() {
        let _com = Com::enter().unwrap();
        let (scheduler, _) = connect().unwrap();
        let identity = current_identity().unwrap();
        let sid = identity.sid();
        let executable = login_executable(sid).unwrap();
        let definition = login_definition(&scheduler, sid, &executable).unwrap();
        assert!(check_definition(&definition, sid, Some(&executable)).unwrap());
        assert!(!check_definition(&definition, "S-1-5-18", Some(&executable)).unwrap());
        assert!(
            !check_definition(&definition, sid, Some(Path::new(r"D:\Downloads\snug.exe"))).unwrap()
        );
        unsafe {
            definition
                .Principal()
                .unwrap()
                .SetRunLevel(TASK_RUNLEVEL_LUA)
                .unwrap();
        }
        assert!(!check_definition(&definition, sid, Some(&executable)).unwrap());
        assert!(check_definition(&definition, sid, None).unwrap());
    }

    #[derive(Default)]
    struct FakeRunner {
        calls: Mutex<Vec<(String, Vec<String>)>>,
        /// 依次返回的结果；用完之后一律返回成功。
        responses: Mutex<std::collections::VecDeque<CommandOutput>>,
    }

    impl FakeRunner {
        fn with(responses: Vec<CommandOutput>) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                responses: Mutex::new(responses.into()),
            }
        }

        fn calls(&self) -> Vec<(String, Vec<String>)> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl CommandRunner for FakeRunner {
        fn run(&self, program: &str, args: &[String]) -> std::io::Result<CommandOutput> {
            self.calls.lock().unwrap().push((program.to_string(), args.to_vec()));
            Ok(self
                .responses
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(CommandOutput { code: 0, output: String::new() }))
        }
    }

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "snug-rs-startup-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("建临时目录");
        dir
    }

    #[test]
    fn argument_lists_match_csharp() {
        assert_eq!(query_args("T"), vec!["/Query", "/TN", "T"]);
        assert_eq!(query_xml_args("T"), vec!["/Query", "/TN", "T", "/XML"]);
        assert_eq!(
            create_args("T", Path::new(r"C:\tmp\a.xml")),
            vec!["/Create", "/TN", "T", "/XML", r"C:\tmp\a.xml", "/F"]
        );
        assert_eq!(delete_args("T"), vec!["/Delete", "/TN", "T", "/F"]);
    }

    #[test]
    fn task_xml_is_written_as_utf16_with_bom() {
        let bytes = utf16le_with_bom("<a/>");
        assert_eq!(&bytes[..2], &[0xFF, 0xFE]);
        assert_eq!(&bytes[2..], "<a/>".encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
    }

    #[test]
    fn command_tag_is_decoded() {
        let xml = r#"<Task><Actions><Exec><Command>C:\Tools\Snug &amp; Win\SnugWin.App.exe</Command><Arguments>--minimized</Arguments></Exec></Actions></Task>"#;
        assert_eq!(
            parse_task_command(xml).as_deref(),
            Some(r"C:\Tools\Snug & Win\SnugWin.App.exe")
        );
        assert_eq!(parse_task_command("<Task/>"), None);
        assert_eq!(parse_task_command("<Command>   </Command>"), None);
    }

    #[test]
    fn html_decode_handles_named_and_numeric_entities() {
        assert_eq!(html_decode("a &amp; b"), "a & b");
        assert_eq!(html_decode("&lt;x&gt;"), "<x>");
        assert_eq!(html_decode("&quot;q&quot; &apos;s&apos;"), "\"q\" 's'");
        assert_eq!(html_decode("&#65;&#x42;"), "AB");
        // 不认识的实体、没有分号的 & 原样保留。
        assert_eq!(html_decode("&unknown; & tail"), "&unknown; & tail");
    }

    #[test]
    fn refresh_needs_a_different_path() {
        assert!(!needs_refresh(r"C:\a\app.exe", r"C:\A\APP.EXE"));
        assert!(needs_refresh(r"C:\a\app.exe", r"C:\b\app.exe"));
    }

    #[test]
    fn is_enabled_reads_the_exit_code() {
        let enabled = FakeRunner::with(vec![CommandOutput::new(0, "ok", "")]);
        let service = StartupService::new(enabled, "T", r"C:\a\app.exe", temp_dir());
        assert!(service.is_enabled());
        assert_eq!(service.task_name(), "T");

        let disabled = FakeRunner::with(vec![CommandOutput::new(1, "", "找不到任务")]);
        let service = StartupService::new(disabled, "T", r"C:\a\app.exe", temp_dir());
        assert!(!service.is_enabled());
    }

    #[test]
    fn enabling_writes_the_xml_and_calls_create() {
        let dir = temp_dir();
        let exe = dir.join("SnugWin.App.exe");
        std::fs::write(&exe, b"").unwrap();

        let runner = FakeRunner::default();
        let service = StartupService::new(runner, TASK_NAME, &exe, &dir);
        service.set_enabled(true).expect("应能注册");

        let entries: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect();
        assert!(
            !entries.iter().any(|name| name.starts_with(TEMP_PREFIX)),
            "临时 XML 用完要删掉：{entries:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn creating_a_task_passes_the_expected_arguments() {
        let dir = temp_dir();
        let exe = dir.join("SnugWin.App.exe");
        std::fs::write(&exe, b"").unwrap();

        let runner = std::sync::Arc::new(FakeRunner::default());
        let service = StartupService::new(SharedRunner(runner.clone()), TASK_NAME, &exe, &dir);
        service.set_enabled(true).expect("应能注册");

        let calls = runner.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, SCHTASKS);
        assert_eq!(calls[0].1[0], "/Create");
        assert_eq!(calls[0].1[1], "/TN");
        assert_eq!(calls[0].1[2], TASK_NAME);
        assert_eq!(calls[0].1[3], "/XML");
        assert!(calls[0].1[4].starts_with(&dir.to_string_lossy().to_string()));
        assert_eq!(calls[0].1[5], "/F");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 包一层 `Arc`，让测试在注册之后还能读调用记录。
    struct SharedRunner(std::sync::Arc<FakeRunner>);

    impl CommandRunner for SharedRunner {
        fn run(&self, program: &str, args: &[String]) -> std::io::Result<CommandOutput> {
            self.0.run(program, args)
        }
    }

    #[test]
    fn enabling_without_an_exe_fails_fast() {
        let runner = FakeRunner::default();
        let service = StartupService::new(runner, TASK_NAME, r"C:\nope\missing.exe", temp_dir());
        let error = service.set_enabled(true).expect_err("没有 exe 不能注册");
        assert_eq!(error, StartupError::ExeMissing(r"C:\nope\missing.exe".to_string()));
        assert!(error.to_string().contains("无法确定当前可执行文件路径"));
    }

    #[test]
    fn create_failure_reports_the_exit_code_and_output() {
        let dir = temp_dir();
        let exe = dir.join("app.exe");
        std::fs::write(&exe, b"").unwrap();

        let runner = FakeRunner::with(vec![CommandOutput::new(5, "", "拒绝访问")]);
        let service = StartupService::new(runner, TASK_NAME, &exe, &dir);
        let error = service.set_enabled(true).expect_err("创建失败要报错");
        assert_eq!(
            error,
            StartupError::CreateFailed { code: 5, output: "拒绝访问".to_string() }
        );
        assert!(error.to_string().contains("退出码 5"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn disabling_deletes_and_tolerates_a_missing_task() {
        // 删除失败但查询也说"不在" → 当作成功（C# 同样判断）。
        let runner = FakeRunner::with(vec![
            CommandOutput::new(1, "", "任务不存在"),
            CommandOutput::new(1, "", "任务不存在"),
        ]);
        let service = StartupService::new(SharedRunner(std::sync::Arc::new(runner)), TASK_NAME, r"C:\a\app.exe", temp_dir());
        assert!(service.set_enabled(false).is_ok());
    }

    #[test]
    fn disabling_reports_a_real_failure() {
        let runner = FakeRunner::with(vec![
            CommandOutput::new(1, "", "拒绝访问"),
            CommandOutput::new(0, "任务还在", ""),
        ]);
        let service = StartupService::new(runner, TASK_NAME, r"C:\a\app.exe", temp_dir());
        let error = service.set_enabled(false).expect_err("删不掉就要报错");
        assert_eq!(error, StartupError::DeleteFailed { output: "拒绝访问".to_string() });
    }

    #[test]
    fn refresh_re_registers_only_when_the_path_changed() {
        let dir = temp_dir();
        let exe = dir.join("SnugWin.App.exe");
        std::fs::write(&exe, b"").unwrap();

        let xml_same = format!(
            "<Task><Actions><Exec><Command>{}</Command></Exec></Actions></Task>",
            exe.to_string_lossy()
        );
        let runner = std::sync::Arc::new(FakeRunner::with(vec![CommandOutput::new(0, &xml_same, "")]));
        let service = StartupService::new(SharedRunner(runner.clone()), TASK_NAME, &exe, &dir);
        assert!(!service.refresh_path_if_enabled(), "路径没变不该重注册");
        assert_eq!(runner.calls().len(), 1);

        let xml_moved = "<Task><Actions><Exec><Command>C:\\old\\SnugWin.App.exe</Command></Exec></Actions></Task>";
        let runner = std::sync::Arc::new(FakeRunner::with(vec![CommandOutput::new(0, xml_moved, "")]));
        let service = StartupService::new(SharedRunner(runner.clone()), TASK_NAME, &exe, &dir);
        assert!(service.refresh_path_if_enabled(), "路径变了要重注册");
        let calls = runner.calls();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[1].1[0], "/Create");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refresh_copes_with_unreadable_task_xml() {
        let runner = FakeRunner::with(vec![CommandOutput::new(1, "", "找不到")]);
        let service = StartupService::new(runner, TASK_NAME, r"C:\a\app.exe", temp_dir());
        assert!(!service.refresh_path_if_enabled());

        let runner = FakeRunner::with(vec![CommandOutput::new(0, "<Task/>", "")]);
        let service = StartupService::new(runner, TASK_NAME, r"C:\a\app.exe", temp_dir());
        assert!(!service.refresh_path_if_enabled(), "没有 <Command> 就什么都不做");
    }

    #[test]
    fn refresh_migrates_legacy_elevated_tasks_even_if_the_path_is_unchanged() {
        let directory = temp_dir();
        let exe = directory.join("snug.exe");
        std::fs::write(&exe, b"test").unwrap();
        let xml = format!("<Task><RunLevel>HighestAvailable</RunLevel><Command>{}</Command></Task>", exe.display());
        let runner = std::sync::Arc::new(FakeRunner::with(vec![CommandOutput::new(0, &xml, "")]));
        let service = StartupService::new(SharedRunner(runner.clone()), TASK_NAME, &exe, &directory);
        assert!(service.refresh_path_if_enabled());
        assert_eq!(runner.calls()[1].1[0], "/Create");
        std::fs::remove_file(exe).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn refresh_adds_delay_to_an_existing_logon_task() {
        let directory = temp_dir();
        let exe = directory.join("snug.exe");
        std::fs::write(&exe, b"test").unwrap();
        let xml = build_task_xml(&exe.to_string_lossy(), None).replace("<Delay>PT20S</Delay>", "");
        let runner = std::sync::Arc::new(FakeRunner::with(vec![CommandOutput::new(0, &xml, "")]));
        let service = StartupService::new(SharedRunner(runner.clone()), TASK_NAME, &exe, &directory);
        assert!(service.refresh_path_if_enabled());
        assert_eq!(runner.calls()[1].1[0], "/Create");
        std::fs::remove_file(exe).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn current_exe_is_reported_for_the_ui() {
        assert!(current_exe_usable(), "测试进程自己总该有 exe");
        assert_eq!(TEMP_PREFIX, "snugwin-autostart-");
    }
}
