use super::*;

/// Local desk handle. It is never sent to a display driver.
pub(super) const DESK_ID: u32 = u32::MAX;

fn matching_adapter(description: &str, device_id: &str) -> bool {
    let root = r"root\gamevieweridddriver";
    let id = device_id.to_ascii_lowercase();
    (description.eq_ignore_ascii_case("GameViewer Virtual Display Adapter")
        || description.eq_ignore_ascii_case("GameViewer"))
        && (id == root
            || id
                .strip_prefix(root)
                .is_some_and(|s| s.starts_with('\\') && s.len() > 1))
}

fn active_adapter_name() -> Option<String> {
    let mut candidate = None;
    for index in 0.. {
        let mut device = DISPLAY_DEVICEW {
            cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        if !unsafe { EnumDisplayDevicesW(PCWSTR::null(), index, &mut device, 0) }.as_bool() {
            break;
        }
        if !device.StateFlags.contains(DISPLAY_DEVICE_ACTIVE)
            || !matching_adapter(
                &from_wide(&device.DeviceString),
                &from_wide(&device.DeviceID),
            )
        {
            continue;
        }
        let name = normalized(&from_wide(&device.DeviceName));
        if name.is_empty() || candidate.replace(name).is_some() {
            return None;
        }
    }
    candidate
}

fn unique_target<'a>(
    snapshot: &'a CcdSnapshot,
    source: CcdSourceIdentity,
) -> Option<&'a CcdTargetIdentity> {
    let mut paths = snapshot.paths.iter().filter(|path| path.source == source);
    let path = paths.next()?;
    let target = &path.target;
    if paths.next().is_some()
        || !path.target_available
        || target.device_info_status != Some(0)
        || source.adapter.is_zero()
        || target.device_path.is_empty()
        || target.virtual_display_id.is_some()
        || snapshot
            .paths
            .iter()
            .filter(|p| {
                p.target
                    .device_path
                    .eq_ignore_ascii_case(&target.device_path)
            })
            .count()
            != 1
    {
        return None;
    }
    Some(target)
}

pub(super) fn detect(api: &WinDisplay) -> Option<(CcdTargetIdentity, MonitorSnapshot)> {
    let name = active_adapter_name()?;
    let mut monitors = api
        .active_monitors()
        .into_iter()
        .filter(|m| normalized(&m.device_name) == name);
    let monitor = monitors.next()?;
    if monitors.next().is_some() || monitor.virtual_display_id.is_some() {
        return None;
    }
    let source = CcdSourceIdentity {
        adapter: monitor.adapter_id,
        source_id: monitor.source_id,
    };
    let target = unique_target(&api.query_ccd_snapshot()?, source)?.clone();
    (active_adapter_name().as_deref() == Some(&name)).then_some((target, monitor))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uu_super_rejects_mirrors_offline_targets_and_missing_identity() {
        let source = CcdSourceIdentity {
            adapter: AdapterLuid::new(3, 0),
            source_id: 1,
        };
        let mut path = CcdPathRecord {
            source,
            target: CcdTargetIdentity {
                adapter: source.adapter,
                target_id: 3,
                device_path: "UU monitor".into(),
                device_info_status: Some(0),
                virtual_display_id: None,
                kind: CcdTargetKind::Unknown,
            },
            raw: vec![],
            source_mode_index: None,
            target_mode_index: None,
            rotation: 0,
            scaling: 0,
            flags: 1,
            source_status_flags: 0,
            target_status_flags: 0,
            target_available: true,
        };
        let mut snapshot = CcdSnapshot {
            paths: vec![path.clone()],
            modes: vec![],
        };
        assert!(unique_target(&snapshot, source).is_some());
        path.target.target_id += 1;
        path.target.device_path = "second monitor".into();
        snapshot.paths.push(path);
        assert!(unique_target(&snapshot, source).is_none());
        snapshot.paths.pop();
        snapshot.paths[0].target_available = false;
        assert!(unique_target(&snapshot, source).is_none());
        snapshot.paths[0].target_available = true;
        snapshot.paths[0].target.device_path.clear();
        assert!(unique_target(&snapshot, source).is_none());
    }

    #[test]
    fn uu_super_requires_exact_adapter_identity() {
        let description = "GameViewer Virtual Display Adapter";
        assert!(matching_adapter(description, r"Root\GameViewerIddDriver"));
        assert!(matching_adapter(
            "GAMEVIEWER",
            r"ROOT\GAMEVIEWERIDDDRIVER\0000"
        ));
        assert!(!matching_adapter(
            description,
            r"Root\GameViewerIddDriverFake"
        ));
        assert!(!matching_adapter(description, r"Root\OtherDriver"));
        assert!(!matching_adapter(
            "GameViewer Monitor",
            r"Root\GameViewerIddDriver"
        ));
    }
}
