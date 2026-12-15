//! Read-only planning primitives for a future CCD source-mode transaction.
//!
//! This module never calls SetDisplayConfig, GDI, or driver IPC. It verifies a
//! complete caller-supplied snapshot and returns that unchanged snapshot plus
//! one proposed width/height delta. It cannot make a future native write atomic
//! with owner changes or external topology writers.

use crate::display::AdapterLuid;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct CcdSourceIdentity {
    pub adapter: AdapterLuid,
    pub source_id: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CcdTargetIdentity {
    pub adapter: AdapterLuid,
    pub target_id: u32,
    pub device_path: String,
    /// None when target metadata was not queried; otherwise the Win32 status.
    pub device_info_status: Option<u32>,
    pub virtual_display_id: Option<u32>,
    pub kind: CcdTargetKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum CcdTargetKind {
    Virtual,
    Physical,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CcdPathRecord {
    /// Exact bytes of the native DISPLAYCONFIG_PATH_INFO record.
    pub raw: Vec<u8>,
    pub source: CcdSourceIdentity,
    pub target: CcdTargetIdentity,
    pub source_mode_index: Option<usize>,
    pub target_mode_index: Option<usize>,
    /// Raw DISPLAYCONFIG_ROTATION and DISPLAYCONFIG_SCALING discriminants.
    pub rotation: i32,
    pub scaling: i32,
    pub flags: u32,
    pub source_status_flags: u32,
    pub target_status_flags: u32,
    pub target_available: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum CcdModeDescriptor {
    Source {
        source: CcdSourceIdentity,
        width: u32,
        height: u32,
    },
    Target {
        adapter: AdapterLuid,
        target_id: u32,
        active_width: u32,
        active_height: u32,
        total_width: u32,
        total_height: u32,
        vertical_refresh_numerator: u32,
        vertical_refresh_denominator: u32,
    },
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CcdModeRecord {
    /// Exact bytes of the native DISPLAYCONFIG_MODE_INFO record.
    pub raw: Vec<u8>,
    pub descriptor: CcdModeDescriptor,
}

/// Complete active paths and mode records from one CCD query. The caller must
/// preserve the exact native bytes and supply semantic metadata decoded from
/// those same records. fingerprint() hashes every raw record and metadata
/// field deterministically; it is a snapshot identifier, not an OS CAS or proof
/// that the caller's vectors contain a complete/single-query topology.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CcdSnapshot {
    pub paths: Vec<CcdPathRecord>,
    pub modes: Vec<CcdModeRecord>,
}

impl CcdSnapshot {
    pub fn fingerprint(&self) -> [u8; 32] {
        let mut bytes = b"SNUG-CCD-SNAPSHOT-V4".to_vec();
        append_len(&mut bytes, self.paths.len());
        for path in &self.paths {
            append_bytes(&mut bytes, &path.raw);
            append_source(&mut bytes, path.source);
            append_luid(&mut bytes, path.target.adapter);
            bytes.extend_from_slice(&path.target.target_id.to_le_bytes());
            append_string(&mut bytes, &path.target.device_path);
            match path.target.device_info_status {
                Some(status) => {
                    bytes.push(1);
                    bytes.extend_from_slice(&status.to_le_bytes());
                }
                None => bytes.push(0),
            }
            match path.target.virtual_display_id {
                Some(id) => {
                    bytes.push(1);
                    bytes.extend_from_slice(&id.to_le_bytes());
                }
                None => bytes.push(0),
            }
            bytes.push(match path.target.kind {
                CcdTargetKind::Virtual => 1,
                CcdTargetKind::Physical => 2,
                CcdTargetKind::Unknown => 3,
            });
            match path.source_mode_index {
                Some(index) => {
                    bytes.push(1);
                    append_len(&mut bytes, index);
                }
                None => bytes.push(0),
            }
            match path.target_mode_index {
                Some(index) => {
                    bytes.push(1);
                    append_len(&mut bytes, index);
                }
                None => bytes.push(0),
            }
            bytes.extend_from_slice(&path.flags.to_le_bytes());
            bytes.extend_from_slice(&path.source_status_flags.to_le_bytes());
            bytes.extend_from_slice(&path.target_status_flags.to_le_bytes());
            bytes.push(u8::from(path.target_available));
            bytes.extend_from_slice(&path.rotation.to_le_bytes());
            bytes.extend_from_slice(&path.scaling.to_le_bytes());
        }
        append_len(&mut bytes, self.modes.len());
        for mode in &self.modes {
            append_bytes(&mut bytes, &mode.raw);
            match mode.descriptor {
                CcdModeDescriptor::Source {
                    source,
                    width,
                    height,
                } => {
                    bytes.push(1);
                    append_source(&mut bytes, source);
                    bytes.extend_from_slice(&width.to_le_bytes());
                    bytes.extend_from_slice(&height.to_le_bytes());
                }
                CcdModeDescriptor::Target {
                    adapter,
                    target_id,
                    active_width,
                    active_height,
                    total_width,
                    total_height,
                    vertical_refresh_numerator,
                    vertical_refresh_denominator,
                } => {
                    bytes.push(2);
                    append_luid(&mut bytes, adapter);
                    bytes.extend_from_slice(&target_id.to_le_bytes());
                    bytes.extend_from_slice(&active_width.to_le_bytes());
                    bytes.extend_from_slice(&active_height.to_le_bytes());
                    bytes.extend_from_slice(&total_width.to_le_bytes());
                    bytes.extend_from_slice(&total_height.to_le_bytes());
                    bytes.extend_from_slice(&vertical_refresh_numerator.to_le_bytes());
                    bytes.extend_from_slice(&vertical_refresh_denominator.to_le_bytes());
                }
                CcdModeDescriptor::Other => bytes.push(0),
            }
        }
        crate::update::sha256(&bytes)
    }
}

fn append_len(output: &mut Vec<u8>, len: usize) {
    output.extend_from_slice(&(len as u64).to_le_bytes());
}

fn append_bytes(output: &mut Vec<u8>, value: &[u8]) {
    append_len(output, value.len());
    output.extend_from_slice(value);
}

fn append_string(output: &mut Vec<u8>, value: &str) {
    append_bytes(output, value.as_bytes());
}

fn append_luid(output: &mut Vec<u8>, value: AdapterLuid) {
    output.extend_from_slice(&value.low_part.to_le_bytes());
    output.extend_from_slice(&value.high_part.to_le_bytes());
}

fn append_source(output: &mut Vec<u8>, value: CcdSourceIdentity) {
    append_luid(output, value.adapter);
    output.extend_from_slice(&value.source_id.to_le_bytes());
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CcdCandidate {
    pub source: CcdSourceIdentity,
    pub target_adapter: AdapterLuid,
    pub target_id: u32,
    pub target_device_path: String,
    pub virtual_display_id: u32,
}

/// Proposed delta only. No native path or mode record is modified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CcdSourceModeDelta {
    pub path_index: usize,
    pub mode_index: usize,
    pub source: CcdSourceIdentity,
    pub expected_width: u32,
    pub expected_height: u32,
    pub width: u32,
    pub height: u32,
}

#[must_use = "a plan is descriptive only and is not an applied display mode"]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CcdModePlan {
    pub complete_config: CcdSnapshot,
    pub snapshot_fingerprint: [u8; 32],
    pub delta: CcdSourceModeDelta,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CcdPlanError {
    InvalidRequestedSize,
    MissingVirtualTarget,
    AmbiguousVirtualTarget,
    AmbiguousTargetIdentity,
    StaleTargetIdentity,
    PhysicalTarget,
    UnknownTargetKind,
    SharedSource,
    SharedSourceMode,
    InvalidModeIndex,
    SourceModeIdentityMismatch,
    InvalidCurrentModeSize,
    NoChange,
}

impl std::fmt::Display for CcdPlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidRequestedSize => "requested source dimensions must be non-zero",
            Self::MissingVirtualTarget => "virtual target is absent from the CCD snapshot",
            Self::AmbiguousVirtualTarget => "virtual target ID is not unique",
            Self::AmbiguousTargetIdentity => {
                "target device path or adapter/target ID is not unique"
            }
            Self::StaleTargetIdentity => "CCD identity does not match the candidate",
            Self::PhysicalTarget => "candidate path is physical",
            Self::UnknownTargetKind => {
                "target kind is unknown; planning requires verified virtual identity"
            }
            Self::SharedSource => "CCD source is shared by multiple active paths",
            Self::SharedSourceMode => "source-mode record is shared by multiple active paths",
            Self::InvalidModeIndex => "CCD path references a missing source-mode record",
            Self::SourceModeIdentityMismatch => "source-mode record does not match the path source",
            Self::InvalidCurrentModeSize => "current source dimensions are invalid",
            Self::NoChange => "requested dimensions already match the snapshot",
        })
    }
}

impl std::error::Error for CcdPlanError {}

/// Resolve one connector to a dedicated source. A clone shares its DPI with every target.
pub(crate) fn unique_virtual_path(
    snapshot: &CcdSnapshot,
    virtual_display_id: u32,
) -> Result<(usize, &CcdPathRecord), CcdPlanError> {
    let mut matches =
        snapshot.paths.iter().enumerate().filter(|(_, path)| {
            path.target.virtual_display_id == Some(virtual_display_id)
        });
    let (path_index, path) = matches.next().ok_or(CcdPlanError::MissingVirtualTarget)?;
    if matches.next().is_some() {
        return Err(CcdPlanError::AmbiguousVirtualTarget);
    }
    match path.target.kind {
        CcdTargetKind::Physical => return Err(CcdPlanError::PhysicalTarget),
        CcdTargetKind::Unknown => return Err(CcdPlanError::UnknownTargetKind),
        CcdTargetKind::Virtual => {}
    }
    if snapshot
        .paths
        .iter()
        .enumerate()
        .any(|(other_index, other)| {
            other_index != path_index
                && (other
                    .target
                    .device_path
                    .eq_ignore_ascii_case(&path.target.device_path)
                    || (other.target.adapter == path.target.adapter
                        && other.target.target_id == path.target.target_id))
        })
    {
        return Err(CcdPlanError::AmbiguousTargetIdentity);
    }
    if snapshot
        .paths
        .iter()
        .filter(|other| other.source == path.source)
        .count()
        != 1
    {
        return Err(CcdPlanError::SharedSource);
    }

    Ok((path_index, path))
}

/// Plan one source-mode delta without mutating or applying CCD data.
///
/// The virtual ID, target device path, and adapter/target pair must each be
/// unique among active paths. Physical, unknown, and shared sources fail closed.
/// The complete input configuration is cloned without modification, and its
/// deterministic fingerprint is computed over every retained record and field.
pub fn plan_source_mode(
    snapshot: &CcdSnapshot,
    candidate: &CcdCandidate,
    width: u32,
    height: u32,
) -> Result<CcdModePlan, CcdPlanError> {
    if width == 0 || height == 0 {
        return Err(CcdPlanError::InvalidRequestedSize);
    }
    if candidate.target_device_path.is_empty() {
        return Err(CcdPlanError::StaleTargetIdentity);
    }

    let (path_index, path) = unique_virtual_path(snapshot, candidate.virtual_display_id)?;
    if path.source != candidate.source
        || path.target.adapter != candidate.target_adapter
        || path.target.target_id != candidate.target_id
        || !path
            .target
            .device_path
            .eq_ignore_ascii_case(&candidate.target_device_path)
    {
        return Err(CcdPlanError::StaleTargetIdentity);
    }
    let mode_index = path
        .source_mode_index
        .ok_or(CcdPlanError::InvalidModeIndex)?;
    let mode = snapshot
        .modes
        .get(mode_index)
        .ok_or(CcdPlanError::InvalidModeIndex)?;
    if snapshot
        .paths
        .iter()
        .enumerate()
        .any(|(other_index, other)| {
            other_index != path_index && other.source_mode_index == Some(mode_index)
        })
    {
        return Err(CcdPlanError::SharedSourceMode);
    }

    let (mode_source, current_width, current_height) = match mode.descriptor {
        CcdModeDescriptor::Source {
            source,
            width,
            height,
        } => (source, width, height),
        CcdModeDescriptor::Target { .. } | CcdModeDescriptor::Other => {
            return Err(CcdPlanError::SourceModeIdentityMismatch);
        }
    };
    if mode_source != path.source {
        return Err(CcdPlanError::SourceModeIdentityMismatch);
    }
    if current_width == 0 || current_height == 0 {
        return Err(CcdPlanError::InvalidCurrentModeSize);
    }
    if current_width == width && current_height == height {
        return Err(CcdPlanError::NoChange);
    }

    Ok(CcdModePlan {
        complete_config: snapshot.clone(),
        snapshot_fingerprint: snapshot.fingerprint(),
        delta: CcdSourceModeDelta {
            path_index,
            mode_index,
            source: path.source,
            expected_width: current_width,
            expected_height: current_height,
            width,
            height,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_and_availability_are_serialized_and_bound_to_fingerprint() {
        let baseline = snapshot();
        let value = serde_json::to_value(&baseline).unwrap();
        assert_eq!(value["paths"][0]["flags"], 1);
        assert_eq!(value["paths"][0]["target_available"], true);
        assert_eq!(value["paths"][0]["target"]["device_info_status"], 0);
        assert!(value["paths"][0]["raw"].is_array());
        for case in 0..5 {
            let mut changed = baseline.clone();
            match case {
                0 => changed.paths[0].flags ^= 1,
                1 => changed.paths[0].source_status_flags ^= 2,
                2 => changed.paths[0].target_status_flags ^= 4,
                3 => changed.paths[0].target_available = false,
                _ => changed.paths[0].target.device_info_status = Some(31),
            }
            assert_ne!(changed.fingerprint(), baseline.fingerprint(), "case {case}");
        }
    }

    fn source() -> CcdSourceIdentity {
        CcdSourceIdentity {
            adapter: AdapterLuid::new(10, 1),
            source_id: 3,
        }
    }

    fn candidate() -> CcdCandidate {
        CcdCandidate {
            source: source(),
            target_adapter: AdapterLuid::new(20, 2),
            target_id: 7,
            target_device_path: r"\\?\DISPLAY#VIRTUAL-15".into(),
            virtual_display_id: 15,
        }
    }

    fn snapshot() -> CcdSnapshot {
        CcdSnapshot {
            paths: vec![
                CcdPathRecord {
                    raw: vec![1, 2, 3, 4],
                    flags: 1,
                    source_status_flags: 0,
                    target_status_flags: 0,
                    target_available: true,
                    source: source(),
                    target: CcdTargetIdentity {
                        adapter: AdapterLuid::new(20, 2),
                        target_id: 7,
                        device_path: r"\\?\DISPLAY#VIRTUAL-15".into(),
                        device_info_status: Some(0),
                        virtual_display_id: Some(15),
                        kind: CcdTargetKind::Virtual,
                    },
                    source_mode_index: Some(0),
                    target_mode_index: Some(3),
                    rotation: 1,
                    scaling: 1,
                },
                CcdPathRecord {
                    raw: vec![9, 8, 7, 6],
                    flags: 1,
                    source_status_flags: 0,
                    target_status_flags: 0,
                    target_available: true,
                    source: CcdSourceIdentity {
                        adapter: AdapterLuid::new(50, 5),
                        source_id: 11,
                    },
                    target: CcdTargetIdentity {
                        adapter: AdapterLuid::new(60, 6),
                        target_id: 12,
                        device_path: r"\\?\DISPLAY#PHYSICAL-1".into(),
                        device_info_status: Some(0),
                        virtual_display_id: None,
                        kind: CcdTargetKind::Physical,
                    },
                    source_mode_index: Some(1),
                    target_mode_index: None,
                    rotation: 1,
                    scaling: 1,
                },
            ],
            modes: vec![
                CcdModeRecord {
                    raw: vec![5, 6, 7, 8],
                    descriptor: CcdModeDescriptor::Source {
                        source: source(),
                        width: 1080,
                        height: 1920,
                    },
                },
                CcdModeRecord {
                    raw: vec![4, 3, 2, 1],
                    descriptor: CcdModeDescriptor::Source {
                        source: CcdSourceIdentity {
                            adapter: AdapterLuid::new(50, 5),
                            source_id: 11,
                        },
                        width: 2560,
                        height: 1440,
                    },
                },
                CcdModeRecord {
                    raw: vec![7, 7, 7, 7],
                    descriptor: CcdModeDescriptor::Other,
                },
                CcdModeRecord {
                    raw: vec![8, 8, 8, 8],
                    descriptor: CcdModeDescriptor::Target {
                        adapter: AdapterLuid::new(20, 2),
                        target_id: 7,
                        active_width: 1920,
                        active_height: 1080,
                        total_width: 2200,
                        total_height: 1125,
                        vertical_refresh_numerator: 60,
                        vertical_refresh_denominator: 1,
                    },
                },
            ],
        }
    }

    #[test]
    fn plan_preserves_complete_snapshot_and_proposes_one_delta() {
        let snapshot = snapshot();
        let original = snapshot.clone();
        let plan = plan_source_mode(&snapshot, &candidate(), 1920, 1080).unwrap();
        assert_eq!(plan.complete_config, original);
        assert_eq!(plan.snapshot_fingerprint, original.fingerprint());
        assert_eq!(
            plan.delta,
            CcdSourceModeDelta {
                path_index: 0,
                mode_index: 0,
                source: source(),
                expected_width: 1080,
                expected_height: 1920,
                width: 1920,
                height: 1080,
            }
        );
    }

    #[test]
    fn fingerprint_covers_raw_bytes_and_decoded_metadata() {
        let initial = snapshot();
        let digest = initial.fingerprint();
        assert_eq!(digest, initial.fingerprint());

        let mut changed_raw = initial.clone();
        changed_raw.paths[0].raw[0] ^= 0xff;
        assert_ne!(digest, changed_raw.fingerprint());

        let mut changed_identity = initial.clone();
        changed_identity.paths[0].target.target_id += 1;
        assert_ne!(digest, changed_identity.fingerprint());

        let mut changed_index = initial.clone();
        changed_index.paths[0].target_mode_index = Some(2);
        assert_ne!(digest, changed_index.fingerprint());

        let mut changed_rotation = initial.clone();
        changed_rotation.paths[0].rotation += 1;
        assert_ne!(digest, changed_rotation.fingerprint());

        let mut changed_scaling = initial.clone();
        changed_scaling.paths[0].scaling += 1;
        assert_ne!(digest, changed_scaling.fingerprint());

        let mut changed_source_mode = initial.clone();
        if let CcdModeDescriptor::Source { width, .. } =
            &mut changed_source_mode.modes[0].descriptor
        {
            *width += 1;
        }
        assert_ne!(digest, changed_source_mode.fingerprint());

        let mut changed_target_mode = initial;
        if let CcdModeDescriptor::Target { active_width, .. } =
            &mut changed_target_mode.modes[3].descriptor
        {
            *active_width += 1;
        }
        assert_ne!(digest, changed_target_mode.fingerprint());
    }

    #[test]
    fn planner_rejects_physical_target() {
        let mut snapshot = snapshot();
        snapshot.paths[0].target.kind = CcdTargetKind::Physical;
        assert_eq!(
            plan_source_mode(&snapshot, &candidate(), 1920, 1080),
            Err(CcdPlanError::PhysicalTarget)
        );
    }

    #[test]
    fn planner_rejects_unknown_target_kind() {
        let mut snapshot = snapshot();
        snapshot.paths[0].target.kind = CcdTargetKind::Unknown;
        assert_eq!(
            plan_source_mode(&snapshot, &candidate(), 1920, 1080),
            Err(CcdPlanError::UnknownTargetKind)
        );
    }

    #[test]
    fn planner_rejects_duplicate_adapter_target_pair_with_different_virtual_id() {
        let mut snapshot = snapshot();
        let mut duplicate = snapshot.paths[0].clone();
        duplicate.raw = vec![9, 9, 9, 9];
        duplicate.source = CcdSourceIdentity {
            adapter: AdapterLuid::new(30, 3),
            source_id: 4,
        };
        duplicate.target.virtual_display_id = Some(16);
        duplicate.target.device_path = r"\\?\DISPLAY#VIRTUAL-16".into();
        duplicate.source_mode_index = None;
        snapshot.paths.push(duplicate);
        assert_eq!(
            plan_source_mode(&snapshot, &candidate(), 1920, 1080),
            Err(CcdPlanError::AmbiguousTargetIdentity)
        );
    }

    #[test]
    fn planner_rejects_duplicate_device_path_even_with_other_target_id() {
        let mut snapshot = snapshot();
        let mut duplicate = snapshot.paths[0].clone();
        duplicate.raw = vec![9, 9, 9, 9];
        duplicate.source = CcdSourceIdentity {
            adapter: AdapterLuid::new(30, 3),
            source_id: 4,
        };
        duplicate.target.adapter = AdapterLuid::new(40, 4);
        duplicate.target.target_id = 8;
        duplicate.target.virtual_display_id = Some(16);
        duplicate.source_mode_index = None;
        snapshot.paths.push(duplicate);
        assert_eq!(
            plan_source_mode(&snapshot, &candidate(), 1920, 1080),
            Err(CcdPlanError::AmbiguousTargetIdentity)
        );
    }

    #[test]
    fn planner_rejects_shared_source() {
        let mut snapshot = snapshot();
        let mut second = snapshot.paths[0].clone();
        second.raw = vec![9, 9, 9, 9];
        second.target.target_id = 8;
        second.target.device_path = r"\\?\DISPLAY#OTHER".into();
        second.target.virtual_display_id = Some(16);
        snapshot.paths.push(second);
        assert_eq!(
            plan_source_mode(&snapshot, &candidate(), 1920, 1080),
            Err(CcdPlanError::SharedSource)
        );
    }

    #[test]
    fn planner_rejects_duplicate_virtual_identity() {
        let mut snapshot = snapshot();
        let mut duplicate = snapshot.paths[0].clone();
        duplicate.raw = vec![9, 9, 9, 9];
        duplicate.target.target_id = 8;
        duplicate.target.device_path = r"\\?\DISPLAY#OTHER".into();
        snapshot.paths.push(duplicate);
        assert_eq!(
            plan_source_mode(&snapshot, &candidate(), 1920, 1080),
            Err(CcdPlanError::AmbiguousVirtualTarget)
        );
    }

    #[test]
    fn planner_rejects_stale_or_rebound_identity() {
        let mut snapshot = snapshot();
        snapshot.paths[0].target.device_path = r"\\?\DISPLAY#REBOUND".into();
        assert_eq!(
            plan_source_mode(&snapshot, &candidate(), 1920, 1080),
            Err(CcdPlanError::StaleTargetIdentity)
        );
    }

    #[test]
    fn planner_rejects_invalid_or_mismatched_mode_records() {
        let mut invalid = snapshot();
        invalid.paths[0].source_mode_index = Some(4);
        assert_eq!(
            plan_source_mode(&invalid, &candidate(), 1920, 1080),
            Err(CcdPlanError::InvalidModeIndex)
        );

        let mut mismatched = snapshot();
        mismatched.modes[0].descriptor = CcdModeDescriptor::Source {
            source: CcdSourceIdentity {
                adapter: AdapterLuid::new(99, 9),
                source_id: 2,
            },
            width: 1080,
            height: 1920,
        };
        assert_eq!(
            plan_source_mode(&mismatched, &candidate(), 1920, 1080),
            Err(CcdPlanError::SourceModeIdentityMismatch)
        );
    }

    #[test]
    fn planner_rejects_noop_and_zero_dimensions() {
        let snapshot = snapshot();
        assert_eq!(
            plan_source_mode(&snapshot, &candidate(), 1080, 1920),
            Err(CcdPlanError::NoChange)
        );
        assert_eq!(
            plan_source_mode(&snapshot, &candidate(), 0, 1080),
            Err(CcdPlanError::InvalidRequestedSize)
        );
    }
}
