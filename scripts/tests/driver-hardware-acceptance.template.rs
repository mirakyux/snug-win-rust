//! Explicit, owner-scoped real-driver smoke test. Never starts the application.
use serde_json::{Value, json};
use snug_win::ccd_plan::{CcdModeDescriptor, CcdSnapshot, CcdTargetKind};
use snug_win::display::{DisplayApi, MonitorSnapshot, WinDisplay};
use snug_win::vdd::{DEFAULT_PIPE_NAME, RemoveDisposition};
use snug_win::{VddClient, VddError, VddMode, VddMonitor, VddProtocol};
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

type TestResult<T> = Result<T, String>;
const SCHEMA: &str = "snug-owner-hardware-smoke-v1";
const SETTLE: Duration = Duration::from_secs(15);
const MODE_HOLD: Duration = Duration::from_secs(5);
static EVENT_SEQUENCE: AtomicU64 = AtomicU64::new(1);

#[link(name = "user32")]
unsafe extern "system" {
    fn SetThreadDpiAwarenessContext(value: isize) -> isize;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetNamedPipeHandleState(
        pipe: *mut std::ffi::c_void,
        mode: *const u32,
        collection: *const u32,
        timeout: *const u32,
    ) -> i32;
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

fn write_new(path: &Path, value: &Value) -> TestResult<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| format!("create {}: {error}", path.display()))?;
    file.write_all(
        serde_json::to_string_pretty(value)
            .map_err(|e| e.to_string())?
            .as_bytes(),
    )
    .and_then(|()| file.sync_all())
    .map_err(|e| e.to_string())
}

fn ccd_evidence(
    result: &Result<CcdSnapshot, u32>,
    start_ms: u128,
    end_ms: u128,
    elapsed_us: u128,
) -> Value {
    json!({"schema": "snug-ccd-read-v1", "query": "QDC_ONLY_ACTIVE_PATHS",
        "startTimeMs": start_ms, "endTimeMs": end_ms, "elapsedMicros": elapsed_us,
        "win32Error": result.as_ref().err(), "snapshot": result.as_ref().ok(),
        "fingerprint": result.as_ref().ok().map(|s| s.fingerprint().iter().map(|b| format!("{b:02x}")).collect::<String>())})
}

fn capture_ccd() -> (Result<CcdSnapshot, u32>, Value) {
    let start_ms = now_ms();
    let start = Instant::now();
    let result = WinDisplay::new().query_ccd_snapshot_result();
    let evidence = ccd_evidence(&result, start_ms, now_ms(), start.elapsed().as_micros());
    (result, evidence)
}

fn record_event(
    dir: &Path,
    phase: &str,
    detail: Value,
    ccd: &Value,
    observation: Value,
) -> TestResult<()> {
    let value = json!({"timeMs": now_ms(), "processId": std::process::id(),
        "eventSequence": EVENT_SEQUENCE.fetch_add(1, Ordering::Relaxed),
        "phase": phase, "detail": detail, "ccd": ccd, "observation": observation});
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("events.jsonl"))
        .map_err(|e| e.to_string())?;
    writeln!(file, "{value}")
        .and_then(|()| file.sync_all())
        .map_err(|e| e.to_string())?;
    println!("{value}");
    Ok(())
}

fn event(dir: &Path, phase: &str, detail: Value) -> TestResult<()> {
    let (_, evidence) = capture_ccd();
    record_event(dir, phase, detail, &evidence, Value::Null)
}

struct Observation {
    topology: Value,
    ccd: Result<CcdSnapshot, u32>,
    ccd_evidence: Value,
    driver_state_read_at_ms: u128,
    desktop_captured_at_ms: u128,
}

fn observation_event(dir: &Path, phase: &str, current: &Observation) -> TestResult<()> {
    // Log and decide from the SAME CCD capture. Times and raw records are evidence,
    // never fields in the normalized topology persisted in the recovery journal.
    record_event(
        dir,
        phase,
        current.topology.clone(),
        &current.ccd_evidence,
        json!({"driverStateReadAtMs": current.driver_state_read_at_ms,
            "desktopCapturedAtMs": current.desktop_captured_at_ms}),
    )
}

fn observed_event(client: &mut VddClient, dir: &Path, phase: &str) -> TestResult<Observation> {
    let current = snapshot(client)?;
    observation_event(dir, phase, &current)?;
    Ok(current)
}

fn monitor_value(m: &MonitorSnapshot) -> Value {
    // A failed CCD read must never count as evidence for the UI's 100% fallback.
    let dpi = WinDisplay::new().try_dpi_scale_percent(m.adapter_id, m.source_id);
    json!({
        "stableId": m.stable_id, "deviceName": m.device_name,
        "friendlyName": m.friendly_name, "deviceString": m.device_string,
        "virtualId": m.virtual_display_id,
        "adapterLow": m.adapter_id.low_part, "adapterHigh": m.adapter_id.high_part,
        "sourceId": m.source_id, "bounds": format!("{:?}", m.bounds),
        "workArea": format!("{:?}", m.work_area), "primary": m.is_primary,
        "width": m.mode.width, "height": m.mode.height,
        "refreshHz": m.mode.refresh_rate, "dpiPercent": dpi,
    })
}

fn normalized(mut items: Vec<Value>) -> Vec<Value> {
    // Include all fields in the sort key; enumeration order is not identity.
    items.sort_by_key(Value::to_string);
    items
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn mode_reference_value(snapshot: &CcdSnapshot, index: Option<usize>) -> Value {
    let Some(index) = index else {
        return json!({"status": "sentinel"});
    };
    let Some(record) = snapshot.modes.get(index) else {
        return json!({"status": "out-of-range", "index": index});
    };
    // Bind every mode byte, including fields outside the decoded descriptor, but
    // keep raw bytes and enumeration-dependent valid indices out of the baseline.
    let fingerprint = CcdSnapshot {
        paths: vec![],
        modes: vec![record.clone()],
    }
    .fingerprint();
    json!({"status": "record", "descriptor": record.descriptor,
        "recordFingerprint": hex(&fingerprint)})
}

fn normalized_ccd(result: &Result<CcdSnapshot, u32>) -> Value {
    let Ok(snapshot) = result else {
        return json!({"available": false});
    };
    let paths = normalized(snapshot.paths.iter().map(|path| {
        json!({"source": path.source,
            "target": {"adapter": path.target.adapter, "targetId": path.target.target_id,
                "devicePath": path.target.device_path, "deviceInfoStatus": path.target.device_info_status,
                "virtualId": path.target.virtual_display_id,
                "kind": match path.target.kind { CcdTargetKind::Virtual => "virtual",
                    CcdTargetKind::Physical => "physical", CcdTargetKind::Unknown => "unknown" }},
            "sourceMode": mode_reference_value(snapshot, path.source_mode_index),
            "targetMode": mode_reference_value(snapshot, path.target_mode_index),
            "rotation": path.rotation, "scaling": path.scaling, "flags": path.flags,
            "sourceStatusFlags": path.source_status_flags, "targetStatusFlags": path.target_status_flags,
            "targetAvailable": path.target_available})
    }).collect());
    json!({"available": true, "paths": paths})
}

fn snapshot(client: &mut VddClient) -> TestResult<Observation> {
    let state = client
        .state()
        .map_err(|e| e.to_string())?
        .ok_or("a replying V2 driver is required")?;
    let driver_state_read_at_ms = now_ms();
    if client.protocol() != Some(VddProtocol::V2) {
        return Err("driver protocol is not V2".into());
    }
    let (ccd, ccd_evidence) = capture_ccd();
    let desktop = WinDisplay::new().active_monitors();
    if desktop.is_empty() || desktop.iter().filter(|m| m.is_primary).count() != 1 {
        return Err(
            "desktop enumeration is empty or has no unique primary; refusing writes".into(),
        );
    }
    let mut ids = std::collections::BTreeSet::new();
    if state.iter().any(|m| !ids.insert(m.id)) {
        return Err("duplicate IDs in driver State".into());
    }
    let mut desktop_ids = std::collections::BTreeSet::new();
    if desktop
        .iter()
        .filter_map(|m| m.virtual_display_id)
        .any(|id| !desktop_ids.insert(id))
    {
        return Err("duplicate virtual IDs in desktop enumeration".into());
    }
    let desktop = normalized(desktop.iter().map(monitor_value).collect());
    let desktop_captured_at_ms = now_ms();
    Ok(Observation {
        topology: json!({"driver": normalized(state.iter().map(|m| json!(m)).collect()),
            "desktop": desktop, "ccd": normalized_ccd(&ccd)}),
        ccd,
        ccd_evidence,
        driver_state_read_at_ms,
        desktop_captured_at_ms,
    })
}

fn ccd_paths(snapshot: &Value) -> TestResult<&Vec<Value>> {
    let ccd = snapshot
        .get("ccd")
        .ok_or("missing normalized CCD topology")?;
    if ccd["available"] != true {
        return Err("complete CCD topology snapshot is unavailable".into());
    }
    ccd["paths"]
        .as_array()
        .ok_or_else(|| "CCD topology snapshot is missing paths".into())
}

fn unowned_ccd_paths(snapshot: &Value, id: u32) -> TestResult<Vec<Value>> {
    Ok(normalized(
        ccd_paths(snapshot)?
            .iter()
            .filter(|path| path["target"]["virtualId"].as_u64() != Some(u64::from(id)))
            .cloned()
            .collect(),
    ))
}

fn ccd_path_absent(snapshot: &Value, id: u32) -> TestResult<bool> {
    Ok(ccd_paths(snapshot)?
        .iter()
        .all(|path| path["target"]["virtualId"].as_u64() != Some(u64::from(id))))
}

fn same_topology(left: &Value, right: &Value) -> bool {
    // Compare only topology, never acquisition times or the raw evidence envelope.
    let (Ok(left_paths), Ok(right_paths)) = (ccd_paths(left), ccd_paths(right)) else {
        return false;
    };
    let (Ok(left_driver), Ok(right_driver), Ok(left_desktop), Ok(right_desktop)) = (
        items(left, "driver"),
        items(right, "driver"),
        items(left, "desktop"),
        items(right, "desktop"),
    ) else {
        return false;
    };
    normalized(left_driver.clone()) == normalized(right_driver.clone())
        && normalized(left_desktop.clone()) == normalized(right_desktop.clone())
        && normalized(left_paths.clone()) == normalized(right_paths.clone())
}

fn items<'a>(value: &'a Value, key: &str) -> TestResult<&'a Vec<Value>> {
    value
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("missing array {key}"))
}

fn untouched(baseline: &Value, current: &Value, id: u32) -> TestResult<()> {
    for (key, field) in [("driver", "id"), ("desktop", "virtualId")] {
        let rest = normalized(
            items(current, key)?
                .iter()
                .filter(|m| m.get(field).and_then(Value::as_u64) != Some(u64::from(id)))
                .cloned()
                .collect(),
        );
        if rest != normalized(items(baseline, key)?.clone()) {
            return Err(format!(
                "an existing or unexpected {key} screen changed; see snapshots"
            ));
        }
    }
    if unowned_ccd_paths(baseline, id)? != unowned_ccd_paths(current, id)? {
        return Err("an existing or unexpected CCD path or mode changed; see snapshots".into());
    }
    Ok(())
}

// A virtual ID may disappear before CCD removes the screen. Freeze its full native
// address while ownership is still proved; never learn a new address after Release.
fn native_identity(monitor: &Value) -> TestResult<Value> {
    for key in ["stableId", "adapterLow", "sourceId"] {
        if !monitor[key]
            .as_u64()
            .is_some_and(|value| u32::try_from(value).is_ok())
        {
            return Err(format!("missing or invalid native identity field {key}"));
        }
    }
    if !monitor["adapterHigh"]
        .as_i64()
        .is_some_and(|value| i32::try_from(value).is_ok())
        || !monitor["deviceName"]
            .as_str()
            .is_some_and(|value| !value.trim().is_empty())
    {
        return Err("missing or invalid native adapter/device identity".into());
    }
    Ok(
        json!({"stableId": monitor["stableId"], "deviceName": monitor["deviceName"],
        "adapterLow": monitor["adapterLow"], "adapterHigh": monitor["adapterHigh"],
        "sourceId": monitor["sourceId"]}),
    )
}

fn identity_collides(left: &Value, right: &Value) -> bool {
    left["stableId"] == right["stableId"]
        || left["deviceName"]
            .as_str()
            .unwrap_or_default()
            .eq_ignore_ascii_case(right["deviceName"].as_str().unwrap_or_default())
        || (left["adapterLow"] == right["adapterLow"]
            && left["adapterHigh"] == right["adapterHigh"]
            && left["sourceId"] == right["sourceId"])
}

fn native_identities(snapshot: &Value) -> TestResult<Vec<Value>> {
    let mut identities = Vec::new();
    for monitor in items(snapshot, "desktop")? {
        let identity = native_identity(monitor)?;
        if identities
            .iter()
            .any(|other| identity_collides(other, &identity))
        {
            return Err("duplicate or ambiguous native desktop identity".into());
        }
        identities.push(identity);
    }
    Ok(identities)
}

fn bind_release_identity(
    baseline: &Value,
    current: &Value,
    id: u32,
    owner_confirmed: bool,
    saved: Option<&Value>,
) -> TestResult<Option<Value>> {
    let originals = native_identities(baseline)?;
    native_identities(current)?;
    let candidates: Vec<_> = items(current, "desktop")?
        .iter()
        .filter(|monitor| monitor["virtualId"].as_u64() == Some(u64::from(id)))
        .collect();
    if candidates.len() > 1 {
        return Err("cannot bind multiple desktop screens to one owned ID".into());
    }
    let live = candidates
        .first()
        .map(|monitor| native_identity(monitor))
        .transpose()?;
    let identity = if let Some(saved) = saved {
        let identity = native_identity(saved)?;
        if saved != &identity || live.as_ref().is_some_and(|live| live != &identity) {
            return Err("saved release identity conflicts with current owned screen".into());
        }
        Some(identity)
    } else if live.is_some() {
        if !owner_confirmed {
            return Err("cannot bind a native screen without confirmed ownership".into());
        }
        live
    } else {
        None
    };
    if identity.as_ref().is_some_and(|identity| {
        originals
            .iter()
            .any(|original| identity_collides(original, identity))
    }) {
        return Err("owned release identity aliases an original screen".into());
    }
    // Reject any unexplained screen before changing topology. A reservation with no
    // native screen needs no binding, but still has to preserve the exact originals.
    release_observation(baseline, current, id, identity.as_ref(), &mut 0)?;
    Ok(identity)
}

fn validate_release_record(journal: &Value, record: &Value) -> TestResult<Value> {
    if record["schema"] != "snug-release-identity-v1"
        || record["owner"] != journal["owner"]
        || !journal["owner"].as_str().is_some_and(valid_owner)
        || record["id"] != journal["id"]
        || !journal["id"]
            .as_u64()
            .is_some_and(|id| (4..16).contains(&id))
        || record["baseline"] != journal["baseline"]
    {
        return Err("release identity record does not match the recovery journal".into());
    }
    let identity = native_identity(&record["identity"])?;
    if record["identity"] != identity
        || native_identities(&journal["baseline"])?
            .iter()
            .any(|original| identity_collides(original, &identity))
    {
        return Err("invalid or aliased persisted release identity".into());
    }
    Ok(identity)
}

fn release_observation(
    baseline: &Value,
    current: &Value,
    id: u32,
    identity: Option<&Value>,
    consecutive: &mut usize,
) -> TestResult<bool> {
    let baseline_driver = normalized(items(baseline, "driver")?.clone());
    let baseline_desktop = normalized(items(baseline, "desktop")?.clone());
    let originals = native_identities(baseline)?;
    let current_identities = native_identities(current)?;
    if items(baseline, "driver")?
        .iter()
        .any(|monitor| monitor["id"].as_u64() == Some(u64::from(id)))
        || items(baseline, "desktop")?
            .iter()
            .any(|monitor| monitor["virtualId"].as_u64() == Some(u64::from(id)))
    {
        return Err("release ID was not vacant in the original snapshot".into());
    }
    if let Some(identity) = identity
        && (native_identity(identity)? != *identity
            || originals
                .iter()
                .any(|original| identity_collides(original, identity)))
    {
        return Err("invalid or aliased bound release identity".into());
    }
    let driver = items(current, "driver")?;
    let own_driver = driver
        .iter()
        .filter(|monitor| monitor["id"].as_u64() == Some(u64::from(id)))
        .count();
    let driver_rest = normalized(
        driver
            .iter()
            .filter(|monitor| monitor["id"].as_u64() != Some(u64::from(id)))
            .cloned()
            .collect(),
    );
    if own_driver > 1 || driver_rest != baseline_driver {
        return Err("an existing or unexpected driver screen changed during release".into());
    }
    let mut desktop_rest = Vec::new();
    for (monitor, observed) in items(current, "desktop")?.iter().zip(&current_identities) {
        if identity == Some(observed) {
            if !monitor["virtualId"].is_null()
                && monitor["virtualId"].as_u64() != Some(u64::from(id))
            {
                return Err("bound native screen acquired a different virtual ID".into());
            }
        } else {
            desktop_rest.push(monitor.clone());
        }
    }
    if normalized(desktop_rest) != baseline_desktop {
        return Err("an original or unbound desktop screen changed during release".into());
    }
    if !ccd_path_absent(baseline, id)? {
        return Err("release ID was already present in the original CCD snapshot".into());
    }
    if unowned_ccd_paths(baseline, id)? != unowned_ccd_paths(current, id)? {
        return Err("an original or unexpected CCD path or mode changed during release".into());
    }
    // A bound GDI ghost remains pending. CCD must also be available and free of
    // the owned path; an extra null-ID CCD ghost is rejected by preservation.
    let exact = normalized(driver.clone()) == baseline_driver
        && normalized(items(current, "desktop")?.clone()) == baseline_desktop
        && ccd_path_absent(current, id)?;
    *consecutive = if exact {
        consecutive.saturating_add(1)
    } else {
        0
    };
    Ok(*consecutive >= 2)
}

fn release_after_binding<T>(
    binding: TestResult<T>,
    release: impl FnOnce() -> TestResult<()>,
) -> TestResult<T> {
    // Observation/persistence errors must not suppress the authorized cleanup.
    release()?;
    binding
}

fn wait_for_release(
    client: &mut VddClient,
    dir: &Path,
    baseline: &Value,
    id: u32,
    identity: Option<&Value>,
) -> TestResult<()> {
    let deadline = Instant::now() + SETTLE;
    let mut consecutive = 0;
    loop {
        let current = observed_event(client, dir, "released-and-original-screens-preserved")?;
        if release_observation(baseline, &current.topology, id, identity, &mut consecutive)? {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(
                "release: desktop and CCD did not converge to exact originals in 15s".into(),
            );
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn vacant_id(baseline: &Value) -> TestResult<u32> {
    let paths = ccd_paths(baseline)?;
    // Leave the application's usual IDs 0..3 alone, even when they appear vacant.
    (4..16)
        .rev()
        .find(|&id| {
            [("driver", "id"), ("desktop", "virtualId")]
                .iter()
                .all(|(key, field)| {
                    baseline[*key].as_array().is_some_and(|list| {
                        list.iter()
                            .all(|monitor| monitor[*field].as_u64() != Some(u64::from(id)))
                    })
                })
                && paths
                    .iter()
                    .all(|path| path["target"]["virtualId"].as_u64() != Some(u64::from(id)))
        })
        .ok_or_else(|| "no vacant test ID in 4..15; no command sent".into())
}

fn is_not_found(result: Result<(), VddError>) -> TestResult<()> {
    match result {
        Err(VddError::Io(error)) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => Err(format!(
            "expected a trusted owner-matched NotFound reply, got {other:?}"
        )),
    }
}

fn valid_owner(owner: &str) -> bool {
    owner.len() == 32 && owner.bytes().all(|c| c.is_ascii_hexdigit())
}

fn spec(id: u32, width: u32, height: u32) -> VddMonitor {
    VddMonitor {
        id,
        name: Some(format!("Snug hardware acceptance {id}")),
        enabled: true,
        modes: vec![VddMode {
            width,
            height,
            refresh_rates: vec![60],
        }],
    }
}

fn legacy_cases(
    id: u32,
    accepted: &VddMonitor,
    changed: &VddMonitor,
) -> Vec<(&'static str, Value)> {
    vec![
        ("legacy-notify-replace", json!({"Notify": [changed]})),
        ("legacy-notify-omit", json!({"Notify": []})),
        ("legacy-notify-identical", json!({"Notify": [accepted]})),
        ("legacy-remove", json!({"Remove": [id]})),
        ("legacy-remove-all", json!("RemoveAll")),
        (
            "tokenless-snug-update",
            json!({"SnugUpdate": {"monitors": [changed], "replacing": true}}),
        ),
    ]
}

// Use the real legacy wire commands, rather than VddClient::notify (which sends
// SnugUpdate on V2). PIPE_NOWAIT bounds this test-only polling connection; no
// FlushFileBuffers is used because it can wait for a peer indefinitely.
// The State frame on this same connection is a barrier after command handling.
fn legacy_exchange(command: &Value) -> TestResult<Vec<Value>> {
    let mut pipe = OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(0x0001_0000) // SECURITY_ANONYMOUS
        .open(r"\\.\pipe\virtualdisplaydriver")
        .map_err(|e| e.to_string())?;
    let mode = 1_u32; // PIPE_READMODE_BYTE | PIPE_NOWAIT
    if unsafe {
        SetNamedPipeHandleState(
            pipe.as_raw_handle(),
            &mode,
            std::ptr::null(),
            std::ptr::null(),
        )
    } == 0
    {
        return Err(format!(
            "cannot enable bounded legacy probe: {}",
            io::Error::last_os_error()
        ));
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut bytes = serde_json::to_vec(command).map_err(|e| e.to_string())?;
    bytes.extend_from_slice(b"\x04\"State\"\x04");
    let mut offset = 0;
    while offset < bytes.len() {
        if Instant::now() >= deadline {
            return Err("legacy probe write timed out; no replay".into());
        }
        match pipe.write(&bytes[offset..]) {
            Ok(0) => std::thread::sleep(Duration::from_millis(10)),
            Ok(n) => offset += n,
            Err(e) if e.raw_os_error() == Some(232) => {
                std::thread::sleep(Duration::from_millis(10))
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    let mut pending = Vec::new();
    let mut replies = Vec::new();
    let mut buffer = [0_u8; 4096];
    loop {
        if Instant::now() >= deadline {
            return Err("legacy probe State barrier timed out".into());
        }
        match pipe.read(&mut buffer) {
            Ok(0) => {
                // PIPE_NOWAIT may report a successful zero-byte read before the
                // asynchronous server has produced its reply. The deadline
                // distinguishes this from a permanently disconnected peer.
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
            Ok(n) => pending.extend_from_slice(&buffer[..n]),
            Err(e) if e.raw_os_error() == Some(232) => {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
            Err(e) => return Err(e.to_string()),
        }
        if pending.len() > 2 * 1024 * 1024 {
            return Err("legacy probe reply exceeded bound".into());
        }
        while let Some(end) = pending.iter().position(|&x| x == 4) {
            let reply: Value =
                serde_json::from_slice(&pending[..end]).map_err(|e| e.to_string())?;
            pending.drain(..=end);
            let barrier = reply.get("State").is_some();
            replies.push(reply);
            if barrier {
                return Ok(replies);
            }
            if replies.len() >= 64 {
                return Err("legacy probe did not reach State within reply bound".into());
            }
        }
    }
}

fn verify_legacy_reply(command: &Value, replies: &[Value], expected: &[Value]) -> TestResult<()> {
    let last = replies
        .last()
        .ok_or("legacy probe returned no State barrier")?;
    let state = last["State"]
        .as_array()
        .ok_or("legacy probe has no explicit State array")?;
    if normalized(state.clone()) != normalized(expected.to_vec()) {
        return Err("legacy command changed owned or original State".into());
    }
    if command.get("SnugUpdate").is_some() {
        let acks: Vec<_> = replies.iter().filter_map(|v| v.get("SnugUpdate")).collect();
        if acks != [&json!("NotFound")] {
            return Err("tokenless SnugUpdate did not explicitly reject the owned ID".into());
        }
    }
    Ok(())
}

fn exercise_legacy_bypasses(
    client: &mut VddClient,
    dir: &Path,
    baseline: &Value,
    id: u32,
    owner: &str,
    accepted: &VddMonitor,
    changed: &VddMonitor,
) -> TestResult<()> {
    let expected = observed_event(client, dir, "legacy-bypass-baseline")?;
    for (phase, command) in legacy_cases(id, accepted, changed) {
        client
            .verify_owner(id, Some(owner))
            .map_err(|e| e.to_string())?;
        event(dir, &format!("{phase}-planned"), command.clone())?;
        let replies = legacy_exchange(&command)?;
        event(dir, &format!("{phase}-wire-replies"), json!(replies))?;
        verify_legacy_reply(&command, &replies, items(&expected.topology, "driver")?)?;
        client
            .verify_owner(id, Some(owner))
            .map_err(|e| e.to_string())?;
        wait_for(
            client,
            dir,
            baseline,
            id,
            Some(accepted),
            &format!("{phase}-no-effect"),
        )?;
        event(
            dir,
            &format!("{phase}-owner-preserved"),
            json!({"id":id,"verified":true}),
        )?;
    }
    Ok(())
}

fn settled(current: &Value, id: u32, expected: Option<&VddMonitor>) -> TestResult<bool> {
    let driver: Vec<_> = items(current, "driver")?
        .iter()
        .filter(|m| m["id"].as_u64() == Some(u64::from(id)))
        .collect();
    let desktop: Vec<_> = items(current, "desktop")?
        .iter()
        .filter(|m| m["virtualId"].as_u64() == Some(u64::from(id)))
        .collect();
    let Some(expected) = expected else {
        return Ok(driver.is_empty() && desktop.is_empty() && ccd_path_absent(current, id)?);
    };
    let Some(mode) = expected.modes.first() else {
        return Ok(false);
    };
    Ok(driver.len() == 1
        && driver[0] == &json!(expected)
        && desktop.len() == 1
        && desktop[0]["width"].as_u64() == Some(u64::from(mode.width))
        && desktop[0]["height"].as_u64() == Some(u64::from(mode.height))
        && desktop[0]["refreshHz"]
            .as_f64()
            .is_some_and(|hz| (hz - 60.0).abs() < 0.5))
}

// A target timing alone cannot prove that Windows resized its desktop source.
// All identities and indices below come from the same read-only CCD query.
fn ccd_settled(snapshot: Option<&CcdSnapshot>, id: u32, expected: Option<&VddMonitor>) -> bool {
    let Some(snapshot) = snapshot else {
        return false;
    };
    let paths: Vec<_> = snapshot
        .paths
        .iter()
        .filter(|p| p.target.virtual_display_id == Some(id))
        .collect();
    let Some(expected) = expected else {
        return paths.is_empty();
    };
    let [path] = paths.as_slice() else {
        return false;
    };
    let Some(mode) = expected.modes.first() else {
        return false;
    };
    if path.flags & 1 == 0
        || !path.target_available
        || path.rotation != 1
        || path.target.kind != CcdTargetKind::Virtual
        || path.target.device_path.is_empty()
    {
        return false;
    }
    let source_matches = path
        .source_mode_index
        .and_then(|i| snapshot.modes.get(i))
        .is_some_and(|record| {
            matches!(record.descriptor, CcdModeDescriptor::Source { source, width, height }
            if source == path.source && width == mode.width && height == mode.height)
        });
    let target_matches = path.target_mode_index.and_then(|i| snapshot.modes.get(i)).is_some_and(|record| {
        matches!(record.descriptor, CcdModeDescriptor::Target { adapter, target_id, active_width, active_height,
            vertical_refresh_numerator, vertical_refresh_denominator, .. }
            if adapter == path.target.adapter && target_id == path.target.target_id
                && active_width == mode.width && active_height == mode.height && vertical_refresh_denominator != 0
                && (f64::from(vertical_refresh_numerator) / f64::from(vertical_refresh_denominator) - 60.0).abs() < 0.5)
    });
    source_matches && target_matches
}

fn wait_for(
    client: &mut VddClient,
    dir: &Path,
    baseline: &Value,
    id: u32,
    expected: Option<&VddMonitor>,
    phase: &str,
) -> TestResult<Observation> {
    let deadline = Instant::now() + SETTLE;
    let mut consecutive = 0;
    loop {
        let current = match snapshot(client) {
            Ok(current) => current,
            Err(error) => {
                event(
                    dir,
                    &format!("{phase}-snapshot-failed"),
                    json!({"error": &error}),
                )?;
                return Err(error);
            }
        };
        observation_event(dir, phase, &current)?;
        untouched(baseline, &current.topology, id)?;
        consecutive = if settled(&current.topology, id, expected)?
            && ccd_settled(current.ccd.as_ref().ok(), id, expected)
        {
            consecutive + 1
        } else {
            0
        };
        // Two separated snapshots avoid accepting a one-frame transition.
        if consecutive >= 2 {
            return Ok(current);
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "{phase}: desktop and CCD source/target did not converge in 15s"
            ));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn owned_scale(current: &Observation, expected: &VddMonitor) -> TestResult<i32> {
    let id = expected.id;
    let ccd = current
        .ccd
        .as_ref()
        .map_err(|code| format!("CCD read failed: {code}"))?;
    if !settled(&current.topology, id, Some(expected))?
        || !ccd_settled(Some(ccd), id, Some(expected))
    {
        return Err(
            "test screen changed mode or lost its unique CCD target during DPI verification".into(),
        );
    }
    let monitor = items(&current.topology, "desktop")?
        .iter()
        .find(|m| m["virtualId"].as_u64() == Some(u64::from(id)))
        .ok_or("missing test desktop")?;
    let path = ccd
        .paths
        .iter()
        .find(|p| p.target.virtual_display_id == Some(id))
        .ok_or("missing test CCD path")?;
    let source = path.source;
    if ccd.paths.iter().filter(|p| p.source == source).count() != 1
        || monitor["adapterLow"] != source.adapter.low_part
        || monitor["adapterHigh"] != source.adapter.high_part
        || monitor["sourceId"] != source.source_id
    {
        return Err("test desktop has a shared or mismatched CCD source".into());
    }
    monitor["dpiPercent"]
        .as_i64()
        .and_then(|dpi| i32::try_from(dpi).ok())
        .ok_or_else(|| "test screen DPI could not be measured".into())
}

fn scale_steps(initial: i32) -> &'static [i32] {
    // If Windows remembered 200%, first prove that this owner can change it.
    if initial == 200 { &[100, 200] } else { &[200] }
}

fn exercise_scale(
    client: &mut VddClient,
    dir: &Path,
    baseline: &Value,
    expected: &VddMonitor,
    owner: &str,
    wrong: &str,
    before: &Observation,
) -> TestResult<()> {
    let id = expected.id;
    let initial = owned_scale(before, expected)?;
    let steps = scale_steps(initial);
    event(
        dir,
        "wrong-owner-dpi-planned",
        json!({"id": id, "initial": initial, "percent": steps[0]}),
    )?;
    is_not_found(client.set_dpi_scale_owned(id, wrong, steps[0]))?;
    event(dir, "wrong-owner-dpi-rejected", json!({"id": id}))?;
    for sample in 0..2 {
        if sample > 0 {
            std::thread::sleep(Duration::from_millis(500));
        }
        client
            .verify_owner(id, Some(owner))
            .map_err(|e| e.to_string())?;
        let current = observed_event(client, dir, "wrong-owner-dpi-no-effect")?;
        if !same_topology(&before.topology, &current.topology) {
            return Err("the wrong-owner DPI request changed a screen or its DPI".into());
        }
    }
    for &percent in steps {
        event(
            dir,
            "dpi-scale-planned",
            json!({"id": id, "percent": percent}),
        )?;
        client
            .set_dpi_scale_owned(id, owner, percent)
            .map_err(|e| e.to_string())?;
        let deadline = Instant::now() + SETTLE;
        let mut consecutive = 0;
        loop {
            client
                .verify_owner(id, Some(owner))
                .map_err(|e| e.to_string())?;
            let current = observed_event(client, dir, "owned-dpi-sample")?;
            untouched(baseline, &current.topology, id)?;
            if ccd_paths(&current.topology)? != ccd_paths(&before.topology)? {
                return Err("the test screen changed its CCD path or mode during scaling".into());
            }
            consecutive = if owned_scale(&current, expected)? == percent {
                consecutive + 1
            } else {
                0
            };
            if consecutive >= 2 {
                event(
                    dir,
                    "owned-dpi-converged",
                    json!({"id": id, "percent": percent}),
                )?;
                break;
            }
            if Instant::now() >= deadline {
                return Err(format!("owned display DPI did not reach {percent}% in 15s"));
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    Ok(())
}

fn exercise(
    client: &mut VddClient,
    dir: &Path,
    baseline: &Value,
    id: u32,
    owner: &str,
    wrong: &str,
    portrait_landscape: bool,
) -> TestResult<()> {
    // A buggy RemoveAll must never endanger an original unowned virtual screen.
    // Physical CCD outputs are still included in every untouched comparison.
    if !items(baseline, "driver")?.is_empty() {
        return Err(
            "legacy bypass acceptance requires an empty original driver State; no reservation sent"
                .into(),
        );
    }
    event(dir, "reserve-planned", json!({"id": id}))?;
    if !client.reserve_owned(id, owner).map_err(|e| e.to_string())? {
        return Err("driver did not confirm an owner reservation".into());
    }
    // SnugCheck confirms an accepted monitor, not an empty reservation.
    is_not_found(client.verify_owner(id, Some(owner)))?;
    event(dir, "reserved", json!({"id": id}))?;
    let reserved = observed_event(client, dir, "reservation-no-topology-change")?;
    if !same_topology(&reserved.topology, baseline) {
        return Err("reservation changed topology".into());
    }

    // Default Smoke already exercises portrait -> landscape. The optional flag
    // adds the stricter sampled five-second landscape hold below.
    let first = spec(id, 1080, 1920);
    event(dir, "create-planned", json!(first))?;
    client
        .create_owned(std::slice::from_ref(&first), owner)
        .map_err(|e| e.to_string())?;
    let created = observed_event(client, dir, "create-returned")?;
    untouched(baseline, &created.topology, id)?;
    client
        .verify_owner(id, Some(owner))
        .map_err(|e| e.to_string())?;
    let portrait = wait_for(
        client,
        dir,
        baseline,
        id,
        Some(&first),
        "created-mode-converged",
    )?;
    exercise_scale(client, dir, baseline, &first, owner, wrong, &portrait)?;

    let second = spec(id, 1920, 1080);
    exercise_legacy_bypasses(client, dir, baseline, id, owner, &first, &second)?;
    is_not_found(client.verify_owner(id, Some(wrong)))?;
    event(dir, "wrong-owner-check-rejected", json!({"id": id}))?;
    event(dir, "wrong-owner-replace-planned", json!(second))?;
    is_not_found(client.replace_owned(std::slice::from_ref(&second), wrong))?;
    event(dir, "wrong-owner-replace-rejected", json!({"id": id}))?;
    wait_for(
        client,
        dir,
        baseline,
        id,
        Some(&first),
        "wrong-owner-replace-no-effect",
    )?;
    event(dir, "wrong-owner-release-planned", json!({"id": id}))?;
    let release = client
        .remove_owned(&[id], wrong)
        .map_err(|e| e.to_string())?;
    if release != RemoveDisposition::NotOwned {
        return Err(format!(
            "wrong owner release unexpectedly returned {release:?}"
        ));
    }
    event(dir, "wrong-owner-release-rejected", json!({"id": id}))?;
    client
        .verify_owner(id, Some(owner))
        .map_err(|e| e.to_string())?;
    wait_for(
        client,
        dir,
        baseline,
        id,
        Some(&first),
        "wrong-owner-release-no-effect",
    )?;

    event(dir, "replace-planned", json!(second))?;
    client
        .replace_owned(std::slice::from_ref(&second), owner)
        .map_err(|e| e.to_string())?;
    let replaced = observed_event(client, dir, "replace-returned")?;
    untouched(baseline, &replaced.topology, id)?;
    wait_for(
        client,
        dir,
        baseline,
        id,
        Some(&second),
        "replaced-mode-converged",
    )?;
    client
        .verify_owner(id, Some(owner))
        .map_err(|e| e.to_string())?;
    if portrait_landscape {
        event(
            dir,
            "mode-hold-planned",
            json!({"id": id, "seconds": MODE_HOLD.as_secs()}),
        )?;
        let start = Instant::now();
        loop {
            if let Err(error) = client.verify_owner(id, Some(owner)) {
                event(
                    dir,
                    "mode-hold-owner-failed",
                    json!({"error": error.to_string()}),
                )?;
                return Err(error.to_string());
            }
            let current = match snapshot(client) {
                Ok(current) => current,
                Err(error) => {
                    event(dir, "mode-hold-snapshot-failed", json!({"error": &error}))?;
                    return Err(error);
                }
            };
            observation_event(dir, "mode-hold", &current)?;
            untouched(baseline, &current.topology, id)?;
            if !settled(&current.topology, id, Some(&second))?
                || !ccd_settled(current.ccd.as_ref().ok(), id, Some(&second))
            {
                return Err("landscape desktop/CCD changed during the 5s hold".into());
            }
            if start.elapsed() >= MODE_HOLD {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        event(
            dir,
            "mode-hold-passed",
            json!({"id": id, "elapsedMs": start.elapsed().as_millis()}),
        )?;
    }
    Ok(())
}

fn cleanup(client: &mut VddClient, dir: &Path, journal: &Value) -> TestResult<()> {
    let owner = journal["owner"]
        .as_str()
        .filter(|owner| valid_owner(owner))
        .ok_or("invalid journal owner")?;
    let id = journal["id"]
        .as_u64()
        .filter(|id| (4..16).contains(id))
        .ok_or("invalid journal ID")? as u32;
    if journal["schema"] != SCHEMA {
        return Err("unknown journal schema".into());
    }
    let baseline = &journal["baseline"];
    items(baseline, "driver")?;
    items(baseline, "desktop")?;
    let binding = (|| {
        let path = dir.join("release-identity.json");
        let saved = if path.exists() {
            let record: Value =
                serde_json::from_slice(&fs::read(&path).map_err(|error| error.to_string())?)
                    .map_err(|error| error.to_string())?;
            Some(validate_release_record(journal, &record)?)
        } else {
            None
        };
        let before = observed_event(client, dir, "cleanup-before-release")?;
        let owner_confirmed = match client.verify_owner(id, Some(owner)) {
            Ok(()) => true,
            Err(VddError::Io(error)) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(error.to_string()),
        };
        let identity = bind_release_identity(
            baseline,
            &before.topology,
            id,
            owner_confirmed,
            saved.as_ref(),
        )?;
        if saved.is_none()
            && let Some(identity) = &identity
        {
            write_new(
                &path,
                &json!({"schema": "snug-release-identity-v1", "owner": owner,
                "id": id, "baseline": baseline, "identity": identity}),
            )?;
        }
        let _ = event(
            dir,
            "cleanup-native-identity-bound",
            json!({"id": id, "identity": identity}),
        );
        Ok(identity)
    })();
    if let Err(error) = &binding {
        let _ = event(
            dir,
            "cleanup-native-identity-error",
            json!({"error": error}),
        );
    }
    let identity = release_after_binding(binding, || {
        // Logging and binding errors never suppress the owner-scoped cleanup.
        let _ = event(dir, "cleanup-release-planned", json!({"id": id}));
        let released = client
            .remove_owned(&[id], owner)
            .map_err(|error| error.to_string())?;
        if released == RemoveDisposition::SubmittedOnly {
            return Err("legacy cleanup is forbidden".into());
        }
        let _ = event(
            dir,
            "cleanup-release-reply",
            json!({"disposition": format!("{released:?}")}),
        );
        is_not_found(client.verify_owner(id, Some(owner)))
    })?;
    wait_for_release(client, dir, baseline, id, identity.as_ref())
}

fn portrait_landscape_profile(mode: &str, args: &[String]) -> TestResult<bool> {
    match (mode, args.len(), args.get(5).map(String::as_str)) {
        ("cleanup", 3, None) | ("preflight", 4, None) | ("smoke", 5, None) => Ok(false),
        ("smoke", 6, Some("--portrait-landscape")) => Ok(true),
        _ => Err("unexpected arguments; --portrait-landscape is Smoke-only; use --help".into()),
    }
}

fn run() -> TestResult<()> {
    let args: Vec<_> = std::env::args().collect();
    if args.len() == 2 && matches!(args[1].as_str(), "--help" | "-h") {
        println!(
            "preflight RUN_DIR OWNER | smoke RUN_DIR OWNER WRONG_OWNER [--portrait-landscape] | cleanup RUN_DIR\nUse run-driver-hardware-acceptance.ps1. Smoke changes DPI on one owner-scoped screen and changes it from 1080x1920 to 1920x1080. --portrait-landscape additionally requires a sampled five-second landscape hold."
        );
        return Ok(());
    }
    let mode = args
        .get(1)
        .map(String::as_str)
        .ok_or("missing mode; use --help")?;
    if !matches!(mode, "preflight" | "smoke" | "cleanup") {
        return Err("unknown mode".into());
    }
    let portrait_landscape = portrait_landscape_profile(mode, &args)?;
    if !snug_win::is_elevated() {
        return Err(
            "an already elevated terminal is required; this tool never elevates or starts a broker"
                .into(),
        );
    }
    unsafe {
        SetThreadDpiAwarenessContext(-4);
    }
    let dir = PathBuf::from(args.get(2).ok_or("missing RUN_DIR")?);
    if !dir.is_absolute() {
        return Err("RUN_DIR must be absolute".into());
    }
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut client = VddClient::new(DEFAULT_PIPE_NAME);
    if mode == "cleanup" {
        let journal: Value = serde_json::from_slice(
            &fs::read(dir.join("owner-journal.json")).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        let result = cleanup(&mut client, &dir, &journal);
        event(
            &dir,
            "cleanup-finished",
            json!({"passed": result.is_ok(), "error": result.as_ref().err()}),
        )?;
        return result;
    }
    let owner = args
        .get(3)
        .filter(|value| valid_owner(value))
        .ok_or("OWNER must be 32 hex characters")?;
    event(&dir, "read-only-preflight-begin", json!({"mode": mode}))?;
    let baseline = observed_event(&mut client, &dir, "read-only-preflight-baseline")?.topology;
    if items(&baseline, "desktop")?
        .iter()
        .any(|m| m["dpiPercent"].is_null())
    {
        return Err("cannot verify the original DPI of every active desktop".into());
    }
    let id = vacant_id(&baseline)?;
    is_not_found(client.verify_owner(id, Some(owner)))?;
    let after = observed_event(&mut client, &dir, "read-only-preflight-observed")?;
    if !same_topology(&baseline, &after.topology) {
        return Err("read-only preflight observed changing topology".into());
    }
    event(
        &dir,
        "read-only-preflight-passed",
        json!({"id": id, "baseline": baseline}),
    )?;
    if mode == "preflight" {
        write_new(
            &dir.join("result.json"),
            &json!({"schema": SCHEMA, "mode": mode,
            "passed": true, "readOnly": true, "baseline": baseline}),
        )?;
        return Ok(());
    }
    let wrong = args
        .get(4)
        .filter(|value| valid_owner(value) && *value != owner)
        .ok_or("WRONG_OWNER must be a different 32 hex token")?;
    let journal = json!({"schema": SCHEMA, "owner": owner, "id": id,
        "wrongOwner": wrong, "createdMs": now_ms(), "baseline": baseline,
        "portraitLandscape": portrait_landscape, "modeSequence": "portrait-to-landscape",
        "modeHoldSeconds": if portrait_landscape { MODE_HOLD.as_secs() } else { 0 }});
    // The recovery token and baseline are flushed before the first reservation.
    write_new(&dir.join("owner-journal.json"), &journal)?;
    let tested = exercise(
        &mut client,
        &dir,
        &baseline,
        id,
        owner,
        wrong,
        portrait_landscape,
    );
    // Release is owner-scoped and idempotent, even after an unknown Create result.
    let cleaned = cleanup(&mut client, &dir, &journal);
    let passed = tested.is_ok() && cleaned.is_ok();
    write_new(
        &dir.join("result.json"),
        &json!({"schema": SCHEMA, "mode": mode,
        "passed": passed, "id": id, "exerciseError": tested.as_ref().err(),
        "cleanupError": cleaned.as_ref().err(), "cleanupPassed": cleaned.is_ok(),
        "noNativeDisplayWrites": false, "ownerScopedDpiTargetPercent": 200, "applicationStarted": false,
        "portraitLandscape": portrait_landscape, "modeSequence": "portrait-to-landscape",
        "ccdSourceAndTargetRequired": true, "sampledHoldRequired": portrait_landscape,
        "modeHoldSeconds": if portrait_landscape { MODE_HOLD.as_secs() } else { 0 }}),
    )?;
    event(&dir, "smoke-finished", json!({"passed": passed}))?;
    tested.and(cleaned)
}

fn main() {
    if let Err(error) = run() {
        eprintln!("FAILED: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snug_win::ccd_plan::{CcdModeRecord, CcdPathRecord, CcdSourceIdentity, CcdTargetIdentity};
    use snug_win::display::AdapterLuid;

    fn converged_ccd() -> CcdSnapshot {
        let adapter = AdapterLuid::new(20, 2);
        let source = CcdSourceIdentity {
            adapter,
            source_id: 3,
        };
        CcdSnapshot {
            paths: vec![CcdPathRecord {
                raw: vec![1],
                source,
                target: CcdTargetIdentity {
                    adapter,
                    target_id: 7,
                    device_path: r"\?DISPLAY#VIRTUAL-15".into(),
                    device_info_status: Some(0),
                    virtual_display_id: Some(15),
                    kind: CcdTargetKind::Virtual,
                },
                source_mode_index: Some(0),
                target_mode_index: Some(1),
                rotation: 1,
                scaling: 1,
                flags: 1,
                source_status_flags: 0,
                target_status_flags: 0,
                target_available: true,
            }],
            modes: vec![
                CcdModeRecord {
                    raw: vec![2],
                    descriptor: CcdModeDescriptor::Source {
                        source,
                        width: 1920,
                        height: 1080,
                    },
                },
                CcdModeRecord {
                    raw: vec![3],
                    descriptor: CcdModeDescriptor::Target {
                        adapter,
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
    fn ccd_evidence_preserves_native_errors_and_never_invents_a_snapshot() {
        let evidence = ccd_evidence(&Err(31), 100, 102, 1700);
        assert_eq!(evidence["win32Error"], 31);
        assert!(evidence["snapshot"].is_null());
        assert!(evidence["fingerprint"].is_null());
        assert_eq!(evidence["elapsedMicros"], 1700);
        let success = ccd_evidence(&Ok(converged_ccd()), 100, 102, 1700);
        assert!(success["win32Error"].is_null());
        assert_eq!(success["snapshot"]["paths"][0]["target"]["target_id"], 7);
        assert!(
            success["fingerprint"]
                .as_str()
                .is_some_and(|f| !f.is_empty())
        );
    }

    #[test]
    fn landscape_requires_real_ccd_source_target_and_unambiguous_active_path() {
        let baseline = converged_ccd();
        let expected = spec(15, 1920, 1080);
        assert!(ccd_settled(Some(&baseline), 15, Some(&expected)));
        assert!(!ccd_settled(None, 15, Some(&expected)));
        for case in 0..12 {
            let mut broken = baseline.clone();
            match case {
                0 => {
                    broken.modes[0].descriptor = CcdModeDescriptor::Source {
                        source: broken.paths[0].source,
                        width: 1080,
                        height: 1920,
                    }
                }
                1 => broken.paths[0].rotation = 2,
                2 => broken.paths[0].target_available = false,
                3 => broken.paths[0].flags = 0,
                4 => broken.paths[0].source_mode_index = Some(100),
                5 => broken.paths.push(broken.paths[0].clone()),
                6 => broken.paths[0].target.kind = CcdTargetKind::Unknown,
                7 => broken.paths[0].target.target_id += 1,
                8 => broken.paths[0].source.source_id += 1,
                9 => broken.paths[0].target_mode_index = None,
                10 => {
                    if let CcdModeDescriptor::Target {
                        vertical_refresh_denominator,
                        ..
                    } = &mut broken.modes[1].descriptor
                    {
                        *vertical_refresh_denominator = 0;
                    }
                }
                _ => {
                    if let CcdModeDescriptor::Target { active_width, .. } =
                        &mut broken.modes[1].descriptor
                    {
                        *active_width = 1080;
                    }
                }
            }
            assert!(
                !ccd_settled(Some(&broken), 15, Some(&expected)),
                "case {case}"
            );
        }
    }
    #[test]
    #[ignore = "explicit read-only real-driver State probe"]
    fn read_only_raw_state_probe() {
        let replies = legacy_exchange(&json!("State")).unwrap();
        assert!(replies.last().unwrap()["State"].is_array());
    }
    #[test]
    fn legacy_cases_send_the_real_four_protocol_families() {
        let cases = legacy_cases(15, &spec(15, 1280, 720), &spec(15, 1600, 900));
        assert_eq!(cases.len(), 6);
        assert_eq!(cases[0].1["Notify"][0]["modes"][0]["width"], 1600);
        assert_eq!(cases[1].1, json!({"Notify":[]}));
        assert_eq!(cases[2].1["Notify"][0]["modes"][0]["width"], 1280);
        assert_eq!(cases[3].1, json!({"Remove":[15]}));
        assert_eq!(cases[4].1, json!("RemoveAll"));
        assert_eq!(cases[5].1["SnugUpdate"]["replacing"], true);
    }
    #[test]
    fn legacy_barrier_requires_preserved_state_and_explicit_update_rejection() {
        let expected = vec![json!(spec(15, 1280, 720))];
        let command = json!({"SnugUpdate":{"monitors":[spec(15,1600,900)],"replacing":true}});
        assert!(
            verify_legacy_reply(
                &command,
                &[json!({"SnugUpdate":"NotFound"}), json!({"State":expected})],
                &expected
            )
            .is_ok()
        );
        assert!(verify_legacy_reply(&command, &[json!({"State":expected})], &expected).is_err());
        assert!(
            verify_legacy_reply(
                &command,
                &[json!({"SnugUpdate":"Applied"}), json!({"State":expected})],
                &expected
            )
            .is_err()
        );
        assert!(
            verify_legacy_reply(&json!("RemoveAll"), &[json!({"State":[]})], &expected).is_err()
        );
        assert!(
            verify_legacy_reply(
                &json!({"Notify":[]}),
                &[json!({"State":expected})],
                &expected
            )
            .is_ok()
        );
    }
    fn baseline() -> Value {
        json!({"driver": [{"id": 0, "mode": "original"}],
            "desktop": [{"virtualId": null, "deviceName": "physical", "dpi": 100}],
            "ccd": {"available": true, "paths": []}})
    }
    #[test]
    fn test_ids_leave_application_connectors_alone() {
        assert_eq!(vacant_id(&baseline()).unwrap(), 15);
        let occupied = json!({"driver": (4..16).map(|id| json!({"id": id})).collect::<Vec<_>>(), "desktop": [], "ccd": {"available": true, "paths": []}});
        assert!(vacant_id(&occupied).is_err());
    }
    #[test]
    fn selection_considers_desktop_even_if_driver_has_no_id() {
        assert_eq!(
            vacant_id(&json!({"driver": [], "desktop": [{"virtualId": 15}], "ccd": {"available": true, "paths": []}})).unwrap(),
            14
        );
    }
    #[test]
    fn original_screen_changes_are_failures() {
        let mut current = baseline();
        current["desktop"][0]["dpi"] = json!(125);
        assert!(untouched(&baseline(), &current, 15).is_err());
        current = baseline();
        current["driver"][0]["mode"] = json!("changed");
        assert!(untouched(&baseline(), &current, 15).is_err());
    }
    #[test]
    fn only_this_runs_id_can_be_added_without_failure() {
        let mut current = baseline();
        current["driver"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": 15}));
        current["desktop"]
            .as_array_mut()
            .unwrap()
            .push(json!({"virtualId": 15}));
        assert!(untouched(&baseline(), &current, 15).is_ok());
        current["driver"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": 14}));
        assert!(untouched(&baseline(), &current, 15).is_err());
    }
    #[test]
    fn enumeration_order_does_not_change_comparison() {
        let initial = json!({"driver": [{"id": 0}, {"id": 1}], "desktop": [], "ccd": {"available": true, "paths": []}});
        let current = json!({"driver": [{"id": 1}, {"id": 0}], "desktop": [], "ccd": {"available": true, "paths": []}});
        assert!(untouched(&initial, &current, 15).is_ok());
    }
    #[test]
    fn normalized_ccd_omits_raw_evidence_and_survives_mode_reindexing() {
        let initial = converged_ccd();
        let normalized = normalized_ccd(&Ok(initial.clone()));
        let mut reordered = initial.clone();
        reordered.modes.swap(0, 1);
        reordered.paths[0].source_mode_index = Some(1);
        reordered.paths[0].target_mode_index = Some(0);
        reordered.paths[0].raw.push(42);
        assert_eq!(normalized, normalized_ccd(&Ok(reordered.clone())));
        assert_ne!(initial.fingerprint(), reordered.fingerprint());
        assert!(!normalized.to_string().contains("raw"));
        assert!(!normalized.to_string().contains("TimeMs"));
        assert!(normalized["paths"][0]["sourceMode"]["recordFingerprint"].is_string());
    }

    #[test]
    fn nonowned_ccd_mode_bytes_and_path_metadata_are_preserved() {
        let mut original = converged_ccd();
        original.paths[0].target.virtual_display_id = None;
        original.paths[0].target.kind = CcdTargetKind::Physical;
        let mut baseline = baseline();
        baseline["ccd"] = normalized_ccd(&Ok(original.clone()));
        for case in 0..6 {
            let mut changed = original.clone();
            match case {
                0 => changed.modes[0].raw.push(42),
                1 => changed.modes[1].raw.push(42),
                2 => changed.paths[0].rotation += 1,
                3 => changed.paths[0].scaling += 1,
                4 => changed.paths[0].target_status_flags ^= 1,
                _ => changed.paths[0].target.device_info_status = Some(5),
            }
            let mut current = baseline.clone();
            current["ccd"] = normalized_ccd(&Ok(changed));
            assert!(untouched(&baseline, &current, 15).is_err(), "case {case}");
        }
    }

    #[test]
    fn ccd_only_occupied_ids_are_excluded_and_unavailable_ccd_refuses_selection() {
        let mut initial = baseline();
        initial["ccd"] = normalized_ccd(&Ok(converged_ccd()));
        assert_eq!(vacant_id(&initial).unwrap(), 14);
        initial["ccd"] = normalized_ccd(&Err(5));
        assert!(vacant_id(&initial).is_err());
        initial.as_object_mut().unwrap().remove("ccd");
        assert!(vacant_id(&initial).is_err());
    }

    #[test]
    fn preflight_and_reservation_compare_topology_without_capture_times() {
        let first = baseline();
        let mut second = first.clone();
        second["observation"] = json!({"driverStateReadAtMs": 200, "desktopCapturedAtMs": 201});
        second["ccdEvidence"] = json!({"startTimeMs": 202, "endTimeMs": 203});
        assert!(same_topology(&first, &second));
        second["ccd"]["paths"] = normalized_ccd(&Ok(converged_ccd()))["paths"].clone();
        assert!(!same_topology(&first, &second));
        second = first.clone();
        second["ccd"]["available"] = json!(false);
        assert!(!same_topology(&first, &second));
    }

    #[test]
    fn portrait_landscape_flag_is_smoke_only() {
        let args = |parts: &[&str]| {
            parts
                .iter()
                .map(|part| (*part).to_owned())
                .collect::<Vec<_>>()
        };
        assert!(
            !portrait_landscape_profile(
                "smoke",
                &args(&["tool", "smoke", "dir", "owner", "wrong"])
            )
            .unwrap()
        );
        assert!(
            portrait_landscape_profile(
                "smoke",
                &args(&[
                    "tool",
                    "smoke",
                    "dir",
                    "owner",
                    "wrong",
                    "--portrait-landscape"
                ])
            )
            .unwrap()
        );
        assert!(
            portrait_landscape_profile(
                "preflight",
                &args(&["tool", "preflight", "dir", "owner", "--portrait-landscape"])
            )
            .is_err()
        );
        assert!(
            portrait_landscape_profile(
                "cleanup",
                &args(&["tool", "cleanup", "dir", "--portrait-landscape"])
            )
            .is_err()
        );
        assert!(
            portrait_landscape_profile(
                "smoke",
                &args(&["tool", "smoke", "dir", "owner", "wrong", "--unknown"])
            )
            .is_err()
        );
    }

    #[test]
    fn wrong_owner_must_be_an_explicit_trusted_rejection() {
        assert!(is_not_found(Err(VddError::Io(io::Error::from(io::ErrorKind::NotFound)))).is_ok());
        assert!(is_not_found(Ok(())).is_err());
        assert!(is_not_found(Err(VddError::Io(io::Error::from(io::ErrorKind::TimedOut)))).is_err());
        assert!(
            is_not_found(Err(VddError::OutcomeUnknown {
                source: io::Error::from(io::ErrorKind::NotFound)
            }))
            .is_err()
        );
    }
    #[test]
    fn dpi_sequence_must_prove_a_change_even_when_windows_remembers_200_percent() {
        assert_eq!(scale_steps(100), &[200]);
        assert_eq!(scale_steps(175), &[200]);
        assert_eq!(scale_steps(200), &[100, 200]);
    }
    #[test]
    fn dpi_readback_requires_a_measured_value_on_the_same_exclusive_source() {
        let expected = spec(15, 1920, 1080);
        let mut current = Observation {
            topology: json!({"driver": [expected], "desktop": [{
                "virtualId": 15, "adapterLow": 20, "adapterHigh": 2, "sourceId": 3,
                "width": 1920, "height": 1080, "refreshHz": 60, "dpiPercent": 200
            }]}),
            ccd: Ok(converged_ccd()),
            ccd_evidence: Value::Null,
            driver_state_read_at_ms: 0,
            desktop_captured_at_ms: 0,
        };
        assert_eq!(owned_scale(&current, &expected).unwrap(), 200);
        current.topology["desktop"][0]["dpiPercent"] = Value::Null;
        assert!(owned_scale(&current, &expected).is_err());
        current.topology["desktop"][0]["dpiPercent"] = json!(100);
        current.topology["desktop"][0]["sourceId"] = json!(4);
        assert!(owned_scale(&current, &expected).is_err());
        current.topology["desktop"][0]["sourceId"] = json!(3);
        let ccd = current.ccd.as_mut().unwrap();
        let mut clone = ccd.paths[0].clone();
        clone.target.virtual_display_id = None;
        clone.target.kind = CcdTargetKind::Physical;
        clone.target.target_id += 1;
        ccd.paths.push(clone);
        assert!(owned_scale(&current, &expected).is_err());
    }
    #[test]
    fn only_an_accepted_dpi_request_may_change_the_target_and_never_other_desktops() {
        let mut original = release_originals();
        original["desktop"].as_array_mut().unwrap().push(json!({
            "virtualId": 2, "deviceName": "another virtual display", "dpiPercent": 150
        }));
        let mut before = original.clone();
        before["desktop"]
            .as_array_mut()
            .unwrap()
            .push(json!({"virtualId": 15, "dpiPercent": 100}));
        let mut after = before.clone();
        after["desktop"][2]["dpiPercent"] = json!(200);
        assert!(!same_topology(&before, &after));
        assert!(untouched(&original, &after, 15).is_ok());
        for index in 0..2 {
            let mut changed = after.clone();
            changed["desktop"][index]["dpiPercent"] = json!(200);
            assert!(untouched(&original, &changed, 15).is_err());
        }
    }
    #[test]
    fn driver_acceptance_alone_does_not_prove_mode_convergence() {
        let requested = spec(15, 1280, 720);
        let mut current = json!({"driver": [requested], "desktop": []});
        assert!(!settled(&current, 15, Some(&spec(15, 1280, 720))).unwrap());
        current["desktop"] =
            json!([{"virtualId": 15, "width": 1280, "height": 720, "refreshHz": 60.0}]);
        assert!(settled(&current, 15, Some(&spec(15, 1280, 720))).unwrap());
        current["desktop"][0]["width"] = json!(1600);
        assert!(!settled(&current, 15, Some(&spec(15, 1280, 720))).unwrap());
    }
    fn release_originals() -> Value {
        json!({"driver": [], "desktop": [{"virtualId": null, "stableId": 100,
            "deviceName": "physical", "adapterLow": 1, "adapterHigh": 0,
            "sourceId": 0, "width": 2560, "height": 1440, "dpiPercent": 100}],
            "ccd": {"available": true, "paths": []}})
    }
    fn release_live() -> Value {
        let mut current = release_originals();
        current["driver"] = json!([spec(15, 1600, 900)]);
        current["desktop"].as_array_mut().unwrap().push(json!({
            "virtualId": 15, "stableId": 200, "deviceName": "owned",
            "adapterLow": 2, "adapterHigh": -1, "sourceId": 0,
            "width": 1600, "height": 900, "dpiPercent": 100}));
        current
    }
    fn release_ghost() -> Value {
        let mut ghost = release_live();
        ghost["driver"] = json!([]);
        ghost["desktop"][1]["virtualId"] = Value::Null;
        ghost
    }
    fn bound_release() -> Value {
        bind_release_identity(&release_originals(), &release_live(), 15, true, None)
            .unwrap()
            .unwrap()
    }
    #[test]
    fn release_requires_ccd_absence_and_rejects_extra_null_id_ccd_ghost() {
        let initial = release_originals();
        let mut pending = initial.clone();
        pending["ccd"] = normalized_ccd(&Ok(converged_ccd()));
        let mut consecutive = 1;
        assert!(!release_observation(&initial, &pending, 15, None, &mut consecutive).unwrap());
        assert_eq!(consecutive, 0);
        assert!(!release_observation(&initial, &initial, 15, None, &mut consecutive).unwrap());
        assert!(release_observation(&initial, &initial, 15, None, &mut consecutive).unwrap());
        pending["ccd"]["paths"][0]["target"]["virtualId"] = Value::Null;
        assert!(release_observation(&initial, &pending, 15, None, &mut consecutive).is_err());
    }

    #[test]
    fn release_requires_complete_ccd_and_unchanged_original_modes() {
        let mut original_ccd = converged_ccd();
        original_ccd.paths[0].target.virtual_display_id = None;
        original_ccd.paths[0].target.kind = CcdTargetKind::Physical;
        let mut initial = release_originals();
        initial["ccd"] = normalized_ccd(&Ok(original_ccd));
        for replacement in [
            Value::Null,
            json!({"available": false}),
            json!({"available": true}),
        ] {
            let mut current = initial.clone();
            current["ccd"] = replacement;
            assert!(release_observation(&initial, &current, 15, None, &mut 0).is_err());
        }
        let mut current = initial.clone();
        current["ccd"]["paths"][0]["targetMode"]["recordFingerprint"] = json!("changed");
        assert!(release_observation(&initial, &current, 15, None, &mut 0).is_err());
    }

    #[test]
    fn release_null_id_ghost_must_disappear_then_two_exact_frames() {
        let identity = bound_release();
        let mut consecutive = 0;
        assert!(
            !release_observation(
                &release_originals(),
                &release_ghost(),
                15,
                Some(&identity),
                &mut consecutive
            )
            .unwrap()
        );
        assert_eq!(consecutive, 0);
        assert!(
            !release_observation(
                &release_originals(),
                &release_originals(),
                15,
                Some(&identity),
                &mut consecutive
            )
            .unwrap()
        );
        assert_eq!(consecutive, 1);
        // A reappearing bound ghost invalidates the first exact frame.
        assert!(
            !release_observation(
                &release_originals(),
                &release_ghost(),
                15,
                Some(&identity),
                &mut consecutive
            )
            .unwrap()
        );
        assert_eq!(consecutive, 0);
        assert!(
            !release_observation(
                &release_originals(),
                &release_originals(),
                15,
                Some(&identity),
                &mut consecutive
            )
            .unwrap()
        );
        assert!(
            release_observation(
                &release_originals(),
                &release_originals(),
                15,
                Some(&identity),
                &mut consecutive
            )
            .unwrap()
        );
    }
    #[test]
    fn release_persistent_ghost_never_converges() {
        let identity = bound_release();
        let mut consecutive = 0;
        for _ in 0..40 {
            assert!(
                !release_observation(
                    &release_originals(),
                    &release_ghost(),
                    15,
                    Some(&identity),
                    &mut consecutive
                )
                .unwrap()
            );
        }
    }
    #[test]
    fn release_physical_or_unrelated_driver_changes_are_always_failures() {
        let identity = bound_release();
        let mut current = release_ghost();
        current["desktop"][0]["dpiPercent"] = json!(125);
        assert!(
            release_observation(&release_originals(), &current, 15, Some(&identity), &mut 0)
                .is_err()
        );
        current = release_ghost();
        current["driver"] = json!([{"id": 14}]);
        assert!(
            release_observation(&release_originals(), &current, 15, Some(&identity), &mut 0)
                .is_err()
        );
    }
    #[test]
    fn release_rejects_unrelated_extra_wrong_or_reassigned_native_identity() {
        let identity = bound_release();
        for (key, replacement) in [
            ("stableId", json!(201)),
            ("deviceName", json!("other")),
            ("adapterLow", json!(3)),
            ("adapterHigh", json!(0)),
            ("sourceId", json!(1)),
            ("virtualId", json!(14)),
        ] {
            let mut current = release_ghost();
            current["desktop"][1][key] = replacement;
            assert!(
                release_observation(&release_originals(), &current, 15, Some(&identity), &mut 0)
                    .is_err(),
                "accepted changed {key}"
            );
        }
        let mut current = release_ghost();
        current["desktop"]
            .as_array_mut()
            .unwrap()
            .push(json!({"virtualId": null,
            "stableId": 300, "deviceName": "unrelated", "adapterLow": 3,
            "adapterHigh": 0, "sourceId": 2}));
        assert!(
            release_observation(&release_originals(), &current, 15, Some(&identity), &mut 0)
                .is_err()
        );
    }
    #[test]
    fn release_rejects_duplicate_native_identity_and_missing_fields() {
        let identity = bound_release();
        let mut current = release_ghost();
        let duplicate = current["desktop"][1].clone();
        current["desktop"].as_array_mut().unwrap().push(duplicate);
        assert!(
            release_observation(&release_originals(), &current, 15, Some(&identity), &mut 0)
                .is_err()
        );
        for key in [
            "stableId",
            "deviceName",
            "adapterLow",
            "adapterHigh",
            "sourceId",
        ] {
            current = release_live();
            current["desktop"][1].as_object_mut().unwrap().remove(key);
            assert!(
                bind_release_identity(&release_originals(), &current, 15, true, None).is_err(),
                "accepted missing {key}"
            );
        }
        current = release_live();
        current["desktop"][1]["stableId"] = json!(100);
        assert!(bind_release_identity(&release_originals(), &current, 15, true, None).is_err());
    }
    #[test]
    fn release_binding_requires_confirmed_owner_and_unique_virtual_id() {
        assert!(
            bind_release_identity(&release_originals(), &release_live(), 15, false, None).is_err()
        );
        let mut current = release_live();
        let mut duplicate = current["desktop"][1].clone();
        duplicate["stableId"] = json!(300);
        duplicate["deviceName"] = json!("another");
        duplicate["adapterLow"] = json!(3);
        current["desktop"].as_array_mut().unwrap().push(duplicate);
        assert!(bind_release_identity(&release_originals(), &current, 15, true, None).is_err());
    }
    #[test]
    fn release_reservation_only_and_normal_release_require_two_exact_frames() {
        let reservation = json!({"driver": [], "desktop": release_originals()["desktop"],
            "ccd": {"available": true, "paths": []}});
        let identity =
            bind_release_identity(&release_originals(), &reservation, 15, true, None).unwrap();
        assert!(identity.is_none());
        let mut consecutive = 0;
        assert!(
            !release_observation(
                &release_originals(),
                &reservation,
                15,
                None,
                &mut consecutive
            )
            .unwrap()
        );
        assert!(
            release_observation(
                &release_originals(),
                &reservation,
                15,
                None,
                &mut consecutive
            )
            .unwrap()
        );
        assert!(
            bind_release_identity(&release_originals(), &release_ghost(), 15, false, None).is_err()
        );
        let identity = bound_release();
        consecutive = 0;
        assert!(
            !release_observation(
                &release_originals(),
                &release_originals(),
                15,
                Some(&identity),
                &mut consecutive
            )
            .unwrap()
        );
        assert!(
            release_observation(
                &release_originals(),
                &release_originals(),
                15,
                Some(&identity),
                &mut consecutive
            )
            .unwrap()
        );
    }
    #[test]
    fn release_observation_or_persistence_failure_never_suppresses_scoped_cleanup() {
        for error in [
            "snapshot failed",
            "owner verify failed",
            "persist failed",
            "corrupt saved identity",
        ] {
            let mut releases = 0;
            let result = release_after_binding::<()>(Err(error.into()), || {
                releases += 1;
                Ok(())
            });
            assert_eq!(releases, 1);
            assert_eq!(result.unwrap_err(), error);
        }
        let result = release_after_binding::<()>(Err("binding failed".into()), || {
            Err("release failed".into())
        });
        assert_eq!(result.unwrap_err(), "release failed");
    }
    #[test]
    fn release_retry_record_binds_schema_owner_id_baseline_and_full_identity() {
        let journal = json!({"owner": "0123456789abcdef0123456789abcdef", "id": 15,
            "baseline": release_originals()});
        let record = json!({"schema": "snug-release-identity-v1", "owner": journal["owner"],
            "id": 15, "baseline": release_originals(), "identity": bound_release()});
        let identity = validate_release_record(&journal, &record).unwrap();
        assert_eq!(
            bind_release_identity(
                &release_originals(),
                &release_ghost(),
                15,
                false,
                Some(&identity)
            )
            .unwrap(),
            Some(identity.clone())
        );
        assert_eq!(
            bind_release_identity(
                &release_originals(),
                &release_originals(),
                15,
                false,
                Some(&identity)
            )
            .unwrap(),
            Some(identity)
        );
        for (key, bad) in [
            ("schema", json!("wrong")),
            ("owner", json!("foreign")),
            ("id", json!(14)),
            ("baseline", json!({"driver":[],"desktop":[]})),
            ("identity", json!({"stableId":200})),
        ] {
            let mut corrupted = record.clone();
            corrupted[key] = bad;
            assert!(
                validate_release_record(&journal, &corrupted).is_err(),
                "accepted corrupt {key}"
            );
        }
    }
    #[test]
    fn recovery_owner_is_strictly_validated() {
        assert!(valid_owner("0123456789abcdef0123456789abcdef"));
        assert!(!valid_owner("0123456789abcdef0123456789abcdeg"));
        assert!(!valid_owner("short"));
    }
}
