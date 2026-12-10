//! 从屏幕配置、当前选择与会话状态计算建屏目标。

use snug_core::{AppConfig, PhoneScreenMode};

pub(super) fn wants_phone_display(mode: PhoneScreenMode, in_episode: bool) -> bool {
    match mode {
        PhoneScreenMode::Off => false,
        PhoneScreenMode::WhileConnected => in_episode,
        PhoneScreenMode::Always => true,
    }
}

/// Share the exact screen identity between state lookup, display wishes and settings notices.
pub(super) fn match_uu_device_screen(
    screens: &[snug_core::ScreenConfig],
    name: &str,
) -> Option<String> {
    use snug_core::DeviceKind;
    use snug_core::phone_models::normalize;
    use snug_core::session::{ControllerKind, classify};

    let raw = name.trim();
    let suffix = raw.strip_suffix(')').and_then(|s| s.rsplit_once('('));
    let (device, kind) = if let Some((device, suffix)) = suffix
        && classify(suffix) != ControllerKind::Unknown
    {
        (device.trim(), classify(suffix))
    } else {
        (raw, classify(raw))
    };
    let wanted = match kind {
        ControllerKind::Phone => DeviceKind::Phone,
        ControllerKind::Tablet => DeviceKind::Tablet,
        _ => return None,
    };
    if device.is_empty() || classify(device) == ControllerKind::Desktop {
        return None;
    }
    let name = normalize(device);
    let mut matches = screens.iter().filter(|screen| {
        if !screen.enabled || screen.device.kind != wanted {
            return false;
        }
        normalize(&screen.name) == name
            || screen.device.model.as_deref().is_some_and(|model| {
                normalize(model) == name
                    || model
                        .split_once(' ')
                        .is_some_and(|(_, unbranded)| normalize(unbranded) == name)
            })
    });
    let screen = matches.next()?;
    matches.next().is_none().then(|| screen.id.clone())
}

pub(crate) fn selected_screen_id(
    config: &AppConfig,
    active_screen: Option<&str>,
) -> Option<String> {
    active_screen
        .map(str::to_string)
        .or_else(|| config.windows_primary_screen.clone())
        .or_else(|| {
            config
                .primary_touch_screen()
                .filter(|screen| screen.enabled)
                .or_else(|| {
                    config
                        .effective_screens()
                        .into_iter()
                        .find(|screen| screen.enabled)
                })
                .map(|screen| screen.id)
        })
}

/// 根据显示模式、会话和多屏设置决定实际建屏目标。
pub(super) fn active_wishes(
    config: &AppConfig,
    in_episode: bool,
    active_screen: Option<&str>,
) -> Vec<snug_core::screen_plan::ScreenWish> {
    let requested = wants_phone_display(config.phone_screen_mode(), in_episode);
    let pin = config.windows_primary_screen.as_deref();
    if !requested && pin.is_none() {
        return Vec::new();
    }
    let mut wishes = snug_core::screen_plan::ScreenPlan::wishes(config, true, false);
    // 临时会话屏跟随面板选择；指定的 Windows 主屏会在会话外保持在线。
    let wanted_id = selected_screen_id(config, active_screen);
    wishes.retain(|wish| {
        pin == Some(wish.id.as_str())
            || requested
                && (config.simultaneous_screens && !config.use_uu_super_screen
                    || wanted_id.as_deref() == Some(wish.id.as_str()))
    });
    wishes
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    fn config_with_one_screen() -> AppConfig {
        let mut config = AppConfig::default();
        config.screens = Some(config.effective_screens());
        config
    }

    pub(in crate::controller) fn config_with_two_screens() -> AppConfig {
        use snug_core::{DeviceKind, ScreenOrientation};

        let mut config = config_with_one_screen();
        let mut screens = config.effective_screens();
        let mut tablet = screens[0].clone();
        tablet.id = "tablet-1".to_string();
        tablet.name = "iPad".to_string();
        tablet.device.kind = DeviceKind::Tablet;
        tablet.orientation = ScreenOrientation::Landscape;
        screens.push(tablet.sanitize());
        config.screens = Some(screens);
        config
    }

    #[test]
    fn confirmed_uu_encoding_requests_a_screen_without_a_readable_controller_list() {
        use snug_core::config::{AppConfig, PhoneScreenMode};
        use snug_core::session::{ControllerTable, RemoteSession, UUSignals, UuCaptureEvidence};

        let mut config = AppConfig::default();
        config.set_phone_screen_mode(PhoneScreenMode::WhileConnected);
        let mut session = RemoteSession::new();
        let mut sample = UUSignals {
            overlay_visible: false,
            controllers: ControllerTable::unreadable(),
            capture_active: Some(true),
            capture_evidence: UuCaptureEvidence::Unknown,
        };
        session.update(&sample, 0.0);
        assert!(active_wishes(&config, session.in_episode(), None).is_empty());

        sample.capture_evidence = UuCaptureEvidence::HardwareEncoding;
        session.update(&sample, 1.0);
        assert!(session.is_connected());
        assert_eq!(active_wishes(&config, session.in_episode(), None).len(), 1);
    }

    #[test]
    fn uu_super_selects_only_one_panel_and_persists_its_source() {
        let mut config = config_with_two_screens();
        config.simultaneous_screens = true;
        config.use_uu_super_screen = true;
        config.windows_primary_screen = Some("tablet-1".into());
        let config = AppConfig::from_json_or_default(&config.to_json());
        assert!(config.use_uu_super_screen);
        assert!(config.windows_primary_screen.is_none());
        assert!(active_wishes(&config, false, None).is_empty());
        let wishes = active_wishes(&config, true, Some("tablet-1"));
        assert_eq!(wishes.len(), 1);
        assert_eq!(wishes[0].id, "tablet-1");
    }

    /// 真机 bug：退出远控后虚拟屏还挂着。根因就是少了 `remote` 这一段。
    #[test]
    fn no_screen_outside_a_session() {
        let config = config_with_one_screen();
        assert!(active_wishes(&config, false, None).is_empty());
    }

    #[test]
    fn one_screen_during_a_session() {
        let config = config_with_one_screen();
        assert_eq!(active_wishes(&config, true, None).len(), 1);
    }

    #[test]
    fn master_switch_off_wins() {
        let mut config = config_with_one_screen();
        config.set_phone_screen_mode(snug_core::PhoneScreenMode::Off);
        assert!(active_wishes(&config, true, None).is_empty());
        assert!(active_wishes(&config, false, None).is_empty());
    }

    #[test]
    fn always_mode_keeps_the_selected_screen_wish_across_a_session() {
        let mut config = config_with_two_screens();
        config.set_phone_screen_mode(snug_core::PhoneScreenMode::Always);
        let startup = active_wishes(&config, false, Some("tablet-1"));
        assert_eq!(startup.len(), 1);
        assert_eq!(startup[0].id, "tablet-1");
        assert_eq!(active_wishes(&config, true, Some("tablet-1")), startup);
        assert_eq!(active_wishes(&config, false, Some("tablet-1")), startup);
        config.set_phone_screen_mode(snug_core::PhoneScreenMode::WhileConnected);
        assert!(active_wishes(&config, false, Some("tablet-1")).is_empty());
    }

    #[test]
    fn primary_screen_stays_ready_before_the_remote_connects() {
        let mut config = config_with_two_screens();
        let phone = config.effective_screens()[0].id.clone();
        config.windows_primary_screen = Some("tablet-1".into());
        assert_eq!(
            super::selected_screen_id(&config, None),
            config.windows_primary_screen
        );
        let screens = |config: &snug_core::AppConfig, online| {
            active_wishes(config, online, Some(&phone))
                .into_iter()
                .map(|w| w.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(screens(&config, false), ["tablet-1"]);
        assert_eq!(screens(&config, true), [phone.as_str(), "tablet-1"]);
        config.simultaneous_screens = true;
        assert_eq!(screens(&config, false), ["tablet-1"]);
        config.set_phone_screen_mode(snug_core::PhoneScreenMode::Off);
        assert!(screens(&config, true).is_empty());
    }

    #[test]
    fn simultaneous_policy_keeps_four_enabled_screens_independent_of_selection() {
        use snug_core::PhoneScreenMode;
        let mut config = config_with_two_screens();
        config.simultaneous_screens = true;
        let mut screens = config.effective_screens();
        for id in ["third", "fourth", "fifth"] {
            let mut extra = screens[1].clone();
            extra.id = id.into();
            screens.push(extra);
        }
        config.screens = Some(screens);
        let wishes = active_wishes(&config, true, Some("tablet-1"));
        assert_eq!(wishes.len(), 4);
        assert_eq!(wishes, active_wishes(&config, true, None));
        assert!(active_wishes(&config, false, None).is_empty());
        config.set_phone_screen_mode(PhoneScreenMode::Always);
        assert_eq!(active_wishes(&config, false, None), wishes);
        config.screens.as_mut().unwrap()[1].enabled = false;
        assert!(
            active_wishes(&config, false, None)
                .iter()
                .all(|wish| wish.id != "tablet-1")
        );
        config.set_phone_screen_mode(PhoneScreenMode::Off);
        assert!(active_wishes(&config, true, Some("third")).is_empty());
        let restored = snug_core::AppConfig::from_json_or_default(&config.to_json());
        assert!(restored.simultaneous_screens);
        assert!(!snug_core::AppConfig::from_json_or_default("{}").simultaneous_screens);
    }

    /// 关掉某块屏就不该再有这个愿望。
    #[test]
    fn disabled_screen_drops_its_wish() {
        let mut config = config_with_one_screen();
        let mut screens = config.effective_screens();
        screens[0].enabled = false;
        config.screens = Some(screens);
        config.set_phone_screen_mode(snug_core::PhoneScreenMode::Always);
        assert!(active_wishes(&config, true, None).is_empty());
    }

    #[test]
    fn disabled_primary_uses_the_same_enabled_fallback_for_state_and_wishes() {
        let mut config = config_with_two_screens();
        config.screens.as_mut().unwrap()[0].enabled = false;
        assert_eq!(
            super::selected_screen_id(&config, None).as_deref(),
            Some("tablet-1")
        );
        let wishes = active_wishes(&config, true, None);
        assert_eq!(wishes.len(), 1);
        assert_eq!(wishes[0].id, "tablet-1");
        let disabled = config.effective_screens()[0].id.clone();
        assert_eq!(
            super::selected_screen_id(&config, Some(&disabled)),
            Some(disabled.clone())
        );
        assert!(active_wishes(&config, true, Some(&disabled)).is_empty());
    }

    /// 单屏模式下即使配置了多块屏，也只为当前选择创建一块屏。
    /// 不指定时取配置里的第一块。
    #[test]
    fn only_one_screen_is_built_at_a_time() {
        use snug_core::ScreenConfig;

        let config = config_with_two_screens();
        let wishes = active_wishes(&config, true, None);
        assert_eq!(wishes.len(), 1, "同一时刻只该建一块屏");
        assert_eq!(wishes[0].id, ScreenConfig::LEGACY_PHONE_ID);
    }

    /// 切到第二块屏：愿望只剩它（旧屏会被撤掉）。
    #[test]
    fn uu_matching_requires_a_unique_enabled_screen_and_mobile_device_kind() {
        use snug_core::{PhoneChoice, ScreenConfig};
        let mut phone = ScreenConfig::legacy_phone(PhoneChoice::standard(), true);
        phone.name = "我的手机".into();
        let screens = vec![phone.clone()];
        for name in [
            "iPhone 17 Pro Max (Phone)",
            "apple iphone 17 pro max",
            "我的手机 (Phone)",
        ] {
            assert_eq!(
                super::match_uu_device_screen(&screens, name),
                Some(phone.id.clone())
            );
        }
        for name in [
            "iPhone 17 Pro",
            "iPhone 17 Pro Max (Windows)",
            "iPhone 17 Pro Max (Tablet)",
            "未知设备",
            "",
        ] {
            assert!(super::match_uu_device_screen(&screens, name).is_none());
        }
        let mut other = phone.clone();
        other.id = "another-profile".into();
        assert!(
            super::match_uu_device_screen(&[phone.clone(), other.clone()], "我的手机").is_none()
        );
        other.enabled = false;
        assert_eq!(
            super::match_uu_device_screen(&[phone.clone(), other], "我的手机"),
            Some(phone.id)
        );
    }

    #[test]
    fn selecting_a_screen_drops_the_other() {
        let config = config_with_two_screens();
        let wishes = active_wishes(&config, true, Some("tablet-1"));
        assert_eq!(wishes.len(), 1);
        assert_eq!(wishes[0].id, "tablet-1");
        assert_eq!(wishes[0].fit.kind(), snug_core::DeviceKind::Tablet);
    }

    /// 配置里第一块是电脑屏、第二块才是手机时，默认（没选屏）要建手机屏——
    /// 和 `Controller::state_of(None)` 用的 `primary_touch_screen()` 保持同一块。
    #[test]
    fn default_screen_matches_primary_touch_screen() {
        use snug_core::{DeviceKind, ScreenOrientation};

        let mut config = config_with_one_screen();
        let mut base = config.effective_screens().remove(0);

        let mut computer = base.clone();
        computer.id = "pc-1".to_string();
        computer.name = "PC".to_string();
        computer.device.kind = DeviceKind::Computer;
        computer.orientation = ScreenOrientation::Landscape;

        base.id = "phone-2".to_string();
        base.name = "Phone".to_string();

        config.screens = Some(vec![computer.sanitize(), base.sanitize()]);
        let primary = config.primary_touch_screen().expect("配置里有手机屏");

        let wishes = active_wishes(&config, true, None);
        assert_eq!(wishes.len(), 1);
        assert_eq!(
            wishes[0].id, primary.id,
            "默认建屏要和 primary_touch_screen 是同一块"
        );
        assert_eq!(wishes[0].fit.kind(), DeviceKind::Phone);
    }
}
