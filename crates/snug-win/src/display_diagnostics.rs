//! Collection of Windows display evidence for support reports.

use std::io;
use std::path::Path;
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use snug_core::store::JsonFileStore;

use crate::ccd_plan::CcdSnapshot;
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
        "snug_version": env!("CARGO_PKG_VERSION"),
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
