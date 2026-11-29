use snug_win::{WinDisplay, ccd_plan::CcdModeDescriptor};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args == ["--help"] || args == ["-h"] {
        println!(
            "ccd-snapshot [--json]: read one active CCD snapshot; never writes display configuration"
        );
        return;
    }
    let json_output = args == ["--json"];
    if !args.is_empty() && !json_output {
        eprintln!("usage: ccd-snapshot [--json]");
        std::process::exit(2);
    }
    let start_ms = now_ms();
    let start = Instant::now();
    let result = WinDisplay::new().query_ccd_snapshot_result();
    let end_ms = now_ms();
    if json_output {
        println!(
            "{}",
            serde_json::json!({"schema": "snug-ccd-read-v1", "query": "QDC_ONLY_ACTIVE_PATHS",
            "startTimeMs": start_ms, "endTimeMs": end_ms, "elapsedMicros": start.elapsed().as_micros(),
            "win32Error": result.as_ref().err(), "snapshot": result.as_ref().ok(),
            "fingerprint": result.as_ref().ok().map(|s| hex(&s.fingerprint()))})
        );
        if result.is_err() {
            std::process::exit(1);
        }
        return;
    }
    let snapshot = result.unwrap_or_else(|error| {
        eprintln!(
            "QueryDisplayConfig failed with Win32 error {error}; no CCD snapshot was collected."
        );
        std::process::exit(1);
    });

    println!("active_paths={}", snapshot.paths.len());
    println!("mode_records={}", snapshot.modes.len());
    println!("fingerprint={}", hex(&snapshot.fingerprint()));
    for (path_index, path) in snapshot.paths.iter().enumerate() {
        println!(
            "path[{path_index}] source={:?} target={:?} virtual_id={:?} kind={:?} device_path={:?} source_mode_index={:?} target_mode_index={:?} rotation={} scaling={} raw={}",
            path.source,
            (path.target.adapter, path.target.target_id),
            path.target.virtual_display_id,
            path.target.kind,
            path.target.device_path,
            path.source_mode_index,
            path.target_mode_index,
            path.rotation,
            path.scaling,
            hex(&path.raw),
        );
        println!(
            "  flags={} source_status_flags={} target_status_flags={} target_available={}",
            path.flags, path.source_status_flags, path.target_status_flags, path.target_available
        );
        match path.source_mode_index {
            None => println!("  source_mode=sentinel"),
            Some(source_mode_index) => match snapshot.modes.get(source_mode_index) {
                None => println!("  source_mode=index-out-of-range"),
                Some(source_mode) => match source_mode.descriptor {
                    CcdModeDescriptor::Source {
                        source,
                        width,
                        height,
                    } => println!(
                        "  source_mode_index={source_mode_index} source={source:?} identity_matches={} size={}x{}",
                        source == path.source,
                        width,
                        height,
                    ),
                    CcdModeDescriptor::Target { .. } => {
                        println!(
                            "  source_mode_index={source_mode_index} references-target-record"
                        );
                    }
                    CcdModeDescriptor::Other => {
                        println!("  source_mode_index={source_mode_index} non-source-record");
                    }
                },
            },
        }
        let Some(target_mode_index) = path.target_mode_index else {
            println!("  target_mode=sentinel");
            continue;
        };
        let Some(target_mode) = snapshot.modes.get(target_mode_index) else {
            println!("  target_mode=index-out-of-range");
            continue;
        };
        match target_mode.descriptor {
            CcdModeDescriptor::Target {
                adapter,
                target_id,
                active_width,
                active_height,
                total_width,
                total_height,
                vertical_refresh_numerator,
                vertical_refresh_denominator,
            } => println!(
                "  target_mode_index={target_mode_index} target={adapter:?}:{target_id} identity_matches={} active={}x{} total={}x{} vertical_refresh={}/{}",
                adapter == path.target.adapter && target_id == path.target.target_id,
                active_width,
                active_height,
                total_width,
                total_height,
                vertical_refresh_numerator,
                vertical_refresh_denominator,
            ),
            CcdModeDescriptor::Source { .. } => {
                println!("  target_mode_index={target_mode_index} references-source-record");
            }
            CcdModeDescriptor::Other => {
                println!("  target_mode_index={target_mode_index} non-target-record");
            }
        }
    }
    for (mode_index, mode) in snapshot.modes.iter().enumerate() {
        println!(
            "mode[{mode_index}] descriptor={:?} raw={}",
            mode.descriptor,
            hex(&mode.raw),
        );
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02X}")).collect()
}
