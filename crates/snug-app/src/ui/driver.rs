//! Driver preparation, health polling and display-diagnostics capture.

use eframe::egui;
use snug_core::desk::{DeskState, PhoneScreenErrorKind, PhoneScreenPhase};
use snug_win::display_diagnostics::{CaptureTrigger, SavedReport, capture_display_diagnostics};

use super::PhoneHomeApp;
use super::probes::{DriverProbeWorker, start_settings_probe};
use crate::settings::DisplayDiagnosticsStatus;

pub(super) enum ConnectionResult {
    Connected,
    Failed,
    Stopped,
    StartFailed(std::io::Error),
}

impl ConnectionResult {
    pub(super) fn text(&self) -> String {
        match self {
            Self::Connected => tr!("上次连接成功", "Last connection succeeded", "前回の接続に成功しました").into(),
            Self::Failed => tr!(
                "虚拟屏准备失败。可重试连接或修复组件，详情见运行日志。",
                "The virtual display is not ready. Retry or repair the driver. See the log for details.",
                "仮想画面を準備できませんでした。再接続するか、ドライバーを修復してください。詳細はログをご確認ください。"
            ).into(),
            Self::Stopped => tr!(
                "连接任务已停止，可重试连接。",
                "Connection stopped. Try again.",
                "接続が中断されました。もう一度お試しください。"
            ).into(),
            Self::StartFailed(error) => trf!(
                "无法启动连接任务：{error}",
                "Could not start the connection: {error}",
                "接続を開始できませんでした：{error}"
            ),
        }
    }
}

pub(super) struct DisplayDiagnosticsJob {
    stop: Option<std::sync::mpsc::Sender<()>>,
    result: std::sync::mpsc::Receiver<std::io::Result<SavedReport>>,
}

pub(super) fn automatic_capture_trigger(
    state: &DeskState,
    already_captured: &mut bool,
) -> Option<CaptureTrigger> {
    match state.screen_phase {
        PhoneScreenPhase::Off | PhoneScreenPhase::Ready => *already_captured = false,
        PhoneScreenPhase::Failed if !*already_captured => {
            let trigger = match state.screen_failure? {
                PhoneScreenErrorKind::CreateFailed
                | PhoneScreenErrorKind::PhysicalDisplayLost
                | PhoneScreenErrorKind::PrimaryChanged
                | PhoneScreenErrorKind::PhysicalIdentityUncertain => CaptureTrigger::BuildFailed,
                PhoneScreenErrorKind::NeverOnline
                | PhoneScreenErrorKind::TargetInactive
                | PhoneScreenErrorKind::SharedSource => CaptureTrigger::NeverOnline,
            };
            *already_captured = true;
            return Some(trigger);
        }
        _ => {}
    }
    None
}

#[test]
fn automatic_capture_records_one_report_until_the_screen_is_off_or_ready() {
    for failure in [
        PhoneScreenErrorKind::NeverOnline,
        PhoneScreenErrorKind::TargetInactive,
        PhoneScreenErrorKind::SharedSource,
    ] {
        let mut captured = false;
        let mut state = DeskState::default().with_screen_phase(PhoneScreenPhase::Failed);
        state.screen_failure = Some(failure);
        assert_eq!(
            automatic_capture_trigger(&state, &mut captured),
            Some(CaptureTrigger::NeverOnline)
        );
        assert_eq!(automatic_capture_trigger(&state, &mut captured), None);

        state = state.with_screen_phase(PhoneScreenPhase::Preparing);
        assert_eq!(automatic_capture_trigger(&state, &mut captured), None);
        state = state.with_screen_phase(PhoneScreenPhase::Failed);
        state.screen_failure = Some(PhoneScreenErrorKind::CreateFailed);
        assert_eq!(automatic_capture_trigger(&state, &mut captured), None);

        for phase in [PhoneScreenPhase::Off, PhoneScreenPhase::Ready] {
            let recovered = DeskState::default().with_screen_phase(phase);
            assert_eq!(automatic_capture_trigger(&recovered, &mut captured), None);
            assert_eq!(
                automatic_capture_trigger(&state, &mut captured),
                Some(CaptureTrigger::BuildFailed)
            );
        }
    }
}

impl PhoneHomeApp {
    pub(super) fn poll_driver_retry(&mut self) {
        use std::sync::mpsc::TryRecvError;
        let Some(retry) = &self.driver_retry else {
            return;
        };
        let message = match retry.try_recv() {
            Ok(Ok(protocol)) => {
                if self.preview.is_none() {
                    self.controller
                        .retry_failed_screen(self.active_screen.as_deref());
                }
                crate::info!("驱动：连接成功（{protocol:?}）");
                ConnectionResult::Connected
            }
            Ok(Err(error)) => {
                crate::warn!("驱动：{error}");
                ConnectionResult::Failed
            }
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                crate::warn!("驱动：连接任务意外停止");
                ConnectionResult::Stopped
            }
        };
        self.driver_retry = None;
        self.driver_health_checked = None;
        self.driver_connection_result = Some(message);
        self.controller.complete_driver_startup();
    }

    pub(crate) fn prepare_driver_at_startup(&mut self, ctx: &egui::Context, allow_install: bool) {
        self.start_driver_task(ctx, move || {
            crate::driver::prepare_at_startup(allow_install)
        });
        if self.driver_retry.is_none() {
            self.controller.complete_driver_startup();
        }
    }

    pub(super) fn start_driver_task(
        &mut self,
        ctx: &egui::Context,
        task: impl FnOnce() -> Result<snug_win::VddProtocol, String> + Send + 'static,
    ) {
        if self.driver_retry.is_some() {
            return;
        }
        match start_settings_probe(ctx, "snug-driver-connect", task) {
            Ok(rx) => {
                self.driver_retry = Some(rx);
                self.driver_connection_result = None;
            }
            Err(error) => {
                self.driver_connection_result = Some(ConnectionResult::StartFailed(error))
            }
        }
    }

    pub(super) fn poll_driver_probe(&mut self, ctx: &egui::Context, diagnostics_open: bool) {
        const PIPE_INTERVAL: std::time::Duration = std::time::Duration::from_millis(250);
        const HEALTH_INTERVAL: std::time::Duration = std::time::Duration::from_secs(3);
        if let Some(worker) = &mut self.driver_probe
            && worker.pending
        {
            match worker.try_recv() {
                Ok(probe) => {
                    if probe.pipe_ready != self.pipe_ready {
                        let status = if probe.pipe_ready {
                            "就绪"
                        } else {
                            "未就绪"
                        };
                        crate::info!("驱动：管道状态 → {status}");
                        self.pipe_ready = probe.pipe_ready;
                    }
                    if let Some(health) = probe.health {
                        if self.driver_health.as_ref() != Some(&health) {
                            crate::info!("驱动诊断：{health:?}");
                        }
                        self.driver_health = Some(health);
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    crate::warn!("驱动：诊断任务未返回结果");
                    self.driver_probe = None;
                }
            }
        }
        let probe_health = diagnostics_open
            && self
                .driver_health_checked
                .is_none_or(|last| last.elapsed() >= HEALTH_INTERVAL);
        if !probe_health
            && self
                .driver_probe_checked
                .is_some_and(|last| last.elapsed() < PIPE_INTERVAL)
        {
            return;
        }
        let now = std::time::Instant::now();
        self.driver_probe_checked = Some(now);
        if probe_health {
            self.driver_health_checked = Some(now);
        }
        if self.driver_probe.is_none() {
            match DriverProbeWorker::start(ctx) {
                Ok(worker) => self.driver_probe = Some(worker),
                Err(error) => {
                    crate::warn!("驱动：无法启动诊断任务：{error}");
                    return;
                }
            }
        }
        if !self
            .driver_probe
            .as_mut()
            .is_some_and(|worker| worker.request(probe_health))
        {
            crate::warn!("驱动：诊断工作线程已退出");
            self.driver_probe = None;
        }
    }

    pub(super) fn start_display_diagnostics(
        &mut self,
        ctx: &egui::Context,
        trigger: CaptureTrigger,
    ) {
        if self.display_diagnostics.is_some() {
            return;
        }
        let automatic = !matches!(trigger, CaptureTrigger::Manual);
        let log_directory = self.paths.log_directory();
        let (stop, stop_request) = std::sync::mpsc::channel();
        let status = match start_settings_probe(ctx, "snug-display-diagnostics", move || {
            capture_display_diagnostics(&log_directory, stop_request, trigger)
        }) {
            Ok(result) => {
                self.display_diagnostics = Some(DisplayDiagnosticsJob {
                    stop: Some(stop),
                    result,
                });
                DisplayDiagnosticsStatus::Capturing { automatic }
            }
            Err(error) => DisplayDiagnosticsStatus::Failed(error.to_string()),
        };
        self.settings.set_display_diagnostics_status(status);
    }

    pub(super) fn stop_display_diagnostics(&mut self) {
        if let Some(stop) = self
            .display_diagnostics
            .as_mut()
            .and_then(|job| job.stop.take())
        {
            let _ = stop.send(());
            self.settings
                .set_display_diagnostics_status(DisplayDiagnosticsStatus::Saving);
        }
    }

    pub(super) fn poll_display_diagnostics(&mut self) {
        use std::sync::mpsc::TryRecvError;

        let Some(job) = &self.display_diagnostics else {
            return;
        };
        let status = match job.result.try_recv() {
            Ok(Ok(SavedReport { file_name, partial })) => {
                DisplayDiagnosticsStatus::Saved { file_name, partial }
            }
            Ok(Err(error)) => DisplayDiagnosticsStatus::Failed(error.to_string()),
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                DisplayDiagnosticsStatus::Failed(tr!(
                    "诊断任务意外中止",
                    "Diagnostics stopped unexpectedly",
                    "診断が予期せず終了しました"
                ).into())
            }
        };
        self.display_diagnostics = None;
        self.settings.set_display_diagnostics_status(status);
    }
}
