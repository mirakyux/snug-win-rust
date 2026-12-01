//! Query the focused control's editability on an MTA thread. A slow provider must
//! never stall the desktop lane or leave a stale edit result attached to a new window.
use super::{Uia, with_thread_uia};
use snug_core::windows::WindowKey;
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::{
    IUIAutomationTextPattern, IUIAutomationValuePattern, UIA_DocumentControlTypeId,
    UIA_EditControlTypeId, UIA_IsReadOnlyAttributeId, UIA_TextPatternId, UIA_ValuePatternId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId,
};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Focus {
    root: WindowKey,
    child: u64,
}

impl Focus {
    fn still_current(self) -> bool {
        let root = HWND(self.root.handle as usize as *mut _);
        let mut pid = 0;
        let mut info = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            let thread = GetWindowThreadProcessId(root, Some(&mut pid));
            GetForegroundWindow() == root
                && pid == self.root.pid as u32
                && thread != 0
                && GetGUIThreadInfo(thread, &mut info).is_ok()
                && info.hwndFocus.0 as u64 == self.child
        }
    }
}

impl Uia {
    fn edit_focus(&self, focus: Focus) -> Option<bool> {
        let root = self.root(focus.root.handle)?;
        unsafe {
            let element = self.automation.GetFocusedElement().ok()?;
            if !element.CurrentHasKeyboardFocus().ok()?.as_bool()
                || !element.CurrentIsEnabled().ok()?.as_bool()
            {
                return Some(false);
            }
            let kind = element.CurrentControlType().ok()?;
            if kind != UIA_EditControlTypeId && kind != UIA_DocumentControlTypeId {
                return Some(false);
            }
            let writable = if let Ok(value) =
                element.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            {
                !value.CurrentIsReadOnly().ok()?.as_bool()
            } else {
                // A document (including contenteditable) can contain mixed read-only and editable
                // ranges. Require a single selection/caret explicitly reporting writable text.
                let text = element
                    .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                    .ok()?;
                let ranges = text.GetSelection().ok()?;
                if ranges.Length().ok()? != 1 {
                    return Some(false);
                }
                let range = ranges.GetElement(0).ok()?;
                let readonly = range.GetAttributeValue(UIA_IsReadOnlyAttributeId).ok()?;
                explicit_writable_attribute(&readonly)
            };
            if !writable {
                return Some(false);
            }
            // Browser renderers can run in another process and elements may have no HWND.
            // Walk until the exact placed window's UIA element is found.
            let mut node = element.clone();
            for _ in 0..64 {
                if self
                    .automation
                    .CompareElements(&node, &root.element)
                    .ok()?
                    .as_bool()
                {
                    let latest = self.automation.GetFocusedElement().ok()?;
                    return Some(
                        self.automation
                            .CompareElements(&latest, &element)
                            .ok()?
                            .as_bool()
                            && focus.still_current(),
                    );
                }
                node = self.walker.GetParentElement(&node).ok()?;
            }
            Some(false)
        }
    }
}

fn explicit_writable_attribute(value: &windows::Win32::System::Variant::VARIANT) -> bool {
    use windows::Win32::System::Variant::VT_BOOL;
    (unsafe { value.Anonymous.Anonymous.vt == VT_BOOL }) && bool::try_from(value).ok() == Some(false)
}

const FRESH: Duration = Duration::from_secs(2);
type Request = (Focus, Instant);

struct FocusWorker {
    requests: mpsc::SyncSender<Request>,
    result: Arc<Mutex<Option<(Request, bool)>>>,
}

impl FocusWorker {
    fn start(query: impl Fn(Focus) -> bool + Send + 'static) -> Option<Self> {
        let (requests, receive) = mpsc::sync_channel::<Request>(1);
        let result = Arc::new(Mutex::new(None));
        let completed = Arc::clone(&result);
        std::thread::Builder::new()
            .name("snug-edit-focus".into())
            .spawn(move || {
                while let Ok(request) = receive.recv() {
                    if request.1.elapsed() > FRESH {
                        continue;
                    }
                    let writable = query(request.0);
                    if let Ok(mut slot) = completed.lock() {
                        *slot = Some((request, writable));
                    }
                }
            })
            .ok()?;
        Some(Self { requests, result })
    }

    fn sample(&self, focus: Focus) -> bool {
        let _ = self.requests.try_send((focus, Instant::now()));
        self.result
            .try_lock()
            .ok()
            .and_then(|slot| *slot)
            .is_some_and(|((previous, at), writable)| {
                writable && previous == focus && at.elapsed() <= FRESH
            })
    }
}

pub(crate) fn sample_edit_focus(root: WindowKey, child: u64) -> bool {
    static WORKER: OnceLock<Option<FocusWorker>> = OnceLock::new();
    WORKER
        .get_or_init(|| {
            FocusWorker::start(|focus| {
                focus.still_current()
                    && with_thread_uia(|uia| uia.edit_focus(focus))
                        .flatten()
                        .unwrap_or(false)
            })
        })
        .as_ref()
        .is_some_and(|worker| worker.sample(Focus { root, child }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_an_explicit_writable_attribute_accepts_a_document_selection() {
        use windows::Win32::System::Variant::VARIANT;
        assert!(explicit_writable_attribute(&VARIANT::from(false)));
        assert!(!explicit_writable_attribute(&VARIANT::from(true)));
        assert!(!explicit_writable_attribute(&VARIANT::from(0i32)));
        assert!(!explicit_writable_attribute(&VARIANT::default()));
    }

    #[test]
    fn blocked_provider_never_blocks_the_desktop_or_reuses_results_for_another_focus() {
        let old = Focus {
            root: WindowKey::new(1, 20),
            child: 22,
        };
        let new = Focus { child: 23, ..old };
        let (started, entered) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let worker = FocusWorker::start(move |_| {
            let _ = started.send(());
            let _ = wait.recv();
            true
        })
        .unwrap();
        assert!(!worker.sample(old));
        entered.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(!worker.sample(new));
        release.send(()).unwrap();
        entered.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(!worker.sample(new));
        assert!(worker.sample(old));
        worker
            .result
            .lock()
            .unwrap()
            .replace(((old, Instant::now() - Duration::from_secs(3)), true));
        assert!(!worker.sample(old));
    }
}
