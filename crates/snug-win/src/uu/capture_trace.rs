//! Real-time Windows desktop duplication events. The provider's hAdapter is an opaque
//! handle, so a VidPnSourceId can select a screen only when exactly one active CCD path matches.
use snug_core::session::UuCaptureEvidence;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use windows::Win32::System::Diagnostics::Etw::*;
use windows::core::{GUID, PCWSTR, PWSTR};

use super::capture_feed::{FILETIME_EPOCH_TICKS, ServerGeneration, server_generation, utc_ticks};

const DXGKRNL: GUID = GUID::from_u128(0x802ec45a_1e99_4b83_9920_87c98277ba9d);
const SECOND: u64 = 10_000_000;
const CREATE: u16 = 1073;
const FRAME: u16 = 1074;
const DESTROY: u16 = 1078;

#[derive(Default)]
struct Context {
    source: Option<u32>,
    binding: Option<(u32, [u8; 32])>,
    last_frame: Option<u64>,
}
#[derive(Default)]
struct Inventory {
    contexts: HashMap<u64, Context>,
    observed_since: u64,
    first_event: u64,
    last_event: u64,
    last_destroy: Option<u64>,
    partial: bool,
    invalid: bool,
}

impl Inventory {
    fn record(&mut self, event: u16, context: u64, source: Option<u32>, time: u64) {
        if time < self.last_event || context == 0 {
            self.invalid = true;
            return;
        }
        if self.first_event == 0 {
            self.first_event = time;
        }
        self.last_event = time;
        if self.contexts.len() >= 64 && !self.contexts.contains_key(&context) {
            self.invalid = true;
            return;
        }
        match event {
            CREATE => {
                if self
                    .contexts
                    .insert(
                        context,
                        Context {
                            source,
                            ..Default::default()
                        },
                    )
                    .is_some()
                {
                    self.partial = true;
                }
                self.last_destroy = None;
            }
            FRAME => {
                if !self.contexts.contains_key(&context) {
                    self.partial = true;
                }
                self.contexts.entry(context).or_default().last_frame = Some(time);
                self.last_destroy = None;
            }
            DESTROY => {
                if self.contexts.remove(&context).is_none() {
                    self.partial = true;
                }
                self.last_destroy = Some(time);
            }
            _ => {}
        }
    }

    fn reading(
        &self,
        server: ServerGeneration,
        start: u64,
        now: u64,
    ) -> (UuCaptureEvidence, Option<u32>) {
        let unknown = (UuCaptureEvidence::Unknown, None);
        let start = start.max(self.observed_since);
        if self.invalid || self.first_event < server.created || self.last_event > now {
            return unknown;
        }
        if self.contexts.is_empty()
            && self.last_destroy.is_some()
            && !self.partial
            && start < server.created
        {
            let age = now - self.last_event;
            if age < 3 * SECOND {
                return (
                    UuCaptureEvidence::Rebuilding {
                        generation: server.created,
                    },
                    None,
                );
            }
            if age < 12 * SECOND {
                return (
                    UuCaptureEvidence::Stopped {
                        generation: server.created,
                    },
                    None,
                );
            }
        }
        let has_frames = self
            .contexts
            .values()
            .any(|c| c.last_frame.is_some_and(|f| now - f <= 3 * SECOND));
        if !has_frames {
            return unknown;
        }
        let mut sources = self.contexts.values().map(|c| c.source);
        let source = sources.next().flatten().filter(|&id| {
            !self.partial && start < server.created && sources.all(|other| other == Some(id))
        });
        (
            UuCaptureEvidence::Active {
                generation: server.created,
            },
            source,
        )
    }
}

#[derive(Default)]
struct Consumer {
    by_pid: HashMap<u32, Inventory>,
    // A newly tracked PID may have lost events while all slots were occupied.
    lost_through: u64,
    ended: bool,
}

impl Consumer {
    fn for_event(&mut self, pid: u32) -> Option<&mut Inventory> {
        if !self.by_pid.contains_key(&pid) && self.by_pid.len() >= 8 {
            self.lost_through = self.lost_through.max(utc_ticks().unwrap_or(u64::MAX));
            return None;
        }
        Some(self.by_pid.entry(pid).or_insert_with(|| Inventory {
            observed_since: self.lost_through,
            ..Default::default()
        }))
    }

    fn for_server(&mut self, server: ServerGeneration, now: u64) -> &mut Inventory {
        if !self.by_pid.contains_key(&server.pid) && self.by_pid.len() >= 8 {
            self.by_pid.clear();
            self.lost_through = self.lost_through.max(now);
        }
        let inv = self.by_pid.entry(server.pid).or_insert_with(|| Inventory {
            observed_since: self.lost_through,
            ..Default::default()
        });
        if inv.first_event != 0 && inv.first_event < server.created {
            // Discard mixed generations. New frames can show activity, but their
            // source and a complete stop require an uninterrupted lifecycle.
            *inv = Inventory {
                partial: true,
                ..Default::default()
            };
        }
        inv
    }
}

unsafe extern "system" fn event(record: *mut EVENT_RECORD) {
    let Some(event) = (unsafe { record.as_ref() }) else {
        return;
    };
    let header = &event.EventHeader;
    let id = header.EventDescriptor.Id;
    if header.ProviderId != DXGKRNL
        || !matches!(id, CREATE | FRAME | DESTROY)
        || event.UserContext.is_null()
    {
        return;
    }
    let Some(shared) = (unsafe { event.UserContext.cast::<Mutex<Consumer>>().as_ref() }) else {
        return;
    };
    let Ok(mut state) = shared.lock() else { return };
    let Some(inventory) = state.for_event(header.ProcessId) else {
        return;
    };
    if header.EventDescriptor.Version != 0 || event.UserData.is_null() {
        inventory.invalid = true;
        return;
    }
    let bytes = unsafe {
        std::slice::from_raw_parts(event.UserData.cast::<u8>(), event.UserDataLength as usize)
    };
    let width = match u32::from(header.Flags)
        & (EVENT_HEADER_FLAG_32_BIT_HEADER | EVENT_HEADER_FLAG_64_BIT_HEADER)
    {
        EVENT_HEADER_FLAG_32_BIT_HEADER => 4,
        EVENT_HEADER_FLAG_64_BIT_HEADER => 8,
        _ => {
            inventory.invalid = true;
            return;
        }
    };
    let read32 = |offset| {
        bytes
            .get(offset..offset + 4)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes)
    };
    let context = match width {
        4 => read32(0).map(u64::from),
        _ => bytes
            .get(..8)
            .and_then(|b| b.try_into().ok())
            .map(u64::from_le_bytes),
    };
    let source = (id == CREATE).then(|| read32(width * 2)).flatten();
    if context.is_none() || id == CREATE && (source.is_none() || bytes.len() != width * 2 + 8) {
        inventory.invalid = true;
        return;
    }
    let Some(time) = u64::try_from(header.TimeStamp)
        .ok()
        .and_then(|v| FILETIME_EPOCH_TICKS.checked_add(v))
    else {
        inventory.invalid = true;
        return;
    };
    let context = context.unwrap_or_default();
    inventory.record(id, context, source, time);
    if id == CREATE
        && let Some(item) = inventory.contexts.get_mut(&context)
    {
        item.binding = source.and_then(crate::display::capture_display_binding);
    }
}

#[repr(C)]
struct Properties {
    props: EVENT_TRACE_PROPERTIES,
    logger_name: [u16; 128],
}
impl Properties {
    fn new() -> Self {
        let mut p = Self {
            props: Default::default(),
            logger_name: [0; 128],
        };
        p.props.Wnode.BufferSize = std::mem::size_of::<Self>() as u32;
        p.props.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        p.props.Wnode.ClientContext = 1; // QPC; ProcessTrace converts timestamps to FILETIME.
        p.props.LogFileMode = EVENT_TRACE_REAL_TIME_MODE | EVENT_TRACE_NO_PER_PROCESSOR_BUFFERING;
        p.props.BufferSize = 16;
        p.props.MinimumBuffers = 4;
        p.props.MaximumBuffers = 16;
        p.props.FlushTimer = 1;
        p.props.LoggerNameOffset = std::mem::size_of::<EVENT_TRACE_PROPERTIES>() as u32;
        p
    }
}

pub(crate) struct CaptureTrace {
    session: CONTROLTRACE_HANDLE,
    thread: Option<JoinHandle<()>>,
    consumer: Arc<Mutex<Consumer>>,
    started: u64,
}

impl CaptureTrace {
    pub(crate) fn open() -> Result<Self, String> {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let serial = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name: Vec<_> = format!("Snug-UU-{}-{serial}", std::process::id())
            .encode_utf16()
            .chain([0])
            .collect();
        let mut properties = Properties::new();
        let mut session = CONTROLTRACE_HANDLE::default();
        unsafe { StartTraceW(&mut session, PCWSTR(name.as_ptr()), &mut properties.props) }
            .ok()
            .map_err(|e| e.to_string())?;
        let mut trace = Self {
            session,
            thread: None,
            consumer: Default::default(),
            started: u64::MAX,
        };
        // The Microsoft manifest describes only these three events. Ask ETW to filter at source.
        #[repr(C)]
        struct EventIds {
            include: u8,
            reserved: u8,
            count: u16,
            ids: [u16; 3],
        }
        let ids = EventIds {
            include: 1,
            reserved: 0,
            count: 3,
            ids: [CREATE, FRAME, DESTROY],
        };
        let image: Vec<u16> = "GameViewerServer.exe".encode_utf16().chain([0]).collect();
        let mut filters = [
            EVENT_FILTER_DESCRIPTOR {
                Ptr: (&ids as *const EventIds) as u64,
                Size: std::mem::size_of::<EventIds>() as u32,
                Type: EVENT_FILTER_TYPE_EVENT_ID,
            },
            EVENT_FILTER_DESCRIPTOR {
                Ptr: image.as_ptr() as u64,
                Size: (image.len() * 2) as u32,
                Type: EVENT_FILTER_TYPE_EXECUTABLE_NAME,
            },
        ];
        let params = ENABLE_TRACE_PARAMETERS {
            Version: ENABLE_TRACE_PARAMETERS_VERSION_2,
            EnableFilterDesc: filters.as_mut_ptr(),
            FilterDescCount: filters.len() as u32,
            ..Default::default()
        };
        unsafe {
            EnableTraceEx2(
                session,
                &DXGKRNL,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
                TRACE_LEVEL_VERBOSE as u8,
                1,
                0,
                1500,
                Some(&params),
            )
        }
        .ok()
        .map_err(|e| e.to_string())?;
        trace.started = utc_ticks().ok_or("Windows 时间不可用")?;
        let shared = trace.consumer.clone();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        trace.thread = Some(
            std::thread::Builder::new()
                .name("snug-uu-capture".into())
                .spawn(move || {
                    let mut name = name;
                    let mut logger = EVENT_TRACE_LOGFILEW::default();
                    logger.LoggerName = PWSTR(name.as_mut_ptr());
                    logger.Anonymous1.ProcessTraceMode =
                        PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
                    logger.Anonymous2.EventRecordCallback = Some(event);
                    logger.Context = Arc::as_ptr(&shared).cast_mut().cast();
                    let handle = unsafe { OpenTraceW(&mut logger) };
                    let valid = handle.Value != usize::MAX as u64 && handle.Value != u64::MAX;
                    let _ = tx.send(valid);
                    if valid {
                        unsafe {
                            let _ = ProcessTrace(&[handle], None, None);
                            let _ = CloseTrace(handle);
                        }
                    }
                    if let Ok(mut consumer) = shared.lock() {
                        consumer.ended = true;
                    }
                })
                .map_err(|e| e.to_string())?,
        );
        if rx.recv().ok() != Some(true) {
            return Err("无法读取实时 ETW 会话".into());
        }
        Ok(trace)
    }

    pub(crate) fn sample(&self, pid: Option<i32>) -> (UuCaptureEvidence, Option<u32>) {
        let unknown = (UuCaptureEvidence::Unknown, None);
        let Some(server) = pid.and_then(server_generation) else {
            return unknown;
        };
        let mut props = Properties::new();
        let status = unsafe {
            ControlTraceW(
                self.session,
                PCWSTR::null(),
                &mut props.props,
                EVENT_TRACE_CONTROL_QUERY,
            )
        };
        if status.is_err() || props.props.EventsLost != 0 || props.props.RealTimeBuffersLost != 0 {
            return unknown;
        }
        let Ok(mut state) = self.consumer.lock() else {
            return unknown;
        };
        if state.ended {
            return unknown;
        }
        let Some(now) = utc_ticks() else {
            return unknown;
        };
        let inv = state.for_server(server, now);
        let (evidence, source) = inv.reading(server, self.started, now);
        let bound = inv.contexts.values().next().and_then(|c| c.binding);
        let consistent = bound.is_some() && inv.contexts.values().all(|c| c.binding == bound);
        drop(state);
        let current = if consistent {
            source.and_then(crate::display::capture_display_binding)
        } else {
            None
        };
        if consistent
            && source.is_some()
            && current != bound
            && let Ok(mut state) = self.consumer.lock()
            && let Some(inv) = state.by_pid.get_mut(&server.pid)
        {
            for context in inv.contexts.values_mut().filter(|c| c.binding == bound) {
                context.binding = None;
            }
        }
        (evidence, current.filter(|b| Some(*b) == bound).map(|b| b.0))
    }
}

impl Drop for CaptureTrace {
    fn drop(&mut self) {
        let mut p = Properties::new();
        let _ = unsafe {
            ControlTraceW(
                self.session,
                PCWSTR::null(),
                &mut p.props,
                EVENT_TRACE_CONTROL_STOP,
            )
        };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_candidate_list_still_tracks_the_verified_server_without_inventing_a_stop() {
        let mut consumer = Consumer::default();
        for pid in 1..=8 {
            consumer
                .for_event(pid)
                .unwrap()
                .record(CREATE, 9, Some(3), SECOND);
        }
        let server = ServerGeneration {
            pid: 9,
            created: SECOND,
        };
        assert!(consumer.for_event(server.pid).is_none());
        let inv = consumer.for_server(server, 2 * SECOND);
        inv.record(CREATE, 9, Some(3), 3 * SECOND);
        inv.record(FRAME, 9, None, 4 * SECOND);
        assert_eq!(
            inv.reading(server, 0, 4 * SECOND),
            (UuCaptureEvidence::Active { generation: SECOND }, None)
        );
        inv.record(DESTROY, 9, None, 5 * SECOND);
        assert_eq!(
            inv.reading(server, 0, 10 * SECOND).0,
            UuCaptureEvidence::Unknown
        );
        assert!(!consumer.ended);
        assert!(consumer.by_pid.len() <= 8);
    }

    #[test]
    fn a_recycled_pid_requires_fresh_frames_and_cannot_prove_a_complete_stop() {
        let mut consumer = Consumer::default();
        consumer
            .for_event(17)
            .unwrap()
            .record(FRAME, 7, None, SECOND);
        let server = ServerGeneration {
            pid: 17,
            created: 2 * SECOND,
        };
        let inv = consumer.for_server(server, 3 * SECOND);
        assert_eq!(
            inv.reading(server, 0, 3 * SECOND).0,
            UuCaptureEvidence::Unknown
        );
        inv.record(FRAME, 8, None, 4 * SECOND);
        assert_eq!(
            inv.reading(server, 0, 4 * SECOND),
            (
                UuCaptureEvidence::Active {
                    generation: 2 * SECOND
                },
                None
            )
        );
        inv.record(DESTROY, 8, None, 5 * SECOND);
        assert_eq!(
            inv.reading(server, 0, 10 * SECOND).0,
            UuCaptureEvidence::Unknown
        );
    }
    #[test]
    #[ignore = "requires a Windows token with ETW real-time session rights"]
    fn local_etw_session_opens_and_releases_its_logger() {
        let trace = CaptureTrace::open().expect("create and open real-time ETW consumer");
        let mut props = Properties::new();
        unsafe {
            ControlTraceW(
                trace.session,
                PCWSTR::null(),
                &mut props.props,
                EVENT_TRACE_CONTROL_QUERY,
            )
        }
        .ok()
        .unwrap();
        drop(trace);
    }

    #[test]
    fn only_live_unambiguous_frames_select_a_source_and_only_a_complete_lifecycle_can_stop() {
        let s = ServerGeneration {
            pid: 17,
            created: SECOND,
        };
        let mut i = Inventory::default();
        i.record(CREATE, 11, Some(3), 2 * SECOND);
        assert_eq!(
            i.reading(s, 0, 2 * SECOND),
            (UuCaptureEvidence::Unknown, None)
        );
        i.record(FRAME, 11, None, 3 * SECOND);
        assert_eq!(
            i.reading(s, 0, 3 * SECOND),
            (UuCaptureEvidence::Active { generation: SECOND }, Some(3))
        );
        i.record(CREATE, 12, Some(7), 4 * SECOND);
        assert_eq!(i.reading(s, 0, 4 * SECOND).1, None);
        i.record(DESTROY, 11, None, 5 * SECOND);
        i.record(DESTROY, 12, None, 5 * SECOND);
        assert_eq!(
            i.reading(s, 0, 6 * SECOND).0,
            UuCaptureEvidence::Rebuilding { generation: SECOND }
        );
        assert_eq!(
            i.reading(s, 0, 9 * SECOND).0,
            UuCaptureEvidence::Stopped { generation: SECOND }
        );
        assert_eq!(
            i.reading(s, 2 * SECOND, 9 * SECOND).0,
            UuCaptureEvidence::Unknown
        );
        i.record(FRAME, 31, None, 10 * SECOND);
        assert_eq!(i.reading(s, 0, 10 * SECOND).1, None);
        assert_eq!(i.reading(s, 0, 14 * SECOND).0, UuCaptureEvidence::Unknown);
        i.record(DESTROY, 31, None, 15 * SECOND);
        assert_eq!(i.reading(s, 0, 20 * SECOND).0, UuCaptureEvidence::Unknown);
    }
}
