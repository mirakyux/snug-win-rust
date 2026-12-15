//! Read the desktop host in Snug's interactive Windows session through local WMI.

use std::path::Path;

use crate::remote_host::{HostProbe, arguments};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum SunloginActivity {
    Active,
    Idle,
    Absent,
    Unknown,
}

const HOST: HostProbe<SunloginActivity> = HostProbe {
    images: ["SunloginClient.exe", "AweSun.exe"],
    active: SunloginActivity::Active,
    idle: SunloginActivity::Idle,
    absent: SunloginActivity::Absent,
    unknown: SunloginActivity::Unknown,
};

pub fn sample() -> SunloginActivity {
    HOST.sample(|_, path, command| host_activity(path, command))
}

fn host_activity(path: Option<&str>, command: Option<&str>) -> SunloginActivity {
    let Some(path) = path else {
        return SunloginActivity::Unknown;
    };
    let path = Path::new(path);
    if !path.is_absolute() {
        return SunloginActivity::Unknown;
    }
    if !path
        .file_name()
        .and_then(|file| file.to_str())
        .is_some_and(|name| HOST.is_host_image(name))
    {
        return SunloginActivity::Absent;
    }
    let Some(args) = arguments(command) else {
        return SunloginActivity::Unknown;
    };
    if args.iter().any(|arg| arg == "--mod=desktopagent") {
        SunloginActivity::Active
    } else {
        SunloginActivity::Idle
    }
}

#[cfg(test)]
mod tests {
    use super::{SunloginActivity::*, host_activity};

    #[test]
    fn desktop_role_requires_host_image_and_exact_argument() {
        let path = Some(r"C:\Program Files\Oray\AweSun.exe");
        assert_eq!(
            host_activity(
                path,
                Some(r#""C:\Program Files\Oray\AweSun.exe" "--mod=desktopagent""#)
            ),
            Active
        );
        assert_eq!(
            host_activity(
                Some(r"C:\Oray\SunloginClient.exe"),
                Some("client --mod=desktopagent")
            ),
            Active
        );
        for command in [
            "client",
            "client --mod=controller",
            "client --mod=desktopagent2",
            "client --note=--mod=desktopagent",
            r#"client -c "echo --mod=desktopagent""#,
        ] {
            assert_eq!(host_activity(path, Some(command)), Idle);
        }
        assert_eq!(
            host_activity(
                Some(r"C:\Windows\powershell.exe"),
                Some("AweSun.exe --mod=desktopagent")
            ),
            Absent
        );
        assert_eq!(host_activity(path, None), Unknown);
        assert_eq!(
            host_activity(path, Some("client\0 --mod=desktopagent")),
            Unknown
        );
        assert_eq!(
            host_activity(Some("AweSun.exe"), Some("AweSun.exe --mod=desktopagent")),
            Unknown
        );
        assert_eq!(host_activity(None, Some("a --mod=desktopagent")), Unknown);
    }
}
