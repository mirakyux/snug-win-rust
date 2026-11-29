//! Read-only correlation data. None of these helpers owns monitor state or writes displays.
use std::{
    cell::Cell,
    fmt,
    sync::{
        atomic::{AtomicU64, Ordering},
        OnceLock,
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};

static NEXT_SEQUENCE: AtomicU64 = AtomicU64::new(1);
static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);
static EPOCH: OnceLock<(Option<u128>, Instant)> = OnceLock::new();
thread_local! {
    static SYNC_REQUEST: Cell<u64> = const { Cell::new(0) };
}

fn unix_nanos() -> Option<u128> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|value| value.as_nanos())
}

/// Zero means no synchronous IPC request is known on this thread. Never hold this across await.
pub fn with_request<T>(request: u64, operation: impl FnOnce() -> T) -> T {
    struct Restore(u64);
    impl Drop for Restore {
        fn drop(&mut self) {
            SYNC_REQUEST.with(|current| current.set(self.0));
        }
    }
    let previous = SYNC_REQUEST.with(|current| current.replace(request));
    let _restore = Restore(previous);
    operation()
}

pub fn record(event: &str, details: fmt::Arguments<'_>) -> u64 {
    let sequence = NEXT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let epoch = EPOCH.get_or_init(|| (unix_nanos(), Instant::now()));
    let unix_ms = unix_nanos().map(|value| value / 1_000_000);
    let request = SYNC_REQUEST.with(Cell::get);
    // Sequence orders log emission attempts, not completion/causality across threads.
    log::info!(target: "snug_driver_diag",
        "snug_driver_diag event={event} pid={} epoch_unix_ns={:?} seq={sequence} unix_ms={unix_ms:?} mono_us={} sync_request_seq={request} {details}",
        std::process::id(), epoch.0, epoch.1.elapsed().as_micros());
    sequence
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonitorIdentity {
    pub connector: u32,
    pub generation: u64,
    pub configured_by_request: u64,
}
impl MonitorIdentity {
    pub fn new(connector: u32) -> Self {
        Self {
            connector,
            generation: NEXT_GENERATION.fetch_add(1, Ordering::Relaxed),
            configured_by_request: SYNC_REQUEST.with(Cell::get),
        }
    }
}
impl fmt::Display for MonitorIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "connector={} generation={} configured_by_request={}",
            self.connector, self.generation, self.configured_by_request
        )
    }
}

pub struct OptionalIdentity(pub Option<MonitorIdentity>);
impl fmt::Display for OptionalIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(identity) => fmt::Display::fmt(&identity, f),
            None => f.write_str(
                "connector=unavailable generation=unavailable configured_by_request=unavailable",
            ),
        }
    }
}

/// Native additional signal word: 16-bit standard, 6-bit divider, 10 reserved bits.
pub const fn signal_word_fields(word: u32) -> (u32, u32, u32) {
    (word & 0xffff, (word >> 16) & 0x3f, word >> 22)
}

/// Check slice shape before touching the native array; validity still relies on IddCx's contract.
/// The driver supports 16 monitors, so anomalous counts cannot produce unbounded logs.
pub fn path_log_count(count: u32, paths_is_null: bool, path_size: usize) -> Option<usize> {
    if count == 0 {
        return Some(0);
    }
    if paths_is_null || path_size == 0 {
        return None;
    }
    let count = usize::try_from(count).ok()?;
    if count.checked_mul(path_size)? > isize::MAX as usize {
        return None;
    }
    Some(count.min(16))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_paths_allow_null_but_nonzero_paths_do_not() {
        assert_eq!(path_log_count(0, true, 80), Some(0));
        assert_eq!(path_log_count(1, true, 80), None);
        assert_eq!(path_log_count(1, false, 0), None);
        assert_eq!(path_log_count(2, false, usize::MAX), None);
        assert_eq!(path_log_count(32, false, 80), Some(16));
    }

    #[test]
    fn raw_signal_word_keeps_divider_and_reserved_bits_distinct() {
        assert_eq!(signal_word_fields(0), (0, 0, 0));
        assert_eq!(signal_word_fields(0xffff_ffff), (65535, 63, 1023));
        assert_eq!(signal_word_fields(0x0025_1234), (0x1234, 37, 0));
    }

    #[test]
    fn request_scope_is_nested_and_restored_after_unwind() {
        assert_eq!(SYNC_REQUEST.with(Cell::get), 0);
        with_request(17, || {
            assert_eq!(MonitorIdentity::new(3).configured_by_request, 17);
            let _ = std::panic::catch_unwind(|| with_request(29, || panic!("test unwind")));
            assert_eq!(SYNC_REQUEST.with(Cell::get), 17);
        });
        assert_eq!(SYNC_REQUEST.with(Cell::get), 0);
    }

    #[test]
    fn reused_connector_receives_a_new_generation() {
        let first = MonitorIdentity::new(4);
        let second = MonitorIdentity::new(4);
        assert_eq!(first.connector, second.connector);
        assert_ne!(first.generation, second.generation);
        assert_ne!(first.generation, 0);
    }
}
