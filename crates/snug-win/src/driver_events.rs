//! Read-only access to Snug's virtual display driver events.

use serde::Serialize;
use windows::Win32::Foundation::{
    ERROR_INSUFFICIENT_BUFFER, ERROR_NO_MORE_ITEMS, FILETIME, SYSTEMTIME,
};
use windows::Win32::System::EventLog::{
    EVT_HANDLE, EvtClose, EvtNext, EvtQuery, EvtQueryChannelPath, EvtQueryReverseDirection,
    EvtRender, EvtRenderEventXml,
};
use windows::Win32::System::Time::FileTimeToSystemTime;
use windows::core::{HRESULT, PCWSTR, w};

const MAX_RECORDS: usize = 500;
const MAX_XML_BYTES: usize = 1024 * 1024;
const MAX_EVENT_BUFFER_BYTES: u32 = 128 * 1024;
const EVENT_READ_TIMEOUT_MS: u32 = 1_000;

#[derive(Debug, Serialize)]
pub struct DriverEvents {
    /// Retained event XML in Windows event log order, oldest first.
    pub records: Vec<String>,
    /// Older or oversized records were omitted due to the capture limits.
    pub truncated: bool,
}

struct EventHandle(EVT_HANDLE);

impl Drop for EventHandle {
    fn drop(&mut self) {
        let _ = unsafe { EvtClose(self.0) };
    }
}

/// Read events from the local System log for the inclusive Unix-millisecond window.
pub fn read_driver_events(start_ms: u64, end_ms: u64) -> Result<DriverEvents, String> {
    if start_ms > end_ms {
        return Err("driver event window ends before it starts".into());
    }
    let end_exclusive = end_ms
        .checked_add(1)
        .ok_or("invalid driver event end time")?;
    let start = utc_timestamp(start_ms)?;
    let end = utc_timestamp(end_exclusive)?;
    let query = crate::wide::to_wide(&format!(
        "*[System[Provider[@Name='VirtualDisplayDriver'] and \
         TimeCreated[@SystemTime >= '{start}' and @SystemTime < '{end}']]]"
    ));
    let result = EventHandle(
        unsafe {
            EvtQuery(
                None,
                w!("System"),
                PCWSTR(query.as_ptr()),
                EvtQueryChannelPath.0 | EvtQueryReverseDirection.0,
            )
        }
        .map_err(|error| format!("EvtQuery System/VirtualDisplayDriver: {error}"))?,
    );

    let mut capture = DriverEvents {
        records: Vec::new(),
        truncated: false,
    };
    let mut xml_bytes = 0;
    for index in 0..=MAX_RECORDS {
        let mut raw = [0];
        let mut returned = 0;
        if let Err(error) =
            unsafe { EvtNext(result.0, &mut raw, EVENT_READ_TIMEOUT_MS, 0, &mut returned) }
        {
            if error.code() == HRESULT::from_win32(ERROR_NO_MORE_ITEMS.0) {
                break;
            }
            return Err(format!("EvtNext System/VirtualDisplayDriver: {error}"));
        }
        if returned != 1 {
            return Err("EvtNext returned no event handle".into());
        }
        let event = EventHandle(EVT_HANDLE(raw[0]));
        if index == MAX_RECORDS {
            capture.truncated = true;
            break;
        }
        let Some(xml) = render_xml(&event)? else {
            capture.truncated = true;
            continue;
        };
        xml_bytes += xml.len();
        if xml_bytes > MAX_XML_BYTES {
            capture.truncated = true;
            break;
        }
        capture.records.push(xml);
    }
    capture.records.reverse();
    Ok(capture)
}

fn render_xml(event: &EventHandle) -> Result<Option<String>, String> {
    let mut used = 0;
    let mut properties = 0;
    let render = unsafe {
        EvtRender(
            None,
            event.0,
            EvtRenderEventXml.0,
            0,
            None,
            &mut used,
            &mut properties,
        )
    };
    match render {
        Err(error) if error.code() == HRESULT::from_win32(ERROR_INSUFFICIENT_BUFFER.0) => {}
        Err(error) => return Err(format!("EvtRender buffer size: {error}")),
        Ok(()) => return Err("EvtRender did not size the XML buffer".into()),
    }
    if used > MAX_EVENT_BUFFER_BYTES {
        return Ok(None);
    }

    let mut buffer = vec![0u16; used.div_ceil(2) as usize];
    unsafe {
        EvtRender(
            None,
            event.0,
            EvtRenderEventXml.0,
            used,
            Some(buffer.as_mut_ptr().cast()),
            &mut used,
            &mut properties,
        )
    }
    .map_err(|error| format!("EvtRender event XML: {error}"))?;
    Ok(Some(crate::wide::from_wide(&buffer)))
}

fn utc_timestamp(unix_ms: u64) -> Result<String, String> {
    // Windows FILETIME counts 100 ns ticks since 1601-01-01 UTC.
    const UNIX_EPOCH_FILETIME: u64 = 116_444_736_000_000_000;
    let ticks = unix_ms
        .checked_mul(10_000)
        .and_then(|ticks| ticks.checked_add(UNIX_EPOCH_FILETIME))
        .ok_or("driver event timestamp is out of range")?;
    let file_time = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    unsafe { FileTimeToSystemTime(&file_time, &mut utc) }
        .map_err(|error| format!("FileTimeToSystemTime: {error}"))?;
    let SYSTEMTIME {
        wYear,
        wMonth,
        wDay,
        wHour,
        wMinute,
        wSecond,
        wMilliseconds,
        ..
    } = utc;
    if wYear > 9_999 {
        return Err("driver event timestamp is out of range".into());
    }
    Ok(format!(
        "{wYear:04}-{wMonth:02}-{wDay:02}T{wHour:02}:{wMinute:02}:{wSecond:02}.{wMilliseconds:03}Z"
    ))
}
