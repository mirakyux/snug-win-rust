mod history;

use std::io::{self, Write};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use snug_win::crossdesk::{CrossDeskActivity, CrossDeskSensor};
use snug_win::uu::{ControllerDiagnosis, UuProbe, WinProbe};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Remote {
    Uu,
    CrossDesk,
    Sunlogin,
    AskLink,
    RustDesk,
    ToDesk,
}

impl Remote {
    fn parse(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "uu" => Some(Self::Uu),
            "crossdesk" => Some(Self::CrossDesk),
            "sunlogin" => Some(Self::Sunlogin),
            "asklink" => Some(Self::AskLink),
            "rustdesk" => Some(Self::RustDesk),
            "todesk" => Some(Self::ToDesk),
            _ => None,
        }
    }

    // Log prefixes must keep matching existing files regardless of the report language.
    fn log_name(self) -> &'static str {
        match self {
            Self::Uu => "UU远程",
            Self::CrossDesk => "CrossDesk",
            Self::Sunlogin => "向日葵",
            Self::AskLink => "连连控",
            Self::RustDesk => "RustDesk",
            Self::ToDesk => "ToDesk",
        }
    }

    fn display_name(self) -> &'static str {
        let name = match self {
            Self::Uu => "UU Remote",
            Self::Sunlogin => "Sunlogin",
            Self::AskLink => "AskLink",
            _ => self.log_name(),
        };
        snug_core::i18n::current().select(self.log_name(), name, name)
    }
}

// Report the local product name and version. Portable copies may have no uninstall entry.
fn installation(remote: Remote) -> io::Result<(Option<String>, Option<String>)> {
    const QUERY: &str = r#"
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
$paths=@(
 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*',
 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*',
 'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*'
)
$entry=Get-ItemProperty -Path $paths -ErrorAction SilentlyContinue |
 Where-Object { $_.DisplayName -match $env:SNUG_REMOTE_CHECK_PATTERN } |
 Select-Object -First 1
if($entry){
 $version=if($entry.DisplayVersion){$entry.DisplayVersion}else{'版本未知'}
 "entry=$($entry.DisplayName) · $version" -replace '[\r\n]', ' '
}
$session=[Diagnostics.Process]::GetCurrentProcess().SessionId
$versions=@(Get-Process -Name $env:SNUG_REMOTE_PROCESS_NAME -ErrorAction SilentlyContinue |
 Where-Object SessionId -eq $session |
 ForEach-Object { if($_.Path){ (Get-Item -LiteralPath $_.Path -ErrorAction SilentlyContinue).VersionInfo.FileVersion } } |
 Where-Object { $_ -match '^\d+(\.\d+){1,3}$' } | Sort-Object -Unique)
if($versions.Count -eq 1){ "process=$($versions[0])" }
"#;
    let pattern = match remote {
        Remote::Uu => r"^(UU\s*远程|网易\s*UU\s*远程|UU\s*GameViewer)(\s|$)",
        Remote::CrossDesk => r"^CrossDesk(\s|$)",
        Remote::Sunlogin => {
            r"^(向日葵(远程控制(软件)?)?(客户端|个人版)?|Sunlogin(\s*Client)?|AweSun)([\s(（-]|$)"
        }
        Remote::AskLink => r"^(连连控|AskLink)(\s|$)",
        Remote::RustDesk => r"^RustDesk(\s|$)",
        Remote::ToDesk => r"^ToDesk(\s|$)",
    };
    let out = Command::new(snug_win::system_paths::powershell()?)
        .args(["-NoProfile", "-NonInteractive", "-Command", QUERY])
        .env("SNUG_REMOTE_CHECK_PATTERN", pattern)
        .env(
            "SNUG_REMOTE_PROCESS_NAME",
            match remote {
                Remote::Uu => "GameViewer",
                Remote::CrossDesk => "CrossDesk",
                Remote::Sunlogin => "SunloginClient",
                Remote::AskLink => "AskLink",
                Remote::RustDesk => "rustdesk",
                Remote::ToDesk => "ToDesk",
            },
        )
        .creation_flags(0x0800_0000)
        .stdin(Stdio::null())
        .output()?;
    if !out.status.success() {
        return Err(io::Error::other(tr!(
            "Windows 安装记录读取失败",
            "Could not read the Windows installation records",
            "Windows のインストール記録を読み取れません"
        )));
    }
    let details = String::from_utf8_lossy(&out.stdout);
    let entry = details.lines().find_map(|line| line.strip_prefix("entry=")).map(str::to_owned);
    let running = details.lines().find_map(|line| line.strip_prefix("process=")).map(str::to_owned);
    Ok((entry, running))
}

fn diagnosis_text(diagnosis: ControllerDiagnosis) -> &'static str {
    let (en, ja) = match diagnosis {
        ControllerDiagnosis::NoVisibleWindow => (
            "GameViewer has no visible top-level window (normal when minimized to the tray)",
            "GameViewer のトップレベルウィンドウが表示されていません（トレイに格納中は正常です）",
        ),
        ControllerDiagnosis::ComFailed => (
            "UI Automation COM initialization failed",
            "UI Automation の COM 初期化に失敗しました",
        ),
        ControllerDiagnosis::UiaUnreadable => (
            "UI Automation could not read the controller list (unexpected layout, inaccessible window, or read limit reached)",
            "UI Automation で接続元一覧を取得できません（画面構成の違い、ウィンドウの読み取り不可、または読み取り上限の超過）",
        ),
    };
    snug_core::i18n::current().select(diagnosis.describe(), en, ja)
}

fn report(remote: Remote, detailed: bool, out: &mut impl Write) -> io::Result<bool> {
    writeln!(out, "{} · {}", remote.display_name(), tr!(
        "Windows 远控自检", "Windows remote access diagnostics", "Windows リモート接続の診断"
    ))?;
    let installation = installation(remote);
    let installed_label = tr!("安装记录：", "Installation: ", "インストール記録：");
    match &installation {
        Ok((Some(v), _)) => {
            if let Some(name) = v.strip_suffix(" · 版本未知") {
                writeln!(out, "{installed_label}{name} · {}", tr!("版本未知", "version unknown", "バージョン不明"))?;
            } else {
                writeln!(out, "{installed_label}{v}")?;
            }
        }
        Ok((None, _)) => writeln!(out, "{installed_label}{}", tr!(
            "未找到（便携版可能没有登记）",
            "Not found (portable versions may not be registered)",
            "見つかりません（ポータブル版は登録されない場合があります）"
        ))?,
        Err(e) => writeln!(out, "{installed_label}{}", trf!(
            "读取失败（{e}）", "Read failed ({e})", "読み取りに失敗しました（{e}）"
        ))?,
    }
    let actual = installation.as_ref().ok().and_then(|(_, running)| running.as_deref());
    writeln!(out, "{}{}",
        tr!("运行文件版本：", "Running executable version: ", "実行中のファイルのバージョン："),
        actual.unwrap_or(tr!("无法确认", "Unknown", "不明"))
    )?;
    let reference = match remote {
        Remote::Uu => Some(("4.48.4.6020", tr!(
            "本机进程和日志文件读取", "local processes and log files", "この PC のプロセスとログを確認"
        ))),
        Remote::CrossDesk => Some(("1.7.8", tr!(
            "上游源码及日志格式回归，尚未完成远端设备实测",
            "upstream source and log format tests; not yet tested with a remote device",
            "上流のソースコードとログ形式で確認。リモート端末での実機検証は未実施"
        ))),
        Remote::RustDesk => Some(("1.5.3", tr!(
            "普通版只读会话协议及 TangSY 画布扩展，尚未完成远端设备实测",
            "standard read-only session protocol and TangSY canvas extension; not yet tested with a remote device",
            "通常版の読み取り専用セッションプロトコルと TangSY のキャンバス拡張で確認。リモート端末での実機検証は未実施"
        ))),
        Remote::ToDesk => Some(("5.2.3.0", tr!(
            "上游 Windows 进程标记源码，真实连接尚待验证",
            "Windows process flags in upstream source; not yet tested with a live connection",
            "上流のソースコードで Windows のプロセスフラグを確認。実際の接続は未検証"
        ))),
        _ => None,
    };
    if let Some((version, evidence)) = reference {
        let registered = installation.as_ref().ok().and_then(|(entry,_)| entry.as_deref()).and_then(|v| v.rsplit_once(" · ")).map(|(_, v)| v);
        let comparison = match actual.or(registered) {
            Some(installed) if installed == version => tr!(
                "与参考一致", "local version matches", "参照バージョンと一致"
            ),
            Some(v) if v.chars().any(|c| c.is_ascii_digit()) => tr!(
                "与参考不同，此版本需复核", "local version differs and needs verification", "バージョンが異なるため要確認"
            ),
            _ => tr!("本机版本无法确认", "local version unknown", "この PC のバージョンは不明"),
        };
        writeln!(out, "{}", trf!(
            "参考版本 {version}（{evidence}），{comparison}",
            "Reference version {version} ({evidence}): {comparison}",
            "参照バージョン {version}（{evidence}）：{comparison}"
        ))?;
    } else {
        writeln!(out, "{}", tr!(
            "参考版本尚无 Windows 实测记录。",
            "No reference version has been tested on Windows yet.",
            "Windows で実機検証済みの参照バージョンはありません。"
        ))?;
    }
    let session = tr!("会话：", "Session: ", "セッション：");
    let client = tr!("客户端进程：", "Client process: ", "クライアントプロセス：");
    let seen = match remote {
        Remote::Uu => {
            // A second diagnostic process must not take the live capture service's single pipe.
            let reading = snug_win::UuSensor::with_probe(Box::new(WinProbe)).sample(0.0);
            writeln!(out, "{client}{}", running(reading.client_running))?;
            let pid = WinProbe.process_pid("GameViewerServer");
            let server = pid.is_some();
            let target = pid.and_then(|pid| snug_win::uu::recent_capture_target(&snug_core::Paths::default(), pid));
            writeln!(out, "{}{}",
                tr!("当前捕获的 Windows 显示器：", "Windows display being captured: ", "キャプチャ中の Windows ディスプレイ："),
                target.map(|id| id.to_string()).unwrap_or_else(|| tr!("未确认", "Unconfirmed", "未確認").into())
            )?;
            writeln!(out, "{}{}", tr!("服务端进程：", "Server process: ", "サーバープロセス："), running(server))?;
            let super_screen = snug_win::WinPhoneDisplays::new().uu_super_available();
            let availability = if super_screen {
                tr!("已确认", "Confirmed", "確認済み")
            } else {
                tr!("未发现唯一可用的扩展屏", "No unique extended display available", "利用可能な拡張画面を一つに特定できません")
            };
            writeln!(out, "{}{availability}", tr!(
                "独立 UU 超级屏：", "Separate UU Super Screen: ", "独立した UU スーパー画面："
            ))?;
            let controllers = tr!("被控列表：", "Controller list: ", "接続元一覧：");
            if reading.controllers.readable {
                let count = reading.controllers.names.len();
                writeln!(out, "{controllers}{}", trf!(
                    "可读，{count} 个控制端", "Readable, connected devices: {count}", "取得可能、接続元 {count} 台"
                ))?;
            } else {
                writeln!(
                    out,
                    "{controllers}{}",
                    reading
                        .controller_diagnosis
                        .map(diagnosis_text)
                        .unwrap_or(tr!("当前不可读", "Currently unreadable", "現在読み取れません"))
                )?;
            }
            reading.client_running || server
        }
        Remote::CrossDesk => {
            let present = WinProbe.process_pid("CrossDesk").is_some();
            writeln!(out, "{client}{}", running(present))?;
            let sharing = match CrossDeskSensor::new().sample() {
                CrossDeskActivity::Active => tr!("观察到正在共享屏幕", "Screen sharing detected", "画面共有を検出しました"),
                CrossDeskActivity::Inactive => tr!("当前未观察到活动共享", "No active sharing detected", "画面共有は検出されませんでした"),
                CrossDeskActivity::Unknown => tr!(
                    "当前日志或进程不足以判断", "Insufficient log or process data", "ログまたはプロセスの情報が不足しているため判定できません"
                ),
            };
            writeln!(out, "{session}{sharing}")?;
            present
        }
        Remote::Sunlogin => {
            use snug_win::sunlogin::SunloginActivity;
            let activity = snug_win::sunlogin::sample();
            let message = match activity {
                SunloginActivity::Active => tr!(
                    "本 Windows 会话正在被控桌面",
                    "This Windows desktop is under remote control",
                    "この Windows デスクトップはリモート操作中です"
                ),
                SunloginActivity::Idle => tr!(
                    "客户端已运行，未观察到被控桌面",
                    "Client running, no remote control detected",
                    "クライアントは起動中ですが、リモート操作は検出されませんでした"
                ),
                SunloginActivity::Absent => tr!(
                    "当前 Windows 会话未发现客户端进程",
                    "No client process detected in this Windows session",
                    "この Windows セッションでクライアントプロセスが見つかりません"
                ),
                SunloginActivity::Unknown => tr!(
                    "当前进程信息不足以判断", "Insufficient process data", "プロセスの情報が不足しているため判定できません"
                ),
            };
            writeln!(out, "{session}{message}")?;
            matches!(activity, SunloginActivity::Active | SunloginActivity::Idle)
        }
        Remote::AskLink => {
            let present = snug_win::asklink::host_present();
            writeln!(out, "{}{}", tr!("AskLink 进程：", "AskLink process: ", "AskLink プロセス："), running(present))?;
            let overlay = match snug_win::asklink::sample() {
                CrossDeskActivity::Active => running(true),
                CrossDeskActivity::Inactive => running(false),
                CrossDeskActivity::Unknown => tr!("未确认", "Unknown", "不明"),
            };
            writeln!(out, "{}{overlay}", tr!("被控悬浮窗：", "Host overlay: ", "ホストのフローティングウィンドウ："))?;
            present
        }
        Remote::RustDesk => {
            use snug_win::rustdesk::SessionSample;
            let sample = snug_win::rustdesk::sample();
            match sample {
                SessionSample::Active { viewport, .. } => {
                    writeln!(out, "{session}{}", tr!(
                        "已确认本 Windows 会话正在被控桌面",
                        "Confirmed remote control of this Windows desktop",
                        "この Windows デスクトップがリモート操作中であることを確認しました"
                    ))?;
                    if let Some((width, height)) = viewport.and_then(|v| v.display_mode()) {
                        writeln!(out, "{}", trf!(
                            "控制端画布建议：{width} × {height}（仅供手动应用）",
                            "Suggested controller canvas: {width} × {height} (apply manually)",
                            "接続元のキャンバスの推奨サイズ：{width} × {height}（手動で適用）"
                        ))?;
                    } else {
                        writeln!(out, "{}", tr!(
                            "控制端画布：不可用（普通版不提供此协议）",
                            "Controller canvas: Unavailable (the standard edition does not support this protocol)",
                            "接続元のキャンバス：取得できません（通常版ではこのプロトコルは非対応です）"
                        ))?;
                    }
                }
                SessionSample::Idle => writeln!(out, "{session}{}", tr!(
                    "已确认当前未被控桌面", "Confirmed no remote control", "リモート操作中でないことを確認しました"
                ))?,
                SessionSample::Unavailable => {
                    writeln!(out, "{session}{}", tr!(
                        "身份、协议或日志信息不足，当前无法确认",
                        "Insufficient identity, protocol, or log data to confirm session status",
                        "識別情報、プロトコル、またはログの情報が不足しているため、状態を確認できません"
                    ))?
                }
            }
            !matches!(sample, SessionSample::Unavailable)
        }
        Remote::ToDesk => {
            use snug_win::todesk::ToDeskActivity;
            let activity = snug_win::todesk::sample();
            let message = match activity {
                ToDeskActivity::Active => tr!(
                    "当前 Windows 会话观察到 ToDesk 视频会话进程",
                    "ToDesk video session process detected in this Windows session",
                    "この Windows セッションで ToDesk のビデオセッションプロセスを検出しました"
                ),
                ToDeskActivity::Idle => tr!(
                    "当前 Windows 会话发现 ToDesk，但无视频会话",
                    "ToDesk detected in this Windows session, no video session",
                    "この Windows セッションで ToDesk を検出しましたが、ビデオセッションはありません"
                ),
                ToDeskActivity::Absent => tr!(
                    "当前 Windows 会话未发现 ToDesk 进程",
                    "No ToDesk process detected in this Windows session",
                    "この Windows セッションで ToDesk のプロセスが見つかりません"
                ),
                ToDeskActivity::Unknown => tr!(
                    "当前进程信息不足以判断 ToDesk 会话",
                    "Insufficient process data to determine ToDesk session status",
                    "プロセスの情報が不足しているため ToDesk のセッション状態を判定できません"
                ),
            };
            writeln!(out, "{session}{message}")?;
            matches!(activity, ToDeskActivity::Active | ToDeskActivity::Idle)
        }
    };
    let historical = history::write(remote, detailed, out)?;
    Ok(seen || historical || matches!(installation, Ok((Some(_),_))))
}

fn running(present: bool) -> &'static str {
    if present { tr!("已发现", "Detected", "検出") } else { tr!("未发现", "Not detected", "未検出") }
}

pub fn run(args: &[String]) -> i32 {
    let [mode, name] = args else {
        eprintln!(
            "{}snug.exe --check-remote|--dump-remote uu|crossdesk|asklink|sunlogin|rustdesk|todesk",
            tr!("用法：", "Usage: ", "使い方：")
        );
        return 2;
    };
    let Some(remote) = Remote::parse(name) else {
        eprintln!("{}", tr!(
            "支持的远控：uu、crossdesk、asklink、sunlogin、rustdesk、todesk",
            "Supported clients: uu, crossdesk, asklink, sunlogin, rustdesk, todesk",
            "対応クライアント：uu、crossdesk、asklink、sunlogin、rustdesk、todesk"
        ));
        return 2;
    };
    let detailed = mode == "--dump-remote";
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let result = report(remote, detailed, &mut buffer).map(|found| (buffer, found));
        let _ = sender.send(result);
    });
    match receiver.recv_timeout(Duration::from_secs(12)) {
        Ok(Ok((buffer, found))) if io::stdout().lock().write_all(&buffer).is_ok() => {
            i32::from(!found)
        }
        Ok(Ok(_)) => 1,
        Ok(Err(err)) => {
            eprintln!("{}", trf!("远控自检失败：{err}", "Remote diagnostics failed: {err}", "リモート接続の診断に失敗しました：{err}"));
            1
        }
        Err(_) => {
            eprintln!("{}", tr!(
                "远控自检未能在 12 秒内完成",
                "Remote diagnostics did not finish within 12 seconds",
                "リモート接続の診断が 12 秒以内に完了しませんでした"
            ));
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_supported_remote_names() {
        assert_eq!(Remote::parse("CrossDesk"), Some(Remote::CrossDesk));
        assert_eq!(Remote::parse("UU"), Some(Remote::Uu));
        assert_eq!(Remote::parse("asklink"), Some(Remote::AskLink));
        assert_eq!(Remote::parse("sunlogin"), Some(Remote::Sunlogin));
        assert_eq!(Remote::parse("RustDesk"), Some(Remote::RustDesk));
        assert_eq!(Remote::parse("ToDesk"), Some(Remote::ToDesk));
        assert_eq!(Remote::parse("all"), None);
    }
}
