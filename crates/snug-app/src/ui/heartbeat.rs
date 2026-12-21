//! Maintains native redraws while the root window is hidden or waiting for a screen.

use eframe::egui;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use super::window_title;

/// Keeps native redraws arriving even when egui has merged its pending repaint requests.
pub struct UiHeartbeat {
    running: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl UiHeartbeat {
    pub fn start(ctx: egui::Context) -> std::io::Result<Self> {
        // Resolve on the owning GUI thread. Reading our title from the worker would
        // synchronously send WM_GETTEXT and could deadlock shutdown's worker join.
        let window = snug_win::find_own_window(window_title()).ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotFound,
                tr!("无法找到界面心跳的主窗口", "Couldn't find Snug's main window.", "Snug のメインウィンドウが見つかりません。"))
        })?;
        Self::start_with_wake(ctx, move || {
            let _ = snug_win::request_own_window_redraw(window);
        })
    }

    pub(super) fn start_with_wake(
        ctx: egui::Context,
        mut wake: impl FnMut() + Send + 'static,
    ) -> std::io::Result<Self> {
        let running = Arc::new(AtomicBool::new(true));
        let worker_running = running.clone();
        let worker = std::thread::Builder::new()
            .name("snug-ui-tick".to_string())
            .spawn(move || {
                while worker_running.load(Ordering::Relaxed) {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    if worker_running.load(Ordering::Relaxed) {
                        ctx.request_repaint();
                        // egui only invokes its callback once until a new frame consumes it.
                        // WM_PAINT provides an independent wake without waiting for the UI thread.
                        wake();
                    }
                }
            })
            .map_err(|error| {
                std::io::Error::new(error.kind(), trf!("无法启动界面心跳线程：{error}",
                    "Couldn't start UI refresh: {error}", "画面の更新を開始できませんでした：{error}"))
            })?;
        Ok(Self {
            running,
            worker: Some(worker),
        })
    }

    pub(super) fn stop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for UiHeartbeat {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod heartbeat_tests {
    use super::*;

    #[test]
    fn heartbeat_keeps_native_wakes_running_without_an_egui_frame() {
        let ctx = egui::Context::default();
        ctx.run_ui(egui::RawInput::default(), |_| {})
            .drop_without_applying_deltas();
        let callbacks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let callbacks_for_ctx = callbacks.clone();
        ctx.set_request_repaint_callback(move |_| {
            callbacks_for_ctx.fetch_add(1, Ordering::Relaxed);
        });
        let (sender, receiver) = std::sync::mpsc::channel();
        let mut heartbeat = UiHeartbeat::start_with_wake(ctx, move || {
            let _ = sender.send(());
        })
        .unwrap();
        let first_wake = receiver.recv_timeout(std::time::Duration::from_secs(2));
        let second_wake = receiver.recv_timeout(std::time::Duration::from_secs(2));
        heartbeat.stop();
        assert!(
            first_wake.is_ok() && second_wake.is_ok(),
            "native wake must keep ticking when no egui frame consumes the repaint request"
        );
        assert!(
            callbacks.load(Ordering::Relaxed) <= 1,
            "egui merges pending repaint callbacks, so two native wakes must not depend on two callbacks"
        );
    }

    #[test]
    fn heartbeat_stops_and_releases_its_worker_idempotently() {
        let mut heartbeat = UiHeartbeat::start_with_wake(egui::Context::default(), || {}).unwrap();
        let weak = Arc::downgrade(&heartbeat.running);
        heartbeat.stop();
        heartbeat.stop();
        assert!(heartbeat.worker.is_none());
        assert!(!heartbeat.running.load(Ordering::Relaxed));
        drop(heartbeat);
        assert!(
            weak.upgrade().is_none(),
            "the worker must release its state before shutdown returns"
        );
    }
}
