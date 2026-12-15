//! Run only while the driver pins the requested connector to its IddCx target.
//! The desktop process has access to CCD. The UMDF host normally runs in session 0.

use super::{
    AdapterLuid, CcdSnapshot, CcdSourceIdentity, DPI_SCALE_TABLE, DpiScaleGet, WinDisplay,
    read_dpi_scale, write_dpi_scale,
};
use crate::ccd_plan::unique_virtual_path;
use std::io::{self, Error, ErrorKind};

#[derive(Debug, Clone, Copy, serde::Deserialize)]
pub(crate) struct PinnedTarget {
    adapter_low: u32,
    adapter_high: i32,
    target_id: u32,
}

fn resolve(snapshot: &CcdSnapshot, id: u32, target: PinnedTarget) -> io::Result<CcdSourceIdentity> {
    let (_, path) = unique_virtual_path(snapshot, id).map_err(Error::other)?;
    if path.flags & 1 == 0
        || !path.target_available
        || path.target.device_info_status != Some(0)
        || path.target.device_path.is_empty()
        || path.source.adapter.is_zero()
        || path.target.adapter.is_zero()
        || path.target.adapter != AdapterLuid::new(target.adapter_low, target.adapter_high)
        || path.target.target_id != target.target_id
    {
        return Err(Error::other("活动路径与驱动锁定的虚拟屏不符"));
    }
    Ok(path.source)
}

pub(crate) fn apply(
    id: u32,
    target: PinnedTarget,
    percent: i32,
    connected: impl FnOnce() -> bool,
) -> io::Result<()> {
    apply_to_source(
        percent,
        || {
            let snapshot = WinDisplay::new()
                .query_ccd_snapshot_result()
                .map_err(|code| Error::from_raw_os_error(code as i32))?;
            resolve(&snapshot, id, target)
        },
        read_dpi_scale,
        |source, relative| {
            // Never reconnect mid-operation. A new pipe cannot inherit this pin.
            if !connected() {
                return Err(Error::new(
                    ErrorKind::BrokenPipe,
                    "缩放操作的驱动连接已失效",
                ));
            }
            write_dpi_scale(source, relative)
        },
    )
}

fn apply_to_source(
    percent: i32,
    mut resolve: impl FnMut() -> io::Result<CcdSourceIdentity>,
    mut read: impl FnMut(CcdSourceIdentity) -> io::Result<DpiScaleGet>,
    write: impl FnOnce(CcdSourceIdentity, i32) -> io::Result<()>,
) -> io::Result<()> {
    let source = resolve()?;
    let current = read(source)?;
    let actual = current
        .percent()
        .ok_or_else(|| Error::other("无法确认当前缩放档位"))?;
    if actual == percent {
        return Ok(());
    }
    // min_scale_rel is the offset from the recommended preset down to 100%.
    // Reject an unavailable preset instead of clamping it to a different percentage.
    let relative = DPI_SCALE_TABLE
        .iter()
        .position(|&entry| entry == percent)
        .map(|index| index as i32 + current.min_scale_rel)
        .filter(|&value| value <= current.max_scale_rel)
        .ok_or_else(|| Error::new(ErrorKind::Unsupported, "当前显示模式不支持目标缩放档位"))?;

    // The driver serializes ownership changes, but Windows can reconfigure CCD independently.
    if resolve()? != source {
        return Err(Error::other("缩放前显示路径已变化"));
    }
    write(source, relative)?;
    if resolve()? != source || read(source)?.percent() != Some(percent) {
        return Err(Error::other("缩放后的显示路径或比例未获确认"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ccd_plan::{CcdPathRecord, CcdTargetIdentity, CcdTargetKind};

    const TARGET: PinnedTarget = PinnedTarget {
        adapter_low: 20,
        adapter_high: 2,
        target_id: 7,
    };
    const SOURCE: CcdSourceIdentity = CcdSourceIdentity {
        adapter: AdapterLuid::new(10, 1),
        source_id: 2,
    };

    fn path(id: Option<u32>, adapter: u32) -> CcdPathRecord {
        CcdPathRecord {
            raw: vec![],
            source: CcdSourceIdentity {
                adapter: AdapterLuid::new(adapter, 1),
                ..SOURCE
            },
            target: CcdTargetIdentity {
                adapter: AdapterLuid::new(adapter + 10, 2),
                target_id: 7,
                device_path: format!("monitor-{adapter}"),
                device_info_status: Some(0),
                virtual_display_id: id,
                kind: if id.is_some() {
                    CcdTargetKind::Virtual
                } else {
                    CcdTargetKind::Physical
                },
            },
            source_mode_index: None,
            target_mode_index: None,
            flags: 1,
            target_available: true,
            rotation: 1,
            scaling: 1,
            source_status_flags: 1,
            target_status_flags: 1,
        }
    }

    fn scale(min: i32, cur: i32, max: i32) -> DpiScaleGet {
        DpiScaleGet {
            header: Default::default(),
            min_scale_rel: min,
            cur_scale_rel: cur,
            max_scale_rel: max,
        }
    }

    #[test]
    fn physical_and_other_virtual_sources_with_the_same_local_number_are_untouched() {
        let snapshot = CcdSnapshot {
            paths: vec![path(None, 11), path(Some(1), 12), path(Some(0), 10)],
            modes: vec![],
        };
        let mut calls = vec![];
        let mut readings = [scale(-3, -3, 3), scale(-3, 1, 3)].into_iter();
        apply_to_source(
            200,
            || resolve(&snapshot, 0, TARGET),
            |source| {
                assert_eq!(source, SOURCE);
                Ok(readings.next().unwrap())
            },
            |source, rel| {
                calls.push((source, rel));
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(calls, [(SOURCE, 1)]);
        assert!(resolve(&snapshot, 1, TARGET).is_err());
        assert!(
            resolve(
                &snapshot,
                0,
                PinnedTarget {
                    adapter_high: 0,
                    ..TARGET
                }
            )
            .is_err()
        );
        assert!(
            resolve(
                &snapshot,
                0,
                PinnedTarget {
                    target_id: 8,
                    ..TARGET
                }
            )
            .is_err()
        );
    }

    #[test]
    fn shared_ambiguous_unavailable_and_stale_targets_are_rejected() {
        let mut snapshot = CcdSnapshot {
            paths: vec![path(Some(0), 10), path(None, 11)],
            modes: vec![],
        };
        snapshot.paths[1].source = SOURCE;
        assert!(resolve(&snapshot, 0, TARGET).is_err());
        snapshot.paths[1] = path(Some(0), 12);
        assert!(resolve(&snapshot, 0, TARGET).is_err());
        snapshot.paths.pop();
        snapshot.paths[0].target_available = false;
        assert!(resolve(&snapshot, 0, TARGET).is_err());
        snapshot.paths[0].target_available = true;
        snapshot.paths[0].flags = 0;
        assert!(resolve(&snapshot, 0, TARGET).is_err());
        snapshot.paths[0] = path(None, 10);
        assert!(resolve(&snapshot, 0, TARGET).is_err());
    }

    #[test]
    fn no_write_on_rebind_bad_range_unsupported_preset_or_no_change() {
        let mut sources = [
            SOURCE,
            CcdSourceIdentity {
                source_id: 3,
                ..SOURCE
            },
        ]
        .into_iter();
        assert!(
            apply_to_source(
                200,
                || Ok(sources.next().unwrap()),
                |_| Ok(scale(-3, 0, 2)),
                |_, _| panic!("stale source")
            )
            .is_err()
        );
        for (min, cur, max, ok) in [
            (-4, 0, 1, true),
            (-2, 0, 1, false),
            (i32::MIN, 0, 2, false),
            (-2, 5, 2, false),
            (1, 1, 2, false),
        ] {
            assert_eq!(
                apply_to_source(
                    200,
                    || Ok(SOURCE),
                    |_| Ok(scale(min, cur, max)),
                    |_, _| panic!("unexpected write")
                )
                .is_ok(),
                ok
            );
        }
    }

    #[test]
    fn readback_checks_absolute_percentage_and_never_retries_the_write() {
        let mut readings = [scale(-3, 0, 3), scale(-2, 1, 3)].into_iter();
        assert!(
            apply_to_source(
                200,
                || Ok(SOURCE),
                |_| Ok(readings.next().unwrap()),
                |_, rel| {
                    assert_eq!(rel, 1);
                    Ok(())
                }
            )
            .is_err()
        );
    }
}
