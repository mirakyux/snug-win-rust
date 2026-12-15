//! Correlate allowlisted signals from local logs. Never return a raw client log line.
use super::Remote;
use snug_core::left_behind::{format_iso8601, parse_iso8601};
use snug_win::crossdesk::{CrossDeskActivity, HistoryEvent};
use snug_win::uu::{UuProbe, WinProbe};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const DAY: i64 = 86_400_000;
const APP_LOG_OFFSET: i64 = 8 * 3_600_000;
const MATCH_WINDOW: i64 = 15_000;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Event {
    SnugStart,
    SnugStop,
    Restart,
    ExternalStart,
    ExternalStop,
    Unknown,
    UuControllers(u32),
    StreamFile,
    Registered(String, bool),
    CrossTarget(u32),
    UuTarget(Option<u32>),
}

impl Event {
    fn label(&self) -> String {
        match self {
            Self::SnugStart => "Snug 已识别连入".into(),
            Self::SnugStop => "Snug 已识别断开".into(),
            Self::Restart => "Snug 日志启动".into(),
            Self::ExternalStart => "被控端记录开始共享".into(),
            Self::ExternalStop => "被控端记录停止共享或重新初始化".into(),
            Self::Unknown => "被控端记录中断，状态待确认".into(),
            Self::UuControllers(n) => format!("UU 自身的被控列表有 {n} 个控制端（Snug 当时采样）"),
            Self::StreamFile => "UU 推流日志有写入，仅作为心跳".into(),
            Self::Registered(name, available) => format!("CrossDesk 枚举 {name}，可用={available}"),
            Self::CrossTarget(slot) => format!("CrossDesk 捕获器选择的屏幕索引 {slot}"),
            Self::UuTarget(Some(id)) => format!("UU 捕获的 Windows 显示器 ID {id}"),
            Self::UuTarget(None) => "UU 捕获目标无法确认".into(),
        }
    }
}

#[derive(Default)]
struct History {
    events: Vec<(i64, Event)>,
    app_samples: Vec<i64>,
    app_files: u32,
    source_files: u32,
    truncated: bool,
}

fn tail(path: &Path, mut visit: impl FnMut(&[u8])) -> io::Result<bool> {
    const LIMIT: u64 = 1024 * 1024;
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let start = size.saturating_sub(LIMIT);
    file.seek(SeekFrom::Start(start))?;
    let mut visible = Vec::new();
    file.take(size - start).read_to_end(&mut visible)?;
    let mut lines = visible.split_inclusive(|&byte| byte == b'\n');
    if start > 0 {
        lines.next();
    }
    for line in lines {
        if line.ends_with(b"\n") {
            visit(line);
        }
    }
    Ok(start != 0)
}

fn snug_event(remote: Remote, msg: &str) -> Option<Event> {
    if msg == "日志已启动" {
        return Some(Event::Restart);
    }
    match remote {
        Remote::Uu => {
            if msg.starts_with("远程会话：已连入（控制端 ") {
                return Some(Event::SnugStart);
            }
            if msg.starts_with("远程会话：已断开（控制端 ") || msg == "UU：本次远程会话结束"
            {
                return Some(Event::SnugStop);
            }
            if let Some(target) = msg.strip_prefix("UU：当前捕获显示器=") {
                if target == "None" {
                    return Some(Event::UuTarget(None));
                }
                return Some(Event::UuTarget(Some(
                    target
                        .strip_prefix("Some(")?
                        .strip_suffix(')')?
                        .parse()
                        .ok()?,
                )));
            }
            let (_, rest) = msg.strip_prefix("UU 探测：")?.split_once(" 控制端=")?;
            let (count, _) = rest.split_once("（可读）")?;
            Some(Event::UuControllers(count.parse().ok()?))
        }
        Remote::CrossDesk => match msg {
            "CrossDesk：会话观测=Active" => Some(Event::SnugStart),
            "CrossDesk：会话观测=Inactive" | "CrossDesk：会话观测=Unknown" => {
                Some(Event::SnugStop)
            }
            _ => None,
        },
        Remote::AskLink | Remote::Sunlogin | Remote::RustDesk | Remote::ToDesk => {
            let (name, action) = msg.split_once('：')?;
            if name != remote.name() {
                return None;
            }
            match action {
                "检测到被控桌面会话" => Some(Event::SnugStart),
                "本次远程会话结束" => Some(Event::SnugStop),
                _ => None,
            }
        }
    }
}

fn read_snug(history: &mut History, remote: Remote, since: i64, now: i64) {
    let dir = snug_core::Paths::default().log_directory();
    for n in 0..=3 {
        let local = format_iso8601(now + APP_LOG_OFFSET - n * DAY);
        let date = &local[..10];
        let path = dir.join(format!("snug-{}.log", date.replace('-', "")));
        if let Ok(truncated) = tail(&path, |line| {
            let Ok(line) = std::str::from_utf8(line) else {
                return;
            };
            let Some((clock, level_msg)) = line
                .trim_end()
                .strip_prefix('[')
                .and_then(|s| s.split_once("] ["))
            else {
                return;
            };
            if clock.len() != 8 || !clock.is_ascii() {
                return;
            }
            let Some(at) = parse_iso8601(&format!("{date}T{clock}+08:00")) else {
                return;
            };
            if !(since..=now).contains(&at) {
                return;
            }
            let Some((_, msg)) = level_msg.split_once("] ") else {
                return;
            };
            history.app_samples.push(at);
            if let Some(event) = snug_event(remote, msg) {
                history.events.push((at, event));
            }
        }) {
            history.app_files += 1;
            history.truncated |= truncated;
        }
    }
}

fn read_external(history: &mut History, remote: Remote, since: i64, now: i64) {
    match remote {
        Remote::CrossDesk => {
            for path in snug_win::crossdesk::history_files() {
                if let Ok(truncated) = tail(&path, |line| {
                    let Some((at, event)) = snug_win::crossdesk::history_event(line) else {
                        return;
                    };
                    if !(since..=now).contains(&at) {
                        return;
                    }
                    let event = match event {
                        HistoryEvent::Sharing(CrossDeskActivity::Active) => Event::ExternalStart,
                        HistoryEvent::Sharing(CrossDeskActivity::Inactive) => Event::ExternalStop,
                        HistoryEvent::Sharing(CrossDeskActivity::Unknown) => Event::Unknown,
                        HistoryEvent::Registered(name, available) => {
                            Event::Registered(name, available)
                        }
                        HistoryEvent::CaptureTarget(slot) => Event::CrossTarget(slot),
                    };
                    history.events.push((at, event));
                }) {
                    history.source_files += 1;
                    history.truncated |= truncated;
                }
            }
        }
        Remote::Uu => {
            // Existing lookup also knows the vendor's fallback installation directories.
            let pid = WinProbe.process_pid("GameViewerServer").unwrap_or(0);
            let Some(dir) = WinProbe.server_log_dir(pid) else {
                return;
            };
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten().take(4096) {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                let Some(stem) = name.strip_suffix(".slog") else {
                    continue;
                };
                let base = stem.split_once('.').map_or(stem, |(base, _)| base);
                let Some(pid) = base.rsplit_once('_').and_then(|(_, s)| s.parse().ok()) else {
                    continue;
                };
                if !snug_win::uu::is_streamer_log_name(&format!("{base}.slog"), pid) {
                    continue;
                }
                let Ok(meta) = entry.metadata() else { continue };
                if !meta.is_file() || meta.len() == 0 {
                    continue;
                }
                let Some(at) = meta.modified().ok().and_then(unix_ms) else {
                    continue;
                };
                if (since..=now).contains(&at) {
                    history.source_files += 1;
                    history.events.push((at, Event::StreamFile));
                }
            }
        }
        _ => {}
    }
}

fn unix_ms(time: SystemTime) -> Option<i64> {
    time.duration_since(UNIX_EPOCH)
        .ok()?
        .as_millis()
        .try_into()
        .ok()
}

#[derive(Default, Debug, PartialEq)]
struct Counts {
    matched: usize,
    missed: Vec<i64>,
    unknown: Vec<i64>,
}

fn correlate(history: &History) -> Counts {
    let mut counts = Counts::default();
    let mut external_active = false;
    let mut snug_active = false;
    for (index, (at, event)) in history.events.iter().enumerate() {
        match event {
            Event::Restart => {
                snug_active = false;
                external_active = false;
            }
            Event::SnugStart => snug_active = true,
            Event::SnugStop => snug_active = false,
            Event::ExternalStop | Event::Unknown | Event::UuControllers(0) => {
                external_active = false
            }
            Event::ExternalStart | Event::UuControllers(_) if !external_active => {
                external_active = true;
                let follows = history.events[index + 1..]
                    .iter()
                    .take_while(|(t, e)| {
                        t - at <= MATCH_WINDOW
                            && !matches!(
                                e,
                                Event::Restart | Event::ExternalStop | Event::UuControllers(0)
                            )
                    })
                    .any(|(_, e)| *e == Event::SnugStart);
                if snug_active || follows {
                    counts.matched += 1;
                } else {
                    let before = history.app_samples.partition_point(|t| t <= at);
                    let after = history
                        .app_samples
                        .partition_point(|t| *t < at + MATCH_WINDOW);
                    let covered = history.app_samples[..before]
                        .last()
                        .is_some_and(|t| at - t <= 90_000)
                        && history
                            .app_samples
                            .get(after)
                            .is_some_and(|t| t - at <= 90_000);
                    if covered {
                        counts.missed.push(*at);
                    } else {
                        counts.unknown.push(*at);
                    }
                }
            }
            _ => {}
        }
    }
    counts
}

pub(super) fn write(remote: Remote, detailed: bool, out: &mut impl Write) -> io::Result<bool> {
    let now = unix_ms(SystemTime::now()).unwrap_or_default();
    let mut history = History::default();
    read_snug(&mut history, remote, now - 3 * DAY, now);
    read_external(&mut history, remote, now - 3 * DAY, now);
    history.events.sort();
    history.events.dedup();
    history.app_samples.sort_unstable();
    writeln!(
        out,
        "\n历史诊断（最近 72 小时，时间为 UTC），Snug 日志 {} 个，外部文件 {} 个。",
        history.app_files, history.source_files
    )?;
    if history.truncated {
        writeln!(out, "大文件仅核对末尾 1 MiB，较早记录可能缺失。")?;
    }
    let counts = correlate(&history);
    writeln!(
        out,
        "有连入证据的会话：已识别 {}，疑似漏判 {}，缺少同期记录 {}。",
        counts.matched,
        counts.missed.len(),
        counts.unknown.len()
    )?;
    for (group, label) in [
        (&counts.missed, "疑似漏判"),
        (&counts.unknown, "缺少同期记录"),
    ] {
        for t in group.iter().rev().take(if detailed { 150 } else { 8 }) {
            writeln!(out, "  {}  {label}", format_iso8601(*t))?;
        }
    }
    let targets = history
        .events
        .iter()
        .any(|(_, e)| matches!(e, Event::CrossTarget(_) | Event::UuTarget(Some(_))));
    if !targets {
        writeln!(out, "所选推流目标无法从保留记录确认。")?;
    }
    if !history
        .events
        .iter()
        .any(|(_, e)| matches!(e, Event::ExternalStart | Event::UuControllers(1..)))
    {
        writeln!(out, "缺少可确认连入的独立信号，无法判定期间是否漏识别。")?;
    }
    let limit = if detailed { 300 } else { 12 };
    let relevant: Vec<_> = history
        .events
        .iter()
        .filter(|(_, e)| detailed || !matches!(e, Event::Restart | Event::UuControllers(0)))
        .collect();
    writeln!(
        out,
        "最近记录（{} / {}）",
        relevant.len().min(limit),
        relevant.len()
    )?;
    for (at, event) in relevant.iter().skip(relevant.len().saturating_sub(limit)) {
        writeln!(out, "  {}  {}", format_iso8601(*at), event.label())?;
    }
    Ok(history.source_files > 0
        || history.events.iter().any(|(_, e)| {
            matches!(
                e,
                Event::SnugStart | Event::ExternalStart | Event::UuControllers(1..)
            )
        }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn positive_evidence_needs_coverage_to_call_a_miss_and_targets_are_private() {
        let mut h = History::default();
        h.events = vec![
            (400, Event::ExternalStart),
            (500, Event::SnugStart),
            (1000, Event::ExternalStop),
            (1010, Event::SnugStop),
            (60_000, Event::ExternalStart),
            (61_000, Event::ExternalStop),
            (300_000, Event::ExternalStart),
        ];
        h.app_samples = vec![400, 59_990, 75_020];
        assert_eq!(
            correlate(&h),
            Counts {
                matched: 1,
                missed: vec![60_000],
                unknown: vec![300_000]
            }
        );
        assert_eq!(
            snug_event(Remote::Uu, "UU：当前捕获显示器=Some(100)"),
            Some(Event::UuTarget(Some(100)))
        );
        assert_eq!(
            snug_event(Remote::Uu, "UU：当前捕获显示器=Some(100), private"),
            None
        );
        assert_eq!(
            snug_event(
                Remote::Uu,
                "UU 探测：客户端=true 控制端=2（可读）视频编码=true"
            ),
            Some(Event::UuControllers(2))
        );
        assert_eq!(
            snug_event(Remote::ToDesk, "ToDesk：检测到被控桌面会话"),
            Some(Event::SnugStart)
        );
        assert_eq!(
            snug_event(Remote::ToDesk, "ToDesk：本次远程会话结束"),
            Some(Event::SnugStop)
        );
        assert_eq!(snug_event(Remote::ToDesk, "RustDesk：检测到被控桌面会话"), None);
    }
}
