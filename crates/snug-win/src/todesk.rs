//! Detect Windows ToDesk desktop-sharing sessions in Snug's interactive session.

use std::path::Path;

use crate::remote_host::{HostProbe, arguments};

const MAIN_IMAGE: &str = "ToDesk.exe";
const LEGACY_SESSION_IMAGE: &str = "ToDesk_Session.exe";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToDeskActivity {
    Active,
    Idle,
    Absent,
    Unknown,
}

const HOST: HostProbe<ToDeskActivity> = HostProbe {
    images: [MAIN_IMAGE, LEGACY_SESSION_IMAGE],
    active: ToDeskActivity::Active,
    idle: ToDeskActivity::Idle,
    absent: ToDeskActivity::Absent,
    unknown: ToDeskActivity::Unknown,
};

/// A video-session process is the only Windows ToDesk signal used to establish presence.
/// Capture logs and ordinary ToDesk processes do not create a session.
pub fn sample() -> ToDeskActivity {
    HOST.sample(host_activity)
}

fn host_activity(name: Option<&str>, path: Option<&str>, command: Option<&str>) -> ToDeskActivity {
    let Some(name) = name else {
        return ToDeskActivity::Unknown;
    };
    if !HOST.is_host_image(name) {
        return ToDeskActivity::Absent;
    }
    let Some(path) = path else {
        return ToDeskActivity::Unknown;
    };
    let path = Path::new(path);
    if !path.is_absolute()
        || !path
            .file_name()
            .and_then(|file| file.to_str())
            .is_some_and(|name| HOST.is_host_image(name))
    {
        return ToDeskActivity::Unknown;
    }
    let Some(args) = arguments(command) else {
        return ToDeskActivity::Unknown;
    };
    let has_non_video_session = args.iter().any(|argument| {
        let name = argument
            .split_once('=')
            .map_or(argument.as_str(), |(name, _)| name);
        ["--isCameraSession", "--isMcpToolsSession"]
            .iter()
            .any(|flag| name.eq_ignore_ascii_case(flag))
    });
    if has_non_video_session {
        return ToDeskActivity::Idle;
    }
    let video_session = args.iter().find(|argument| {
        let name = argument
            .split_once('=')
            .map_or(argument.as_str(), |(name, _)| name);
        name.eq_ignore_ascii_case("--isVideoSession")
    });
    match video_session {
        Some(argument) if argument.eq_ignore_ascii_case("--isvideosession") => {
            ToDeskActivity::Active
        }
        Some(argument) => match argument.split_once('=').map(|(_, value)| value) {
            Some(value) if value.eq_ignore_ascii_case("true") || value == "1" => {
                ToDeskActivity::Active
            }
            Some(value) if value.eq_ignore_ascii_case("false") || value == "0" => {
                ToDeskActivity::Idle
            }
            _ => ToDeskActivity::Unknown,
        },
        None if name.eq_ignore_ascii_case(LEGACY_SESSION_IMAGE) => ToDeskActivity::Active,
        None => ToDeskActivity::Idle,
    }
}

#[cfg(test)]
mod tests {
    use super::{ToDeskActivity::*, host_activity};

    #[test]
    fn video_session_requires_a_known_image_and_exact_session_role() {
        let path = Some(r"C:\Program Files\ToDesk\ToDesk.exe");
        assert_eq!(
            host_activity(
                Some("ToDesk.exe"),
                path,
                Some(r#""C:\Program Files\ToDesk\ToDesk.exe" --isVideoSession=true"#)
            ),
            Active
        );
        assert_eq!(
            host_activity(
                Some("ToDesk.exe"),
                path,
                Some("ToDesk.exe --isVideoSession")
            ),
            Active
        );
        assert_eq!(
            host_activity(
                Some("ToDesk_Session.exe"),
                Some(r"C:\Program Files\ToDesk\ToDesk_Session.exe"),
                Some("ToDesk_Session.exe --run-session"),
            ),
            Active
        );
    }

    #[test]
    fn ordinary_and_non_video_processes_are_idle() {
        let path = Some(r"C:\Program Files\ToDesk\ToDesk.exe");
        for command in [
            "ToDesk.exe",
            "ToDesk.exe --runservice",
            "ToDesk.exe --isVideoSession=false",
            "ToDesk.exe --isVideoSession=0",
            "ToDesk.exe --isCameraSession=true",
            "ToDesk.exe --isMcpToolsSession=true",
            "ToDesk.exe --isVideoSession --isCameraSession=true",
            "ToDesk.exe --isMcpToolsSession --isVideoSession=1",
            "ToDesk.exe --note=--isVideoSession=true",
            "ToDesk.exe --isVideoSession-extra=true",
        ] {
            assert_eq!(host_activity(Some("ToDesk.exe"), path, Some(command)), Idle);
        }
        assert_eq!(
            host_activity(
                Some("ToDesk_Session.exe"),
                Some(r"C:\Program Files\ToDesk\ToDesk_Session.exe"),
                Some("ToDesk_Session.exe --isVideoSession=false"),
            ),
            Idle
        );
    }

    #[test]
    fn unreadable_or_mismatched_process_identity_is_unknown() {
        assert_eq!(
            host_activity(
                Some("ToDesk.exe"),
                Some(r"C:\Windows\other.exe"),
                Some("ToDesk.exe --isVideoSession")
            ),
            Unknown
        );
        assert_eq!(
            host_activity(None, None, Some("ToDesk.exe --isVideoSession=true")),
            Unknown
        );
        assert_eq!(
            host_activity(Some("ToDesk.exe"), None, Some("--isVideoSession=true")),
            Unknown
        );
        assert_eq!(
            host_activity(
                Some("ToDesk.exe"),
                Some("ToDesk.exe"),
                Some("--isVideoSession=true")
            ),
            Unknown
        );
        assert_eq!(
            host_activity(Some("ToDesk.exe"), Some(r"C:\ToDesk\ToDesk.exe"), None),
            Unknown
        );
        assert_eq!(
            host_activity(
                Some("ToDesk.exe"),
                Some(r"C:\ToDesk\ToDesk.exe"),
                Some("ToDesk.exe --isVideoSession=maybe")
            ),
            Unknown
        );
        assert_eq!(
            host_activity(
                Some("other.exe"),
                Some(r"C:\ToDesk\ToDesk.exe"),
                Some("--isVideoSession=true")
            ),
            Absent
        );
    }
}
