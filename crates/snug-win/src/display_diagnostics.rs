//! Collection of Windows display evidence for support reports.

use std::io;
use std::path::Path;
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use snug_core::store::JsonFileStore;
use windows::Win32::Graphics::Gdi::DISPLAYCONFIG_PATH_ACTIVE;

use crate::ccd_plan::{CcdPathRecord, CcdSnapshot, CcdSourceIdentity, CcdTargetKind};
use crate::display::{AdapterLuid, WinDisplay};
use crate::driver_events::read_driver_events;

pub const CAPTURE_DURATION: Duration = Duration::from_secs(120);
const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);
const EVENT_LOOKBACK_MS: u64 = 120_000;
const TIMEOUT_SAMPLE_WAIT: Duration = Duration::from_secs(2);
const MAX_CREATION_STAGES: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureTrigger {
    Manual,
    BuildFailed,
    NeverOnline,
}

#[derive(Debug)]
pub struct SavedReport {
    pub file_name: String,
    pub partial: bool,
}

#[derive(Serialize)]
struct TopologySample {
    unix_ms: u64,
    elapsed_ms: u128,
    snapshot: Result<CcdSnapshot, u32>,
}

type CcdRead = Result<CcdSnapshot, u32>;

#[derive(Serialize)]
struct CreationSample {
    query: &'static str,
    unix_ms: u64,
    candidate_id: u32,
    stage: &'static str,
    failed_after: Option<&'static str>,
    snapshot: Option<CcdRead>,
    candidate_topology: Option<CandidateTopology>,
    target_changes: Option<TargetChanges>,
    possible_residual_targets: Vec<TargetKey>,
}

/// Evidence derived from the same snapshot saved in `CreationSample::snapshot`.
/// Path indices address that snapshot, including inactive QDC_ALL_PATHS alternatives.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct CandidateTopology {
    matching_path_indices: Vec<usize>,
    active_matching_path_indices: Vec<usize>,
    shared_active_sources: Vec<SharedActiveSource>,
    matching_targets: Vec<TargetKey>,
    state: CandidateState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
struct TargetKey {
    adapter: AdapterLuid,
    target_id: u32,
}

fn target_key(path: &CcdPathRecord) -> TargetKey {
    TargetKey {
        adapter: path.target.adapter,
        target_id: path.target.target_id,
    }
}

fn distinct_targets<'a>(paths: impl Iterator<Item = &'a CcdPathRecord>) -> Vec<TargetKey> {
    let mut targets = Vec::new();
    for key in paths.map(target_key) {
        if !targets.contains(&key) {
            targets.push(key);
        }
    }
    targets
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum CandidateState {
    NotObserved,
    Unverified,
    Unavailable,
    Ambiguous,
    Inactive,
    Active,
    SharedSource,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct SharedActiveSource {
    source: CcdSourceIdentity,
    candidate_path_index: usize,
    other_active_path_indices: Vec<usize>,
}

fn shared_active_sources(snapshot: &CcdSnapshot, candidate_id: u32) -> Vec<SharedActiveSource> {
    let mut candidates = snapshot.paths.iter().enumerate().filter(|(_, path)| {
        path.flags & DISPLAYCONFIG_PATH_ACTIVE != 0
            && path.target.virtual_display_id == Some(candidate_id)
    });
    let Some((index, candidate)) = candidates.next() else {
        return vec![];
    };
    if candidates.next().is_some()
        || !candidate.target_available
        || candidate.target.device_info_status != Some(0)
        || candidate.target.kind != CcdTargetKind::Virtual
    {
        return vec![];
    }
    let other_active_path_indices: Vec<usize> = snapshot
        .paths
        .iter()
        .enumerate()
        .filter(|(_, peer)| {
            peer.flags & DISPLAYCONFIG_PATH_ACTIVE != 0
                && peer.source == candidate.source
                && (peer.target.adapter, peer.target.target_id)
                    != (candidate.target.adapter, candidate.target.target_id)
        })
        .map(|(index, _)| index)
        .collect();
    if other_active_path_indices.is_empty() {
        vec![]
    } else {
        vec![SharedActiveSource {
            source: candidate.source,
            candidate_path_index: index,
            other_active_path_indices,
        }]
    }
}

/// Read-only diagnosis for one uniquely verified, active virtual target. Inactive alternatives,
/// recycled source IDs on other adapters and duplicate paths to one target do not
/// establish that another target shares the candidate's active source.
pub(crate) fn candidate_has_shared_active_source(
    snapshot: &CcdSnapshot,
    candidate_id: u32,
) -> bool {
    !shared_active_sources(snapshot, candidate_id).is_empty()
}

pub(crate) fn candidate_is_inactive(snapshot: &CcdSnapshot, candidate_id: u32) -> bool {
    candidate_topology(snapshot, candidate_id).state == CandidateState::Inactive
}

fn candidate_topology(snapshot: &CcdSnapshot, candidate_id: u32) -> CandidateTopology {
    let matching_path_indices: Vec<usize> = snapshot
        .paths
        .iter()
        .enumerate()
        .filter(|(_, path)| path.target.virtual_display_id == Some(candidate_id))
        .map(|(index, _)| index)
        .collect();
    let active_matching_path_indices: Vec<_> = matching_path_indices
        .iter()
        .copied()
        .filter(|&index| snapshot.paths[index].flags & DISPLAYCONFIG_PATH_ACTIVE != 0)
        .collect();
    let matching_targets =
        distinct_targets(matching_path_indices.iter().map(|&i| &snapshot.paths[i]));
    let shared_active_sources = shared_active_sources(snapshot, candidate_id);
    let state = match matching_targets.as_slice() {
        [] => CandidateState::NotObserved,
        [target] => {
            let identity = &snapshot.paths[matching_path_indices[0]].target;
            let mut alternatives = snapshot
                .paths
                .iter()
                .filter(|path| target_key(path) == *target);
            if identity.kind != CcdTargetKind::Virtual
                || identity.device_info_status != Some(0)
                || identity.device_path.is_empty()
                || identity.adapter.is_zero()
                || alternatives.clone().any(|p| p.target != *identity)
            {
                CandidateState::Unverified
            } else if alternatives.any(|path| !path.target_available) {
                CandidateState::Unavailable
            } else if active_matching_path_indices.len() > 1 {
                CandidateState::Ambiguous
            } else if !shared_active_sources.is_empty() {
                CandidateState::SharedSource
            } else if active_matching_path_indices.is_empty() {
                CandidateState::Inactive
            } else {
                CandidateState::Active
            }
        }
        _ => CandidateState::Ambiguous,
    };
    CandidateTopology {
        matching_path_indices,
        active_matching_path_indices,
        shared_active_sources,
        matching_targets,
        state,
    }
}

#[derive(Serialize)]
struct TargetChanges {
    added: Vec<TargetKey>,
    removed: Vec<TargetKey>,
}

impl CreationSample {
    fn topology(&self) -> Option<&CcdSnapshot> {
        self.snapshot.as_ref()?.as_ref().ok()
    }

    fn annotate(&mut self, previous: &[Self]) {
        let Some(snapshot) = self.topology() else {
            return;
        };
        let evidence = candidate_topology(snapshot, self.candidate_id);
        let changes = if self.stage == "before_create" {
            self.possible_residual_targets = previous
                .last()
                .and_then(|last| last.possible_residual(snapshot))
                .into_iter()
                .collect();
            None
        } else {
            previous
                .iter()
                .rev()
                .find(|s| s.stage == "before_create")
                .filter(|s| s.candidate_id == self.candidate_id)
                .and_then(Self::topology)
                .map(|baseline| {
                    let old = distinct_targets(baseline.paths.iter());
                    let new = distinct_targets(snapshot.paths.iter());
                    TargetChanges {
                        added: new
                            .iter()
                            .filter(|key| !old.contains(key))
                            .copied()
                            .collect(),
                        removed: old
                            .iter()
                            .filter(|key| !new.contains(key))
                            .copied()
                            .collect(),
                    }
                })
        };
        self.target_changes = changes;
        self.candidate_topology = Some(evidence);
    }

    // A disabled target alone is normal in QDC_ALL_PATHS. Require a new
    // verified target at failure and the same inactive device at the next
    // attempt. This observation cannot authorize any cleanup.
    fn possible_residual(&self, next: &CcdSnapshot) -> Option<TargetKey> {
        let candidate = self.candidate_topology.as_ref()?;
        if !matches!(self.stage, "failed" | "never_online")
            || candidate.state != CandidateState::Inactive
            || !candidate_is_inactive(next, self.candidate_id)
        {
            return None;
        }
        let path = &self.topology()?.paths[candidate.matching_path_indices[0]];
        let key = target_key(path);
        (self.target_changes.as_ref()?.added.contains(&key)
            && next.paths.iter().any(|p| p.target == path.target))
        .then_some(key)
    }
}

#[derive(Default)]
struct CaptureState {
    pending: Vec<(CreationSample, mpsc::Receiver<CcdRead>)>,
    first_gap: Option<usize>,
}

struct CaptureResult {
    end_unix_ms: u64,
    stages: Vec<CreationSample>,
    truncated: bool,
}

impl CaptureResult {
    fn first_never_online(&self) -> Option<&CreationSample> {
        self.stages
            .iter()
            .find(|sample| sample.stage == "never_online")
    }
}

static TIMEOUT_CAPTURE: Mutex<Option<CaptureState>> = Mutex::new(None);

struct TimeoutCapture {
    armed: bool,
}

impl TimeoutCapture {
    fn arm() -> io::Result<Self> {
        let mut capture = TIMEOUT_CAPTURE
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if capture.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                snug_core::tr!(
                    "显示诊断正在采集中",
                    "Display diagnostics are already running",
                    "ディスプレイの診断はすでに実行中です"
                ),
            ));
        }
        *capture = Some(CaptureState::default());
        Ok(Self { armed: true })
    }

    fn disarm(&mut self) -> Option<CaptureState> {
        if !std::mem::take(&mut self.armed) {
            return None;
        }
        TIMEOUT_CAPTURE
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
    }

    fn finish(mut self) -> CaptureResult {
        let capture = self.disarm().unwrap_or_default();
        let end_unix_ms = unix_ms();
        let deadline = Instant::now() + TIMEOUT_SAMPLE_WAIT;
        let mut stages = Vec::with_capacity(capture.pending.len());
        for (mut sample, response) in capture.pending {
            sample.snapshot = response
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .ok();
            // The reserved timeout slot may follow omitted attempts. In that
            // case the last retained baseline belongs to an unknown attempt.
            if capture.first_gap == Some(stages.len()) {
                sample.annotate(&[]);
                sample.failed_after = None;
            } else {
                sample.annotate(&stages);
            }
            stages.push(sample);
        }
        CaptureResult {
            end_unix_ms,
            stages,
            truncated: capture.first_gap.is_some(),
        }
    }
}

impl Drop for TimeoutCapture {
    fn drop(&mut self) {
        self.disarm();
    }
}

/// Called from the display lane before it returns a failed creation to cleanup.
pub(crate) fn record_never_online(candidate_id: u32, read_snapshot: impl FnOnce() -> CcdRead) {
    record_creation_stage(candidate_id, "never_online", read_snapshot)
}

pub(crate) fn record_creation_stage(
    candidate_id: u32,
    stage: &'static str,
    read_snapshot: impl FnOnce() -> CcdRead,
) {
    let response = {
        let mut capture = TIMEOUT_CAPTURE
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let Some(state) = capture.as_mut() else {
            return;
        };
        let last_timeout = state
            .pending
            .iter()
            .rposition(|(s, _)| s.stage == "never_online");
        if stage == "never_online"
            && let Some(index) = last_timeout
            && !state.pending[index + 1..]
                .iter()
                .any(|(s, _)| s.stage == "before_create")
        {
            return;
        }
        // Keep one slot for the original first_never_online evidence even if
        // many earlier creations succeeded.
        let reserve = usize::from(stage != "never_online" && last_timeout.is_none());
        if state.pending.len() + reserve >= MAX_CREATION_STAGES {
            state.first_gap.get_or_insert(state.pending.len());
            return;
        }
        let failed_after = state
            .pending
            .last()
            .filter(|(last, _)| {
                matches!(stage, "failed" | "never_online") && last.candidate_id == candidate_id
            })
            .map(|(last, _)| last.stage);
        let (response, receiver) = mpsc::channel();
        state.pending.push((
            CreationSample {
                query: "QDC_ALL_PATHS",
                unix_ms: unix_ms(),
                candidate_id,
                stage,
                failed_after,
                snapshot: None,
                candidate_topology: None,
                target_changes: None,
                possible_residual_targets: Vec::new(),
            },
            receiver,
        ));
        response
    };
    // The read must run before retirement. Sending the result does not wait for export.
    let _ = response.send(read_snapshot());
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn sample_topology(
    start: Instant,
    duration: Duration,
    stop: mpsc::Receiver<()>,
    read_snapshot: impl Fn() -> CcdRead,
) -> (Vec<TopologySample>, bool) {
    let mut topology = Vec::new();
    loop {
        topology.push(TopologySample {
            unix_ms: unix_ms(),
            elapsed_ms: start.elapsed().as_millis(),
            snapshot: read_snapshot(),
        });
        let remaining = duration.saturating_sub(start.elapsed());
        if remaining.is_zero() {
            return (topology, false);
        }
        match stop.recv_timeout(SAMPLE_INTERVAL.min(remaining)) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => return (topology, true),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Collect on a background thread. Sending a stop signal saves the evidence collected so far.
pub fn capture_display_diagnostics(
    log_directory: &Path,
    stop: mpsc::Receiver<()>,
    trigger: CaptureTrigger,
) -> io::Result<SavedReport> {
    let start_unix_ms = unix_ms();
    let start = Instant::now();
    let timeout_capture = TimeoutCapture::arm()?;
    let display = WinDisplay::new();
    let (topology, stopped_early) = sample_topology(start, CAPTURE_DURATION, stop, || {
        display.query_ccd_snapshot_result()
    });

    let creation = timeout_capture.finish();
    let end_unix_ms = creation.end_unix_ms;
    let event_start_unix_ms = start_unix_ms.saturating_sub(EVENT_LOOKBACK_MS);
    let driver_events = read_driver_events(event_start_unix_ms, end_unix_ms);
    let partial = driver_events
        .as_ref()
        .map_or(true, |events| events.truncated)
        || topology.iter().any(|sample| sample.snapshot.is_err())
        || creation.truncated
        || creation
            .stages
            .iter()
            .any(|sample| sample.topology().is_none());
    let report = serde_json::json!({
        "schema": "snug-display-diagnostics-v1",
        "snug_version": snug_core::version::APP_VERSION,
        "trigger": trigger,
        "partial": partial,
        "stopped_early": stopped_early,
        "start_unix_ms": start_unix_ms,
        "end_unix_ms": end_unix_ms,
        "topology": {
            "query": "QDC_ONLY_ACTIVE_PATHS",
            "samples": topology,
            "first_never_online": creation.first_never_online(),
            "creation_stages": creation.stages,
            "creation_stages_truncated": creation.truncated,
        },
        "driver_events": {
            "channel": "System",
            "provider": "VirtualDisplayDriver",
            "start_unix_ms": event_start_unix_ms,
            "end_unix_ms": end_unix_ms,
            "result": driver_events,
        },
    });
    let file_name = format!("snug-display-{start_unix_ms}-{}.json", std::process::id());
    JsonFileStore::new(log_directory.join(&file_name)).save(&report)?;
    Ok(SavedReport { file_name, partial })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ccd_plan::{CcdPathRecord, CcdTargetIdentity};
    use crate::display::AdapterLuid;

    fn shared_source_snapshot() -> CcdSnapshot {
        let candidate = CcdPathRecord {
            raw: vec![],
            source: CcdSourceIdentity {
                adapter: AdapterLuid::new(80370, 0),
                source_id: 0,
            },
            target: CcdTargetIdentity {
                adapter: AdapterLuid::new(80370, 0),
                target_id: 872415488,
                device_path: "virtual-15".into(),
                device_info_status: Some(0),
                virtual_display_id: Some(15),
                kind: CcdTargetKind::Virtual,
            },
            source_mode_index: None,
            target_mode_index: None,
            rotation: 1,
            scaling: 1,
            flags: DISPLAYCONFIG_PATH_ACTIVE,
            source_status_flags: 0,
            target_status_flags: 0,
            target_available: true,
        };
        let mut physical = candidate.clone();
        physical.target.target_id = 265988;
        physical.target.device_path = "physical".into();
        physical.target.virtual_display_id = None;
        physical.target.kind = CcdTargetKind::Physical;
        CcdSnapshot {
            paths: vec![candidate, physical],
            modes: vec![],
        }
    }

    #[test]
    fn shared_source_diagnosis_preserves_exact_active_path_evidence() {
        let mut snapshot = shared_source_snapshot();
        let mut inactive_alternative = snapshot.paths[0].clone();
        inactive_alternative.flags = 0;
        inactive_alternative.source.source_id = 1;
        snapshot.paths.push(inactive_alternative);
        let unchanged = snapshot.clone();

        assert!(candidate_has_shared_active_source(&snapshot, 15));
        let evidence = candidate_topology(&snapshot, 15);
        assert_eq!(evidence.matching_path_indices, vec![0, 2]);
        assert_eq!(evidence.active_matching_path_indices, vec![0]);
        assert_eq!(
            evidence.shared_active_sources,
            vec![SharedActiveSource {
                source: snapshot.paths[0].source,
                candidate_path_index: 0,
                other_active_path_indices: vec![1],
            }]
        );
        assert_eq!(snapshot, unchanged, "diagnosis must never alter topology");
        let serialized = serde_json::to_value(evidence).unwrap();
        assert_eq!(
            serialized["shared_active_sources"][0]["source"]["source_id"],
            0
        );
        assert_eq!(
            serialized["shared_active_sources"][0]["other_active_path_indices"],
            serde_json::json!([1])
        );
    }

    #[test]
    fn shared_source_diagnosis_requires_verified_active_candidate_and_distinct_peer() {
        let baseline = shared_source_snapshot();
        let mut cases = Vec::new();
        let mut snapshot = baseline.clone();
        snapshot.paths[0].flags = 0;
        cases.push(("inactive candidate", snapshot));
        let mut snapshot = baseline.clone();
        snapshot.paths[0].target_available = false;
        cases.push(("unavailable candidate", snapshot));
        let mut snapshot = baseline.clone();
        snapshot.paths[0].target.device_info_status = Some(5);
        cases.push(("unverified candidate metadata", snapshot));
        let mut snapshot = baseline.clone();
        snapshot.paths[0].target.kind = CcdTargetKind::Unknown;
        cases.push(("unknown target kind", snapshot));
        let mut snapshot = baseline.clone();
        snapshot.paths[0].target.virtual_display_id = Some(16);
        cases.push(("another virtual display", snapshot));
        let mut snapshot = baseline.clone();
        snapshot.paths[1].flags = 0;
        cases.push(("inactive alternative peer", snapshot));
        let mut snapshot = baseline.clone();
        snapshot.paths[1].source.adapter = AdapterLuid::new(80371, 0);
        cases.push(("same source id on another adapter", snapshot));
        let mut snapshot = baseline.clone();
        snapshot.paths[1].source.source_id = 1;
        cases.push(("independent source", snapshot));
        let mut snapshot = baseline.clone();
        let mut duplicate_id = snapshot.paths[0].clone();
        duplicate_id.target.target_id += 1;
        duplicate_id.source.source_id = 1;
        snapshot.paths.push(duplicate_id);
        cases.push(("ambiguous active virtual display id", snapshot));
        let mut snapshot = baseline;
        snapshot.paths[1].target = snapshot.paths[0].target.clone();
        cases.push(("duplicate path to the same target", snapshot));

        for (name, snapshot) in cases {
            assert!(!candidate_has_shared_active_source(&snapshot, 15), "{name}");
            assert!(
                candidate_topology(&snapshot, 15)
                    .shared_active_sources
                    .is_empty(),
                "{name}"
            );
        }
    }

    #[test]
    fn shared_source_peer_identity_includes_target_adapter() {
        let mut snapshot = shared_source_snapshot();
        snapshot.paths[1].target.target_id = snapshot.paths[0].target.target_id;
        snapshot.paths[1].target.adapter = AdapterLuid::new(80371, 0);
        assert!(candidate_has_shared_active_source(&snapshot, 15));
    }

    #[test]
    fn all_paths_collapses_source_alternatives_but_keeps_targets_and_adapters_distinct() {
        let mut snapshot = shared_source_snapshot();
        let mut candidate = snapshot.paths.remove(0);
        candidate.flags = 0;
        for id in 256..260 {
            candidate.target.target_id = id;
            for source in 0..10 {
                candidate.source.source_id = source;
                snapshot.paths.push(candidate.clone());
            }
        }
        let evidence = candidate_topology(&snapshot, 15);
        assert_eq!(evidence.matching_path_indices.len(), 40);
        assert_eq!(evidence.matching_targets.len(), 4);
        assert_eq!(evidence.state, CandidateState::Ambiguous);
        assert!(!candidate_is_inactive(&snapshot, 15));
        snapshot.paths.truncate(11);
        assert!(candidate_is_inactive(&snapshot, 15));
        let mut other = snapshot.paths[1].clone();
        other.target.adapter = AdapterLuid::new(80371, 0);
        snapshot.paths.push(other);
        assert!(!candidate_is_inactive(&snapshot, 15));
        snapshot.paths.pop();
        snapshot.paths[1].flags = DISPLAYCONFIG_PATH_ACTIVE;
        assert!(!candidate_is_inactive(&snapshot, 15));
        assert_eq!(
            candidate_topology(&snapshot, 15).state,
            CandidateState::SharedSource
        );
        snapshot.paths[1].flags = 0;
        snapshot.paths[2].target_available = false;
        assert!(!candidate_is_inactive(&snapshot, 15));
        snapshot.paths[2].target_available = true;
        snapshot.paths[2].target.device_path.clear();
        assert!(!candidate_is_inactive(&snapshot, 15));
    }

    #[test]
    fn topology_sampling_keeps_one_sample_when_stopped_or_expired_immediately() {
        let (signal, stop) = mpsc::channel();
        signal.send(()).unwrap();
        let (samples, stopped_early) =
            sample_topology(Instant::now(), CAPTURE_DURATION, stop, || Err(5));
        assert!(stopped_early);
        assert_eq!(samples.len(), 1);
        assert_eq!(samples[0].snapshot, Err(5));

        let (_signal, stop) = mpsc::channel();
        let (samples, stopped_early) =
            sample_topology(Instant::now(), Duration::ZERO, stop, || Err(122));
        assert!(!stopped_early);
        assert_eq!(samples.len(), 1);
        assert_eq!(samples[0].snapshot, Err(122));
    }

    #[test]
    fn timeout_samples_first_candidate_only_and_releases_capture_slot() {
        record_never_online(1, || panic!("no capture is armed"));
        record_creation_stage(1, "before_create", || panic!("no capture is armed"));
        let capture = TimeoutCapture::arm().unwrap();
        let mut candidate = shared_source_snapshot();
        candidate.paths[0].flags = 0;
        let mut baseline = candidate.clone();
        baseline.paths.remove(0);
        record_creation_stage(15, "before_create", || Ok(baseline.clone()));
        record_creation_stage(15, "driver_confirmed", || Ok(candidate.clone()));
        record_never_online(15, || Ok(candidate.clone()));
        record_creation_stage(16, "before_create", || Ok(candidate.clone()));
        record_creation_stage(16, "failed", || Ok(baseline.clone()));
        record_never_online(16, || Ok(baseline.clone()));
        let result = capture.finish();
        let stages = &result.stages;
        assert_eq!(result.first_never_online().unwrap().candidate_id, 15);
        assert_eq!(stages[5].candidate_id, 16);
        assert_eq!(stages[1].target_changes.as_ref().unwrap().added.len(), 1);
        assert!(stages[1].possible_residual_targets.is_empty());
        assert_eq!(stages[2].failed_after, Some("driver_confirmed"));
        assert_eq!(
            stages[3].possible_residual_targets,
            [target_key(&candidate.paths[0])]
        );
        assert_eq!(stages[4].target_changes.as_ref().unwrap().removed.len(), 1);
        assert!(!result.truncated);

        let capture = TimeoutCapture::arm().unwrap();
        for _ in 0..MAX_CREATION_STAGES {
            record_creation_stage(15, "before_create", || Ok(baseline.clone()));
        }
        record_creation_stage(15, "failed", || panic!("capture budget exhausted"));
        record_never_online(15, || Ok(candidate.clone()));
        let result = capture.finish();
        assert!(result.truncated);
        assert_eq!(result.stages.len(), MAX_CREATION_STAGES);
        let timeout = result.first_never_online().unwrap();
        assert!(timeout.target_changes.is_none());
        assert!(timeout.failed_after.is_none());

        let capture = TimeoutCapture::arm().unwrap();
        assert!(
            matches!(TimeoutCapture::arm(), Err(error) if error.kind() == io::ErrorKind::AlreadyExists)
        );
        record_never_online(2, || Err(5));
        record_never_online(3, || {
            panic!("the first sample already claimed this capture")
        });
        let result = capture.finish();
        let sample = result.first_never_online().unwrap();
        assert_eq!(sample.query, "QDC_ALL_PATHS");
        assert_eq!(sample.candidate_id, 2);
        assert!(sample.unix_ms > 0);
        assert!(sample.unix_ms <= result.end_unix_ms);
        assert_eq!(sample.snapshot, Some(Err(5)));
        assert!(sample.candidate_topology.is_none());

        let capture = TimeoutCapture::arm().unwrap();
        let snapshot = shared_source_snapshot();
        record_never_online(15, || Ok(snapshot.clone()));
        let result = capture.finish();
        let sample = result.first_never_online().unwrap();
        assert_eq!(sample.snapshot, Some(Ok(snapshot.clone())));
        assert_eq!(
            sample.candidate_topology,
            Some(candidate_topology(&snapshot, 15))
        );

        let capture = TimeoutCapture::arm().unwrap();
        drop(capture);
        record_never_online(4, || panic!("dropping the capture disarmed it"));
        assert!(
            TimeoutCapture::arm()
                .unwrap()
                .finish()
                .first_never_online()
                .is_none()
        );

        let previous = TimeoutCapture::arm().unwrap();
        let (started, started_signal) = mpsc::channel();
        let (complete, complete_signal) = mpsc::channel();
        let late = std::thread::spawn(move || {
            record_never_online(5, || {
                started.send(()).unwrap();
                complete_signal.recv().unwrap();
                Err(5)
            });
        });
        started_signal.recv().unwrap();
        drop(previous);
        let current = TimeoutCapture::arm().unwrap();
        complete.send(()).unwrap();
        late.join().unwrap();
        record_never_online(6, || Err(122));
        let result = current.finish();
        let sample = result.first_never_online().unwrap();
        assert_eq!(sample.candidate_id, 6);
        assert_eq!(sample.snapshot, Some(Err(122)));
    }
}
