mod history;

use std::io::{self, Write};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use snug_win::crossdesk::{CrossDeskActivity, CrossDeskSensor};
use snug_win::uu::{UuProbe, WinProbe};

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

    fn name(self) -> &'static str {
        match self {
            Self::Uu => "UU远程",
            Self::CrossDesk => "CrossDesk",
            Self::Sunlogin => "向日葵",
            Self::AskLink => "连连控",
            Self::RustDesk => "RustDesk",
            Self::ToDesk => "ToDesk",
        }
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
        return Err(io::Error::other("Windows 安装记录读取失败"));
    }
    let details = String::from_utf8_lossy(&out.stdout);
    let entry = details.lines().find_map(|line| line.strip_prefix("entry=")).map(str::to_owned);
    let running = details.lines().find_map(|line| line.strip_prefix("process=")).map(str::to_owned);
    Ok((entry, running))
}

fn report(remote: Remote, detailed: bool, out: &mut impl Write) -> io::Result<bool> {
    writeln!(out, "{} · Windows 远控自检", remote.name())?;
    let installation = installation(remote);
    match &installation {
        Ok((Some(v),_)) => writeln!(out, "安装记录：{v}")?,
        Ok((None,_)) => writeln!(out, "安装记录：未找到（便携版可能没有登记）")?,
        Err(e) => writeln!(out, "安装记录：读取失败（{e}）")?,
    }
    let actual = installation.as_ref().ok().and_then(|(_, running)| running.as_deref());
    writeln!(out, "运行文件版本：{}", actual.unwrap_or("无法确认"))?;
    let reference = match remote {
        Remote::Uu => Some(("4.48.4.6020", "本机进程和日志文件读取")),
        Remote::CrossDesk => Some(("1.7.8", "上游源码及日志格式回归，尚未完成远端设备实测")),
        Remote::RustDesk => Some((
            "1.5.3",
            "普通版只读会话协议及 TangSY 画布扩展，尚未完成远端设备实测",
        )),
        Remote::ToDesk => Some(("5.2.3.0", "上游 Windows 进程标记源码，真实连接尚待验证")),
        _ => None,
    };
    if let Some((version, evidence)) = reference {
        let registered = installation.as_ref().ok().and_then(|(entry,_)| entry.as_deref()).and_then(|v| v.rsplit_once(" · ")).map(|(_, v)| v);
        let comparison = match actual.or(registered) {
            Some(installed) if installed == version => "与参考一致",
            Some(v) if v.chars().any(|c| c.is_ascii_digit()) => "与参考不同，此版本需复核",
            _ => "本机版本无法确认",
        };
        writeln!(out, "参考版本 {version}（{evidence}），{comparison}")?;
    } else {
        writeln!(out, "参考版本尚无 Windows 实测记录。")?;
    }
    let seen = match remote {
        Remote::Uu => {
            // A second diagnostic process must not take the live capture service's single pipe.
            let reading = snug_win::UuSensor::with_probe(Box::new(WinProbe)).sample(0.0);
            writeln!(out, "客户端进程：{}", running(reading.client_running))?;
            let pid = WinProbe.process_pid("GameViewerServer");
            let server = pid.is_some();
            let target = pid.and_then(|pid| snug_win::uu::recent_capture_target(&snug_core::Paths::default(), pid));
            writeln!(out, "当前捕获的 Windows 显示器：{}", target.map(|id| id.to_string()).unwrap_or_else(|| "未确认".into()))?;
            writeln!(out, "服务端进程：{}", running(server))?;
            let super_screen = snug_win::WinPhoneDisplays::new().uu_super_available();
            writeln!(out, "独立 UU 超级屏：{}", if super_screen { "已确认" } else { "未发现唯一可用的扩展屏" })?;
            if reading.controllers.readable {
                writeln!(
                    out,
                    "被控列表：可读，{} 个控制端",
                    reading.controllers.names.len()
                )?;
            } else {
                writeln!(
                    out,
                    "被控列表：{}",
                    reading
                        .controller_diagnosis
                        .map(|v| v.describe())
                        .unwrap_or("当前不可读")
                )?;
            }
            reading.client_running || server
        }
        Remote::CrossDesk => {
            let present = WinProbe.process_pid("CrossDesk").is_some();
            writeln!(out, "客户端进程：{}", running(present))?;
            let sharing = match CrossDeskSensor::new().sample() {
                CrossDeskActivity::Active => "观察到正在共享屏幕",
                CrossDeskActivity::Inactive => "当前未观察到活动共享",
                CrossDeskActivity::Unknown => "当前日志或进程不足以判断",
            };
            writeln!(out, "会话：{sharing}")?;
            present
        }
        Remote::Sunlogin => {
            use snug_win::sunlogin::SunloginActivity;
            let activity = snug_win::sunlogin::sample();
            let message = match activity {
                SunloginActivity::Active => "本 Windows 会话正在被控桌面",
                SunloginActivity::Idle => "客户端已运行，未观察到被控桌面",
                SunloginActivity::Absent => "当前 Windows 会话未发现客户端进程",
                SunloginActivity::Unknown => "当前进程信息不足以判断",
            };
            writeln!(out, "会话：{message}")?;
            matches!(activity, SunloginActivity::Active | SunloginActivity::Idle)
        }
        Remote::AskLink => {
            let present = snug_win::asklink::host_present();
            writeln!(out, "AskLink 进程：{}", running(present))?;
            writeln!(out, "被控悬浮窗：{:?}", snug_win::asklink::sample())?;
            present
        }
        Remote::RustDesk => {
            use snug_win::rustdesk::SessionSample;
            let sample = snug_win::rustdesk::sample();
            match sample {
                SessionSample::Active { viewport, .. } => {
                    writeln!(out, "会话：已确认本 Windows 会话正在被控桌面")?;
                    if let Some((width, height)) = viewport.and_then(|v| v.display_mode()) {
                        writeln!(out, "控制端画布建议：{width} × {height}（仅供手动应用）")?;
                    } else {
                        writeln!(out, "控制端画布：不可用（普通版不提供此协议）")?;
                    }
                }
                SessionSample::Idle => writeln!(out, "会话：已确认当前未被控桌面")?,
                SessionSample::Unavailable => {
                    writeln!(out, "会话：身份、协议或日志信息不足，当前无法确认")?
                }
            }
            !matches!(sample, SessionSample::Unavailable)
        }
        Remote::ToDesk => {
            use snug_win::todesk::ToDeskActivity;
            let activity = snug_win::todesk::sample();
            let message = match activity {
                ToDeskActivity::Active => "当前 Windows 会话观察到 ToDesk 视频会话进程",
                ToDeskActivity::Idle => "当前 Windows 会话发现 ToDesk，但无视频会话",
                ToDeskActivity::Absent => "当前 Windows 会话未发现 ToDesk 进程",
                ToDeskActivity::Unknown => "当前进程信息不足以判断 ToDesk 会话",
            };
            writeln!(out, "会话：{message}")?;
            matches!(activity, ToDeskActivity::Active | ToDeskActivity::Idle)
        }
    };
    let historical = history::write(remote, detailed, out)?;
    Ok(seen || historical || matches!(installation, Ok((Some(_),_))))
}

fn running(present: bool) -> &'static str {
    if present { "已发现" } else { "未发现" }
}

pub fn run(args: &[String]) -> i32 {
    let [mode, name] = args else {
        eprintln!(
            "用法：snug.exe --check-remote|--dump-remote uu|crossdesk|asklink|sunlogin|rustdesk|todesk"
        );
        return 2;
    };
    let Some(remote) = Remote::parse(name) else {
        eprintln!("支持的远控：uu、crossdesk、asklink、sunlogin、rustdesk、todesk");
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
            eprintln!("远控自检失败：{err}");
            1
        }
        Err(_) => {
            eprintln!("远控自检未能在 12 秒内完成");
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
