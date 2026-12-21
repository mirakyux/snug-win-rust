//! A single, non-persistent position correction for a confirmed Snug arrival or
//! departure. Keep both snapshots local to that operation, never to a retry.

use super::*;

pub(in crate::display) enum LayoutChange {
    Added(u32),
    Removed(u32),
}

pub(in crate::display) struct Layout(Vec<Output>);

impl PhoneScreen<WinDisplay, VddClient> {
    pub(in crate::display) fn session_layout(&self) -> Option<Layout> {
        if lock_maps(&self.maps).borrow_uu {
            return None;
        }
        let outputs = read_extended().ok()?.outputs;
        outputs
            .iter()
            .all(|out| self.session_output(out))
            .then_some(Layout(outputs))
    }

    fn session_output(&self, out: &Output) -> bool {
        out.connector.is_none_or(|id| {
            self.owners.contains_key(&id)
                && self.primary_containers.get(&id) == out.container.as_ref()
                && !self.removals.contains_key(&id)
        })
    }
}

fn read_extended() -> Result<NativeDesktop, String> {
    let desktop = NativeDesktop::read()?;
    if !independent_outputs(&desktop, physical_target) {
        return Err("无法确认独立扩展屏布局".into());
    }
    Ok(desktop)
}

/// NativeDesktop already checks active targets, unique paths and one primary
/// source. A complete clone group is valid for primary translation, not here.
fn independent_outputs(
    desktop: &NativeDesktop,
    physical: impl Fn(&DISPLAYCONFIG_PATH_INFO, &str) -> bool,
) -> bool {
    let mut sources = HashSet::new();
    let mut connectors = HashSet::new();
    let mut count = 0;
    for out in &desktop.outputs {
        if out.size.contains(&0) || !sources.insert(out.source) {
            return false;
        }
        if let Some(id) = out.connector {
            if out.position == [0, 0] || out.container.is_none() || !connectors.insert(id) {
                return false;
            }
        } else {
            // CCD paths retain priority order; outputs are sorted by monitor path.
            let Some(path) = desktop
                .paths
                .iter()
                .find(|p| endpoint(p.targetInfo.adapterId, p.targetInfo.id) == out.target)
            else {
                return false;
            };
            if !physical(path, &out.path) {
                return false;
            }
            count += 1;
        }
    }
    count >= 2
}

fn same_target(a: &Output, b: &Output) -> bool {
    a.path == b.path
        && a.target == b.target
        && a.source.0 == b.source.0
        && a.source.1 == b.source.1
        && a.connector == b.connector
        && a.container == b.container
        && (a.position == [0, 0]) == (b.position == [0, 0])
}

impl LayoutChange {
    fn matches(&self, before: &[Output], after: &[Output]) -> bool {
        let (smaller, larger, id) = match *self {
            Self::Added(id) => (before, after, id),
            Self::Removed(id) => (after, before, id),
        };
        // Windows can renumber physical sources on the same adapter. Unlike
        // source IDs, native targets and device instances must survive intact.
        smaller.len() + 1 == larger.len()
            && smaller.iter().all(|o| o.connector != Some(id))
            && larger.iter().filter(|o| o.connector == Some(id)).count() == 1
            && smaller
                .iter()
                .zip(larger.iter().filter(|o| o.connector != Some(id)))
                .all(|(a, b)| same_target(a, b))
    }
}

impl Layout {
    pub(in crate::display) fn after<'a>(
        self,
        service: &'a WinPhoneDisplays,
        screen: &PhoneScreen<WinDisplay, VddClient>,
        change: LayoutChange,
    ) -> Option<LayoutRepair<'a>> {
        let after = screen.session_layout()?;
        if !change.matches(&self.0, &after.0) {
            return None;
        }
        let added = match change {
            LayoutChange::Added(id) => Some(id),
            LayoutChange::Removed(_) => None,
        };
        Some(Box::new(move |notify| {
            let mut submitted = false;
            let result = service.with_ops(|screen| {
                repair_checked(
                    &self.0,
                    &after.0,
                    added,
                    read_extended,
                    |out| {
                        if screen.session_output(out) {
                            screen.verified_primary_owner(out)
                        } else {
                            Ok(None)
                        }
                    },
                    |mut desktop, desired, action| {
                        if action == SDC_APPLY {
                            notify();
                            submitted = true;
                        }
                        desktop.submit(desired, action)
                    },
                )
            });
            match result {
                Ok(()) if submitted => crate::info("已恢复实体屏排布并核对显示器位置"),
                Err(error) => crate::warn(&format!("未确认多屏排布恢复：{error}")),
                _ => {}
            }
            submitted
        }))
    }
}

fn repair_checked(
    before: &[Output],
    after: &[Output],
    added: Option<u32>,
    mut read: impl FnMut() -> Result<NativeDesktop, String>,
    mut owner: impl FnMut(&Output) -> Result<Option<String>, String>,
    mut submit: impl FnMut(NativeDesktop, &[Output], SET_DISPLAY_CONFIG_FLAGS) -> Result<(), String>,
) -> Result<(), String> {
    let desktop = read()?;
    // The mode restore may change dimensions. Never overwrite another move,
    // a replug, or a new incarnation of the same numbered virtual display.
    if desktop.outputs.len() != after.len()
        || desktop
            .outputs
            .iter()
            .zip(after)
            .any(|(a, b)| !same_target(a, b) || a.source != b.source || a.position != b.position)
    {
        return Ok(());
    }
    let Some(desired) = arrangement::plan(before, &desktop.outputs, added) else {
        return Ok(());
    };
    let expected = desktop.outputs.clone();
    let mut owners = || {
        expected
            .iter()
            .filter(|out| out.connector.is_some())
            .map(|out| owner(out)?.ok_or_else(|| "虚拟屏归属已变化".to_owned()))
            .collect::<Result<Vec<_>, String>>()
    };
    let pinned = owners()?;
    submit(desktop, &desired, SDC_VALIDATE)?;
    if owners()? != pinned {
        return Err("验证期间虚拟屏归属已变化".into());
    }
    let fresh = read()?;
    if fresh.outputs != expected {
        return Err("验证期间活动显示布局已变化".into());
    }
    submit(fresh, &desired, SDC_APPLY)?;
    if read()?.outputs != desired {
        return Err("Windows 应用后的显示布局尚未确认".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::tests::output;
    use super::*;

    fn desktop(outputs: Vec<Output>) -> NativeDesktop {
        let paths = outputs
            .iter()
            .rev()
            .map(|out| {
                let mut path = DISPLAYCONFIG_PATH_INFO::default();
                path.targetInfo.adapterId.LowPart = out.target.0;
                path.targetInfo.id = out.target.2;
                path
            })
            .collect();
        NativeDesktop {
            paths,
            modes: vec![],
            outputs,
            modifiers: SDC_VIRTUAL_MODE_AWARE,
        }
    }

    fn arrival() -> (Vec<Output>, Vec<Output>) {
        let before = vec![output(0, [0, 0], None), output(1, [1920, 0], None)];
        let mut after = before.clone();
        after[1].position = [1920, 1080];
        after.push(output(2, [1920, 0], Some(7)));
        (before, after)
    }

    #[test]
    fn only_independent_physical_paths_and_session_instances_are_eligible() {
        let (_, mut after) = arrival();
        assert!(independent_outputs(
            &desktop(after.clone()),
            |path, name| name == format!("monitor-{}", path.targetInfo.id)
        ));
        assert!(!independent_outputs(
            &desktop(after.clone()),
            |_, name| name == "monitor-0"
        ));
        let mut clone = after.clone();
        clone[1].source = clone[0].source;
        assert!(!independent_outputs(&desktop(clone), |_, _| true));
        let mut duplicate = after.clone();
        duplicate.push(output(3, [-1920, 0], Some(7)));
        assert!(!independent_outputs(&desktop(duplicate), |_, _| true));
        after[0].position = [-1920, 0];
        after[2].position = [0, 0];
        assert!(!independent_outputs(&desktop(after.clone()), |_, _| true));
        let mut screen =
            PhoneScreen::new(WinDisplay::new(), VddClient::default(), Timings::default());
        let phone = &after[2];
        assert!(!screen.session_output(phone));
        screen.owners.insert(7, "token".into());
        screen.primary_containers.insert(7, "old".into());
        assert!(!screen.session_output(phone));
        screen
            .primary_containers
            .insert(7, phone.container.clone().unwrap());
        assert!(screen.session_output(phone));
        screen.removals.insert(7, RemoveDisposition::NotOwned);
        assert!(!screen.session_output(phone));
    }

    #[test]
    fn only_one_exact_arrival_or_departure_can_trigger_a_repair() {
        let (before, mut after) = arrival();
        after[1].source.2 = 8;
        let added = LayoutChange::Added(7);
        assert!(added.matches(&before, &after));
        assert!(LayoutChange::Removed(7).matches(&after, &before));
        assert!(!LayoutChange::Removed(1).matches(&after, &before));
        assert!(!added.matches(&before, &before));
        for mutate in [
            |out: &mut Output| out.target.2 += 1,
            |out: &mut Output| out.source.0 += 1,
            |out: &mut Output| out.path.push('x'),
            |out: &mut Output| out.position = [0, 0],
        ] {
            let mut changed = after.clone();
            mutate(&mut changed[1]);
            assert!(!added.matches(&before, &changed));
        }
        after.push(output(3, [-1920, 0], None));
        assert!(!added.matches(&before, &after));
    }

    #[test]
    fn one_native_apply_uses_live_modes_and_fresh_paths_for_both_changes() {
        let (before, after) = arrival();
        for added in [Some(7), None] {
            let mut before = before.clone();
            let mut after = after.clone();
            if added.is_none() {
                before.push(after.pop().unwrap());
                before[2].position = [3840, 0];
            }
            let mut live = after.clone();
            live[1].size[0] = 1600;
            live[1].refresh = [60000, 1001];
            let mut expected = live.clone();
            expected[1].position = [1920, 0];
            if added.is_some() {
                expected[2].position = [3520, 0];
            }
            let mut reads = [live.clone(), live, expected.clone()]
                .into_iter()
                .enumerate();
            let mut calls = Vec::new();
            repair_checked(
                &before,
                &after,
                added,
                || {
                    let (index, outputs) = reads.next().unwrap();
                    let mut native = desktop(outputs);
                    native.paths[0].flags = index as u32;
                    Ok(native)
                },
                |_| Ok(Some("owner".into())),
                |native, desired, flag| {
                    assert_eq!(native.paths[0].flags, calls.len() as u32);
                    assert_eq!(desired, expected);
                    calls.push(flag);
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(calls, [SDC_VALIDATE, SDC_APPLY]);
            assert!(reads.next().is_none());
        }
    }

    #[test]
    fn no_stale_apply_or_replay_on_validation_owner_or_readback_failure() {
        let (before, after) = arrival();
        for failure in [
            "manual", "foreign", "invalid", "owner", "reused", "resized", "apply", "readback",
        ] {
            let mut reads = 0;
            let mut checks = 0;
            let mut calls = Vec::new();
            let result = repair_checked(
                &before,
                &after,
                Some(7),
                || {
                    reads += 1;
                    let mut live = after.clone();
                    match (reads, failure) {
                        (1, "manual") => live[1].position[1] += 1,
                        (2, "reused") => live[2].container = Some("other-instance".into()),
                        (2, "resized") => live[1].size[1] += 1,
                        _ => {}
                    }
                    Ok(desktop(live))
                },
                |_| {
                    checks += 1;
                    match (checks, failure) {
                        (1, "foreign") => Ok(None),
                        (2, "owner") => Ok(Some("other".into())),
                        _ => Ok(Some("owner".into())),
                    }
                },
                |_, _, flag| {
                    calls.push(flag);
                    if (failure == "invalid" && flag == SDC_VALIDATE)
                        || (failure == "apply" && flag == SDC_APPLY)
                    {
                        return Err("Windows rejected request".into());
                    }
                    Ok(())
                },
            );
            assert_eq!(result.is_ok(), failure == "manual", "{failure}");
            match failure {
                "manual" | "foreign" => assert!(calls.is_empty()),
                "apply" | "readback" => assert_eq!(calls, [SDC_VALIDATE, SDC_APPLY]),
                _ => assert_eq!(calls, [SDC_VALIDATE]),
            }
        }
    }
}
