//! 虚拟屏驱动的自动安装。
//!
//! 用户不该为了装个驱动先去别处找文件、也不该知道 `\\\\.\\pipe\\virtualdisplaydriver`
//! 这种东西。GUI 通过同一 EXE 的一次性管理员入口完成安装：
//!
//! 1. 手动启动时检查 PnP 绑定版本是否达到内嵌包版本；
//! 2. 缺少设备或版本过旧时，在后台释放内嵌包、公开证书并运行安装脚本；
//! 3. 安装脚本核对发布清单、将已固定指纹的证书导入本机信任存储，再完成 PnP 安装；
//! 4. 子进程结束后清理临时脚本、压缩包、证书和解压目录，exe 旁无需 `driver\`。
//!
//! 全程在后台线程，避免安装驱动时卡住界面。
//! 失败了也不拦着程序启动——建屏的重试阶梯还在，设置页里也能手动再来一次。

use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use snug_win::driver_health::{DriverHealth, driver_version_parts, package_driver_version};
use snug_win::system_paths::{create_protected_directory, powershell, system_directory};

/// 装完等待驱动响应的上限。
const PIPE_WAIT: Duration = Duration::from_secs(40);

#[cfg(feature = "bundled-driver")]
const DRIVER_PAYLOAD: Option<(&[u8], &[u8], &[u8])> = Some((
    include_bytes!("../../../driver/virtual-desktop-driver-installer-x64.zip"),
    include_bytes!("../../../driver/driver-package.json"),
    include_bytes!("../../../driver/Snug-Self-Signed.cer"),
));
#[cfg(not(feature = "bundled-driver"))]
const DRIVER_PAYLOAD: Option<(&[u8], &[u8], &[u8])> = None;

const DRIVER_SCRIPT: &[u8] = include_bytes!("../../../driver/Install-SnugDriver.ps1");
const DRIVER_ARCHIVE_NAME: &str = "virtual-desktop-driver-installer-x64.zip";
const DRIVER_MANIFEST_NAME: &str = "driver-package.json";
const DRIVER_CERT_NAME: &str = "Snug-Self-Signed.cer";
const DRIVER_SCRIPT_NAME: &str = "Install-SnugDriver.ps1";
fn driver_not_bundled() -> &'static str {
    tr!(
        "此开发构建未内嵌 Snug 驱动包，无法安装或修复驱动。",
        "This development build does not include the Snug driver and cannot install or repair it.",
        "この開発版には Snug ドライバーが含まれていないため、インストールや修復はできません。"
    )
}
static INSTALL_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// 独占的临时安装目录；只在安装期间存在，不依赖 exe 所在目录可写。
struct BundledDriver {
    directory: PathBuf,
}

impl BundledDriver {
    fn prepare() -> std::io::Result<Self> {
        let (archive, manifest, certificate) = DRIVER_PAYLOAD.ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotFound, driver_not_bundled())
        })?;
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(std::io::Error::other)?
            .as_nanos();
        // 不使用 TEMP/TMP、Windows\Temp 或 ProgramData：这些父目录可能允许普通用户
        // 创建/删除子项。直接放在受系统 ACL 保护的 System32 下，避免父级 DELETE_CHILD 竞态。
        let directory = system_directory()?.join(format!("snug-driver-{}-{nonce}", std::process::id()));
        create_protected_directory(&directory)?;
        Self::write_contents(directory, archive, manifest, certificate)
    }

    fn write_contents(
        directory: PathBuf,
        archive: &[u8],
        manifest: &[u8],
        certificate: &[u8],
    ) -> std::io::Result<Self> {
        let bundle = Self { directory };
        std::fs::write(bundle.script(), DRIVER_SCRIPT)?;
        std::fs::write(bundle.directory.join(DRIVER_ARCHIVE_NAME), archive)?;
        std::fs::write(bundle.directory.join(DRIVER_MANIFEST_NAME), manifest)?;
        std::fs::write(bundle.directory.join(DRIVER_CERT_NAME), certificate)?;
        Ok(bundle)
    }

    fn script(&self) -> PathBuf {
        self.directory.join(DRIVER_SCRIPT_NAME)
    }
}

impl Drop for BundledDriver {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.directory) {
            crate::warn!("驱动：清理临时安装目录 {} 失败：{error}", self.directory.display());
        }
    }
}

/// 驱动管道在不在（也就是"驱动装好并且服务起着"）。
pub fn pipe_available() -> bool {
    snug_win::vdd::is_driver_pipe_available(snug_win::vdd::DEFAULT_PIPE_NAME)
}

/// 驱动**装没装**（注册表里有没有那块设备），和管道起没起来是两件事。
fn driver_installed() -> bool {
    snug_win::display::virtual_display_instance_id().is_some()
}

/// 等命名管道起来，最多等 `budget`。
fn wait_for_pipe(budget: Duration) -> bool {
    let deadline = Instant::now() + budget;
    while Instant::now() < deadline {
        if pipe_available() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    pipe_available()
}

fn should_install_at_launch(installed: bool, bound: Option<[u16; 4]>, bundled: [u16; 4]) -> bool {
    !installed || bound.is_some_and(|version| version < bundled)
}

/// Manual elevated startup installs a missing or older driver before accepting its pipe.
fn ensure_installed() -> Result<(), String> {
    let Some((_, manifest, _)) = DRIVER_PAYLOAD else {
        return if driver_installed() { Ok(()) } else { Err(driver_not_bundled().into()) };
    };
    let (bundled_version, bundled) =
        package_driver_version(manifest).map_err(|error| trf!(
            "无法读取内嵌驱动清单：{error}",
            "Could not read the bundled driver manifest: {error}",
            "内蔵ドライバーのマニフェストを読み込めません：{error}"
        ))?;
    let health = DriverHealth::probe();
    let bound = health.version.as_deref().and_then(driver_version_parts);
    if should_install_at_launch(health.installed, bound, bundled) {
        crate::info!("驱动：当前版本 {}，开始安装内嵌版本 {bundled_version}",
            health.version.as_deref().unwrap_or("未安装"));
        install_bundled().map_err(|error| error.to_string())?;
        let installed = DriverHealth::probe().version;
        if !installed.as_deref().and_then(driver_version_parts).is_some_and(|version| version >= bundled) {
            return Err(trf!(
                "驱动仍绑定到 {}，未切换到内嵌版本 {bundled_version}。",
                "Windows is still using driver {} instead of the bundled version {bundled_version}.",
                "Windows は内蔵バージョン {bundled_version} に切り替わらず、ドライバー {} を使用しています。",
                installed.as_deref().unwrap_or(tr!("未知版本", "unknown version", "バージョン不明"))
            ));
        }
    }
    Ok(())
}

/// 自动安装与设置页的显式安装共用内嵌包；等待子进程退出后才释放临时目录。
fn install_bundled() -> io::Result<()> {
    if DRIVER_PAYLOAD.is_none() {
        return Err(io::Error::new(io::ErrorKind::NotFound, driver_not_bundled()));
    }
    let _install_guard = match INSTALL_LOCK.try_lock() {
        Ok(guard) => guard,
        Err(std::sync::TryLockError::Poisoned(error)) => error.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                tr!("Snug 驱动安装任务已在进行。", "Snug is already installing the driver.", "Snug ドライバーをインストール中です。"),
            ));
        }
    };
    if !snug_win::elevation::try_is_elevated()? {
        return crate::privileged::install_driver();
    }
    let bundle = BundledDriver::prepare()
        .map_err(|error| io::Error::other(trf!(
            "无法准备内嵌驱动安装包：{error}",
            "Could not prepare the bundled driver: {error}",
            "内蔵ドライバーのインストールを準備できません：{error}"
        )))?;
    let script = bundle.script();
    crate::info!("驱动：使用内嵌驱动安装包（{}）", script.display());
    let started = Instant::now();
    // 用 `-Command` 包一层，而不是 `-File`：顺手把子进程的控制台输出编码钉成 UTF-8。
    //
    // 不钉的话输出按系统代码页（简中 936/GBK）编码，我们按 UTF-8 读会整段变成替换符，
    // 日志里就只剩「驱动：����λ��…」——真机上安装失败时用户完全看不出哪里出错。
    let escaped = script.to_string_lossy().replace('\'', "''");
    let command = format!(
        "$env:PSModulePath=[IO.Path]::Combine($PSHOME,'Modules'); \
         [Console]::OutputEncoding=[System.Text.UTF8Encoding]::new($false); \
         & '{escaped}' -Action Install; exit $LASTEXITCODE"
    );
    let powershell = powershell()
        .map_err(|error| io::Error::other(trf!(
            "无法定位系统 PowerShell：{error}",
            "Could not find Windows PowerShell: {error}",
            "Windows PowerShell が見つかりません：{error}"
        )))?;
    let modules = powershell.parent().expect("system PowerShell has a parent").join("Modules");
    let output = std::process::Command::new(&powershell)
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &command])
        // **别把 PowerShell 7 的 `PSModulePath` 传下去。**
        // 真机踩到过：本程序的父进程若是 PS7（开发环境、或从 PS7 里启动的批处理），
        // 子进程 `powershell.exe`（5.1）会先在 PS7 的模块目录里找 `Microsoft.PowerShell.Utility`，
        // 那个模块是 PS7 专用的、5.1 加载不了，于是 `Get-FileHash` 这类 cmdlet 全部"不存在"，
        // 管理员子进程只从系统模块目录自动加载，避免默认用户模块目录参与查找。
        .env("PSModulePath", modules)
        .current_dir(&bundle.directory)
        .creation_flags_hidden()
        .output()
        .map_err(|error| io::Error::other(trf!(
            "无法启动驱动安装脚本：{error}",
            "Could not start the driver installer: {error}",
            "ドライバーのインストールスクリプトを起動できません：{error}"
        )))?;
    let stdout = decode_console(&output.stdout);
    let stderr = decode_console(&output.stderr);
    for line in stdout.lines().chain(stderr.lines()).filter(|line| !line.trim().is_empty()) {
        crate::info!("驱动：{line}");
    }
    if !output.status.success() {
        return Err(install_script_error(
            output.status.code().unwrap_or(-1),
            &stderr,
            &stdout,
        ));
    }
    let ms = started.elapsed().as_millis();
    crate::info!("驱动：安装脚本结束（{ms} ms），等命名管道就绪…");

    if !wait_for_pipe(PIPE_WAIT) {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            trf!(
                "驱动安装后，控制管道未在 {} 秒内就绪。",
                "The driver control pipe was not ready within {} seconds of installation.",
                "インストール後 {} 秒以内にドライバーの制御パイプが使用可能になりませんでした。",
                PIPE_WAIT.as_secs()
            ),
        ));
    }
    snug_win::VddClient::default()
        .probe_owner_protocol()
        .map_err(|error| io::Error::other(trf!(
            "驱动安装后归属协议检查失败：{error}",
            "Could not verify the driver’s display ownership protocol after installation: {error}",
            "インストール後にドライバーの画面所有権プロトコルを確認できませんでした：{error}"
        )))
}

fn install_script_error(code: i32, stderr: &str, stdout: &str) -> io::Error {
    let mut message = trf!(
        "驱动安装脚本失败（退出码 {code}）。",
        "Driver installation failed (exit code {code}).",
        "ドライバーのインストールに失敗しました（終了コード {code}）。"
    );
    let stderr = stderr.trim();
    let detail = if stderr.is_empty() { stdout.trim() } else { stderr };
    if !detail.is_empty() {
        message.push_str("\n\n");
        if let Some((end, _)) = detail.char_indices().nth(1200) {
            message.push_str(&detail[..end]);
            message.push('…');
        } else {
            message.push_str(detail);
        }
    }
    io::Error::other(message)
}

/// Entry used only by the fixed, short-lived elevated command path.
pub(crate) fn install_privileged() -> io::Result<()> {
    if !snug_win::elevation::try_is_elevated()? {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            tr!(
                "驱动安装需要管理员权限。",
                "Administrator rights are required to install the driver.",
                "ドライバーをインストールするには管理者権限が必要です。"
            ),
        ));
    }
    install_bundled()
}

/// 解出子进程的控制台输出。
///
/// `powershell.exe` 的输出按**控制台代码页**编码（简中机器上是 936/GBK），
/// 直接 `from_utf8_lossy` 会把中文变成一串替换符——真机日志里就是这样，
/// 用户根本看不出安装脚本到底报了什么错。先按 UTF-8 严格解码，不成立再按系统
/// ANSI 代码页转一次。
fn decode_console(bytes: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_string();
    }
    // 兜底：系统 ANSI 与 OEM 代码页都试一次，挑替换符少的那个。
    // 简中机器上两者都是 936，一样；但开了「Beta: 使用 Unicode UTF-8」的机器
    // ANSI 会变成 65001，这时只有 OEM 能解对。
    let ansi = codepage_to_string(bytes, CP_ACP);
    let oem = codepage_to_string(bytes, CP_OEMCP);
    match (ansi, oem) {
        (Some(ansi), Some(oem)) => {
            if replacement_count(&oem) < replacement_count(&ansi) {
                oem
            } else {
                ansi
            }
        }
        (Some(ansi), None) => ansi,
        (None, Some(oem)) => oem,
        (None, None) => String::from_utf8_lossy(bytes).into_owned(),
    }
}

const CP_ACP: u32 = 0;
const CP_OEMCP: u32 = 1;

fn replacement_count(text: &str) -> usize {
    text.chars().filter(|c| *c == '\u{FFFD}').count()
}

/// `MultiByteToWideChar(code_page)`：指定代码页 → `String`。
fn codepage_to_string(bytes: &[u8], code_page: u32) -> Option<String> {
    unsafe extern "system" {
        fn MultiByteToWideChar(
            code_page: u32,
            flags: u32,
            multi_byte_str: *const u8,
            cb_multi_byte: i32,
            wide_char_str: *mut u16,
            cch_wide_char: i32,
        ) -> i32;
    }
    if bytes.is_empty() {
        return Some(String::new());
    }
    let needed = unsafe {
        MultiByteToWideChar(
            code_page,
            0,
            bytes.as_ptr(),
            bytes.len() as i32,
            std::ptr::null_mut(),
            0,
        )
    };
    if needed <= 0 {
        return None;
    }
    let mut wide = vec![0u16; needed as usize];
    let written = unsafe {
        MultiByteToWideChar(code_page, 0, bytes.as_ptr(), bytes.len() as i32, wide.as_mut_ptr(), needed)
    };
    if written <= 0 {
        return None;
    }
    wide.truncate(written as usize);
    Some(String::from_utf16_lossy(&wide))
}

const LOGIN_PIPE_WAIT: Duration = Duration::from_secs(20);

fn connect_without_installing() -> Result<snug_win::VddProtocol, String> {
    if !pipe_available() && !(driver_installed() && wait_for_pipe(LOGIN_PIPE_WAIT)) {
        return Err(tr!(
            "驱动尚未就绪。请在桌面设置中连接驱动或安装修复。",
            "Driver not ready. Open desktop settings to connect, install, or repair the driver.",
            "ドライバーが使用できません。デスクトップ設定からドライバーに接続するか、インストールまたは修復してください。"
        ).into());
    }
    snug_win::driver_health::retry_connection_without_prompt()
}

pub fn prepare_at_startup(allow_install: bool) -> Result<snug_win::VddProtocol, String> {
    if allow_install && snug_win::elevation::try_is_elevated().map_err(|error| error.to_string())? {
        ensure_installed()?;
    }
    connect_without_installing()
}

pub fn retry_connection() -> Result<snug_win::VddProtocol, String> {
    snug_win::driver_health::retry_connection()
}

pub fn install_and_connect() -> Result<snug_win::VddProtocol, String> {
    if DRIVER_PAYLOAD.is_none() {
        return Err(driver_not_bundled().into());
    }
    install_bundled().map_err(|error| error.to_string())?;
    retry_connection()
}

/// `CREATE_NO_WINDOW`：别给用户闪一个蓝框 PowerShell 出来。
trait HiddenWindow {
    fn creation_flags_hidden(&mut self) -> &mut Self;
}

impl HiddenWindow for std::process::Command {
    fn creation_flags_hidden(&mut self) -> &mut Self {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        self.creation_flags(CREATE_NO_WINDOW)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_startup_upgrades_older_bound_versions_without_downgrading() {
        let bundled = [0, 4, 0, 13];
        assert!(should_install_at_launch(false, None, bundled));
        assert!(should_install_at_launch(true, Some([0, 4, 0, 1]), bundled));
        assert!(!should_install_at_launch(true, Some(bundled), bundled));
        assert!(!should_install_at_launch(true, Some([0, 4, 0, 14]), bundled));
        assert!(!should_install_at_launch(true, None, bundled));
    }

    fn isolated_driver_dir(label: &str) -> PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("snug-driver-test-{label}-{}-{nonce}", std::process::id()))
    }

    #[test]
    fn installer_can_be_read_by_windows_powershell() {
        assert!(DRIVER_SCRIPT.starts_with(b"\xef\xbb\xbf"));
        let script = std::str::from_utf8(DRIVER_SCRIPT).unwrap();
        assert!(script.contains(DRIVER_ARCHIVE_NAME));
        assert!(script.contains(DRIVER_MANIFEST_NAME));
        assert!(script.contains(DRIVER_CERT_NAME));
    }

    #[test]
    fn bundled_certificate_is_a_nonempty_der_resource() {
        let Some((_, _, certificate)) = DRIVER_PAYLOAD else { return };
        assert!(certificate.len() > 256);
        assert_eq!(certificate[0], 0x30, "X.509 DER certificate must start with a SEQUENCE");
    }

    #[test]
    fn standalone_driver_extracts_without_sidecar_files_and_cleans_up() {
        let directory = isolated_driver_dir("standalone");
        let (archive, manifest, certificate) =
            DRIVER_PAYLOAD.unwrap_or((b"test archive", b"test manifest", b"test certificate"));
        {
            std::fs::create_dir(&directory).unwrap();
            let bundle =
                BundledDriver::write_contents(directory.clone(), archive, manifest, certificate).unwrap();
            assert_eq!(bundle.script(), directory.join(DRIVER_SCRIPT_NAME));
            assert_eq!(std::fs::read(bundle.script()).unwrap(), DRIVER_SCRIPT);
            assert_eq!(std::fs::read(directory.join(DRIVER_ARCHIVE_NAME)).unwrap(), archive);
            assert_eq!(std::fs::read(directory.join(DRIVER_MANIFEST_NAME)).unwrap(), manifest);
            assert_eq!(std::fs::read(directory.join(DRIVER_CERT_NAME)).unwrap(), certificate);
            let installer = directory.join("installer");
            std::fs::create_dir(&installer).unwrap();
            std::fs::write(installer.join("VirtualDisplayDriver.inf"), b"test INF").unwrap();
        }
        assert!(!directory.exists(), "安装完成后不应保留驱动临时副本");
    }

    #[test]
    fn pipe_probe_does_not_panic() {
        // 只是探一下，真机有没有驱动都行：不能崩。
        let _ = pipe_available();
    }

    #[test]
    fn device_probe_does_not_panic() {
        // "驱动装没装"的注册表查询：装没装都要能安全回答。
        let _ = driver_installed();
    }

    #[test]
    fn zero_budget_wait_just_reports_the_current_state() {
        // 预算为 0 时不该睡、也不该谎报：结果必须与当前探测一致。
        assert_eq!(wait_for_pipe(Duration::ZERO), pipe_available());
    }

    #[test]
    fn utf8_output_is_kept_as_is() {
        assert_eq!(decode_console("[OK] 安装成功".as_bytes()), "[OK] 安装成功");
    }

    #[test]
    fn failed_install_reports_script_diagnostics() {
        let stderr = "驱动存储中的文件与当前包不同：VirtualDisplayDriver.dll";
        let stdout = "正在安装驱动";
        let message = install_script_error(1, stderr, stdout).to_string();
        assert!(message.contains("退出码 1"));
        assert!(message.ends_with(stderr));
        assert!(
            install_script_error(1, " \n", stdout)
                .to_string()
                .ends_with(stdout)
        );
        assert!(
            install_script_error(1, &"中".repeat(1201), "")
                .to_string()
                .ends_with("中…")
        );
    }

    #[test]
    fn non_utf8_output_never_panics() {
        // 系统 ANSI 代码页的输出（简中机器上是 GBK）：解出来成不成字不重要，
        // 重要的是不能 panic、不能整段字符串丢掉。
        let gbk = b"\xd7\xb0\xb1\xb8\xa3\xbaOK";
        let text = decode_console(gbk);
        assert!(!text.is_empty(), "ANSI 输出不该被丢成空串");
    }
}

