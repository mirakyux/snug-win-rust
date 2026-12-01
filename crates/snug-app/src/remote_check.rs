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
}

impl Remote {
    fn parse(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "uu" => Some(Self::Uu),
            "crossdesk" => Some(Self::CrossDesk),
            "sunlogin" => Some(Self::Sunlogin),
            "asklink" => Some(Self::AskLink),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Uu => "UU远程",
            Self::CrossDesk => "CrossDesk",
            Self::Sunlogin => "向日葵",
            Self::AskLink => "连连控",
        }
    }
}

// Report the local product name and version. Portable copies may have no uninstall entry.
fn installation(remote: Remote) -> io::Result<Option<String>> {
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
 "$($entry.DisplayName) · $version" -replace '[\r\n]', ' '
}
"#;
    let pattern = match remote {
        Remote::Uu => r"^(UU\s*远程|网易\s*UU\s*远程|UU\s*GameViewer)(\s|$)",
        Remote::CrossDesk => r"^CrossDesk(\s|$)",
        Remote::Sunlogin => {
            r"^(向日葵(远程控制(软件)?)?(客户端|个人版)?|Sunlogin(\s*Client)?|AweSun)([\s(（-]|$)"
        }
        Remote::AskLink => r"^(连连控|AskLink)(\s|$)",
    };
    let out = Command::new(snug_win::system_paths::powershell()?)
        .args(["-NoProfile", "-NonInteractive", "-Command", QUERY])
        .env("SNUG_REMOTE_CHECK_PATTERN", pattern)
        .creation_flags(0x0800_0000)
        .stdin(Stdio::null())
        .output()?;
    if !out.status.success() {
        return Err(io::Error::other("Windows 安装记录读取失败"));
    }
    let details = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    Ok((!details.is_empty()).then_some(details))
}

fn report(remote: Remote, out: &mut impl Write) -> io::Result<bool> {
    writeln!(out, "{} · Windows 远控自检", remote.name())?;
    let installation = installation(remote);
    match &installation {
        Ok(Some(v)) => writeln!(out, "安装记录：{v}")?,
        Ok(None) => writeln!(out, "安装记录：未找到（便携版可能没有登记）")?,
        Err(e) => writeln!(out, "安装记录：读取失败（{e}）")?,
    }
    let seen = match remote {
        Remote::Uu => {
            // A second diagnostic process must not take the live capture service's single pipe.
            let reading = snug_win::UuSensor::with_probe(Box::new(WinProbe)).sample(0.0);
            writeln!(out, "客户端进程：{}", running(reading.client_running))?;
            let server = WinProbe.process_pid("GameViewerServer").is_some();
            writeln!(out, "服务端进程：{}", running(server))?;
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
            let present = WinProbe.process_pid("AskLink").is_some();
            writeln!(out, "AskLink 进程：{}", running(present))?;
            writeln!(out, "会话：Windows 被控端连断信号待验证")?;
            present
        }
    };
    Ok(seen || matches!(installation, Ok(Some(_))))
}

fn running(present: bool) -> &'static str {
    if present { "已发现" } else { "未发现" }
}

pub fn run(args: &[String]) -> i32 {
    let [_, name] = args else {
        eprintln!("用法：snug.exe --check-remote uu|crossdesk|asklink|sunlogin");
        return 2;
    };
    let Some(remote) = Remote::parse(name) else {
        eprintln!("支持的远控：uu、crossdesk、asklink、sunlogin");
        return 2;
    };
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let result = report(remote, &mut buffer).map(|found| (buffer, found));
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
        assert_eq!(Remote::parse("all"), None);
    }
}
