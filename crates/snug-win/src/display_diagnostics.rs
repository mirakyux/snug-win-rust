//! User-initiated collection of Windows display evidence for support reports.

use std::io;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use snug_core::store::JsonFileStore;

use crate::ccd_plan::CcdSnapshot;
use crate::display::WinDisplay;
use crate::driver_events::read_driver_events;

pub const CAPTURE_DURATION: Duration = Duration::from_secs(30);
const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);
const EVENT_LOOKBACK_MS: u64 = 120_000;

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

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// Collect on a background thread. The file is committed only after collection ends.
pub fn capture_display_diagnostics(log_directory: &Path) -> io::Result<SavedReport> {
    let start_unix_ms = unix_ms();
    let start = Instant::now();
    let display = WinDisplay::new();
    let mut topology = Vec::new();
    loop {
        let elapsed = start.elapsed();
        topology.push(TopologySample {
            unix_ms: unix_ms(),
            elapsed_ms: elapsed.as_millis(),
            snapshot: display.query_ccd_snapshot_result(),
        });
        if elapsed >= CAPTURE_DURATION {
            break;
        }
        let remaining = CAPTURE_DURATION.saturating_sub(start.elapsed());
        std::thread::sleep(SAMPLE_INTERVAL.min(remaining));
    }

    let end_unix_ms = unix_ms();
    let event_start_unix_ms = start_unix_ms.saturating_sub(EVENT_LOOKBACK_MS);
    let driver_events = read_driver_events(event_start_unix_ms, end_unix_ms);
    let partial = driver_events
        .as_ref()
        .map_or(true, |events| events.truncated)
        || topology.iter().any(|sample| sample.snapshot.is_err());
    let report = serde_json::json!({
        "schema": "snug-display-diagnostics-v1",
        "snug_version": env!("CARGO_PKG_VERSION"),
        "partial": partial,
        "start_unix_ms": start_unix_ms,
        "end_unix_ms": end_unix_ms,
        "topology": {"query": "QDC_ONLY_ACTIVE_PATHS", "samples": topology},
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
