//! Collection of Windows display evidence for support reports.

use std::io;
use std::path::Path;
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use snug_core::store::JsonFileStore;
use windows::Win32::Graphics::Gdi::DISPLAYCONFIG_PATH_ACTIVE;

use crate::ccd_plan::{CcdSnapshot, CcdSourceIdentity, CcdTargetKind};
use crate::display::WinDisplay;
use crate::driver_events::read_driver_events;

pub const CAPTURE_DURATION: Duration = Duration::from_secs(120);
const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);
const EVENT_LOOKBACK_MS: u64 = 120_000;
const TIMEOUT_SAMPLE_WAIT: Duration = Duration::from_secs(2);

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
struct TimeoutSample {
    query: &'static str,
    unix_ms: u64,
    candidate_id: u32,
    snapshot: Option<CcdRead>,
    candidate_topology: Option<CandidateTopology>,
}

/// Evidence derived from the same snapshot saved in `TimeoutSample::snapshot`.
/// Path indices address that snapshot, including inactive QDC_ALL_PATHS alternatives.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct CandidateTopology {
    matching_path_indices: Vec<usize>,
    active_matching_path_indices: Vec<usize>,
    shared_active_sources: Vec<SharedActiveSource>,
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

fn candidate_topology(snapshot: &CcdSnapshot, candidate_id: u32) -> CandidateTopology {
    let matching_path_indices: Vec<usize> = snapshot
        .paths
        .iter()
        .enumerate()
        .filter(|(_, path)| path.target.virtual_display_id == Some(candidate_id))
        .map(|(index, _)| index)
        .collect();
    let active_matching_path_indices = matching_path_indices
        .iter()
        .copied()
        .filter(|&index| snapshot.paths[index].flags & DISPLAYCONFIG_PATH_ACTIVE != 0)
        .collect();
    CandidateTopology {
        matching_path_indices,
        active_matching_path_indices,
        shared_active_sources: shared_active_sources(snapshot, candidate_id),
    }
}

enum CaptureState {
    Armed,
    Sampling(TimeoutSample, mpsc::Receiver<CcdRead>),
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
                "display capture is already active",
            ));
        }
        *capture = Some(CaptureState::Armed);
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

    fn finish(mut self) -> (u64, Option<TimeoutSample>) {
        let capture = self.disarm();
        let end_unix_ms = unix_ms();
        let Some(CaptureState::Sampling(mut sample, response)) = capture else {
            return (end_unix_ms, None);
        };
        sample.snapshot = response.recv_timeout(TIMEOUT_SAMPLE_WAIT).ok();
        sample.candidate_topology = sample
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.as_ref().ok())
            .map(|snapshot| candidate_topology(snapshot, sample.candidate_id));
        (end_unix_ms, Some(sample))
    }
}

impl Drop for TimeoutCapture {
    fn drop(&mut self) {
        self.disarm();
    }
}

/// Called from the display lane before it returns a failed creation to cleanup.
pub(crate) fn record_never_online(candidate_id: u32, read_snapshot: impl FnOnce() -> CcdRead) {
    let response = {
        let mut capture = TIMEOUT_CAPTURE
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if !matches!(*capture, Some(CaptureState::Armed)) {
            return;
        }
        let (response, receiver) = mpsc::channel();
        *capture = Some(CaptureState::Sampling(
            TimeoutSample {
                query: "QDC_ALL_PATHS",
                unix_ms: unix_ms(),
                candidate_id,
                snapshot: None,
                candidate_topology: None,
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

    let (end_unix_ms, first_never_online) = timeout_capture.finish();
    let event_start_unix_ms = start_unix_ms.saturating_sub(EVENT_LOOKBACK_MS);
    let driver_events = read_driver_events(event_start_unix_ms, end_unix_ms);
    let partial = driver_events
        .as_ref()
        .map_or(true, |events| events.truncated)
        || topology.iter().any(|sample| sample.snapshot.is_err())
        || first_never_online
            .as_ref()
            .is_some_and(|sample| !matches!(sample.snapshot, Some(Ok(_))));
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
            "first_never_online": first_never_online,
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
        let capture = TimeoutCapture::arm().unwrap();
        assert!(
            matches!(TimeoutCapture::arm(), Err(error) if error.kind() == io::ErrorKind::AlreadyExists)
        );
        record_never_online(2, || Err(5));
        record_never_online(3, || {
            panic!("the first sample already claimed this capture")
        });
        let (end_unix_ms, sample) = capture.finish();
        let sample = sample.unwrap();
        assert_eq!(sample.query, "QDC_ALL_PATHS");
        assert_eq!(sample.candidate_id, 2);
        assert!(sample.unix_ms > 0);
        assert!(sample.unix_ms <= end_unix_ms);
        assert_eq!(sample.snapshot, Some(Err(5)));
        assert!(sample.candidate_topology.is_none());

        let capture = TimeoutCapture::arm().unwrap();
        let snapshot = shared_source_snapshot();
        record_never_online(15, || Ok(snapshot.clone()));
        let sample = capture.finish().1.unwrap();
        assert_eq!(sample.snapshot, Some(Ok(snapshot.clone())));
        assert_eq!(
            sample.candidate_topology,
            Some(candidate_topology(&snapshot, 15))
        );

        let capture = TimeoutCapture::arm().unwrap();
        drop(capture);
        record_never_online(4, || panic!("dropping the capture disarmed it"));
        assert!(TimeoutCapture::arm().unwrap().finish().1.is_none());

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
        let sample = current.finish().1.unwrap();
        assert_eq!(sample.candidate_id, 6);
        assert_eq!(sample.snapshot, Some(Err(122)));
    }
}
