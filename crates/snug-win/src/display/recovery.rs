use super::*;

// Loss has to survive more than one two-second topology poll. Each ready
// connector gets one reannouncement and, if needed, one disable/enable cycle.
const LOSS_GRACE: Duration = Duration::from_secs(5);
const REBUILD_GRACE: Duration = Duration::from_secs(12);

#[derive(Clone, Copy, PartialEq, Eq)]
enum NextAttempt {
    Reannounce,
    Rebuild,
    FinishRebuild,
    Done,
}

pub(super) struct ReadyDisplay {
    physical: Vec<String>,
    desired: VddMonitor,
    since: Option<Instant>,
    online_since: Option<Instant>,
    next: NextAttempt,
}

pub(super) fn physical_outputs(
    snapshot: &CcdSnapshot,
    target: u32,
    present: bool,
    owned: &[u32],
) -> Option<Vec<String>> {
    let mut physical = Vec::new();
    let mut sources = HashSet::new();
    let mut paths = HashSet::new();
    let mut virtual_ids = HashSet::new();
    for path in &snapshot.paths {
        if !path.target_available
            || path.target.device_info_status != Some(0)
            || path.target.device_path.is_empty()
            || !sources.insert((path.source.adapter, path.source.source_id))
            || !paths.insert(path.target.device_path.to_lowercase())
        {
            return None;
        }
        match path.target.kind {
            CcdTargetKind::Physical => physical.push(path.target.device_path.to_lowercase()),
            CcdTargetKind::Virtual => {
                let id = path.target.virtual_display_id?;
                if !owned.contains(&id) || !virtual_ids.insert(id) {
                    return None;
                }
            }
            CcdTargetKind::Unknown => return None,
        }
    }
    if physical.is_empty() || virtual_ids.contains(&target) != present {
        return None;
    }
    physical.sort();
    Some(physical)
}

impl<A: DisplayApi, V: VirtualDisplays> PhoneScreen<A, V> {
    pub(super) fn remember_ready_display(&mut self, id: u32, name: &str) {
        let owned: Vec<_> = self.owners.keys().copied().collect();
        let Some(physical) = self.api.recovery_topology(id, true, &owned) else {
            return;
        };
        let Some(fit) = lock_maps(&self.maps).fits.get(&id).cloned() else {
            return;
        };
        let (width, height) = fit.pixel_size(fit.base_width());
        let desired = VddMonitor {
            id,
            name: Some(name.to_owned()),
            enabled: true,
            modes: vec![VddMode {
                width: width as u32,
                height: height as u32,
                refresh_rates: vec![60],
            }],
        };
        self.recovery.insert(
            id,
            ReadyDisplay {
                physical,
                desired,
                since: None,
                online_since: None,
                next: NextAttempt::Reannounce,
            },
        );
    }

    pub(super) fn remember_ready_mode(&mut self, id: u32, mode: DisplayModeInfo) {
        if let Some(display) = self.recovery.get_mut(&id) {
            display.desired.modes = vec![VddMode {
                width: mode.width as u32,
                height: mode.height as u32,
                refresh_rates: vec![mode.refresh_rate.round() as u32],
            }];
        }
    }

    pub(super) fn check_ready_display(
        &mut self,
        id: u32,
        observed: &[(u32, String)],
        now: Instant,
    ) {
        let Some(display) = self.recovery.get_mut(&id) else {
            return;
        };
        let Some(gdi) = lock_maps(&self.maps).device_names.get(&id).cloned() else {
            return;
        };
        let Some(owner) = self.owners.get(&id).cloned() else {
            return;
        };
        // Use the controller's existing EDID-verified topology poll. A GDI
        // name may have been recycled for a physical monitor or another ID.
        let mut found = observed
            .iter()
            .filter(|(observed_id, _)| *observed_id == id);
        if found
            .next()
            .is_some_and(|(_, name)| name.eq_ignore_ascii_case(&gdi))
            && found.next().is_none()
        {
            display.since = None;
            if display.next != NextAttempt::Reannounce
                && now.duration_since(*display.online_since.get_or_insert(now)) >= LOSS_GRACE
                && self.ipc.verify_owner(id, Some(&owner)).is_ok()
            {
                display.next = NextAttempt::Reannounce;
            }
            return;
        }
        display.online_since = None;
        let owned: Vec<_> = self.owners.keys().copied().collect();
        if self.api.recovery_topology(id, false, &owned).as_ref() != Some(&display.physical) {
            // A projection-only desktop, foreign virtual output, GDI rename or
            // incomplete CCD query must not trigger a driver write.
            display.since = None;
            if self.api.recovery_topology(id, true, &owned).is_some()
                && self.ipc.verify_owner(id, Some(&owner)).is_ok()
            {
                self.refresh_binding(id);
            }
            return;
        }
        let grace = match display.next {
            NextAttempt::Reannounce | NextAttempt::FinishRebuild => LOSS_GRACE,
            NextAttempt::Rebuild => REBUILD_GRACE,
            NextAttempt::Done => return,
        };
        let since = *display.since.get_or_insert(now);
        if now.duration_since(since) < grace {
            return;
        }
        let attempt = display.next;
        let desired = display.desired.clone();
        let physical = display.physical.clone();
        if self.ipc.verify_owner(id, Some(&owner)).is_err()
            || self.api.recovery_topology(id, false, &owned).as_ref() != Some(&physical)
        {
            display.since = None;
            return;
        }
        // Consume the budget before IPC. A lost reply must never replay a mutation.
        display.since = Some(now);
        display.next = NextAttempt::Done;
        if attempt == NextAttempt::Rebuild {
            let mut unplugged = desired.clone();
            unplugged.enabled = false;
            if let Err(error) = self.ipc.replace_owned(&[unplugged], &owner) {
                crate::warn(&format!("虚拟屏 #{id} 离线重建未获确认：{error}"));
                return;
            }
            // Only complete the cycle while physical displays remain as observed.
            if self.api.recovery_topology(id, false, &owned).as_ref() != Some(&physical) {
                display.next = NextAttempt::FinishRebuild;
                display.since = None;
                return;
            }
        }
        self.last_modeset = Some(Instant::now());
        match self.ipc.replace_owned(&[desired], &owner) {
            Ok(()) => {
                if attempt == NextAttempt::Reannounce {
                    display.next = NextAttempt::Rebuild;
                }
                crate::info(&format!(
                    "已请求按原归属重新上线虚拟屏 #{id}，等待 Windows 输出"
                ));
            }
            Err(error) => crate::warn(&format!("虚拟屏 #{id} 离线回接未获确认：{error}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(source: u32, kind: CcdTargetKind, id: Option<u32>) -> CcdPathRecord {
        let adapter = AdapterLuid::new(1, 1);
        CcdPathRecord {
            raw: Vec::new(),
            source: CcdSourceIdentity {
                adapter,
                source_id: source,
            },
            target: CcdTargetIdentity {
                adapter,
                target_id: source,
                device_path: format!("output-{source}"),
                device_info_status: Some(0),
                virtual_display_id: id,
                kind,
            },
            source_mode_index: None,
            target_mode_index: None,
            rotation: 1,
            scaling: 1,
            flags: 1,
            source_status_flags: 0,
            target_status_flags: 0,
            target_available: true,
        }
    }

    #[test]
    fn exclusive_unknown_cloned_and_foreign_targets_pause_recovery() {
        let physical = path(1, CcdTargetKind::Physical, None);
        let ours = path(2, CcdTargetKind::Virtual, Some(5));
        let remote = path(3, CcdTargetKind::Unknown, None);
        let snapshot = |paths| CcdSnapshot {
            paths,
            modes: vec![],
        };
        assert_eq!(
            physical_outputs(
                &snapshot(vec![physical.clone(), ours.clone()]),
                5,
                true,
                &[5]
            ),
            Some(vec!["output-1".to_owned()])
        );
        for outputs in [
            vec![remote.clone()],
            vec![],
            vec![ours.clone()],
            vec![physical.clone(), remote],
            vec![physical.clone(), physical.clone()],
            vec![physical.clone(), path(3, CcdTargetKind::Virtual, Some(7))],
        ] {
            assert!(physical_outputs(&snapshot(outputs), 5, false, &[5]).is_none());
        }
        assert!(
            physical_outputs(&snapshot(vec![physical.clone(), ours]), 5, false, &[5]).is_none()
        );
        assert!(physical_outputs(&snapshot(vec![physical]), 5, false, &[5]).is_some());
    }
}
