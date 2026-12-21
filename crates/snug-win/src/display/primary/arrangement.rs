//! Restore physical monitor positions after one Snug display arrives or leaves.

use super::Output;
use std::cmp::Reverse;
use std::collections::HashSet;

/// Paths identify the same monitors in both snapshots. Only the new connector
/// may yield space; existing virtual displays keep their current positions.
pub(super) fn plan(
    before: &[Output],
    current: &[Output],
    added: Option<u32>,
) -> Option<Vec<Output>> {
    let new = match added {
        Some(id) => Some(current.iter().position(|out| out.connector == Some(id))?),
        None => None,
    };
    let primary = |out: &Output| out.connector.is_none() && out.position == [0, 0];
    let original_anchor = before.iter().position(primary)?;
    let anchor = current.iter().position(primary)?;
    if before[original_anchor].path != current[anchor].path {
        return None;
    }

    // Use the live modes, even if Windows failed to restore the old resolution.
    let mut desired = current.to_vec();
    let mut moved = Vec::new();
    for (i, out) in desired.iter_mut().enumerate() {
        if out.connector.is_some() {
            continue;
        }
        let old = before.iter().find(|old| old.path == out.path)?;
        if old.position != out.position {
            moved.push(i);
            out.position = old.position;
        }
    }

    // A blocked monitor stays put and may now block another destination.
    while let Some(blocked) = moved.iter().position(|&i| {
        desired
            .iter()
            .enumerate()
            .any(|(j, other)| i != j && Some(j) != new && overlaps(&desired[i], other))
    }) {
        let i = moved.remove(blocked);
        desired[i].position = current[i].position;
    }
    if moved.is_empty() {
        return None;
    }

    // A phone can disappear at any time. Never rely on it as the only way
    // to reach a moved monitor or a monitor that was already connected.
    let live = reachable(current, anchor, true);
    let restored = reachable(&desired, anchor, true);
    if !live.is_subset(&restored)
        || moved
            .iter()
            .any(|&i| !restored.contains(current[i].path.as_str()))
    {
        return None;
    }

    // A user can rearrange monitors while Windows creates the phone. Only
    // repair a physical route lost during this change, never a position alone.
    let original = reachable(before, original_anchor, true);
    if !restored
        .difference(&live)
        .any(|path| original.contains(path))
    {
        return None;
    }

    if let Some(i) = new {
        let phone = &desired[i];
        let others = desired
            .iter()
            .enumerate()
            .filter_map(|(j, out)| (j != i).then_some(out));
        if others.clone().any(|out| overlaps(phone, out))
            || !others.clone().any(|out| touches(phone, out))
        {
            let edge = others.max_by_key(|out| (end(out, 0), Reverse(out.position[1])))?;
            desired[i].position = [i32::try_from(end(edge, 0)).ok()?, edge.position[1]];
        }
    }

    // A fixed phone may itself depend on a monitor we are moving away.
    if current.iter().any(|out| out.connector.is_some()) {
        let mut desktop = reachable(current, anchor, false);
        desktop.extend(new.map(|i| current[i].path.as_str()));
        if !desktop.is_subset(&reachable(&desired, anchor, false)) {
            return None;
        }
    }

    for (from, to) in current.iter().zip(&desired) {
        if (from.position == [0, 0]) != (to.position == [0, 0])
            || (0..2).any(|axis| end(to, axis) > i64::from(i32::MAX))
        {
            return None;
        }
    }
    Some(desired)
}

// An arrival or removal changes indices between snapshots, not monitor paths.
fn reachable(layout: &[Output], anchor: usize, physical_only: bool) -> HashSet<&str> {
    let mut reached = HashSet::from([layout[anchor].path.as_str()]);
    let mut pending = vec![anchor];
    while let Some(i) = pending.pop() {
        for (j, other) in layout.iter().enumerate() {
            if (!physical_only || other.connector.is_none())
                && touches(&layout[i], other)
                && reached.insert(other.path.as_str())
            {
                pending.push(j);
            }
        }
    }
    reached
}

fn end(out: &Output, axis: usize) -> i64 {
    i64::from(out.position[axis]) + i64::from(out.size[axis])
}

// A negative span is a gap, zero is contact along that axis.
fn intersection(a: &Output, b: &Output) -> [i64; 2] {
    [0, 1].map(|axis| {
        end(a, axis).min(end(b, axis)) - i64::from(a.position[axis].max(b.position[axis]))
    })
}

fn overlaps(a: &Output, b: &Output) -> bool {
    let [x, y] = intersection(a, b);
    x > 0 && y > 0
}

fn touches(a: &Output, b: &Output) -> bool {
    let [x, y] = intersection(a, b);
    (x == 0 && y > 0) || (y == 0 && x > 0)
}

#[cfg(test)]
mod tests {
    use super::super::tests::output;
    use super::*;

    fn monitor(id: u32, x: i32, y: i32) -> Output {
        output(id, [x, y], None)
    }

    fn phone(id: u32, x: i32, y: i32) -> Output {
        Output {
            size: [540, 931],
            ..output(id, [x, y], Some(id))
        }
    }

    #[test]
    fn new_phone_yields_the_right_monitor_slot_without_changing_modes_or_order() {
        let before = [
            monitor(1, -1920, 472),
            monitor(2, 1920, 0),
            monitor(3, 0, 0),
        ];
        let mut current = before.to_vec();
        current[1].position = [0, 1552];
        current[1].refresh = [60000, 1001];
        current.push(phone(7, 1920, 0));
        let mut expected = current.clone();
        expected[1].position = [1920, 0];
        expected[3].position = [3840, 0];
        assert_eq!(plan(&before, &current, Some(7)), Some(expected));
    }

    #[test]
    fn retirement_keeps_a_reconnected_monitor_but_allows_one_pixel_indirect_edges() {
        let mut now = [
            monitor(1, -1920, 472),
            monitor(2, 1920, 0),
            monitor(3, 0, 0),
        ];
        let mut before = now.to_vec();
        before[1].position = [0, 1552];
        before.push(phone(7, 1920, 0));
        assert_eq!(plan(&before, &now, None), None);
        now[1].position = [0, 1552];
        before[1].position = [0, 1551];
        assert_eq!(plan(&before, &now, None).unwrap(), before[..3]);
    }

    #[test]
    fn a_rearranged_but_connected_desktop_belongs_to_the_user() {
        let before = [monitor(1, 0, 0), monitor(2, 1920, 0)];
        let now = [monitor(1, 0, 0), monitor(2, 0, 1080), phone(7, 1920, 0)];
        assert_eq!(plan(&before, &now, Some(7)), None);
    }

    #[test]
    fn a_monitor_already_dependent_on_a_phone_is_not_a_new_disconnection() {
        let before = [monitor(1, 0, 0), phone(2, 1920, 0), monitor(3, 2460, 0)];
        // The old position would now fit, but it was never physically reachable.
        let mut now = [monitor(1, 0, 0), monitor(3, 2460, 1080)];
        now[0].size[0] = 2460;
        assert_eq!(plan(&before, &now, None), None);
    }

    #[test]
    fn restoring_a_bridge_can_reconnect_a_stationary_monitor_after_indices_shift() {
        let before = [
            monitor(1, 0, 0),
            phone(2, -540, 0),
            monitor(3, 1920, 0),
            monitor(4, 3840, 0),
        ];
        let now = [monitor(1, 0, 0), monitor(3, 0, -1080), monitor(4, 3840, 0)];
        let mut expected = now.to_vec();
        expected[1].position = [1920, 0];
        assert_eq!(plan(&before, &now, None), Some(expected));
    }

    #[test]
    fn a_gap_after_a_mode_change_cannot_be_bridged_by_a_virtual_screen() {
        let mut before = [monitor(1, 0, 0), monitor(2, 2460, 0)];
        before[0].size[0] = 2460;
        let now = [monitor(1, 0, 0), monitor(2, 2460, 931), phone(7, 1920, 0)];
        assert_eq!(plan(&before, &now, Some(7)), None);
    }

    #[test]
    fn no_partial_restore_if_a_moved_or_stationary_monitor_would_be_stranded() {
        let now = [
            monitor(1, 0, 0),
            monitor(2, 1920, 0),
            monitor(3, 3840, 0),
            monitor(4, -1920, -1080),
        ];
        let mut before = now.clone();
        before[1].position = [-1920, 0];
        before[3].position = [0, 1080];
        assert_eq!(plan(&before, &now, None), None);
        before[2].position = [-3840, 1080];
        assert_eq!(plan(&before, &now, None), None);
    }

    #[test]
    fn a_fixed_phone_blocks_a_move_and_every_move_depending_on_it() {
        let mut before = [
            monitor(1, 0, 0),
            monitor(2, 3840, 0),
            monitor(3, 1920, 0),
            monitor(4, 0, -1080),
            phone(7, 1920, 800),
        ];
        before[2].size[1] = 800;
        let now = [
            monitor(1, 0, 0),
            monitor(2, -1920, 0),
            monitor(3, 3840, 0),
            monitor(4, 1920, -1080),
            phone(7, 1920, 800),
        ];
        let mut expected = now.to_vec();
        expected[3].position = [0, -1080];
        assert_eq!(plan(&before, &now, None), Some(expected));
    }

    #[test]
    fn moving_a_shorter_monitor_cannot_strand_an_existing_phone() {
        let mut before = [
            monitor(1, 0, 0),
            monitor(2, 1920, 0),
            monitor(3, -1920, 0),
            phone(7, 3840, 1400),
        ];
        before[1].size[1] = 1536;
        let now = [
            monitor(1, 0, 0),
            monitor(2, 1920, 600),
            monitor(3, -1920, -1080),
            phone(7, 3840, 1400),
        ];
        assert_eq!(plan(&before, &now, None), None);
    }

    #[test]
    fn only_a_stranded_new_phone_moves_and_it_clears_existing_screens() {
        let before = [monitor(1, 0, 0), monitor(2, 1920, 0), phone(7, 3840, -80)];
        let mut now = before.to_vec();
        now[1].position = [-1920, 1080];
        now.push(phone(8, -2460, 1080));
        let mut expected = before.to_vec();
        expected.push(phone(8, 4380, -80));
        assert_eq!(plan(&before, &now, Some(8)), Some(expected.clone()));
        now[3].position = [-540, 0];
        expected[3].position = [-540, 0];
        assert_eq!(plan(&before, &now, Some(8)), Some(expected));
    }

    #[test]
    fn unchanged_and_translated_layouts_need_no_write() {
        let before = [monitor(1, 0, 0), monitor(2, 1920, 0)];
        assert_eq!(plan(&before, &before, None), None);
        let shifted = [monitor(1, -1920, 0), monitor(2, 0, 0)];
        assert_eq!(plan(&before, &shifted, None), None);
        let alone = [monitor(1, 0, 0), phone(7, 2500, 0)];
        assert_eq!(plan(&before[..1], &alone, Some(7)), None);
    }

    #[test]
    fn never_changes_primary_or_wraps_the_right_edge() {
        let before = [monitor(1, 0, 0), monitor(2, 1920, 0)];
        let now = [monitor(1, 0, 1080), monitor(2, 0, 0)];
        assert_eq!(plan(&before, &now, None), None);
        let mut now = [monitor(1, 0, 0), monitor(2, 1920, 1080), phone(7, 1920, 0)];
        now[1].size[0] = i32::MAX as u32 - 1920;
        assert_eq!(plan(&before, &now, Some(7)), None);
    }
}
