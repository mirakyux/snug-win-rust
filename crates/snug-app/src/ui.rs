//! 手机屏上的「App 资源库」界面（egui 实现）。
//!
//! 对应 C# 版 `SnugWin.App.PhoneHomeWindow`：顶部搜索、运行中/全部两页、
//! 底部指示条（返回资源库 / 相机键）。当前阶段是骨架 + 真实数据接口占位。

mod secondary;

use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

use snug_core::desk::{DeskState, PhoneScreenErrorKind, PhoneScreenPhase};
use snug_core::{AppConfig, Paths, PhoneScreenMode};
use snug_win::display_diagnostics::{CaptureTrigger, SavedReport, capture_display_diagnostics};

use crate::computer_library::{ComputerAction, ComputerLibrary};
use crate::controller::{Controller, TouchEvent};
use crate::desktop_settings::DesktopSettings;
use crate::library::Library;
use crate::mobile_library::{LibraryAction, MobileLibraryUi};
use crate::settings::{ChangeImpact, SettingsAction, SettingsOutcome, SettingsTab, SettingsWindow, StatusInfo};
use crate::settings::DisplayDiagnosticsStatus;
use crate::tray::{Tray, TrayCommand};

use snug_core::apps::AppAction;

#[derive(Clone)]
enum MobileSheet {
    Screens,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PanelDestination { Remote, Preview, Reentry, Offscreen }

fn panel_destination(ready: bool, preview: bool, settings_open: bool, reentry: bool) -> PanelDestination {
    if ready { PanelDestination::Remote }
    else if preview { PanelDestination::Preview }
    else if reentry && !settings_open { PanelDestination::Reentry }
    else { PanelDestination::Offscreen }
}

/// 手机屏窗口的标题。托盘生命周期里靠它找到自己的 `HWND`（eframe 不对外暴露句柄），
/// 改这里必须和 `main.rs` 里 `ViewportBuilder::with_title` 保持一致。
pub const WINDOW_TITLE: &str = "Snug 手机屏";

/// Keeps native redraws arriving even when egui has merged its pending repaint requests.
pub struct UiHeartbeat {
    running: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl UiHeartbeat {
    pub fn start(ctx: egui::Context) -> std::io::Result<Self> {
        // Resolve on the owning GUI thread. Reading our title from the worker would
        // synchronously send WM_GETTEXT and could deadlock shutdown's worker join.
        let window = snug_win::find_own_window(WINDOW_TITLE).ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotFound, "无法找到界面心跳的主窗口")
        })?;
        Self::start_with_wake(ctx, move || {
            let _ = snug_win::request_own_window_redraw(window);
        })
    }

    fn start_with_wake(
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
                std::io::Error::new(error.kind(), format!("无法启动界面心跳线程：{error}"))
            })?;
        Ok(Self { running, worker: Some(worker) })
    }

    fn stop(&mut self) {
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
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        let callbacks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let callbacks_for_ctx = callbacks.clone();
        ctx.set_request_repaint_callback(move |_| {
            callbacks_for_ctx.fetch_add(1, Ordering::Relaxed);
        });
        let (sender, receiver) = std::sync::mpsc::channel();
        let mut heartbeat = UiHeartbeat::start_with_wake(ctx, move || {
            let _ = sender.send(());
        }).unwrap();
        let first_wake = receiver.recv_timeout(std::time::Duration::from_secs(2));
        let second_wake = receiver.recv_timeout(std::time::Duration::from_secs(2));
        heartbeat.stop();
        assert!(first_wake.is_ok() && second_wake.is_ok(),
            "native wake must keep ticking when no egui frame consumes the repaint request");
        assert!(callbacks.load(Ordering::Relaxed) <= 1,
            "egui merges pending repaint callbacks, so two native wakes must not depend on two callbacks");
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
        assert!(weak.upgrade().is_none(), "the worker must release its state before shutdown returns");
    }
}

struct AutostartProbe {
    enabled: bool,
    error: Option<String>,
}

struct AutostartJob {
    changing: bool,
    receiver: std::sync::mpsc::Receiver<AutostartProbe>,
}

struct DisplayDiagnosticsJob {
    stop: Option<std::sync::mpsc::Sender<()>>,
    result: std::sync::mpsc::Receiver<std::io::Result<SavedReport>>,
}

fn automatic_capture_trigger(
    state: &DeskState,
    already_captured: &mut bool,
) -> Option<CaptureTrigger> {
    match state.screen_phase {
        PhoneScreenPhase::Off | PhoneScreenPhase::Ready => *already_captured = false,
        PhoneScreenPhase::Failed if !*already_captured => {
            let trigger = match state.screen_failure? {
                PhoneScreenErrorKind::CreateFailed | PhoneScreenErrorKind::PhysicalDisplayLost => CaptureTrigger::BuildFailed,
                PhoneScreenErrorKind::NeverOnline | PhoneScreenErrorKind::SharedSource => CaptureTrigger::NeverOnline,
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
    for failure in [PhoneScreenErrorKind::NeverOnline, PhoneScreenErrorKind::SharedSource] {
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

struct DriverProbe {
    pipe_ready: bool,
    health: Option<snug_win::driver_health::DriverHealth>,
}

struct DriverProbeWorker {
    requests: std::sync::mpsc::Sender<bool>,
    results: std::sync::mpsc::Receiver<DriverProbe>,
    pending: bool,
}

impl DriverProbeWorker {
    fn start(ctx: &egui::Context) -> std::io::Result<Self> {
        Self::start_with_probe(ctx.clone(), |probe_health| DriverProbe {
            pipe_ready: crate::driver::pipe_available(),
            health: probe_health.then(snug_win::driver_health::DriverHealth::probe),
        }).map(|(worker, _thread)| worker)
    }

    fn start_with_probe(
        ctx: egui::Context,
        mut probe: impl FnMut(bool) -> DriverProbe + Send + 'static,
    ) -> std::io::Result<(Self, JoinHandle<()>)> {
        let (requests, request_rx) = std::sync::mpsc::channel();
        let (result_tx, results) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new().name("snug-driver-status".into()).spawn(move || {
            while let Ok(probe_health) = request_rx.recv() {
                if result_tx.send(probe(probe_health)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        })?;
        // Windows health queries can block. Dropping the channels asks the worker
        // to exit after its current probe; app shutdown must never join it.
        Ok((Self { requests, results, pending: false }, thread))
    }

    fn request(&mut self, probe_health: bool) -> bool {
        if self.pending || self.requests.send(probe_health).is_err() {
            return false;
        }
        self.pending = true;
        true
    }

    fn try_recv(&mut self) -> Result<DriverProbe, std::sync::mpsc::TryRecvError> {
        let result = self.results.try_recv();
        if !matches!(result, Err(std::sync::mpsc::TryRecvError::Empty)) {
            self.pending = false;
        }
        result
    }
}

#[cfg(test)]
mod driver_probe_worker_tests {
    use super::*;
    use std::sync::mpsc::{self, TryRecvError};
    use std::time::{Duration, Instant};

    fn receive(worker: &mut DriverProbeWorker) -> DriverProbe {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match worker.try_recv() {
                Ok(probe) => return probe,
                Err(TryRecvError::Empty) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(1));
                }
                _ => panic!("driver probe did not return"),
            }
        }
    }

    #[test]
    fn driver_probe_reuses_one_worker_and_forwards_each_health_request() {
        let (calls, observed) = mpsc::channel();
        let (mut worker, thread) = DriverProbeWorker::start_with_probe(
            egui::Context::default(), move |health| {
                calls.send((std::thread::current().id(), health)).unwrap();
                DriverProbe { pipe_ready: true, health: None }
            },
        ).unwrap();
        let mut identity = None;
        for health in [false, true, false, true] {
            assert!(worker.request(health));
            assert!(receive(&mut worker).pipe_ready);
            let (id, requested_health) = observed.recv_timeout(Duration::from_secs(2)).unwrap();
            assert_eq!(requested_health, health);
            assert_ne!(id, std::thread::current().id());
            assert_eq!(*identity.get_or_insert(id), id);
        }
        drop(worker);
        thread.join().unwrap();
    }

    #[test]
    fn driver_probe_ui_never_waits_or_queues_more_than_one_request() {
        let (entered, started) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        let (mut worker, thread) = DriverProbeWorker::start_with_probe(
            egui::Context::default(), move |_| {
                entered.send(()).unwrap();
                blocked.recv_timeout(Duration::from_secs(2)).unwrap();
                DriverProbe { pipe_ready: true, health: None }
            },
        ).unwrap();
        assert!(worker.request(false));
        started.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(matches!(worker.try_recv(), Err(TryRecvError::Empty)));
        for _ in 0..100 {
            assert!(!worker.request(true));
        }
        release.send(()).unwrap();
        assert!(receive(&mut worker).pipe_ready);
        assert!(started.try_recv().is_err(), "no second request may have queued");
        drop(worker);
        thread.join().unwrap();
    }

    #[test]
    fn driver_probe_drop_does_not_join_a_blocked_windows_probe() {
        let (entered, started) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        let (mut worker, thread) = DriverProbeWorker::start_with_probe(
            egui::Context::default(), move |_| {
                entered.send(()).unwrap();
                blocked.recv_timeout(Duration::from_secs(2)).unwrap();
                DriverProbe { pipe_ready: true, health: None }
            },
        ).unwrap();
        assert!(worker.request(false));
        started.recv_timeout(Duration::from_secs(2)).unwrap();
        let (dropped, confirmed) = mpsc::channel();
        let dropper = std::thread::spawn(move || {
            drop(worker);
            dropped.send(()).unwrap();
        });
        let returned_without_probe = confirmed.recv_timeout(Duration::from_millis(500)).is_ok();
        release.send(()).unwrap();
        dropper.join().unwrap();
        thread.join().unwrap();
        assert!(returned_without_probe, "closing settings state must not wait for Windows");
    }

    #[test]
    fn driver_probe_stops_after_result_channel_disconnects() {
        let (calls, observed) = mpsc::channel();
        let (worker, thread) = DriverProbeWorker::start_with_probe(
            egui::Context::default(), move |_| {
                calls.send(()).unwrap();
                DriverProbe { pipe_ready: true, health: None }
            },
        ).unwrap();
        let DriverProbeWorker { requests, results, .. } = worker;
        drop(results);
        requests.send(false).unwrap();
        thread.join().unwrap();
        assert_eq!(observed.try_iter().count(), 1);
        assert!(requests.send(true).is_err(), "worker must stop even while requests remain connected");
    }
}

fn start_settings_probe<T: Send + 'static>(
    ctx: &egui::Context,
    name: &str,
    probe: impl FnOnce() -> T + Send + 'static,
) -> std::io::Result<std::sync::mpsc::Receiver<T>> {
    let (sender, receiver) = std::sync::mpsc::channel();
    let repaint = ctx.clone();
    std::thread::Builder::new().name(name.into()).spawn(move || {
        let result = probe();
        if sender.send(result).is_ok() {
            repaint.request_repaint();
        }
    })?;
    Ok(receiver)
}

#[test]
fn settings_status_probe_does_not_wait_for_windows() {
    use std::sync::mpsc::{self, TryRecvError};
    use std::time::Duration;

    let (release, waiting) = mpsc::channel();
    let result = start_settings_probe(&egui::Context::default(), "test-settings-probe", move || {
        waiting.recv_timeout(Duration::from_secs(2)) == Ok(())
    })
    .unwrap();
    assert_eq!(result.try_recv(), Err(TryRecvError::Empty));
    release.send(()).unwrap();
    assert_eq!(result.recv_timeout(Duration::from_secs(2)), Ok(true));
}

pub struct PhoneHomeApp {
    pub config: AppConfig,
    pub paths: Paths,
    /// 虚拟屏驱动管道是否就绪。
    ///
    /// **不是启动那一刻的死快照**：驱动自动安装是在运行过程中完成的，用启动时的值
    /// 会让设置窗在装完驱动后还写着「未检测到」（真机反馈）。所以这个字段是缓存，
    /// 由 [`Self::refresh_settings_status`] 定时刷新。
    pub pipe_ready: bool,
    driver_probe_checked: Option<std::time::Instant>,
    driver_probe: Option<DriverProbeWorker>,
    driver_health: Option<snug_win::driver_health::DriverHealth>,
    driver_health_checked: Option<std::time::Instant>,
    driver_retry: Option<std::sync::mpsc::Receiver<Result<snug_win::VddProtocol, String>>>,
    driver_connection_result: Option<String>,
    display_diagnostics: Option<DisplayDiagnosticsJob>,
    captured_display_failure: bool,
    autostart: Option<bool>,
    autostart_checked: Option<std::time::Instant>,
    autostart_job: Option<AutostartJob>,
    autostart_requested: Option<bool>,
    autostart_error: Option<String>,
    update_only: bool,
    install_after_update_check: bool,
    protected_login_copy: bool,
    pub controller: Controller,
    /// Hidden-window repaint worker; joined during app shutdown.
    ui_heartbeat: UiHeartbeat,
    secondary: std::collections::HashMap<String, secondary::SecondaryPane>,
    library_ui: MobileLibraryUi,
    computer_library: ComputerLibrary,
    /// 手机屏的逻辑宽度（点），用于把界面元素按屏宽等比放大。
    /// 设置窗（无人操作时它自己返回 `Idle`，不画任何东西）。
    pub settings: SettingsWindow,
    desktop_settings: DesktopSettings,
    display_layout: crate::display_layout::DisplayLayout,
    /// 本进程是否管理员（设置窗要显示，重启提权也要用）。
    pub elevated: bool,
    /// 设置里点了"以管理员身份重启"，下一帧收尾退出。
    pub request_exit: bool,
    /// 托盘（这台机器没有托盘时为 `None`，界面照样能用）。
    pub tray: Option<Tray>,
    /// 自己那个窗口的句柄（找到后缓存）。
    pub phone_window: Option<u64>,
    root_zoom: f32,
    applied_root_zoom: f32,
    viewport_scaling_initialized: bool,
    /// 上次把窗口摆到的手机屏矩形，用来避免每帧重复 `SetWindowPos`。
    last_uu_panel: Option<String>,
    before_uu_panel: Option<String>,
    pub last_phone_rect: Option<snug_core::Rect>,
    /// 日志框已经显示到文件的第几个字节（增量追加用；日志轮换时归零重来）。
    pub log_seen_len: u64,
    /// 正在跑的更新检查（后台线程结果从这里回来；`None` 表示没有任务）。
    pub update_rx: Option<std::sync::mpsc::Receiver<UpdateCheckOutcome>>,
    /// 上一次检查的结果（安装更新要用它拿下载地址）。
    pub last_update: Option<snug_win::UpdateCheckResult>,
    /// 正在跑的下载/校验（进度与结果都从这里回来）。
    pub install_rx: Option<std::sync::mpsc::Receiver<InstallOutcome>>,
    /// App 资源库（后台扫描 + 图标缓存）。
    pub library: Library,
    /// 截图覆盖层（相机键）。
    pub shots: crate::shots::Shots,
    /// "选后复制"的气泡（选区结束才弹）。
    pub bubble: crate::bubble::CopyBubble,
    copy_target: Option<snug_core::windows::WindowKey>,
    /// 界面窗口当前是不是被挪到屏幕外待命（避免反复 SetWindowPos）。
    pub last_offscreen: Option<bool>,
    /// 收尾是否已经做过（`on_exit` 与 `Drop` 都会调，必须幂等）。
    pub finished: bool,
    /// 桌面预览（对应 C# `OpenScreenPreview` 开的那个只读预览窗）。
    ///
    /// 我们只有一个窗口，所以预览不是"再开一个窗"，而是把**这个**窗口搬到主屏上、
    /// 按机型比例缩放到工作区里，并且只读——C# 预览模式下所有会动手机屏的动作
    /// 都只弹一条"预览模式只读"提示。
    pub preview: Option<PreviewState>,
    /// 当前生效的是不是深色主题（`Auto` 时由系统决定）。
    pub dark: bool,
    /// 界面里手写颜色用的调色板（随主题切换）。
    pub palette: crate::theme::Palette,
    /// 当前界面正在显示哪块屏（`None` = 主触控屏）。
    ///
    /// 选中的屏幕使用主视口，同时显示时其余已启用屏幕各有独立视口。
    pub active_screen: Option<String>,
    /// 用户按下了重入 pill 上的「×」（C# `_reentryPillHidden`）：这次会话里不再弹。
    pub reentry_pill_hidden: bool,
    /// 从资源库打开的屏幕选择浮层。
    mobile_sheet: Option<MobileSheet>,
}

/// 桌面预览的运行态。
#[derive(Debug, Clone)]
pub struct PreviewState {
    active_screen: Option<String>,
    capture: Option<PreviewCapture>,
}

#[derive(Debug, Clone)]
struct PreviewCapture {
    path: std::path::PathBuf,
    started: std::time::Instant,
    requested: bool,
}

fn displayed_screen<'a>(
    active: &'a Option<String>,
    preview: &'a Option<PreviewState>,
) -> Option<&'a str> {
    preview
        .as_ref()
        .map_or(active, |state| &state.active_screen)
        .as_deref()
}

/// Preview navigation must never change the real controller's selected screen.
fn select_displayed_screen(
    active: &mut Option<String>,
    preview: &mut Option<PreviewState>,
    id: String,
) -> Option<String> {
    if let Some(preview) = preview {
        preview.active_screen = Some(id);
        None
    } else {
        *active = Some(id.clone());
        Some(id)
    }
}

/// A deleted selection cannot be reached by the picker once its virtual screen is gone.
fn repair_removed_screen_selection(active: &mut Option<String>, config: &AppConfig) -> bool {
    let screens = config.effective_screens();
    if active
        .as_ref()
        .is_none_or(|id| screens.iter().any(|screen| &screen.id == id))
    {
        return false;
    }
    *active = config
        .primary_touch_screen()
        .filter(|screen| screen.enabled)
        .or_else(|| screens.into_iter().find(|screen| screen.enabled))
        .map(|screen| screen.id);
    true
}

fn failed_resolution_screen(
    config: &AppConfig,
    active_screen: Option<&str>,
    notice: Option<snug_core::desk::DeskNotice>,
) -> Option<String> {
    (notice == Some(snug_core::desk::DeskNotice::ReshapeFailed))
        .then(|| crate::controller::selected_screen_id(config, active_screen))
        .flatten()
}

fn selected_screen_config(config: &AppConfig, screen_id: Option<&str>) -> Option<snug_core::ScreenConfig> {
    let id = crate::controller::selected_screen_id(config, screen_id)?;
    config.effective_screens().into_iter().find(|screen| screen.id == id)
}

/// Publish a new primary preference only after it is safe to close the display on restart.
fn unpin_closing_screen(config: &mut AppConfig, id: &str, path: &std::path::Path) -> std::io::Result<bool> {
    if config.windows_primary_screen.as_deref() != Some(id) {
        return Ok(false);
    }
    let mut next = config.clone();
    next.windows_primary_screen = None;
    next.save(path)?;
    *config = next;
    Ok(true)
}

fn revert_unsaved_primary_edit(config: &mut AppConfig, before: &AppConfig) -> Option<AppConfig> {
    (config.windows_primary_screen != before.windows_primary_screen)
        .then(|| std::mem::replace(config, before.clone()))
}

impl Drop for PhoneHomeApp {
    fn drop(&mut self) {
        // eframe 在某些路径下不会调 `on_exit`（真机撞到过），Drop 兜底。
        self.finish();
    }
}

/// 后台检查更新的结果。
pub type UpdateCheckOutcome = Result<snug_win::UpdateCheckResult, snug_win::UpdateError>;

/// 下载线程发回的消息：先是一串进度，最后是结果。
#[derive(Debug)]
pub enum InstallOutcome {
    Progress(f64),
    Done(Result<snug_win::PreparedUpdate, snug_win::UpdateError>),
}

impl PhoneHomeApp {
    pub fn new(
        config: AppConfig,
        paths: Paths,
        pipe_ready: bool,
        controller: Controller,
        ui_heartbeat: UiHeartbeat,
        display_layout: crate::display_layout::DisplayLayout,
        update_only: bool,
    ) -> Self {
        let settings = SettingsWindow::new();
        let desktop_settings = DesktopSettings::new(&config, controller.display_service());
        // 托盘必须在主线程建（它建的那个隐藏窗口靠 eframe 的消息泵分发），
        // 而 `new` 就是在 `run_native` 的创建回调里跑的。
        let tray = if update_only {
            None
        } else {
            match Tray::new(false, config.phone_screen_mode()) {
                Some(tray) => {
                    crate::info!("托盘已就绪");
                    Some(tray)
                }
                None => {
                    crate::warn!("托盘创建失败（可能没有 shell 会话），本次没有托盘图标");
                    None
                }
            }
        };
        let elevated = snug_win::is_elevated();
        let protected_login_copy = elevated && snug_win::startup::is_elevated_login_executable()
            .inspect_err(|error| crate::warn!("读取登录副本状态失败：{error}"))
            .unwrap_or(false);
        Self {
            config,
            paths,
            pipe_ready,
            driver_probe_checked: None,
            driver_probe: None,
            driver_health: None,
            driver_health_checked: None,
            driver_retry: None,
            driver_connection_result: None,
            display_diagnostics: None,
            captured_display_failure: false,
            autostart: None,
            autostart_checked: None,
            autostart_job: None,
            autostart_requested: None,
            autostart_error: None,
            update_only,
            install_after_update_check: false,
            protected_login_copy,
            controller,
            ui_heartbeat,
            secondary: Default::default(),
            library_ui: MobileLibraryUi::default(),
            computer_library: ComputerLibrary::default(),
            settings,
            desktop_settings,
            display_layout,
            elevated,
            request_exit: false,
            tray,
            phone_window: None,
            root_zoom: 1.0,
            applied_root_zoom: 1.0,
            viewport_scaling_initialized: false,
            last_phone_rect: None,
            last_uu_panel: None,
            before_uu_panel: None,
            log_seen_len: 0,
            update_rx: None,
            last_update: None,
            install_rx: None,
            library: Library::new(),
            shots: crate::shots::Shots::new(std::sync::Arc::new(|| {})),
            bubble: crate::bubble::CopyBubble::new(),
            copy_target: None,
            finished: false,
            last_offscreen: None,
            preview: None,
            // 真正的应用发生在 `update()` 第一帧（那里才拿得到 `Context`）。
            dark: false,
            palette: crate::theme::Palette::DARK,
            active_screen: None,
            reentry_pill_hidden: false,
            mobile_sheet: None,
        }
    }

    /// 现在是不是"重入 pill"形态：手机屏被收起、还能重进、没开预览、用户没按过 ×。
    ///
    /// 对应 C# `PhoneReentryWindow`：屏收起时在**主屏右下角**留一个小胶囊，
    /// 点一下就回到手机屏。C# 那是独立的置顶窗口；我们只有一块窗口，
    /// 收起时就把它本身缩成这个胶囊（不新开视口，见 `docs/multi-screen.md`）。
    fn pill_mode(&self) -> bool {
        self.preview.is_none()
            && !self.reentry_pill_hidden
            && !self.settings.is_open()
            && self.state().screen_phase != PhoneScreenPhase::Ready
            && self.controller.can_reenter()
    }

    /// 胶囊该摆在哪、多大（物理像素）。照 C# `ShowAtBottomRight`：
    /// 主屏工作区右下角、留 18 点边距，尺寸取 260×52 点。
    fn pill_rect(&self, ctx: &egui::Context) -> Option<snug_core::Rect> {
        const WIDTH_POINTS: f64 = 260.0;
        const HEIGHT_POINTS: f64 = 52.0;
        const MARGIN_POINTS: f64 = 18.0;
        let area = self.controller.main_area()?;
        let native = f64::from(ctx.pixels_per_point() / self.applied_root_zoom);
        let width = WIDTH_POINTS * native;
        let height = HEIGHT_POINTS * native;
        let margin = MARGIN_POINTS * native;
        Some(snug_core::Rect::new(
            (area.x + area.width - width - margin).max(area.x + margin),
            (area.y + area.height - height - margin).max(area.y + margin),
            width,
            height,
        ))
    }

    /// 画重入胶囊（只有 [`Self::pill_mode`] 为真时才走这里）。
    fn draw_pill(&mut self, ctx: &egui::Context) {
        let palette = self.palette;
        egui::CentralPanel::default()
            .frame(
                egui::Frame::default()
                    .fill(palette.card)
                    .inner_margin(egui::Margin::symmetric(12, 8)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let enter = ui.add(
                        egui::Button::new(
                            egui::RichText::new("📱 进入手机屏")
                                .size(15.0)
                                .color(palette.text),
                        )
                        .frame(false),
                    );
                    if enter.clicked() {
                        crate::info!("重入胶囊：进入手机屏");
                        self.reentry_pill_hidden = false;
                        self.last_phone_rect = None;
                        self.controller.reenter();
                        ctx.request_repaint();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(egui::Button::new(egui::RichText::new("×").size(15.0)).frame(false))
                            .on_hover_text("收起这个按钮（仍可从托盘菜单重进）")
                            .clicked()
                        {
                            crate::info!("重入胶囊：用户收起");
                            self.reentry_pill_hidden = true;
                            self.last_offscreen = None;
                            ctx.request_repaint();
                        }
                    });
                });
            });
    }

    /// 当前显示的这块屏的状态（`active_screen` 为空时是主触控屏）。
    fn state(&self) -> snug_core::desk::DeskState {
        self.controller.state_of(self.active_screen.as_deref())
    }

    /// 后台查一次新版（C# `OnCheckUpdate`：`await _updates.CheckAsync()` 之后刷界面）。
    ///
    /// 默认检查 Rust 版的 GitHub Releases，定制构建可覆盖更新源。
    pub(crate) fn check_for_updates_at_startup(&mut self) {
        if self.config.auto_check_updates {
            self.start_update_check();
        }
    }

    fn start_update_check(&mut self) {
        use crate::settings::UpdateUiState;

        if self.update_rx.is_some() || self.install_rx.is_some() {
            return;
        }
        let service = snug_win::update::AppUpdateService::new(
            snug_win::update::CurlHttpClient::default(),
        );
        if !service.is_configured() {
            crate::warn!("设置：更新检查不可用，构建时指定的发布仓库无效");
            self.settings
                .set_update_state(UpdateUiState::CheckFailed("未配置发布仓库".to_string()));
            return;
        }

        crate::info!("设置：开始检查更新");
        self.settings.set_update_state(UpdateUiState::Checking);
        let (tx, rx) = std::sync::mpsc::channel();
        self.update_rx = Some(rx);
        if let Err(err) = std::thread::Builder::new()
            .name("snug-update-check".to_string())
            .spawn(move || {
                let _ = tx.send(service.check_for_update());
            })
        {
            self.update_rx = None;
            crate::warn!("设置：无法启动更新检查线程 {err}");
            self.settings.set_update_state(UpdateUiState::CheckFailed(err.to_string()));
        }
    }

    /// 每帧收一次后台检查的结果。
    fn poll_update_check(&mut self) {
        use crate::settings::UpdateUiState;
        use std::sync::mpsc::TryRecvError;

        let Some(rx) = &self.update_rx else { return };
        let outcome = match rx.try_recv() {
            Ok(outcome) => outcome,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.update_rx = None;
                self.install_after_update_check = false;
                crate::warn!("设置：更新检查线程异常结束");
                self.settings.set_update_state(UpdateUiState::CheckFailed(
                    "检查线程异常结束".to_string(),
                ));
                return;
            }
        };
        self.update_rx = None;
        let install_after_check = std::mem::take(&mut self.install_after_update_check);

        match outcome {
            Ok(result) if result.has_update => {
                let downloadable = result.is_downloadable();
                crate::info!(
                    "设置：发现新版本 v{}（当前 v{}）",
                    result.latest_version,
                    result.current_version
                );
                self.settings.set_update_state(UpdateUiState::Available {
                    version: result.latest_version.clone(),
                    downloadable,
                });
                self.settings.set_release_notes(&result.release_notes);
                self.last_update = Some(result);
                if install_after_check && downloadable {
                    self.start_install_update();
                }
            }
            Ok(result) => {
                crate::info!("设置：已是最新版本 v{}", result.current_version);
                self.settings.set_update_state(UpdateUiState::UpToDate);
                self.last_update = None;
            }
            Err(err) => {
                crate::warn!("设置：检查更新失败 {err}");
                self.settings
                    .set_update_state(UpdateUiState::CheckFailed(err.to_string()));
                self.last_update = None;
            }
        }
    }

    /// 下载 + 校验 + 解包，成功后交给 `apply-update.ps1` 并退出（C# `OnInstallUpdate`）。
    fn start_install_update(&mut self) {
        use crate::settings::UpdateUiState;

        let Some(check) = self.last_update.clone() else {
            crate::warn!("设置：还没有检查结果，无法安装更新");
            return;
        };
        let version = check.latest_version.clone();
        if self.elevated {
            let result = match snug_win::startup::is_elevated_login_executable() {
                Ok(true) => snug_win::apps::open_web_url(&check.release_url),
                Ok(false) => snug_win::apps::open_update_mode().inspect(|_| self.request_exit = true),
                Err(error) => Err(error),
            };
            if let Err(error) = result {
                self.settings.set_update_state(UpdateUiState::InstallFailed {
                    version,
                    message: format!("无法打开更新入口：{error}"),
                });
            }
            return;
        }
        crate::info!("设置：开始下载 v{version}");

        let service = snug_win::update::AppUpdateService::new(
            snug_win::update::CurlHttpClient::default(),
        );
        if !service.is_configured() {
            self.settings.set_update_state(UpdateUiState::InstallFailed {
                version,
                message: "未配置发布仓库".to_string(),
            });
            return;
        }

        self.settings.set_update_state(UpdateUiState::Downloading {
            version: version.clone(),
            progress: 0.0,
        });
        let (tx, rx) = std::sync::mpsc::channel();
        self.install_rx = Some(rx);
        let progress_tx = tx.clone();
        if let Err(err) = std::thread::Builder::new()
            .name("snug-update-download".to_string())
            .spawn(move || {
                let mut progress = |fraction: f64| {
                    let _ = progress_tx.send(InstallOutcome::Progress(fraction));
                };
                let outcome = service.download_and_prepare(&check, &mut progress);
                let _ = tx.send(InstallOutcome::Done(outcome));
            })
        {
            self.install_rx = None;
            crate::warn!("设置：无法启动下载线程 {err}");
            self.settings.set_update_state(UpdateUiState::InstallFailed {
                version,
                message: err.to_string(),
            });
        }
    }

    /// 每帧收一次下载进度与结果。
    fn poll_install_update(&mut self) {
        use crate::settings::UpdateUiState;
        use std::sync::mpsc::TryRecvError;

        loop {
            let Some(rx) = &self.install_rx else { return };
            let message = match rx.try_recv() {
                Ok(message) => message,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.install_rx = None;
                    crate::warn!("设置：下载线程异常结束");
                    let version = self
                        .last_update
                        .as_ref()
                        .map(|check| check.latest_version.clone())
                        .unwrap_or_default();
                    self.settings.set_update_state(UpdateUiState::InstallFailed {
                        version,
                        message: "下载线程异常结束".to_string(),
                    });
                    return;
                }
            };
            match message {
                InstallOutcome::Progress(fraction) => {
                    let version = self
                        .last_update
                        .as_ref()
                        .map(|check| check.latest_version.clone())
                        .unwrap_or_default();
                    self.settings.set_update_state(UpdateUiState::Downloading {
                        version,
                        progress: fraction as f32,
                    });
                }
                InstallOutcome::Done(outcome) => {
                    self.install_rx = None;
                    match outcome {
                        Ok(prepared) => {
                            crate::info!(
                                "设置：v{} 已下载并校验通过，交给 apply-update.ps1 后退出",
                                prepared.version
                            );
                            self.settings.set_update_state(UpdateUiState::Ready);
                            // 用户已点击安装，替换完成后按普通应用入口重新打开并请求 UAC。
                            match snug_win::update::launch_apply_script(&prepared, false) {
                                Ok(script) => {
                                    crate::info!("设置：替换脚本已启动 {}，本进程退出", script.display());
                                    self.request_exit = true;
                                }
                                Err(err) => {
                                    crate::warn!("设置：启动替换脚本失败 {err}");
                                    self.settings.set_update_state(UpdateUiState::InstallFailed {
                                        version: prepared.version,
                                        message: err.to_string(),
                                    });
                                }
                            }
                        }
                        Err(err) => {
                            crate::warn!("设置：下载/校验失败 {err}");
                            let version = self
                                .last_update
                                .as_ref()
                                .map(|check| check.latest_version.clone())
                                .unwrap_or_default();
                            self.settings.set_update_state(UpdateUiState::InstallFailed {
                                version,
                                message: err.to_string(),
                            });
                        }
                    }
                    return;
                }
            }
        }
    }

    /// 增量刷新设置窗里的日志框（C# `LogAppended` 事件的效果）。
    ///
    /// 首帧或跨天轮换时整体取末尾 200 行，之后只把新增的字节按行追加上去：
    /// 日志一天能写几万字，每帧 `read_to_string` 整份文件会把界面拖卡。
    fn refresh_logs(&mut self) {
        use std::io::{Read, Seek, SeekFrom};

        let Some(path) = crate::logging::current_file() else { return };
        let len = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
        if self.log_seen_len == 0 || len < self.log_seen_len {
            self.settings.set_logs(crate::logging::tail(200));
            self.log_seen_len = len;
            return;
        }
        if len == self.log_seen_len {
            return;
        }
        let Ok(mut file) = std::fs::File::open(&path) else { return };
        if file.seek(SeekFrom::Start(self.log_seen_len)).is_err() {
            return;
        }
        let mut buffer = Vec::new();
        if file.read_to_end(&mut buffer).is_err() {
            return;
        }
        self.log_seen_len = len;
        for line in String::from_utf8_lossy(&buffer).lines() {
            self.settings.append_log(line);
        }
    }

    /// 一次性收尾：撤托盘、撤手机屏、把窗口还回去、存配置。
    ///
    /// 真机上撞到过 **eframe 没有调 `on_exit`**（进程正常退出、日志里一行收尾都没有，
    /// 虚拟屏就留在桌面上）。所以收尾做成幂等，`on_exit` 和 `Drop` 都调它：
    /// 只要它被调用一次，桌面就不会留孤儿屏。
    pub fn finish(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        if self.update_only {
            self.ui_heartbeat.stop();
            self.controller.shutdown();
            return;
        }
        let (desktop_config, _) = self.desktop_settings.take_changes();
        if let Some(config) = desktop_config {
            self.config = config;
        }
        self.desktop_settings.close();
        crate::info!("收尾：开始（撤托盘 + 撤屏 + 归位窗口 + 存配置）");
        self.ui_heartbeat.stop();
        // 托盘要先撤掉：进程退出后留着图标，explorer 会留一个"幽灵图标"直到鼠标划过。
        self.tray = None;
        // 先让状态机收干净（窗口归位、手机屏撤除），再存配置。
        self.controller.shutdown();
        self.save_config();
        crate::info!("收尾：完成");
    }

    fn save_config(&mut self) -> bool {
        let file = self.paths.config_file();
        let result = self.config.save(&file);
        self.report_config_save(&file, result)
    }

    fn report_config_save(&mut self, file: &std::path::Path, result: std::io::Result<()>) -> bool {
        let error = match result {
            Ok(()) => {
                crate::info!("配置已保存 {}", file.display());
                None
            }
            Err(err) => {
                crate::warn!("配置保存失败 {}：{err}", file.display());
                Some(err.to_string())
            }
        };
        let saved = error.is_none();
        self.settings.set_config_save_error(error);
        self.desktop_settings.sync_runtime_from(&self.settings);
        for pane in self.secondary.values_mut() {
            pane.settings.sync_runtime_from(&self.settings);
        }
        saved
    }

    /// 让界面窗口跟着手机屏走：屏在就把窗口搬上去，屏没了就藏起来。
    ///
    /// 对应 C# 里 `PhoneHomeWindow` 始终待在虚拟屏上（由 `_displays.BoundsOf` 定位），
    /// 没有手机屏时整个程序只剩托盘图标。这条是"Rust 版看起来像不像原版"的关键，
    /// 所以失败时只记 warn，不阻塞界面。
    fn sync_window(
        &mut self,
        ctx: &egui::Context,
        phone_layout: Option<(snug_core::Rect, snug_core::Rect)>,
        computer_screen: bool,
    ) -> bool {
        let state = self.state();
        let ready = state.screen_phase == PhoneScreenPhase::Ready;
        // 有窗口铺在手机屏上时，我们只留底部那条指示条（C# 里 `PhoneHomeWindow` 隐、
        // `HomeBarWindow` 显）；没有窗口铺着时，整块手机屏都是资源库。
        //
        // 注意条件必须是「铺着 **且** 不在看列表」：点了指示条上的「‹ 资源库」之后
        // `list_visible` 变 true，但窗口还在手机屏上（`placed` 仍有值）。如果只看
        // `placed`，界面就永远停在指示条，用户怎么点都回不到资源库——真机反馈的
        // 「打开后没法返回那个列表」就是这条。
        // 设置窗打开时必须让窗口恢复整屏：设置窗是画在**当前窗口**里的 `egui::Window`，
        // 而指示条状态下窗口只有 1080×56，把它塞进去只会剩一条灰边（真机反馈）。
        let showing_bar =
            state.placed.is_some() && !state.list_visible && !self.settings.is_open()
                && !self.shots.is_open() && self.mobile_sheet.is_none()
                && state.screen_phase == PhoneScreenPhase::Ready;
        // 手机屏起来了就把预览让掉：我们只有一个窗口，C# 那边预览窗和手机屏窗是两个。
        if ready && self.preview.is_some() {
            self.preview = None;
            self.mobile_sheet = None;
            crate::info!("预览：手机屏已就绪，预览窗口让位");
        }
        if ready && let Some((full_screen, _)) = phone_layout {
            let native = (ctx.pixels_per_point() / self.applied_root_zoom).max(0.5);
            let zoom = touch_zoom(full_screen.width as f32, full_screen.height as f32, native);
            self.apply_ui_scale(ctx, if computer_screen { 1.0 } else { zoom }, "屏幕界面");
        }
        let computer_dock = computer_screen && !self.settings.is_open() && self.mobile_sheet.is_none();
        let bounds = match panel_destination(ready, self.preview.is_some(), self.settings.is_open(), self.pill_mode()) {
          PanelDestination::Remote => {
            if computer_dock {
                phone_layout.map(|(screen, _)| {
                    self.computer_library.bounds(screen, ctx.pixels_per_point() as f64)
                })
            } else if showing_bar && !computer_screen {
                phone_layout.map(|(_, bar)| bar)
            } else {
                phone_layout.map(|(full, _)| full)
            }
          }
          PanelDestination::Preview => self.preview_rect(ctx),
          PanelDestination::Reentry => self.pill_rect(ctx),
          PanelDestination::Offscreen => None,
        };

        let Some(bounds) = bounds else {
            // 手机屏不在了：**不能把窗口隐藏**。
            // 真机实测：窗口一旦 `Visible(false)`，eframe/winit 就不再出帧，
            // `update()` 几乎不跑 → 托盘点击、退出请求、后续搬窗全部失效。
            // 做法改成"挪到屏幕外"：Windows 认为它可见（帧照常来），用户看不见。
            self.last_phone_rect = None;
            if self.phone_window.is_none() {
                self.phone_window = snug_win::find_own_window(WINDOW_TITLE);
            }
            if self.last_offscreen != Some(true) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            }
            if let Some(hwnd) = self.phone_window {
                let far = snug_core::Rect::new(-30_000.0, -30_000.0, 540.0, 800.0);
                let mut request = snug_win::PlacementRequest::new(far);
                request.no_activate = true;
                if (self.last_offscreen != Some(true) || !snug_win::placement_matches(hwnd, &request, 2.0))
                    && snug_win::placement::apply_background(hwnd, &request) {
                    crate::info!("手机屏未就绪：界面窗口挪到屏幕外待命");
                    self.last_offscreen = Some(true);
                }
            }
            return false;
        };
        self.last_offscreen = Some(false);

        if self.phone_window.is_none() {
            self.phone_window = snug_win::find_own_window(WINDOW_TITLE);
        }
        let Some(hwnd) = self.phone_window else {
            crate::warn!("找不到自己的窗口「{WINDOW_TITLE}」，等待确认手机屏位置");
            return false;
        };

        // 除了"我们想要的矩形变了"，还要核对"窗口实际还在不在那里"：显示器 DPI 变化
        // （虚拟屏是 116.7%）时 winit 会按新比例自己改窗口尺寸，绕开 `SetWindowPos`，
        // 结果界面比屏小一圈、右边和底部留黑边。每帧比一次，不一致就重新摆。
        let mut request = snug_win::PlacementRequest::new(bounds);
        request.no_activate = (if computer_screen {
            computer_dock && !self.computer_library.expanded
        } else { showing_bar }) || self.pill_mode();
        request.focus_if_activated = computer_dock
            && self.computer_library.expanded
            && self.computer_library.request_focus();
        let placed_ok = self.last_phone_rect == Some(bounds)
            && snug_win::placement_matches(hwnd, &request, 2.0);
        if !placed_ok {
            // 尺寸与位置都交给 `SetWindowPos`（物理像素，和虚拟屏分辨率同一套单位）。
            //
            // 这里**不能**再发 `ViewportCommand::InnerSize`：那是 egui 的逻辑点，eframe 会按
            // `pixels_per_point` 换算回物理像素，和 `SetWindowPos` 抢同一个窗口尺寸。
            // `WS_EX_NOACTIVATE` 不能一直钉着：钉住以后这个窗口**永远拿不到键盘焦点**，
            // 资源库上的搜索框点了也打不出字（真机反馈）。
            //
            // C# 是按需设的（`PhoneHomeWindow.ShowOnDisplay` 里
            // `noActivate: !AcceptsKeys`）：只有"屏幕上是一个铺好的 App、界面只剩底下那条"
            // 时才不抢焦点。我们照这个口径：整屏资源库、设置、预览这些"要输入"的形态
            // 允许被点击激活；只剩底部指示条/胶囊时仍然不抢。
            //
            // 注意 `focus_if_activated` 保持 false：允许被**点**激活，但绝不主动抢前台，
            // 否则每一帧摆窗口都会把焦点从用户正在用的窗口上抢走。
            if snug_win::apply_placement(hwnd, &request) {
                crate::info!(
                    "{}：{}，搬到 ({}, {}) {}×{}",
                    if self.preview.is_some() {
                        "预览窗"
                    } else if self.pill_mode() {
                        "重入胶囊"
                    } else {
                        "手机屏界面"
                    },
                    if computer_dock {
                        "电脑屏左缘资源库"
                    } else if showing_bar {
                        "收成底部指示条"
                    } else if self.preview.is_some() {
                        "预览（只读）"
                    } else if self.pill_mode() {
                        "主屏右下角"
                    } else {
                        "铺满资源库"
                    },
                    bounds.x,
                    bounds.y,
                    bounds.width,
                    bounds.height
                );
                self.last_phone_rect = Some(bounds);
            } else {
                crate::warn!("搬动手机屏界面失败（SetWindowPos 返回失败）");
                self.last_phone_rect = None;
                return false;
            }
        }
        placed_ok || snug_win::placement_matches(hwnd, &request, 2.0)
    }

    /// 预览窗该摆在哪：主屏工作区里按机型比例居中。
    ///
    /// 缩放规则照 C# `ScreenFit.ComputePreviewLayout`：最宽取工作区 72%、最高取 84% 减 48，
    /// 缩放上限 0.84、下限 0.35。C# 用 `ScaleTransform` 缩整个界面，egui 这边用
    /// `zoom_factor` 达到同样效果——窗口物理尺寸 = 设计点 × 缩放 × 屏幕原生 DPI。
    ///
    /// 返回 `None` 表示拿不到主屏区域，调用方按"没有手机屏"处理（窗口挪到屏幕外）。
    fn desktop_layout(&self, ctx: &egui::Context) -> Option<(snug_core::Rect, f32)> {
        let area = self.controller.main_area()?;
        let screen = selected_screen_config(
            &self.config,
            displayed_screen(&self.active_screen, &self.preview),
        ).unwrap_or_default();
        let fit = snug_core::ScreenPlan::fit_of(&screen);
        let (design_width, design_height, scale) = snug_core::ScreenFit::compute_preview_layout(
            snug_core::Size::new(area.width, area.height),
            &fit,
        );
        let native = f64::from(ctx.pixels_per_point() / self.applied_root_zoom);
        let width = design_width * scale * native;
        let height = design_height * scale * native;
        let rect = snug_core::Rect::new(
            area.x + (area.width - width) / 2.0,
            area.y + (area.height - height) / 2.0,
            width,
            height,
        );
        Some((rect, touch_zoom(width as f32, height as f32, native as f32)))
    }

    /// 在下一帧更新触控界面的缩放。桌面设置继续按所在显示器的 DPI 绘制。
    fn apply_ui_scale(&mut self, ctx: &egui::Context, scale: f32, why: &str) {
        if (self.root_zoom - scale).abs() > 0.01 {
            self.root_zoom = scale;
            ctx.request_repaint();
            crate::info!("{why}：界面缩放 {scale:.2}");
        }
    }

    /// 预览模式的窗口矩形；保留预览临时选中的屏幕。
    fn preview_rect(&mut self, ctx: &egui::Context) -> Option<snug_core::Rect> {
        let (rect, scale) = self.desktop_layout(ctx)?;
        self.apply_ui_scale(ctx, scale, "预览");
        Some(rect)
    }

    /// 开桌面预览（C# `OpenScreenPreview`）。
    ///
    /// C# 里手机屏已经就绪时不去开预览窗，而是把资源库列表翻出来——这里保持一致。
    pub(crate) fn open_preview(&mut self, ctx: &egui::Context) {
        let state = self.state();
        if state.screen_phase == PhoneScreenPhase::Ready {
            crate::info!("预览：手机屏已就绪，改为回到资源库列表");
            if self.selected_computer_screen() {
                self.computer_library.expanded = true;
            }
            self.controller.show_list_of(self.active_screen.as_deref());
            return;
        }
        if self.preview.is_some() {
            return;
        }
        crate::info!("预览：打开桌面预览（只读）");
        // 先把窗口摆正，下一帧 `sync_window` 会按实际可摆放的矩形再校准一次。
        self.last_phone_rect = None;
        self.last_offscreen = None;
        self.preview = Some(PreviewState {
            active_screen: self.active_screen.clone(),
            capture: None,
        });
        self.computer_library.expanded = self.selected_computer_screen();
        if self.preview_rect(ctx).is_none() {
            crate::warn!("预览：暂未取得主屏工作区，等待下一次布局采样");
        }
        ctx.request_repaint();
    }

    /// 命令行预览可直接打开全部应用、搜索或置顶管理页，便于检查实际渲染。
    pub(crate) fn set_preview_library(&mut self, all: bool, search: Option<String>, pins: bool) {
        if self.preview.is_some() {
            self.library_ui.set_preview_page(all, search, pins);
        }
    }

    /// Capture this preview's rendered framebuffer, including occluded OpenGL windows.
    pub(crate) fn capture_preview_to(&mut self, path: std::path::PathBuf) {
        if let Some(preview) = &mut self.preview {
            preview.capture = Some(PreviewCapture {
                path,
                started: std::time::Instant::now(),
                requested: false,
            });
        }
    }

    fn poll_preview_capture(&mut self, ctx: &egui::Context) {
        let Some(preview) = &mut self.preview else {
            return;
        };
        let Some(capture) = &mut preview.capture else {
            return;
        };
        let image = ctx.input(|input| {
            input.events.iter().find_map(|event| {
                if let egui::Event::Screenshot { image, .. } = event {
                    Some(image.clone())
                } else {
                    None
                }
            })
        });
        if let Some(image) = image {
            let path = capture.path.clone();
            preview.capture = None;
            let rgba = image
                .pixels
                .iter()
                .flat_map(|pixel| pixel.to_array())
                .collect();
            if let Some(image) = snug_win::screenshot::PixelImage::new(
                image.size[0] as i32,
                image.size[1] as i32,
                rgba,
            ) {
                match std::fs::write(&path, snug_win::screenshot::encode_png(&image)) {
                    Ok(()) => crate::info!("预览截图已保存 {}", path.display()),
                    Err(error) => crate::warn!("预览截图写入失败：{error}"),
                }
            }
        } else if !capture.requested
            && capture.started.elapsed() >= std::time::Duration::from_secs(3)
        {
            capture.requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    /// 关掉桌面预览，界面窗口回到屏幕外待命。
    fn close_preview(&mut self, ctx: &egui::Context) {
        if self.preview.take().is_some() {
            self.mobile_sheet = None;
            crate::info!("预览：关闭");
            self.apply_ui_scale(ctx, 1.0, "屏幕界面");
            self.last_phone_rect = None;
            self.last_offscreen = None;
            ctx.request_repaint();
        }
    }

    /// 开机自启服务（每次都按当前 exe 现取，换目录后也能对上）。
    fn startup_service() -> snug_win::StartupService<snug_win::startup::SystemRunner> {
        snug_win::StartupService::for_current_exe()
    }

    fn autostart_change_pending(&self) -> bool {
        self.autostart_requested.is_some()
            || self.autostart_job.as_ref().is_some_and(|job| job.changing)
    }

    fn poll_autostart(&mut self, ctx: &egui::Context, settings_open: bool) {
        const QUERY_INTERVAL: std::time::Duration = std::time::Duration::from_secs(10);
        if let Some(job) = &self.autostart_job {
            match job.receiver.try_recv() {
                Ok(sample) => {
                    self.autostart = Some(sample.enabled);
                    if job.changing || sample.error.is_some() {
                        self.autostart_error = sample.error;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.autostart_error = Some("后台启动状态读取失败".into());
                }
            }
            self.autostart_job = None;
            self.autostart_checked = settings_open.then(std::time::Instant::now);
        }
        if !settings_open {
            self.autostart_checked = None;
        }
        let requested = self.autostart_requested.take();
        if requested.is_none()
            && (!settings_open || self.autostart_checked.is_some_and(|last| last.elapsed() < QUERY_INTERVAL))
        {
            return;
        }
        match start_settings_probe(ctx, "snug-autostart", move || {
            let service = Self::startup_service();
            let change = requested.map(|enabled| service.set_enabled(enabled).map_err(|error| error.to_string()));
            let enabled = service.is_enabled();
            let error = match change {
                Some(Err(error)) => Some(error),
                Some(Ok(())) if requested != Some(enabled) => Some("未能确认后台启动设置已生效".into()),
                _ => None,
            };
            if let Some(error) = &error {
                crate::warn!("设置：后台启动设置失败：{error}");
            } else if requested.is_some() {
                crate::info!("设置：开机自启 → {enabled}（任务 {}）", service.task_name());
            }
            AutostartProbe { enabled, error }
        }) {
            Ok(receiver) => self.autostart_job = Some(AutostartJob { changing: requested.is_some(), receiver }),
            Err(error) => {
                self.autostart_checked = Some(std::time::Instant::now());
                self.autostart_error = Some(format!("后台启动状态读取失败：{error}"));
            }
        }
    }

    /// 把界面读到的运行态喂给设置窗（对应 C# 每次打开设置窗时的 `Refresh`）。
    fn refresh_settings_status(&mut self, ctx: &egui::Context) {
        let needs_logs = self.settings.needs_logs() || self.desktop_settings.needs_logs()
            || self.secondary.values().any(|pane| pane.settings.needs_logs());
        self.poll_driver_probe(ctx, needs_logs);
        let state = self.state();
        let failed_resolution_screen = failed_resolution_screen(
            &self.config,
            self.active_screen.as_deref(),
            state.notice,
        );
        let broker_status = snug_win::driver_health::broker_status();
        let driver_broker_connected = matches!(broker_status, snug_win::vdd_broker::BrokerStatus::Connected);
        let driver_connection_result = match broker_status {
            snug_win::vdd_broker::BrokerStatus::Failed(snug_win::vdd_broker::BrokerFailure::Cancelled)
                if self.driver_retry.is_none() => Some("已取消管理员授权，可重试连接。".into()),
            _ => self.driver_connection_result.clone(),
        };
        let status = StatusInfo {
            autostart: self.autostart,
            autostart_changing: self.autostart_change_pending(),
            autostart_error: self.autostart_error.clone(),
            pipe_available: self.pipe_ready,
            driver_health: self.driver_health.clone(),
            driver_broker_connected,
            driver_reconnecting: self.driver_retry.is_some(),
            driver_connection_result,
            screen_failure: state.screen_failure,
            screen_retry_exhausted: state.screen_retry_exhausted,
            failed_resolution_screen,
            windows_primary_status: self.controller.windows_primary_status(),
            crossdesk_restart: self.controller.restart_status(),
            rustdesk_viewport: self.controller.rustdesk_viewport(),
            elevated: self.elevated,
            protected_login_copy: self.protected_login_copy,
            phone_screen_ready: state.screen_phase == PhoneScreenPhase::Ready,
            phone_scale_percent: state
                .display_id
                .and_then(|id| self.display_layout.phone_scale_percent(id)),
            can_reenter: self.controller.can_reenter(),
            status_summary: self.screen_status_summary(state.screen_phase),
            current_version: snug_core::version::APP_VERSION.to_string(),
            self_contained: true,
        };
        self.settings.set_status(status);
        // 日志框：只在"驱动与日志"页增量刷新，别每帧把整个文件读进文本框。
        if needs_logs {
            self.refresh_logs();
        }
        if self.desktop_settings.is_open() {
            self.desktop_settings.sync_runtime_from(&self.settings);
        }
    }

    pub fn open_desktop_settings(&mut self, tab: SettingsTab) {
        crate::info!("桌面设置：收到打开请求");
        self.desktop_settings.open(tab);
    }

    pub fn open_update_settings(&mut self) {
        self.start_update_check();
        self.install_after_update_check = self.update_rx.is_some();
    }

    fn apply_desktop_settings(&mut self, ctx: &egui::Context) {
        let (config, actions) = self.desktop_settings.take_changes();
        if let Some(config) = config {
            let before = std::mem::replace(&mut self.config, config);
            self.apply_settings_change(ctx, &before, SettingsOutcome::Changed);
        }
        for action in actions {
            self.apply_setting(action, ctx);
        }
    }

    fn apply_settings_change(&mut self, ctx: &egui::Context, before: &AppConfig, outcome: SettingsOutcome) {
        if outcome != SettingsOutcome::Changed {
            return;
        }
        // A failed edit that removes a pinned desk must restore its screen and mode as well.
        let saved = self.save_config();
        if !saved && let Some(attempted) = revert_unsaved_primary_edit(&mut self.config, before) {
            self.settings.sync_committed_screens(&attempted, &self.config);
            for pane in self.secondary.values_mut() {
                pane.settings.sync_committed_screens(&attempted, &self.config);
            }
            self.desktop_settings.sync_config(&self.config);
            ctx.request_repaint_of(egui::ViewportId::ROOT);
            return;
        }
        let mode = self.config.phone_screen_mode();
        if mode != before.phone_screen_mode() {
            crate::info!("设置：手机屏显示方式 → {mode:?}");
            self.controller.set_phone_screen_mode(mode);
        }
        self.settings.sync_committed_screens(before, &self.config);
        for pane in self.secondary.values_mut() {
            pane.settings.sync_committed_screens(before, &self.config);
        }
        self.desktop_settings.sync_config(&self.config);
        if repair_removed_screen_selection(&mut self.active_screen, &self.config) {
            self.controller.set_active_screen(self.active_screen.clone());
            self.last_phone_rect = None;
            self.last_offscreen = None;
        }
        if let Some(preview) = &mut self.preview {
            repair_removed_screen_selection(&mut preview.active_screen, &self.config);
        }
        let impact = crate::settings::classify_change(before, &self.config);
        if saved && let Some(hint) = crate::settings::change_hint(impact) {
            crate::info!("设置：{hint}");
        }
        match impact {
            ChangeImpact::RebuildPhoneScreen => self.controller.apply_screens(&self.config),
            ChangeImpact::ReloadGestures => self.controller.apply_gesture_settings(&self.config),
            ChangeImpact::Screens => self.controller.apply_screens(&self.config),
            ChangeImpact::Theme | ChangeImpact::RefreshHomeBar | ChangeImpact::None => {}
        }
        ctx.request_repaint_of(egui::ViewportId::ROOT);
    }

    fn poll_driver_retry(&mut self) {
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
                "上次连接成功"
            }
            Ok(Err(error)) => {
                crate::warn!("驱动：{error}");
                "虚拟屏准备失败。可重试连接或修复组件，详情见运行日志。"
            }
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                crate::warn!("驱动：连接任务意外停止");
                "连接任务已停止，可重试连接。"
            }
        };
        self.driver_retry = None;
        self.driver_health_checked = None;
        self.driver_connection_result = Some(message.into());
        self.controller.complete_driver_startup();
    }

    pub(crate) fn prepare_driver_at_startup(&mut self, ctx: &egui::Context, allow_install: bool) {
        self.start_driver_task(ctx, move || crate::driver::prepare_at_startup(allow_install));
        if self.driver_retry.is_none() {
            self.controller.complete_driver_startup();
        }
    }

    fn start_driver_task(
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
                self.driver_connection_result = Some(format!("无法启动连接任务：{error}"))
            }
        }
    }

    fn poll_driver_probe(&mut self, ctx: &egui::Context, diagnostics_open: bool) {
        const PIPE_INTERVAL: std::time::Duration = std::time::Duration::from_millis(250);
        const HEALTH_INTERVAL: std::time::Duration = std::time::Duration::from_secs(3);
        if let Some(worker) = &mut self.driver_probe
            && worker.pending
        {
            match worker.try_recv() {
                Ok(probe) => {
                    if probe.pipe_ready != self.pipe_ready {
                        let status = if probe.pipe_ready { "就绪" } else { "未就绪" };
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
            && self.driver_health_checked.is_none_or(|last| last.elapsed() >= HEALTH_INTERVAL);
        if !probe_health && self.driver_probe_checked.is_some_and(|last| last.elapsed() < PIPE_INTERVAL) {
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
        if !self.driver_probe.as_mut().is_some_and(|worker| worker.request(probe_health)) {
            crate::warn!("驱动：诊断工作线程已退出");
            self.driver_probe = None;
        }
    }

    fn start_display_diagnostics(&mut self, ctx: &egui::Context, trigger: CaptureTrigger) {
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
                self.display_diagnostics = Some(DisplayDiagnosticsJob { stop: Some(stop), result });
                DisplayDiagnosticsStatus::Capturing { automatic }
            }
            Err(error) => DisplayDiagnosticsStatus::Failed(error.to_string()),
        };
        self.settings.set_display_diagnostics_status(status);
    }

    fn stop_display_diagnostics(&mut self) {
        if let Some(stop) = self.display_diagnostics.as_mut().and_then(|job| job.stop.take()) {
            let _ = stop.send(());
            self.settings.set_display_diagnostics_status(DisplayDiagnosticsStatus::Saving);
        }
    }

    fn poll_display_diagnostics(&mut self) {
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
                DisplayDiagnosticsStatus::Failed("诊断任务意外中止".into())
            }
        };
        self.display_diagnostics = None;
        self.settings.set_display_diagnostics_status(status);
    }

    /// 执行设置窗排出来的动作。副作用都在这里落地，`settings.rs` 本身不做事。
    fn apply_setting(&mut self, action: SettingsAction, ctx: &egui::Context) {
        match action {
            SettingsAction::ReenterScreen => {
                crate::info!("设置：进入手机屏");
                self.controller.reenter();
            }
            SettingsAction::OpenPreview => {
                crate::info!("设置：预览界面");
                self.open_preview(ctx);
            }
            SettingsAction::OpenProjection => {} // Consumed by the desktop viewport.
            SettingsAction::SetAutoStart(on) => {
                self.autostart_requested = Some(on);
                self.autostart_error = None;
            }
            SettingsAction::OpenLogDirectory => {
                let dir = self.paths.log_directory();
                crate::info!("设置：打开日志目录 {}", dir.display());
                if let Err(err) = snug_win::apps::open_directory(&dir) {
                    crate::warn!("打开日志目录失败：{err}");
                }
            }
            SettingsAction::StartDisplayDiagnostics => {
                self.start_display_diagnostics(ctx, CaptureTrigger::Manual);
            }
            SettingsAction::StopDisplayDiagnostics => self.stop_display_diagnostics(),
            SettingsAction::RetryPhoneScreen(screen) => {
                self.controller.retry_exhausted_screen(screen.as_deref().or(self.active_screen.as_deref()));
            }
            SettingsAction::OpenWindowsDisplaySettings => {
                if let Err(error) = snug_win::apps::open_display_settings() {
                    crate::warn!("打开 Windows 显示设置失败：{error}");
                }
            }
            SettingsAction::OpenRepository => {
                const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
                let repository = if REPOSITORY.is_empty() {
                    snug_win::update::ReleaseRepo::from_default()
                        .map(|repo| format!("https://github.com/{}", repo.slug()))
                } else {
                    Some(REPOSITORY.to_owned())
                };
                let result = repository
                    .ok_or_else(|| std::io::Error::other("未配置有效的仓库地址"))
                    .and_then(|url| snug_win::apps::open_web_url(&url));
                if let Err(err) = result {
                    crate::warn!("打开仓库主页失败：{err}");
                }
            }
            SettingsAction::RestartElevated => {
                if self.elevated {
                    crate::info!("设置：已经是管理员，无需重启");
                } else {
                    match snug_win::restart_elevated(&["--wait-for-parent".into(), std::process::id().to_string()]) {
                        Ok(()) => {
                            crate::info!("设置：已请求以管理员身份重启，本进程退出");
                            self.request_exit = true;
                        }
                        Err(err) => crate::warn!("提权重启失败（可能是 UAC 被取消）：{err}"),
                    }
                }
            }
            SettingsAction::CheckUpdate => self.start_update_check(),
            SettingsAction::RestartCrossDesk(host) => self.controller.request_crossdesk_restart(host),
            SettingsAction::InstallUpdate => self.start_install_update(),
            SettingsAction::InstallDriver => {
                self.start_driver_task(ctx, crate::driver::install_and_connect);
            }
            SettingsAction::RetryDriverConnection => {
                self.start_driver_task(ctx, crate::driver::retry_connection);
            }
            SettingsAction::RetryResolution(id) => self.controller.retry_resolution(id),
            SettingsAction::UnpinScreenById(id) => {
                if self.preview.is_none() { self.clear_primary_screen(&id, ctx); }
            }
            SettingsAction::DismissScreenById(id) => {
                if self.preview.is_none() { self.dismiss_displayed_screen(Some(&id), ctx); }
            }
            SettingsAction::RetrySaveConfig => {
                self.save_config();
            }
            SettingsAction::DismissScreen => self.dismiss_active_screen(ctx),
            SettingsAction::ApplyGestureSettings => {
                crate::info!("设置：手势配置已变，重建钩子");
                self.controller.apply_gesture_settings(&self.config);
            }
        }
    }

    /// 铺着窗口时的那一条底部指示条（对应 C# `HomeBarWindow`）。
    ///
    /// 这一条要**一直盖在被铺开的窗口上面**，否则用户没法回到资源库；所以它由我们
    /// 自己的置顶窗口承担（`PlacementRequest` 默认 `topmost`）。
    fn draw_home_bar(&mut self, ctx: &egui::Context) {
        self.draw_mobile_bar(ctx);
    }

    /// 手机屏当前阶段的简短文案。
    fn phase_text(phase: PhoneScreenPhase) -> &'static str {
        match phase {
            PhoneScreenPhase::Off => "手机屏：关",
            PhoneScreenPhase::Preparing => "手机屏：准备中",
            PhoneScreenPhase::Ready => "手机屏：在线",
            PhoneScreenPhase::Failed => "手机屏：失败",
        }
    }

    fn screen_status_summary(&self, phase: PhoneScreenPhase) -> String {
        let status = Self::phase_text(phase);
        if self.controller.reconnect_ticket().is_some() {
            format!("{status} · 等待远控重连")
        } else if phase == PhoneScreenPhase::Ready && self.controller.asklink_new_screen() {
            format!("{status} · 连连控连接后新增了屏幕，请断开后在 15 秒内重连，再选择新屏")
        } else if phase == PhoneScreenPhase::Ready && self.controller.crossdesk_new_screen() {
            format!("{status} · 若 CrossDesk 未列出新屏，请在所有远控断开后重启被控端，再重新选屏")
        } else {
            status.to_string()
        }
    }
}

impl eframe::App for PhoneHomeApp {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if !self.viewport_scaling_initialized {
            // Keyboard zoom in egui is global, so it would also resize the other windows.
            ctx.options_mut(|options| options.zoom_with_keyboard = false);
            ctx.on_end_pass("snug-viewport-ime", std::sync::Arc::new(scale_viewport_ime));
            self.viewport_scaling_initialized = true;
        }

        if raw.viewport_id == egui::ViewportId::ROOT {
            self.applied_root_zoom = self.root_zoom;
        }
        let zoom = apply_touch_viewport_zoom(raw, self.applied_root_zoom);
        ctx.data_mut(|data| data.insert_temp(egui::Id::new(VIEWPORT_ZOOM), zoom));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.finish();
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.library.set_pins(&self.config.pinned_apps);
        // 主题：每帧核对一次（`Auto` 还要看系统设置变没变），变了才重建样式。
        let dark = crate::theme::resolve_dark(self.config.theme);
        if dark != self.dark || self.palette.dark != dark {
            self.dark = dark;
            self.palette = crate::theme::palette(dark);
            crate::theme::apply(ctx, dark);
            crate::info!(
                "主题：{}（{}）",
                self.config.theme.label(),
                if dark { "深色" } else { "浅色" }
            );
        }

        // 关闭请求在自己的代码里拦一次：真机上 eframe 的 `on_exit` 没被调用过，
        // 结果虚拟屏留在了桌面上。这里收尾是可靠的（进程还活着，事件循环还在跑）。
        if ctx.input(|i| i.viewport().close_requested()) {
            crate::info!("界面收到关闭请求");
            self.finish();
        }
        if self.update_only {
            if self.finished {
                return;
            }
            self.poll_update_check();
            self.poll_install_update();
            self.settings.show_update_only(ctx);
            for action in self.settings.take_actions() {
                match action {
                    SettingsAction::CheckUpdate => self.start_update_check(),
                    SettingsAction::InstallUpdate => self.start_install_update(),
                    _ => {}
                }
            }
            if self.request_exit {
                self.finish();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else if self.update_rx.is_some() || self.install_rx.is_some() {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
            return;
        }
        // 数据目录里的 `quit.request`：给脚本/外部程序一个"体面退出"的入口。
        // 真机上 `CloseMainWindow` 会让进程直接消失、不走任何 Rust 收尾，这条才是
        // 能保证"撤屏 + 归位窗口"的路。
        let quit_flag = self.paths.data_dir().join("quit.request");
        if quit_flag.exists() {
            let _ = std::fs::remove_file(&quit_flag);
            crate::info!("收到退出请求文件，开始收尾");
            self.finish();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        self.apply_desktop_settings(ctx);
        if self.preview.is_none() {
            let target = self.controller.uu_streamed_panel();
            if target != self.last_uu_panel {
                if self.last_uu_panel.is_none() {
                    self.before_uu_panel = self.active_screen.clone();
                }
                if target.is_some() || self.active_screen == self.last_uu_panel {
                    self.active_screen = target.clone().or_else(|| self.before_uu_panel.take());
                    self.last_phone_rect = None;
                    self.last_offscreen = None;
                }
                self.last_uu_panel = target;
            }
        }
        self.poll_preview_capture(ctx);
        // 手势钩子跟着手机屏与配置走（区域没变时什么都不做）。
        // 缩放、摆窗和触控共享本帧的显示器快照，避免每帧重复全量枚举。
        let state = self.state();
        let phone_id = if state.screen_phase == PhoneScreenPhase::Ready { state.display_id } else { None };
        let secondary = self.secondary_screens();
        let mut ids: Vec<_> = phone_id.into_iter().chain(secondary.iter().filter_map(|(_, state)| state.display_id)).collect();
        ids.sort_unstable();
        ids.dedup();
        self.display_layout.refresh(self.desktop_settings.is_open(), &ids);
        let phone_layout = phone_id.and_then(|id| self.display_layout.phone_bounds(id));
        let computer_screen = (phone_id.is_some() || self.preview.is_some()) && self.selected_computer_screen();
        if !computer_screen {
            self.computer_library.expanded = false;
        }

        // 选区结束 → 在选区上方弹"复制"气泡（C# `ShowCopySelectionBubble`）。
        let selection_target = |at| {
            std::iter::once(&state).chain(secondary.iter().map(|(_, state)| state)).find_map(|state| {
                let layout = state.display_id.and_then(|id| self.display_layout.phone_bounds(id))?;
                if state.screen_phase == PhoneScreenPhase::Ready && !state.list_visible && layout.0.contains(at) {
                    state.placed.as_ref().map(|placed| placed.window.key)
                } else {
                    None
                }
            })
        };
        for event in self.controller.take_selection_events() {
            match event {
                TouchEvent::SelectionCompleted(at) if self.config.copy_after_selection => {
                    self.copy_target = selection_target(at);
                    if self.copy_target.is_some() { self.bubble.show_at(at); } else { self.bubble.hide(); }
                }
                _ => { self.copy_target = None; self.bubble.hide(); }
            }
        }
        if let Some(at) = self.bubble.poll(ctx, self.applied_root_zoom) {
            let copied = self.copy_target.take().filter(|&key| selection_target(at) == Some(key))
                .is_some_and(|key| self.controller.copy_selection_at(at, key));
            crate::info!(
                "复制气泡：{}",
                if copied { "已发送复制快捷键" } else { "未能复制（前台窗口不符或注入被挡）" }
            );
        }

        // 托盘事件：菜单点击、双击。先把事件收齐再处理，避免与 `apply_setting` 抢借用。
        let tray_commands = self.tray.as_mut().map(|tray| tray.poll()).unwrap_or_default();
        for command in tray_commands {
            match command {
                TrayCommand::OpenSettings(tab) => {
                    let tab = if tab == 0 { SettingsTab::Screens } else { SettingsTab::from_index(tab) };
                    self.open_desktop_settings(tab);
                    ctx.request_repaint();
                }
                TrayCommand::OpenPreview => {
                    crate::debug!("托盘：预览手机界面");
                    self.open_preview(ctx);
                }
                TrayCommand::OpenProjection => {
                    self.desktop_settings.sync_config(&self.config);
                    self.desktop_settings.open_projection();
                    ctx.request_repaint();
                }
                TrayCommand::Reenter => {
                    crate::info!("托盘：重新进入手机屏");
                    self.controller.reenter();
                    ctx.request_repaint();
                }
                TrayCommand::EndInterruptedRemote(ticket) => {
                    self.controller.end_interrupted_remote(ticket);
                }
                TrayCommand::ClearPrimary(id) => self.clear_primary_screen(&id, ctx),
                TrayCommand::SetPhoneScreenMode(mode) => {
                    let before = self.config.clone();
                    self.config.set_phone_screen_mode(mode);
                    self.apply_settings_change(ctx, &before, SettingsOutcome::Changed);
                }
                TrayCommand::Quit => {
                    crate::info!("托盘：退出（先还原窗口）");
                    // 先收尾再关窗：关窗之后 Rust 侧可能一行都跑不到（真机实测）。
                    self.finish();
                    self.request_exit = true;
                }
            }
        }
        {
            let state = self.state();
            let summary = self.screen_status_summary(state.screen_phase);
            let ready = state.screen_phase == PhoneScreenPhase::Ready;
            let reenter = self.controller.can_reenter();
            let reconnect = self.controller.reconnect_ticket();
            if let Some(tray) = &mut self.tray {
                tray.set_status(&summary, ready);
                tray.set_phone_screen_mode(self.config.phone_screen_mode());
                tray.set_reenter_available(reenter);
                tray.set_primary_screen(self.config.windows_primary_screen.as_deref());
                tray.set_reconnect_ticket(reconnect);
            }
        }
        // 托盘事件来自另一个消息窗口，egui 没有输入就不会重绘；靠这个定时器
        // 让 `poll` 有节奏地跑起来（200ms 足够，不是每帧空转）。
        ctx.request_repaint_after(std::time::Duration::from_millis(200));

        // 界面窗口跟着手机屏走（对应 C# 里 PhoneHomeWindow 一直待在虚拟屏上）。
        let root_positioned = self.sync_window(ctx, phone_layout, computer_screen);
        let mut touch = self.show_secondary_screens(ctx, &secondary);
        if !computer_screen
            && let (Some((full, _)), Some(panel)) = (phone_layout, self.last_phone_rect)
            && let Some(region) = crate::controller::TouchPane::for_display(&state, full, panel)
        {
            touch.push(region);
        }
        self.controller.sync_touch(&self.config, &touch, self.bubble.screen_bounds(ctx.pixels_per_point() as f64));

        // 截图覆盖层：过期检查 + 画在最上层。
        self.shots.poll();
        self.shots.show(ctx);

        // 设置窗：先执行上一帧排出的动作，再画这一帧（动作会影响配置和控制器状态）。
        self.poll_update_check();
        self.poll_install_update();
        // 资源库：收扫描结果；手机屏就绪或太久没扫就重扫一次。
        self.library.poll();
        if self.library.needs_scan(false) {
            self.library.start_scan();
        }
        for action in self.settings.take_actions() {
            self.apply_setting(action, ctx);
        }
        self.poll_driver_retry();
        self.poll_display_diagnostics();
        if let Some(trigger) = automatic_capture_trigger(&state, &mut self.captured_display_failure) {
            self.start_display_diagnostics(ctx, trigger);
        }
        let settings_open = self.settings.is_open() || self.desktop_settings.is_open()
            || self.secondary.values().any(|pane| pane.settings.is_open());
        self.poll_autostart(ctx, settings_open);
        if settings_open {
            self.refresh_settings_status(ctx);
        }
        if !self.request_exit && self.desktop_settings.is_open() {
            let state = self.state();
            let display_id = state.display_id.filter(|_| {
                state.screen_phase == PhoneScreenPhase::Ready
                    && self.config.phone_screen_mode() != PhoneScreenMode::Off
            });
            self.desktop_settings.show(ctx, self.display_layout.desktop_monitors(), display_id);
        }
        // 设置窗画在手机屏这块界面上：用户是在手机（UU 远程）上操作的，独立窗口开在
        // 电脑主屏反而看不见。顶部有「返回」可以关掉，标题栏的 X 也能关。
        let showing_settings = self.settings.is_open();
        if self.settings.live_screen().is_some_and(|screen| {
            crate::controller::selected_screen_id(&self.config, self.active_screen.as_deref()).as_deref() != Some(screen)
        }) {
            self.settings.close();
            ctx.request_repaint();
            return;
        }
        if showing_settings && !root_positioned {
            self.library_ui.hide();
            self.computer_library.hide();
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        }
        let before = self.config.clone();
        let outcome = self.settings.show(ctx, &mut self.config);
        self.apply_settings_change(ctx, &before, outcome);
        if self.request_exit {
            // 同样先收尾：关窗之后 Rust 侧可能一行都跑不到。
            self.finish();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if showing_settings || self.settings.is_open() {
            self.library_ui.hide();
            self.computer_library.hide();
            if !self.settings.is_open() {
                ctx.request_repaint();
            }
            return;
        }

        // 手机屏被收起、还能重进：窗口缩成主屏右下角的小胶囊（C# `PhoneReentryWindow`）。
        if self.pill_mode() {
            self.library_ui.hide();
            self.computer_library.hide();
            self.draw_pill(ctx);
            return;
        }
        let computer_bounds = phone_layout.map(|(full, _)| full)
            .or_else(|| self.preview.as_ref().and(self.last_phone_rect));
        if computer_screen && let Some(screen) = computer_bounds {
            self.library_ui.hide();
            if self.mobile_sheet.is_some() {
                self.computer_library.hide();
                self.draw_screen_picker(ctx);
            } else {
                let state = self.state();
                if let Some(config) = selected_screen_config(&self.config, displayed_screen(&self.active_screen, &self.preview)) {
                    self.computer_library.screen_name = config.name;
                }
                match self.computer_library.show(ctx, &mut self.library, screen, state.work.is_some(), &state.borrowed, self.preview.is_some()) {
                    Some(ComputerAction::Focus(window)) if self.preview.is_none() => {
                        self.controller.focus_window(window.key, screen);
                    }
                    Some(ComputerAction::Return(key)) if self.preview.is_none() => {
                        self.controller.return_borrowed(self.active_screen.as_deref(), key);
                    }
                    Some(ComputerAction::Focus(_) | ComputerAction::Return(_)) => {}
                    Some(ComputerAction::Library(action)) => self.apply_library_action(action, ctx),
                    None => {}
                }
            }
            return;
        }

        self.computer_library.hide();
        // 有窗口铺在手机屏上时，界面只剩底部指示条（C#：PhoneHomeWindow 隐、HomeBarWindow 显）。
        // 和 `sync_window` 同一个条件：点了「‹ 资源库」之后 `list_visible=true`，即使窗口
        // 还铺在手机屏上，也必须回到资源库列表。
        let bar_state = self.state();
        if bar_state.placed.is_some()
            && !bar_state.list_visible
            && !self.settings.is_open()
            && self.mobile_sheet.is_none()
        {
            self.library_ui.hide();
            if !self.shots.is_open() {
                self.draw_home_bar(ctx);
            }
            return;
        }

        self.draw_mobile_home(ctx);
    }
}

impl PhoneHomeApp {
    fn selected_computer_screen(&self) -> bool {
        let state = self.state();
        if self.preview.is_none() && state.display_id.is_some() {
            return state.behavior == snug_core::ScreenBehavior::Computer;
        }
        selected_screen_config(&self.config, displayed_screen(&self.active_screen, &self.preview))
            .is_some_and(|screen| screen.enabled && screen.effective_behavior() == snug_core::ScreenBehavior::Computer)
    }

    fn dismiss_active_screen(&mut self, ctx: &egui::Context) {
        if self.preview.is_some() { return; }
        let screen = self.active_screen.clone();
        self.dismiss_displayed_screen(screen.as_deref(), ctx);
    }

    fn clear_primary_screen(&mut self, id: &str, ctx: &egui::Context) {
        let file = self.paths.config_file();
        match unpin_closing_screen(&mut self.config, id, &file) {
            Ok(true) => {
                self.report_config_save(&file, Ok(()));
                self.desktop_settings.sync_config(&self.config);
                self.controller.unpin_screen(&self.config, id);
                ctx.request_repaint();
            }
            Ok(false) => {}
            Err(error) => { self.report_config_save(&file, Err(error)); }
        }
    }

    fn dismiss_displayed_screen(&mut self, screen: Option<&str>, ctx: &egui::Context) {
        let Some(id) = crate::controller::selected_screen_id(&self.config, screen) else { return };
        if self.controller.restore_if_display_is_cached(&id) {
            self.mobile_sheet = None;
            ctx.request_repaint();
            return;
        }

        let file = self.paths.config_file();
        match unpin_closing_screen(&mut self.config, &id, &file) {
            Ok(true) => {
                self.report_config_save(&file, Ok(()));
                self.desktop_settings.sync_config(&self.config);
            }
            Err(error) => {
                self.report_config_save(&file, Err(error));
                return;
            }
            Ok(false) => {}
        }
        self.mobile_sheet = None;
        self.reentry_pill_hidden = false;
        self.controller.dismiss_screen_of(id);
        ctx.request_repaint();
    }

    fn draw_mobile_bar(&mut self, ctx: &egui::Context) {
        let state = self.state();
        let constrained = matches!(
            state.notice,
            Some(snug_core::desk::DeskNotice::WindowTooLarge { .. })
        );
        let mut action = None;
        egui::CentralPanel::default()
            .frame(
                egui::Frame::default()
                    .fill(self.palette.home_bar)
                    .inner_margin(egui::Margin::symmetric(8, 6)),
            )
            .show(ctx, |ui| {
                ui.add_enabled_ui(state.work.is_none(), |ui| {
                    action = return_bar(
                        ui,
                        self.config.screenshot && state.placed.is_some() && !self.shots.is_open(),
                        constrained,
                        state.placed.as_ref(),
                        self.palette,
                    );
                });
            });
        match action {
            Some(ReturnBarAction::Library) => {
                self.controller.show_list_of(self.active_screen.as_deref())
            }
            Some(ReturnBarAction::Previous) if self.preview.is_none() => {
                if let Some(placed) = state.placed {
                    self.controller.previous_window(self.active_screen.as_deref(), placed.window.key);
                }
            }
            Some(ReturnBarAction::Zoom(steps)) if self.preview.is_none() => {
                if let Some(placed) = state.placed {
                    self.controller.set_placed_zoom(self.active_screen.as_deref(), placed.window.key, steps);
                }
            }
            Some(ReturnBarAction::Capture) if self.preview.is_none() => {
                if let Some(placed) = state.placed {
                    self.shots.take(&placed.window);
                }
            }
            _ => {}
        }
    }

    fn draw_mobile_home(&mut self, ctx: &egui::Context) {
        if self.mobile_sheet.is_some() {
            self.library_ui.hide();
            self.draw_screen_picker(ctx);
            return;
        }
        let state = self.state();
        let screens = self.controller.enabled_screens();
        let selected_screen = crate::controller::selected_screen_id(
            &self.config, displayed_screen(&self.active_screen, &self.preview),
        );
        let name = screens
            .iter()
            .find(|(id, _)| selected_screen.as_ref() == Some(id))
            .or_else(|| screens.first())
            .map(|(_, name)| name.as_str())
            .unwrap_or("手机屏");
        let action = self.library_ui.show(
            ctx,
            &mut self.library,
            &state,
            self.palette,
            self.preview.is_some(),
            name,
        );
        if let Some(action) = action {
            self.apply_library_action(action, ctx);
        }
        self.draw_screen_picker(ctx);
    }

    fn draw_screen_picker(&mut self, ctx: &egui::Context) {
        if self.mobile_sheet.is_none() {
            return;
        }
        let mut close = false;
        let mut chosen = None;
        let mut settings = false;
        let selected_screen = crate::controller::selected_screen_id(
            &self.config, displayed_screen(&self.active_screen, &self.preview),
        );
        let uu_match = self.preview.is_none().then(|| self.controller.screen_for_current_uu_device()).flatten();
        let response = egui::Modal::new(egui::Id::new("screen-picker")).show(ctx, |ui| {
            ui.set_width((ctx.screen_rect().width() - 56.0).clamp(180.0, 440.0));
            ui.heading("切换屏幕");
            ui.add_space(12.0);
            for (id, name) in self.controller.enabled_screens() {
                let selected = selected_screen.as_deref() == Some(&id);
                let matched = uu_match.as_ref() == Some(&id);
                let label = format!("{}{}{}", if selected { "✓  " } else { "" }, name,
                    if matched { " · 当前 UU 设备" } else { "" });
                if touch_button(ui, &label)
                .clicked()
                {
                    chosen = Some(id);
                    close = true;
                }
            }
            if touch_button(ui, "屏幕与分辨率设置").clicked() {
                settings = true;
                close = true;
            }
            ui.label("归属保护模式保留 Windows 当前缩放比例，如需调整请在 Windows 显示设置中修改。");
            ui.add_space(8.0);
            if touch_button(ui, "取消").clicked() {
                close = true;
            }
        });
        if close || response.should_close() {
            self.mobile_sheet = None;
        }
        if let Some(id) = chosen {
            if let Some(id) =
                select_displayed_screen(&mut self.active_screen, &mut self.preview, id)
            {
                self.controller.set_active_screen(Some(id));
            }
            if self.preview.is_some() {
                self.computer_library.expanded = self.selected_computer_screen();
            }
            self.last_phone_rect = None;
            self.last_offscreen = None;
        }
        if settings {
            self.apply_library_action(LibraryAction::Settings, ctx);
        }
    }

    fn apply_library_action(&mut self, action: LibraryAction, ctx: &egui::Context) {
        if self.preview.is_some() && library_action_changes_desktop(&action) {
            crate::info!("预览：只读模式，未执行应用或显示器操作");
            return;
        }
        let screen = displayed_screen(&self.active_screen, &self.preview).map(str::to_owned);
        self.apply_library_action_for(action, ctx, screen.as_deref());
    }

    fn apply_library_action_for(&mut self, action: LibraryAction, ctx: &egui::Context, screen: Option<&str>) {
        match action {
            LibraryAction::TogglePin(app_id) => {
                if self.preview.is_none() {
                    self.config.pinned_apps = self.library.toggle_pin(&app_id);
                    self.save_config();
                    self.desktop_settings.sync_config(&self.config);
                }
            }
            LibraryAction::App(AppAction::Pull(window)) => self.controller.pull(screen, window),
            LibraryAction::App(AppAction::Open(app)) => self.controller.open(screen, app),
            LibraryAction::NewWindow(app) => self.controller.new_window(screen, app),
            LibraryAction::QuitApp(app) => self.controller.quit(screen, app),
            LibraryAction::CloseWindow(window) => self.controller.close_window(screen, window),
            LibraryAction::ReturnPlaced => self.controller.return_to_placed_of(screen),
            LibraryAction::RestorePlaced => self.controller.restore_placed(screen),
            LibraryAction::SwitchToTouch => {
                if let Some(id) = crate::controller::selected_screen_id(&self.config, screen) {
                    let before = self.config.clone();
                    self.config = self.config.with_screen_updated(&id, |mut screen| {
                        screen.behavior = Some(snug_core::ScreenBehavior::TouchScreen);
                        screen
                    });
                    self.apply_settings_change(ctx, &before, SettingsOutcome::Changed);
                }
            }
            LibraryAction::ZoomIn => self.controller.adjust_zoom(screen, 1),
            LibraryAction::ZoomOut => self.controller.adjust_zoom(screen, -1),
            LibraryAction::ForceQuit { pid, app } => self.controller.force_quit(screen, pid, app),
            LibraryAction::DismissNotice => self.controller.dismiss_notice(screen),
            LibraryAction::ConfirmManualZoomReset => self.controller.confirm_manual_zoom_reset(screen),
            LibraryAction::Settings => {
                if let Some(config) = selected_screen_config(&self.config, screen) {
                    self.settings.open_screen_detail(&config, self.preview.is_none());
                    self.last_phone_rect = None;
                }
            }
            LibraryAction::Screens => {
                self.mobile_sheet = Some(MobileSheet::Screens);
                self.last_phone_rect = None;
            }
            LibraryAction::Dismiss => self.dismiss_displayed_screen(screen, ctx),
            LibraryAction::ClosePreview => self.close_preview(ctx),
        }
        ctx.request_repaint();
    }
}

/// egui-winit supplies coordinates in the window's native logical points.
/// Keep input, layout and rendering in the same coordinate system for this viewport.
fn apply_touch_viewport_zoom(input: &mut egui::RawInput, zoom: f32) -> f32 {
    if zoom == 1.0 || (input.viewport_id != egui::ViewportId::ROOT
        && input.viewport_id != crate::bubble::CopyBubble::viewport_id())
    {
        return 1.0;
    }
    let to_ui = egui::emath::TSTransform::from_scaling(zoom.recip());
    input.screen_rect = input.screen_rect.map(|rect| to_ui * rect);
    if let Some(viewport) = input.viewports.get_mut(&input.viewport_id) {
        viewport.native_pixels_per_point = Some(viewport.native_pixels_per_point.unwrap_or(1.0) * zoom);
        viewport.inner_rect = viewport.inner_rect.map(|rect| to_ui * rect);
        viewport.outer_rect = viewport.outer_rect.map(|rect| to_ui * rect);
        viewport.monitor_size = viewport.monitor_size.map(|size| size / zoom);
    }
    for event in &mut input.events {
        match event {
            egui::Event::PointerMoved(position)
            | egui::Event::PointerButton { pos: position, .. }
            | egui::Event::Touch { pos: position, .. } => *position = to_ui * *position,
            egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, .. } => *delta /= zoom,
            _ => {}
        }
    }
    zoom
}

const VIEWPORT_ZOOM: &str = "snug-viewport-zoom";

fn scale_viewport_ime(ctx: &egui::Context) {
    let zoom = ctx.data(|data| data.get_temp::<f32>(egui::Id::new(VIEWPORT_ZOOM))).unwrap_or(1.0);
    if zoom != 1.0 {
        let to_native = egui::emath::TSTransform::from_scaling(zoom);
        ctx.output_mut(|output| {
            if let Some(ime) = &mut output.ime {
                ime.rect = to_native * ime.rect;
                ime.cursor_rect = to_native * ime.cursor_rect;
            }
        });
    }
}

fn touch_zoom(width: f32, height: f32, native_dpi: f32) -> f32 {
    (width.min(height) / (native_dpi.max(0.5) * snug_core::screen_fit::TOUCH_DESIGN_WIDTH as f32))
        .clamp(0.35, 8.0)
}

fn touch_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add_sized(
        [ui.available_width(), 52.0],
        egui::Button::new(label).truncate(),
    )
}

fn library_action_changes_desktop(action: &LibraryAction) -> bool {
    !matches!(
        action,
        LibraryAction::Settings | LibraryAction::Screens | LibraryAction::ClosePreview
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReturnBarAction {
    Library,
    Capture,
    Previous,
    Zoom(i32),
}

fn return_bar(
    ui: &mut egui::Ui,
    screenshot: bool,
    constrained: bool,
    placed: Option<&snug_core::desk::PlacedWindow>,
    palette: crate::theme::Palette,
) -> Option<ReturnBarAction> {
    let mut action = None;
    let height = ui.available_height().max(1.0);
    ui.spacing_mut().item_spacing.x = 0.0;
    ui.horizontal(|ui| {
        if let Some(placed) = placed.filter(|placed| placed.zoomable()) {
            let id = ui.make_persistent_id(("bar-zoom", ui.ctx().viewport_id(), placed.window.key));
            let draft = ui.data(|data| data.get_temp::<i32>(id));
            if let Some(mut steps) = draft {
                if ui.add_sized([48.0, height], egui::Button::new("原级")).on_hover_text("恢复放入窗口时的字号").clicked() {
                    steps = 0;
                    action = Some(ReturnBarAction::Zoom(0));
                }
                ui.spacing_mut().slider_width = (ui.available_width() - 58.0).clamp(48.0, 220.0);
                let slider = ui.add(egui::Slider::new(&mut steps, snug_core::zoom::MIN_STEPS..=snug_core::zoom::MAX_STEPS)
                    .show_value(false)).on_hover_text(format!("字号级别 {steps:+}"));
                if slider.drag_stopped() || (slider.changed() && !slider.dragged()) {
                    action = Some(ReturnBarAction::Zoom(steps));
                }
                if ui.add_sized([48.0, height], egui::Button::new("完成")).clicked() {
                    ui.data_mut(|data| data.remove::<i32>(id));
                } else {
                    ui.data_mut(|data| data.insert_temp(id, steps));
                }
                return;
            } else if ui.add_sized([48.0, height], egui::Button::new("字号")).clicked() {
                ui.data_mut(|data| data.insert_temp(id, placed.zoom));
            }
        }
        if placed.is_some_and(|window| !window.zoomable()) {
            ui.small("应用内调字号").on_hover_text("可在应用的“视图”或“设置”中调整，浏览器支持 Ctrl + 加号或减号。");
        }
        if screenshot {
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(48.0, height), egui::Sense::click());
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "截图当前窗口")
            });
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "截图",
                egui::FontId::proportional(14.0), palette.text);
            if response.on_hover_text("截图当前窗口").clicked() {
                action = Some(ReturnBarAction::Capture);
            }
        }
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width().max(1.0), height),
            egui::Sense::click_and_drag(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "返回 App 资源库")
        });
        let center = rect.center();
        ui.painter().text(center, egui::Align2::CENTER_CENTER, "资源库",
            egui::FontId::proportional(14.0), palette.text);
        if constrained {
            ui.painter().text(
                rect.right_center() - egui::vec2(18.0, 0.0),
                egui::Align2::CENTER_CENTER,
                "!",
                egui::FontId::proportional(18.0),
                palette.warn,
            );
        }
        let swipe = response.hovered() && ui.input(|input| input.raw_scroll_delta.y >= 12.0);
        let start_id = response.id.with("swipe-start");
        if response.drag_started() && let Some(start) = ui.input(|i| i.pointer.press_origin()) {
            ui.data_mut(|data| data.insert_temp(start_id, start));
        }
        let drag = if response.drag_stopped() {
            let start = ui.data_mut(|data| data.remove_temp::<egui::Pos2>(start_id));
            start.zip(response.interact_pointer_pos()).map(|(start, end)| end - start)
        } else {
            None
        };
        let activated = response.clicked() || swipe
            || drag.is_some_and(|d| d.y <= -12.0 && -d.y > d.x.abs());
        let previous = drag.is_some_and(|d| d.x.abs() >= 30.0 && d.x.abs() > d.y.abs());
        response.on_hover_text(if constrained {
            "尺寸受限；返回资源库查看详情"
        } else {
            "点按或上滑返回资源库，横滑切换上一个窗口"
        });
        if previous {
            action = Some(ReturnBarAction::Previous);
        } else if activated {
            action = Some(ReturnBarAction::Library);
        }
    });
    action
}

#[cfg(test)]
mod mobile_layout_tests {
    use super::*;

    #[test]
    fn unsaved_primary_changes_restore_the_associated_screen_and_mode_together() {
        let mut before = AppConfig::default().sanitize();
        let primary = before.effective_screens()[0].id.clone();
        before.windows_primary_screen = Some(primary.clone());
        for mut config in [before.with_screen_removed(&primary), {
            let mut config = before.clone();
            config.set_phone_screen_mode(PhoneScreenMode::Off);
            config
        }] {
            assert!(config.windows_primary_screen.is_none());
            let attempted = config.clone();
            assert_eq!(revert_unsaved_primary_edit(&mut config, &before), Some(attempted));
            assert_eq!(config, before);
        }
        let mut unrelated = before.clone();
        unrelated.screenshot = !unrelated.screenshot;
        assert!(revert_unsaved_primary_edit(&mut unrelated, &before).is_none());
        assert_ne!(unrelated.screenshot, before.screenshot);
    }

    #[test]
    fn closing_the_primary_requires_a_saved_preference_and_preserves_other_screens() {
        let path = std::env::temp_dir().join(format!("snug-unpin-{}", snug_core::config::new_guid()));
        let mut config = AppConfig::default().sanitize();
        let primary = config.effective_screens()[0].id.clone();
        config.windows_primary_screen = Some(primary.clone());
        std::fs::create_dir(&path).unwrap();
        assert!(!unpin_closing_screen(&mut config, "other", &path).unwrap());
        assert!(unpin_closing_screen(&mut config, &primary, &path).is_err());
        assert_eq!(config.windows_primary_screen.as_ref(), Some(&primary));
        let file = path.join("config.json");
        assert!(unpin_closing_screen(&mut config, &primary, &file).unwrap());
        let saved = AppConfig::from_json_or_default(&std::fs::read_to_string(&file).unwrap());
        assert!(saved.windows_primary_screen.is_none());
        assert_eq!(saved.effective_screens(), config.effective_screens());
        assert!(config.windows_primary_screen.is_none());
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(path).unwrap();
    }

    #[test]
    fn preview_uses_the_enabled_default_screen_resolution() {
        let mut config = AppConfig::default().sanitize();
        let first = config.effective_screens()[0].clone();
        let mut fallback = first.clone();
        fallback.id = "enabled-tablet".into();
        fallback.resolution = Some(snug_core::config::ScreenResolution { width: 1536, height: 2048 });
        config.screens = Some(vec![snug_core::ScreenConfig { enabled: false, ..first }, fallback.clone()]);
        let selected = selected_screen_config(&config, None).unwrap();
        assert_eq!(selected.id, fallback.id);
        let fit = snug_core::ScreenPlan::fit_of(&selected);
        assert_eq!(fit.pixel_size(fit.base_width()), (1536, 2048));
    }

    #[test]
    fn preview_screen_lookup_preserves_explicit_selection_without_implicit_fallback() {
        let config = AppConfig::default().sanitize();
        let first = config.effective_screens()[0].clone();
        assert_eq!(selected_screen_config(&config, Some(&first.id)), Some(first));
        assert_eq!(selected_screen_config(&config, Some("deleted-screen")), None);
        let mut disabled = config;
        disabled.screens.as_mut().unwrap()[0].enabled = false;
        assert_eq!(selected_screen_config(&disabled, None), None);
    }

    #[test]
    fn resolution_failure_follows_the_enabled_default_screen() {
        let mut config = AppConfig::default().sanitize();
        let mut first = config.effective_screens().remove(0);
        first.id = "disabled-phone".into();
        first.enabled = false;
        let mut fallback = first.clone();
        fallback.id = "enabled-phone".into();
        fallback.enabled = true;
        config.screens = Some(vec![first, fallback]);
        assert_eq!(
            failed_resolution_screen(
                &config,
                None,
                Some(snug_core::desk::DeskNotice::ReshapeFailed)
            ),
            Some("enabled-phone".into())
        );
        assert_eq!(
            failed_resolution_screen(
                &config,
                Some("disabled-phone"),
                Some(snug_core::desk::DeskNotice::ReshapeFailed)
            ),
            Some("disabled-phone".into()),
            "an explicit selection retains its own state, including when disabled"
        );
        assert_eq!(failed_resolution_screen(&config, None, None), None);
        config.screens.as_mut().unwrap()[1].enabled = false;
        assert_eq!(
            failed_resolution_screen(
                &config,
                None,
                Some(snug_core::desk::DeskNotice::ReshapeFailed)
            ),
            None
        );
    }

    #[test]
    fn deleting_selected_screen_recovers_an_enabled_screen_without_changing_other_selections() {
        let mut config = AppConfig::default().sanitize();
        let mut first = config.effective_screens()[0].clone();
        first.id = "first".into();
        let mut second = first.clone();
        second.id = "second".into();
        config.screens = Some(vec![first, second]);
        let mut active = Some("first".into());
        assert!(!repair_removed_screen_selection(&mut active, &config));
        assert_eq!(active.as_deref(), Some("first"));
        config = config.with_screen_removed("first");
        assert!(repair_removed_screen_selection(&mut active, &config));
        assert_eq!(active.as_deref(), Some("second"));
        assert!(!repair_removed_screen_selection(&mut active, &config));

        let mut implicit = None;
        assert!(!repair_removed_screen_selection(&mut implicit, &config));
        assert!(implicit.is_none());
        config.screens.as_mut().unwrap()[0].enabled = false;
        assert!(!repair_removed_screen_selection(&mut active, &config));
        active = Some("deleted".into());
        assert!(repair_removed_screen_selection(&mut active, &config));
        assert!(active.is_none());
    }

    #[test]
    fn temporary_preview_selection_does_not_leak_after_close_or_phone_takeover() {
        for original in [None, Some("A".to_string())] {
            let mut active = original.clone();
            let mut preview = Some(PreviewState {
                active_screen: active.clone(),
                capture: None,
            });
            assert_eq!(
                select_displayed_screen(&mut active, &mut preview, "B".into()),
                None
            );
            assert_eq!(displayed_screen(&active, &preview), Some("B"));
            assert_eq!(active, original);
            preview = None;
            assert_eq!(displayed_screen(&active, &preview), original.as_deref());
            assert_eq!(
                select_displayed_screen(&mut active, &mut preview, "C".into()),
                Some("C".into())
            );
            assert_eq!(active.as_deref(), Some("C"));
        }
    }

    #[test]
    fn return_bar_keeps_capture_separate_from_returning_to_the_library() {
        for (screenshot, x, expected) in [
            (true, 24.0, ReturnBarAction::Capture),
            (true, 200.0, ReturnBarAction::Library),
            (false, 24.0, ReturnBarAction::Library),
        ] {
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx, false);
            let draw = |events: Vec<egui::Event>| {
                let mut action = None;
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(400.0, 60.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE)
                            .show(ctx, |ui| {
                                action =
                                    return_bar(ui, screenshot, false, None, crate::theme::Palette::LIGHT);
                            });
                    },
                );
                action
            };
            for _ in 0..3 {
                draw(Vec::new());
            }
            let mut result = None;
            for pressed in [true, false] {
                result = draw(vec![
                    egui::Event::PointerMoved(egui::pos2(x, 30.0)),
                    egui::Event::PointerButton {
                        pos: egui::pos2(x, 30.0),
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
            }
            assert_eq!(result, Some(expected));
        }
    }

    #[test]
    fn touch_bar_horizontal_drag_returns_to_previous_window_and_slider_commits_once() {
        let ctx = egui::Context::default();
        let placed = snug_core::desk::PlacedWindow {
            window: snug_core::windows::WindowInfo { key: snug_core::windows::WindowKey::new(12, 34), app_name: "Code".into(),
                app_id: Some("Code.exe".into()), title: String::new(), minimized: false },
            zoom: 2,
        };
        let frame = |events: Vec<egui::Event>| {
            let mut action = None;
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 52.0))),
                events, ..Default::default()
            }, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                    action = return_bar(ui, false, false, Some(&placed), crate::theme::Palette::LIGHT);
                });
            });
            action
        };
        let at = |x| egui::pos2(x, 26.0);
        let press = |x, pressed| vec![egui::Event::PointerMoved(at(x)), egui::Event::PointerButton {
            pos: at(x), button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE
        }];
        for _ in 0..3 { frame(vec![]); }
        assert!(frame(press(220.0, true)).is_none());
        assert!(frame(vec![egui::Event::PointerMoved(at(170.0))]).is_none());
        assert_eq!(frame(press(145.0, false)), Some(ReturnBarAction::Previous));
        frame(press(24.0, true));
        frame(press(24.0, false));
        for _ in 0..2 { frame(vec![]); }
        frame(press(24.0, true));
        assert_eq!(frame(press(24.0, false)), Some(ReturnBarAction::Zoom(0)));
        frame(press(130.0, true));
        assert!(frame(vec![egui::Event::PointerMoved(at(225.0))]).is_none());
        assert!(matches!(frame(press(225.0, false)), Some(ReturnBarAction::Zoom(1..=8))));
    }

    #[test]
    fn preview_desktop_action_guard_covers_the_new_window_controls() {
        for action in [
            LibraryAction::ReturnPlaced,
            LibraryAction::RestorePlaced,
            LibraryAction::ZoomIn,
            LibraryAction::ZoomOut,
            LibraryAction::Dismiss,
            LibraryAction::ForceQuit {
                pid: 42,
                app: "test".into(),
            },
            LibraryAction::DismissNotice,
            LibraryAction::ConfirmManualZoomReset,
            LibraryAction::TogglePin("fixture.exe".into()),
        ] {
            assert!(library_action_changes_desktop(&action));
        }
        for action in [
            LibraryAction::Settings,
            LibraryAction::Screens,
            LibraryAction::ClosePreview,
        ] {
            assert!(!library_action_changes_desktop(&action));
        }
    }

    #[test]
    fn remote_settings_wait_offscreen_until_their_display_is_ready() {
        use PanelDestination::*;
        assert_eq!(panel_destination(false, false, true, true), Offscreen);
        assert_eq!(panel_destination(false, false, true, false), Offscreen);
        assert_eq!(panel_destination(true, false, true, true), Remote);
        assert_eq!(panel_destination(false, true, true, false), Preview);
        assert_eq!(panel_destination(false, false, false, true), Reentry);
    }

    #[test]
    fn touch_scale_has_equal_short_side_across_dpi_and_orientation() {
        for dpi in [1.0_f32, 1.25, 2.0] {
            let portrait = touch_zoom(1080.0, 1900.0, dpi);
            let landscape = touch_zoom(1900.0, 1080.0, dpi);
            assert!((portrait - landscape).abs() < 0.001);
            assert!((1080.0 / (dpi * portrait) - 400.0).abs() < 0.01);
            let bar =
                snug_core::ScreenFit::home_bar_height_of(snug_core::Size::new(1080.0, 1900.0));
            assert!(bar as f32 / (dpi * portrait) >= 60.0 - 0.01);
        }
    }

    #[test]
    fn touch_zoom_preserves_desktop_dpi_pointer_and_ime_coordinates() {
        let ctx = egui::Context::default();
        ctx.on_end_pass("snug-viewport-ime", std::sync::Arc::new(scale_viewport_ime));
        let desktop = egui::ViewportId::from_hash_of("snug-desktop-settings");

        for (viewport, native_dpi, requested_zoom, expected_zoom) in [
            (egui::ViewportId::ROOT, 1.0, 2.7, 2.7),
            (desktop, 1.5, 2.7, 1.0),
            (crate::bubble::CopyBubble::viewport_id(), 1.0, 2.7, 2.7),
            (egui::ViewportId::ROOT, 1.75, 2.7 / 1.75, 2.7 / 1.75),
            (desktop, 1.5, 2.7 / 1.75, 1.0),
        ] {
            let window_size = egui::vec2(1080.0, 930.0);
            let pointer_px = egui::vec2(432.0, 216.0);
            let mut raw = egui::RawInput {
                viewport_id: viewport,
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, window_size / native_dpi)),
                events: vec![egui::Event::PointerMoved((pointer_px / native_dpi).to_pos2())],
                ..Default::default()
            };
            raw.viewports.entry(viewport).or_default().native_pixels_per_point = Some(native_dpi);
            let zoom = apply_touch_viewport_zoom(&mut raw, requested_zoom);
            assert_eq!(zoom, expected_zoom);
            ctx.data_mut(|data| data.insert_temp(egui::Id::new(VIEWPORT_ZOOM), zoom));
            let output = ctx.run(raw, |ctx| {
                let effective_dpi = ctx.pixels_per_point();
                let pointer = ctx.input(|input| input.pointer.hover_pos()).unwrap();
                assert!((effective_dpi - native_dpi * expected_zoom).abs() < 0.001);
                let screen_rect = ctx.input(|input| input.screen_rect());
                assert!((screen_rect.size() * effective_dpi - window_size).length() < 0.001);
                assert!((pointer.to_vec2() * effective_dpi - pointer_px).length() < 0.001);
                ctx.output_mut(|output| {
                    let caret = egui::Rect::from_min_size(pointer, egui::vec2(1.0, 20.0));
                    output.ime = Some(egui::output::IMEOutput { rect: caret, cursor_rect: caret });
                });
            });
            let ime_px = output.platform_output.ime.unwrap().rect.min.to_vec2() * native_dpi;
            assert!((ime_px - pointer_px).length() < 0.001);
        }
    }
}
