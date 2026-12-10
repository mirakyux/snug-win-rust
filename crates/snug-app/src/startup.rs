//! 启动配置、命令标志、权限决策与单实例锁。

use std::fs::File;

use snug_core::{AppConfig, Paths};

pub(crate) fn phone_settings_preview(argument: &str) -> Option<crate::settings::SettingsTab> {
    let tab = match argument {
        "--preview-settings" => "",
        other => other.strip_prefix("--preview-settings=")?,
    };
    Some(match tab {
        "general" => crate::settings::SettingsTab::Home,
        "interaction" => crate::settings::SettingsTab::Gestures,
        "diagnostics" => crate::settings::SettingsTab::Diagnostics,
        _ => crate::settings::SettingsTab::Screens,
    })
}

pub(crate) fn load_config(paths: &Paths, persist_migrations: bool) -> AppConfig {
    let file = paths.config_file();
    match std::fs::read_to_string(&file) {
        Ok(json) => {
            let (cfg, migrated) = AppConfig::from_json_with_migrations(&json);
            if migrated && persist_migrations && let Err(error) = cfg.save(&file) {
                crate::warn!("无法保存显示器自动编号 {}：{error}", file.display());
            }
            crate::info!("已读取配置 {}", file.display());
            cfg
        }
        Err(_) => {
            crate::info!("首次运行：使用默认配置");
            AppConfig::default()
        }
    }
}

/// 单实例：持有数据目录下的锁文件句柄。
pub(crate) fn acquire_single_instance(
    paths: &Paths,
    wait_for_update_handoff: bool,
) -> Option<File> {
    let lock_path = paths.data_dir().join("snug.lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .ok()?;
    let started = std::time::Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Some(file),
            Err(std::fs::TryLockError::WouldBlock)
                if wait_for_update_handoff
                    && started.elapsed() < std::time::Duration::from_secs(20) =>
            {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(_) => return None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum StartupPermission {
    Continue,
    Elevate,
    SkipOrdinaryBackground,
    RejectElevatedUpdate,
}

pub(crate) fn startup_permission(
    elevated: bool,
    minimized: bool,
    preview_or_isolated: bool,
    update: bool,
) -> StartupPermission {
    if elevated && update {
        StartupPermission::RejectElevatedUpdate
    } else if elevated || preview_or_isolated || update {
        StartupPermission::Continue
    } else if minimized {
        // A legacy standard-permission logon task must neither prompt nor occupy the GUI lock.
        StartupPermission::SkipOrdinaryBackground
    } else {
        StartupPermission::Elevate
    }
}

/// 命令行里有没有 `--minimized`。
///
/// C# 用 `StringComparison.OrdinalIgnoreCase` 比，这里也一样：计划任务里写的是小写，
/// 但有人手动拼 `--MINIMIZED` 也应当认。
pub(crate) fn has_minimized_flag(args: impl IntoIterator<Item = String>) -> bool {
    args.into_iter()
        .any(|arg| arg.eq_ignore_ascii_case("--minimized"))
}

#[cfg(test)]
mod tests {
    use super::{
        StartupPermission, has_minimized_flag, load_config, phone_settings_preview, startup_permission,
    };

    #[test]
    fn normal_startup_persists_migrated_display_numbers() {
        let dir = std::env::temp_dir().join(format!("snug-display-name-{}", snug_core::config::new_guid()));
        std::fs::create_dir(&dir).unwrap();
        let paths = snug_core::Paths::with_data_dir(&dir);
        let file = paths.config_file();
        let legacy = r#"{"Screens":[{"Id":"phone","Enabled":false},{"Id":"tablet"}]}"#;
        std::fs::write(&file, legacy).unwrap();

        let preview = load_config(&paths, false);
        assert_eq!(preview.effective_screens()[1].effective_display_name(), "snug2");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), legacy);

        let startup = load_config(&paths, true);
        let migrated = std::fs::read_to_string(&file).unwrap();
        let (restored, needs_migration) = snug_core::AppConfig::from_json_with_migrations(&migrated);
        assert!(!needs_migration);
        assert_eq!(startup, restored);
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn mobile_settings_preview_flags_do_not_select_the_desktop_window() {
        use crate::settings::SettingsTab;
        assert_eq!(
            phone_settings_preview("--preview-settings"),
            Some(SettingsTab::Screens)
        );
        assert_eq!(
            phone_settings_preview("--preview-settings=general"),
            Some(SettingsTab::Home)
        );
        assert_eq!(phone_settings_preview("--preview"), None);
        assert_eq!(phone_settings_preview("--preview-desktop-settings"), None);
    }

    #[test]
    fn manual_launch_requests_elevation_but_login_preview_and_update_do_not() {
        use StartupPermission::*;
        assert_eq!(startup_permission(false, false, false, false), Elevate);
        assert_eq!(startup_permission(true, false, false, false), Continue);
        assert_eq!(
            startup_permission(false, true, false, false),
            SkipOrdinaryBackground
        );
        assert_eq!(startup_permission(true, true, false, false), Continue);
        assert_eq!(startup_permission(false, false, true, false), Continue);
        assert_eq!(startup_permission(false, false, false, true), Continue);
        assert_eq!(
            startup_permission(true, false, false, true),
            RejectElevatedUpdate
        );
    }

    #[test]
    fn minimized_flag_is_recognized_regardless_of_case() {
        assert!(has_minimized_flag(["--minimized".to_string()]));
        assert!(has_minimized_flag(["--MINIMIZED".to_string()]));
        assert!(has_minimized_flag(["--Minimized".to_string()]));
    }

    #[test]
    fn minimized_flag_needs_other_args_to_be_ignored() {
        assert!(!has_minimized_flag(Vec::new()));
        assert!(!has_minimized_flag([
            "--other".to_string(),
            "minimized".to_string()
        ]));
        assert!(has_minimized_flag([
            "--other".to_string(),
            "--minimized".to_string()
        ]));
    }
}
