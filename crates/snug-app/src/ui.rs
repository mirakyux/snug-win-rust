//! 手机屏上的「App 资源库」界面（egui 实现）。
//!
//! 对应 C# 版 `SnugWin.App.PhoneHomeWindow`：顶部搜索、运行中/全部两页、
//! 底部指示条（返回资源库 / 相机键）。主模块负责各视口和交互流程的编排。

mod command_palette;
mod driver;
mod heartbeat;
mod probes;
mod secondary;
mod updates;

use driver::{DisplayDiagnosticsJob, automatic_capture_trigger};
pub use heartbeat::UiHeartbeat;
use probes::{DriverProbeWorker, start_settings_probe};
pub use updates::{InstallOutcome, UpdateCheckOutcome};

use eframe::egui;
use std::sync::{Arc, Mutex};

use snug_core::desk::{DeskState, PhoneScreenPhase};
use snug_core::{AppConfig, AppThemeMode, Paths, PhoneScreenMode};
use snug_win::display_diagnostics::CaptureTrigger;

use crate::computer_library::{ComputerAction, ComputerLibrary};
use crate::controller::{Controller, TouchEvent};
use crate::desktop_settings::DesktopSettings;
use crate::library::Library;
use crate::mobile_library::{LibraryAction, MobileLibraryUi};
use crate::settings::{
    ChangeImpact, SettingsAction, SettingsOutcome, SettingsTab, SettingsWindow, StatusInfo,
};
use crate::tray::{Tray, TrayCommand};
use command_palette::{Command as PaletteCommand, CommandPalette};

use snug_core::apps::AppAction;

#[derive(Clone)]
enum MobileSheet {
    Screens,
}

enum PrimaryRetry {
    Edit(Box<AppConfig>),
    Unpin(String),
    Dismiss(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PanelDestination {
    Remote,
    Preview,
    Reentry,
    Offscreen,
}

fn panel_destination(
    ready: bool,
    preview: bool,
    settings_open: bool,
    reentry: bool,
) -> PanelDestination {
    if ready {
        PanelDestination::Remote
    } else if preview {
        PanelDestination::Preview
    } else if reentry && !settings_open {
        PanelDestination::Reentry
    } else {
        PanelDestination::Offscreen
    }
}

/// 手机屏窗口的标题。托盘生命周期里靠它找到自己的 `HWND`（eframe 不对外暴露句柄），
/// 改这里必须和 `main.rs` 里 `ViewportBuilder::with_title` 保持一致。
pub(crate) fn window_title() -> &'static str {
    snug_core::i18n::screen_name(snug_core::PHONE_SCREEN_NAME)
}

struct AutostartProbe {
    enabled: bool,
    error: Option<String>,
}

struct AutostartJob {
    changing: bool,
    receiver: std::sync::mpsc::Receiver<AutostartProbe>,
}

/// 命令行预览在关闭手机预览窗后仍是只读进程。正常运行时从托盘打开预览不改变启动模式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LaunchMode {
    Normal,
    Preview,
    Update,
}

pub struct PhoneHomeApp {
    pub config: AppConfig,
    primary_retry: Option<PrimaryRetry>,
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
    driver_connection_result: Option<driver::ConnectionResult>,
    display_diagnostics: Option<DisplayDiagnosticsJob>,
    captured_display_failure: bool,
    autostart: Option<bool>,
    autostart_checked: Option<std::time::Instant>,
    autostart_job: Option<AutostartJob>,
    autostart_requested: Option<bool>,
    autostart_error: Option<String>,
    launch_mode: LaunchMode,
    install_after_update_check: bool,
    protected_login_copy: bool,
    pub controller: Controller,
    /// Hidden-window repaint worker; joined during app shutdown.
    ui_heartbeat: UiHeartbeat,
    secondary: std::collections::HashMap<String, Arc<Mutex<secondary::SecondaryPane>>>,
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
    /// 主屏窗口当前已经放到目标位置；设置窗口需等到它稳定后再显示。
    root_positioned: bool,
    root_zoom: f32,
    applied_root_zoom: f32,
    viewport_scaling_initialized: bool,
    /// 上次把窗口摆到的手机屏矩形，用来避免每帧重复 `SetWindowPos`。
    last_uu_panel: Option<String>,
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
    library: Arc<Mutex<Library>>,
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
    /// 记住用户拖动后的预览位置，关闭并重开预览时沿用。
    last_preview_position: Option<(f64, f64)>,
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
    /// Keyboard-first command palette (Ctrl/Cmd+K).
    command_palette: CommandPalette,
}

/// 桌面预览的运行态。
#[derive(Debug, Clone)]
pub struct PreviewState {
    active_screen: Option<String>,
    position: Option<(f64, f64)>,
    dragging: bool,
    capture: Option<PreviewCapture>,
}

#[derive(Debug, Clone)]
struct PreviewCapture {
    path: std::path::PathBuf,
    started: std::time::Instant,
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

/// Repair navigation only. A queued operation for a disabled screen must never be redirected.
fn repair_screen_selection(active: &mut Option<String>, config: &AppConfig) -> bool {
    if active.is_none() {
        return false;
    }
    let selected = enabled_selection(config, active.as_deref());
    if selected == *active {
        return false;
    }
    *active = selected;
    true
}

/// Choose an enabled screen for navigation, without changing the live selection in preview.
fn enabled_selection(config: &AppConfig, selected: Option<&str>) -> Option<String> {
    let screens = config.effective_screens();
    let enabled = |id: &str| {
        screens
            .iter()
            .any(|screen| screen.enabled && screen.id == id)
    };
    selected
        .filter(|id| enabled(id))
        .map(str::to_owned)
        .or_else(|| crate::controller::selected_screen_id(config, None).filter(|id| enabled(id)))
        .or_else(|| {
            screens
                .into_iter()
                .find(|screen| screen.enabled)
                .map(|screen| screen.id)
        })
}

fn selected_screen_config(
    config: &AppConfig,
    screen_id: Option<&str>,
) -> Option<snug_core::ScreenConfig> {
    let id = crate::controller::selected_screen_id(config, screen_id)?;
    config
        .effective_screens()
        .into_iter()
        .find(|screen| screen.id == id)
}

/// Publish a new primary preference only after it is safe to close the display on restart.
fn unpin_closing_screen(
    config: &mut AppConfig,
    id: &str,
    path: &std::path::Path,
) -> std::io::Result<bool> {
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

impl PhoneHomeApp {
    pub fn new(
        config: AppConfig,
        paths: Paths,
        pipe_ready: bool,
        controller: Controller,
        ui_heartbeat: UiHeartbeat,
        display_layout: crate::display_layout::DisplayLayout,
        launch_mode: LaunchMode,
    ) -> Self {
        let settings = SettingsWindow::new();
        let preview_only = launch_mode == LaunchMode::Preview;
        let desktop_settings =
            DesktopSettings::new(&config, controller.display_service(), preview_only);
        // 托盘必须在主线程建（它建的那个隐藏窗口靠 eframe 的消息泵分发），
        // 而 `new` 就是在 `run_native` 的创建回调里跑的。
        let tray = if launch_mode == LaunchMode::Update {
            None
        } else {
            match Tray::new(false, config.phone_screen_mode(), preview_only) {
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
        let protected_login_copy = elevated
            && snug_win::startup::is_elevated_login_executable()
                .inspect_err(|error| crate::warn!("读取登录副本状态失败：{error}"))
                .unwrap_or(false);
        Self {
            config,
            primary_retry: None,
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
            launch_mode,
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
            root_positioned: false,
            root_zoom: 1.0,
            applied_root_zoom: 1.0,
            viewport_scaling_initialized: false,
            last_phone_rect: None,
            last_uu_panel: None,
            log_seen_len: 0,
            update_rx: None,
            last_update: None,
            install_rx: None,
            library: Arc::new(Mutex::new(Library::new())),
            shots: crate::shots::Shots::new(std::sync::Arc::new(|| {})),
            bubble: crate::bubble::CopyBubble::new(),
            copy_target: None,
            finished: false,
            last_offscreen: None,
            preview: None,
            last_preview_position: None,
            // 真正的应用发生在 `update()` 第一帧（那里才拿得到 `Context`）。
            dark: false,
            palette: crate::theme::Palette::DARK,
            active_screen: None,
            reentry_pill_hidden: false,
            mobile_sheet: None,
            command_palette: CommandPalette::default(),
        }
    }

    /// 现在是不是"重入 pill"形态：手机屏被收起、还能重进、没开预览、用户没按过 ×。
    ///
    /// 对应 C# `PhoneReentryWindow`：屏收起时在**主屏右下角**留一个小胶囊，
    /// 点一下就回到手机屏。C# 那是独立的置顶窗口；我们只有一块窗口，
    /// 收起时就把它本身缩成这个胶囊（不新开视口，见 `docs/guide/multi-screen.md`）。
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
    fn draw_pill(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let palette = self.palette;
        egui::CentralPanel::default()
            .frame(
                egui::Frame::default()
                    .fill(palette.card)
                    .corner_radius(crate::theme::tokens::CARD_RADIUS)
                    .inner_margin(egui::Margin::symmetric(
                        crate::theme::tokens::SPACE_M as i8,
                        crate::theme::tokens::SPACE_S as i8,
                    )),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let enter = ui.add(
                        egui::Button::new(
                            egui::RichText::new(tr!(
                                "📱 进入手机屏",
                                "📱 Open phone screen",
                                "📱 スマホ画面を開く"
                            ))
                            .size(crate::theme::tokens::FONT_LABEL)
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
                            .add(
                                egui::Button::new(egui::RichText::new("×").size(15.0)).frame(false),
                            )
                            .on_hover_text(tr!(
                                "收起这个按钮（仍可从托盘菜单重进）",
                                "Hide this button. You can reopen the screen from the tray.",
                                "このボタンを隠します。トレイから再表示できます。"
                            ))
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

    /// 增量刷新设置窗里的日志框（C# `LogAppended` 事件的效果）。
    ///
    /// 首帧或跨天轮换时整体取末尾 200 行，之后只把新增的字节按行追加上去：
    /// 日志一天能写几万字，每帧 `read_to_string` 整份文件会把界面拖卡。
    fn refresh_logs(&mut self) {
        use std::io::{Read, Seek, SeekFrom};

        let Some(path) = crate::logging::current_file() else {
            return;
        };
        let len = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
        if self.log_seen_len == 0 || len < self.log_seen_len {
            self.settings.set_logs(crate::logging::tail(200));
            self.log_seen_len = len;
            return;
        }
        if len == self.log_seen_len {
            return;
        }
        let Ok(mut file) = std::fs::File::open(&path) else {
            return;
        };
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
        if self.launch_mode == LaunchMode::Normal
            && let (Some(config), _) = self.desktop_settings.take_changes()
        {
            self.config = config;
        }
        self.desktop_settings.close();
        crate::info!("收尾：开始");
        self.ui_heartbeat.stop();
        // 托盘要先撤掉：进程退出后留着图标，explorer 会留一个"幽灵图标"直到鼠标划过。
        self.tray = None;
        // 先让状态机收干净（窗口归位、手机屏撤除），再存配置。
        self.controller.shutdown();
        if self.launch_mode == LaunchMode::Normal {
            self.save_config();
        }
        crate::info!("收尾：完成");
    }

    fn save_config(&mut self) -> bool {
        let file = self.paths.config_file();
        let result = self.config.save(&file);
        self.report_config_save(&file, result)
    }

    fn report_config_save(&mut self, file: &std::path::Path, result: std::io::Result<()>) -> bool {
        // A later edit supersedes a rolled-back operation, even if the new write also fails.
        self.primary_retry = None;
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
            pane.lock()
                .expect("secondary pane")
                .settings
                .sync_runtime_from(&self.settings);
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
        self.poll_preview_drag(ctx);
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
        let showing_bar = state.placed.is_some()
            && !state.list_visible
            && !self.settings.is_open()
            && self.mobile_sheet.is_none()
            && state.screen_phase == PhoneScreenPhase::Ready;
        // 手机屏起来了就把预览让掉：我们只有一个窗口，C# 那边预览窗和手机屏窗是两个。
        if ready && let Some(preview) = self.preview.take() {
            self.last_preview_position = preview.position;
            self.settings.set_read_only(false);
            self.mobile_sheet = None;
            crate::info!("预览：手机屏已就绪，预览窗口让位");
        }
        if ready && let Some((full_screen, _)) = phone_layout {
            let native = (ctx.pixels_per_point() / self.applied_root_zoom).max(0.5);
            let zoom = touch_zoom(full_screen.width as f32, full_screen.height as f32, native);
            self.apply_ui_scale(ctx, if computer_screen { 1.0 } else { zoom }, "屏幕界面");
        }
        let computer_dock =
            computer_screen && !self.settings.is_open() && self.mobile_sheet.is_none();
        let bounds = match panel_destination(
            ready,
            self.preview.is_some(),
            self.settings.is_open(),
            self.pill_mode(),
        ) {
            PanelDestination::Remote => {
                if computer_dock {
                    phone_layout.map(|(screen, _)| {
                        self.computer_library
                            .bounds(screen, ctx.pixels_per_point() as f64)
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
                self.phone_window = snug_win::find_own_window(window_title());
            }
            if self.last_offscreen != Some(true) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            }
            if let Some(hwnd) = self.phone_window {
                let far = snug_core::Rect::new(-30_000.0, -30_000.0, 540.0, 800.0);
                let mut request = snug_win::PlacementRequest::new(far);
                request.no_activate = true;
                if (self.last_offscreen != Some(true)
                    || !snug_win::placement_matches(hwnd, &request, 2.0))
                    && snug_win::placement::apply_background(hwnd, &request)
                {
                    crate::info!("手机屏未就绪：界面窗口挪到屏幕外待命");
                    self.last_offscreen = Some(true);
                }
            }
            return false;
        };
        self.last_offscreen = Some(false);

        if self.phone_window.is_none() {
            self.phone_window = snug_win::find_own_window(window_title());
        }
        let Some(hwnd) = self.phone_window else {
            crate::warn!("找不到自己的窗口「{}」，等待确认手机屏位置", window_title());
            return false;
        };

        // 除了"我们想要的矩形变了"，还要核对"窗口实际还在不在那里"：显示器 DPI 变化
        // （虚拟屏是 116.7%）时 winit 会按新比例自己改窗口尺寸，绕开 `SetWindowPos`，
        // 结果界面比屏小一圈、右边和底部留黑边。每帧比一次，不一致就重新摆。
        let mut request = snug_win::PlacementRequest::new(bounds);
        request.no_activate = (if computer_screen {
            computer_dock && !self.computer_library.expanded
        } else {
            showing_bar
        }) || self.pill_mode();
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
        )
        .unwrap_or_default();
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
        let position = self.preview.as_ref().and_then(|preview| preview.position);
        let rect = preview_bounds(rect, area, position);
        Some((rect, touch_zoom(width as f32, height as f32, native as f32)))
    }

    fn poll_preview_drag(&mut self, ctx: &egui::Context) {
        if !self
            .preview
            .as_ref()
            .is_some_and(|preview| preview.dragging)
        {
            return;
        }
        let Some(hwnd) = self
            .phone_window
            .or_else(|| snug_win::find_own_window(window_title()))
        else {
            return;
        };
        self.phone_window = Some(hwnd);

        if let (Some(actual), Some(previous)) = (
            snug_win::window::own_window_rect(hwnd),
            self.last_phone_rect,
        ) {
            let moved = (actual.x - previous.x).abs() > 2.0 || (actual.y - previous.y).abs() > 2.0;
            if moved {
                let position = (actual.x, actual.y);
                if let Some(preview) = &mut self.preview {
                    preview.position = Some(position);
                }
                self.last_preview_position = Some(position);
                self.last_phone_rect = Some(actual);
            }
        }

        if !ctx.input(|input| input.pointer.any_down())
            && let Some(preview) = &mut self.preview
        {
            preview.dragging = false;
        }
    }

    fn remember_preview_position(&mut self) {
        if let Some(preview) = &self.preview {
            self.last_preview_position = preview.position;
        }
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
        self.settings.close();
        self.mobile_sheet = None;
        if state.screen_phase == PhoneScreenPhase::Ready {
            crate::info!("预览：手机屏已就绪，改为回到资源库列表");
            if self.selected_computer_screen() {
                self.computer_library.expanded = true;
            }
            self.controller.show_list_of(self.active_screen.as_deref());
            return;
        }
        if self.preview.is_some() {
            self.computer_library.expanded = self.selected_computer_screen();
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            ctx.request_repaint();
            return;
        }
        crate::info!("预览：打开桌面预览（只读）");
        self.settings.set_read_only(true);
        // 先把窗口摆正，下一帧 `sync_window` 会按实际可摆放的矩形再校准一次。
        self.last_phone_rect = None;
        self.last_offscreen = None;
        self.preview = Some(PreviewState {
            active_screen: enabled_selection(&self.config, self.active_screen.as_deref()),
            position: self.last_preview_position,
            dragging: false,
            capture: None,
        });
        self.computer_library.expanded = self.selected_computer_screen();
        if self.preview_rect(ctx).is_none() {
            crate::warn!("预览：暂未取得主屏工作区，等待下一次布局采样");
        }
        ctx.request_repaint();
    }

    /// 命令行预览可直接打开全部应用、搜索或置顶分组，便于检查实际渲染。
    pub(crate) fn set_preview_library(&mut self, all: bool, search: Option<String>, pins: bool) {
        if self.preview.is_some() {
            self.computer_library
                .set_preview_page(all, search.clone(), pins);
            self.library_ui.set_preview_page(all, search, pins);
        }
    }

    /// Capture this preview's rendered framebuffer, including occluded OpenGL windows.
    pub(crate) fn capture_preview_to(&mut self, path: std::path::PathBuf) {
        if let Some(preview) = &mut self.preview {
            preview.capture = Some(PreviewCapture {
                path,
                started: std::time::Instant::now(),
            });
        }
    }

    fn poll_preview_capture(&mut self, ctx: &egui::Context) {
        let Some(preview) = &mut self.preview else {
            return;
        };
        let Some(capture) = &preview.capture else {
            return;
        };
        if capture.started.elapsed() >= std::time::Duration::from_secs(3) {
            let path = capture.path.clone();
            preview.capture = None;
            let repaint_ctx = ctx.clone();
            ctx.request_screenshot(move |image| {
                let rgba = image
                    .pixels()
                    .iter()
                    .flat_map(|pixel| pixel.to_array())
                    .collect();
                if let Some(image) = snug_win::screenshot::PixelImage::new(
                    image.resolution()[0] as i32,
                    image.resolution()[1] as i32,
                    rgba,
                ) {
                    match std::fs::write(&path, snug_win::screenshot::encode_png(&image)) {
                        Ok(()) => crate::info!("预览截图已保存 {}", path.display()),
                        Err(error) => crate::warn!("预览截图写入失败：{error}"),
                    }
                }
                repaint_ctx.request_repaint();
            });
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    /// 关掉桌面预览，界面窗口回到屏幕外待命。
    fn close_preview(&mut self, ctx: &egui::Context) {
        if self.preview.is_some() {
            self.remember_preview_position();
            self.preview = None;
            self.settings.set_read_only(false);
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
                    self.autostart_error = Some(
                        tr!(
                            "后台启动状态读取失败",
                            "Couldn't read startup settings.",
                            "自動起動の設定を読み取れませんでした。"
                        )
                        .into(),
                    );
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
            && (!settings_open
                || self
                    .autostart_checked
                    .is_some_and(|last| last.elapsed() < QUERY_INTERVAL))
        {
            return;
        }
        match start_settings_probe(ctx, "snug-autostart", move || {
            let service = Self::startup_service();
            let change = requested.map(|enabled| {
                service
                    .set_enabled(enabled)
                    .map_err(|error| error.to_string())
            });
            let enabled = service.is_enabled();
            let error = match change {
                Some(Err(error)) => Some(error),
                Some(Ok(())) if requested != Some(enabled) => Some(
                    tr!(
                        "未能确认后台启动设置已生效",
                        "Couldn't confirm the startup change.",
                        "自動起動の変更を確認できませんでした。"
                    )
                    .into(),
                ),
                _ => None,
            };
            if let Some(error) = &error {
                crate::warn!("设置：后台启动设置失败：{error}");
            } else if requested.is_some() {
                crate::info!("设置：开机自启 → {enabled}（任务 {}）", service.task_name());
            }
            AutostartProbe { enabled, error }
        }) {
            Ok(receiver) => {
                self.autostart_job = Some(AutostartJob {
                    changing: requested.is_some(),
                    receiver,
                })
            }
            Err(error) => {
                self.autostart_checked = Some(std::time::Instant::now());
                self.autostart_error = Some(trf!(
                    "后台启动状态读取失败：{error}",
                    "Couldn't read startup settings: {error}",
                    "自動起動の設定を読み取れませんでした：{error}"
                ));
            }
        }
    }

    /// 把界面读到的运行态喂给设置窗（对应 C# 每次打开设置窗时的 `Refresh`）。
    fn refresh_settings_status(&mut self, ctx: &egui::Context) {
        let needs_logs = self.settings.needs_logs()
            || self.desktop_settings.needs_logs()
            || self
                .secondary
                .values()
                .any(|pane| pane.lock().expect("secondary pane").settings.needs_logs());
        self.poll_driver_probe(ctx, needs_logs);
        let state = self.state();
        let broker_status = snug_win::driver_health::broker_status();
        let driver_broker_connected =
            matches!(broker_status, snug_win::vdd_broker::BrokerStatus::Connected);
        let driver_connection_result = match broker_status {
            snug_win::vdd_broker::BrokerStatus::Failed(
                snug_win::vdd_broker::BrokerFailure::Cancelled,
            ) if self.driver_retry.is_none() => Some(
                tr!(
                    "已取消管理员授权，可重试连接。",
                    "Administrator access was canceled. Try connecting again.",
                    "管理者権限の要求がキャンセルされました。もう一度接続してください。"
                )
                .into(),
            ),
            _ => self
                .driver_connection_result
                .as_ref()
                .map(driver::ConnectionResult::text),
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
            failed_resolution_screens: self.controller.failed_resolution_screens(),
            windows_primary_status: self.controller.windows_primary_status(),
            crossdesk_restart: self.controller.restart_status(),
            rustdesk_viewport: self.controller.rustdesk_viewport(),
            elevated: self.elevated,
            protected_login_copy: self.protected_login_copy,
            phone_screen_ready: state.screen_phase == PhoneScreenPhase::Ready,
            watched_screen: self.controller.uu_streamed_panel(),
            phone_scale_percent: state
                .display_id
                .and_then(|id| self.display_layout.phone_scale_percent(id)),
            phone_target_scale_percent: state
                .display_id
                .and_then(|id| self.controller.display_service().target_scale_of(id)),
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
        if self.launch_mode != LaunchMode::Normal {
            return;
        }
        let (config, actions) = self.desktop_settings.take_changes();
        if let Some(config) = config {
            let before = std::mem::replace(&mut self.config, config);
            self.apply_settings_change(ctx, &before);
        }
        for action in actions {
            self.apply_setting(action, ctx);
        }
    }

    fn apply_settings_outcome(&mut self, ctx: &egui::Context, outcome: SettingsOutcome) {
        if let SettingsOutcome::Changed(before) = outcome {
            self.apply_settings_change(ctx, &before);
        }
    }

    fn refresh_language(&mut self, ctx: &egui::Context) {
        snug_core::i18n::activate(self.config.language, snug_win::system_language());
        crate::embedded_fonts::refresh(ctx);
        if let Some(tray) = &mut self.tray {
            tray.refresh_language();
        }
        ctx.send_viewport_cmd_to(
            egui::ViewportId::ROOT,
            egui::ViewportCommand::Title(window_title().into()),
        );
        let viewports = ctx.input(|i| i.raw.viewports.keys().copied().collect::<Vec<_>>());
        for viewport in viewports {
            ctx.request_repaint_of(viewport);
        }
    }

    fn apply_settings_change(&mut self, ctx: &egui::Context, before: &AppConfig) {
        // A failed edit that removes a pinned desk must restore its screen and mode as well.
        let saved = self.save_config();
        if !saved && let Some(attempted) = revert_unsaved_primary_edit(&mut self.config, before) {
            self.settings
                .sync_committed_screens(&attempted, &self.config);
            for pane in self.secondary.values_mut() {
                pane.lock()
                    .expect("secondary pane")
                    .settings
                    .sync_committed_screens(&attempted, &self.config);
            }
            self.desktop_settings.sync_config(&self.config);
            self.primary_retry = Some(PrimaryRetry::Edit(Box::new(attempted)));
            ctx.request_repaint_of(egui::ViewportId::ROOT);
            return;
        }
        if self.config.language != before.language {
            self.refresh_language(ctx);
        }
        let mode = self.config.phone_screen_mode();
        if mode != before.phone_screen_mode() {
            crate::info!("设置：手机屏显示方式 → {mode:?}");
            self.controller.set_phone_screen_mode(mode);
        }
        self.settings.sync_committed_screens(before, &self.config);
        for pane in self.secondary.values_mut() {
            pane.lock()
                .expect("secondary pane")
                .settings
                .sync_committed_screens(before, &self.config);
        }
        self.desktop_settings.sync_config(&self.config);
        let mut manual = self.controller.manual_screen();
        if repair_screen_selection(&mut manual, &self.config) {
            self.controller.set_active_screen(manual.clone());
        }
        if repair_screen_selection(&mut self.active_screen, &self.config) {
            self.active_screen = manual;
            self.last_phone_rect = None;
            self.last_offscreen = None;
        }
        if let Some(preview) = &mut self.preview {
            let selected = enabled_selection(&self.config, preview.active_screen.as_deref());
            if preview.active_screen != selected {
                preview.active_screen = selected;
                self.settings.close();
                self.mobile_sheet = None;
                self.computer_library.expanded = self.selected_computer_screen();
                self.last_phone_rect = None;
            }
        }
        let impact = crate::settings::classify_change(before, &self.config);
        if saved && let Some(hint) = crate::settings::change_hint(impact) {
            crate::info!("设置：{hint}");
        }
        if matches!(
            impact,
            ChangeImpact::RebuildPhoneScreen | ChangeImpact::Screens
        ) {
            self.controller.apply_screens(&self.config);
        }
        // 多个窗口的编辑可能合并提交，屏幕变化不应覆盖同批手势变化。
        if crate::settings::gestures_changed(before, &self.config) {
            self.controller.apply_gesture_settings(&self.config);
        }
        ctx.request_repaint_of(egui::ViewportId::ROOT);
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
                self.controller
                    .retry_exhausted_screen(screen.as_deref().or(self.active_screen.as_deref()));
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
                    match snug_win::restart_elevated(&[
                        "--wait-for-parent".into(),
                        std::process::id().to_string(),
                    ]) {
                        Ok(()) => {
                            crate::info!("设置：已请求以管理员身份重启，本进程退出");
                            self.request_exit = true;
                        }
                        Err(err) => crate::warn!("提权重启失败（可能是 UAC 被取消）：{err}"),
                    }
                }
            }
            SettingsAction::CheckUpdate => self.start_update_check(),
            SettingsAction::RestartCrossDesk(host) => {
                self.controller.request_crossdesk_restart(host)
            }
            SettingsAction::InstallUpdate => self.start_install_update(),
            SettingsAction::InstallDriver => {
                self.start_driver_task(ctx, crate::driver::install_and_connect);
            }
            SettingsAction::RetryDriverConnection => {
                self.start_driver_task(ctx, crate::driver::retry_connection);
            }
            SettingsAction::RetryResolution(id) => self.controller.retry_resolution(id),
            SettingsAction::UnpinScreenById(id) => {
                if self.launch_mode == LaunchMode::Normal {
                    self.clear_primary_screen(&id, ctx);
                }
            }
            SettingsAction::DismissScreenById(id) => {
                if self.launch_mode == LaunchMode::Normal {
                    self.dismiss_displayed_screen(Some(&id), ctx);
                }
            }
            SettingsAction::RetrySaveConfig => match self.primary_retry.take() {
                Some(PrimaryRetry::Edit(config)) => {
                    let before = std::mem::replace(&mut self.config, *config);
                    self.apply_settings_change(ctx, &before);
                }
                Some(PrimaryRetry::Unpin(id)) => self.clear_primary_screen(&id, ctx),
                Some(PrimaryRetry::Dismiss(id)) => self.dismiss_displayed_screen(Some(&id), ctx),
                None => {
                    self.save_config();
                }
            },
            SettingsAction::DismissScreen => self.dismiss_active_screen(ctx),
        }
    }

    /// 铺着窗口时的那一条底部指示条（对应 C# `HomeBarWindow`）。
    ///
    /// 这一条要**一直盖在被铺开的窗口上面**，否则用户没法回到资源库；所以它由我们
    /// 自己的置顶窗口承担（`PlacementRequest` 默认 `topmost`）。
    fn draw_home_bar(&mut self, ui: &mut egui::Ui) {
        self.draw_mobile_bar(ui);
    }

    /// 手机屏当前阶段的简短文案。
    fn phase_text(phase: PhoneScreenPhase) -> &'static str {
        match phase {
            PhoneScreenPhase::Off => tr!("屏幕已关闭", "Display off", "画面オフ"),
            PhoneScreenPhase::Preparing => tr!("屏幕准备中", "Preparing display", "画面を準備中"),
            PhoneScreenPhase::Ready => tr!("屏幕在线", "Display online", "画面はオンラインです"),
            PhoneScreenPhase::Failed => tr!(
                "屏幕启动失败",
                "Display failed to start",
                "画面の起動に失敗しました"
            ),
        }
    }

    fn screen_status_summary(&self, phase: PhoneScreenPhase) -> String {
        let status = Self::phase_text(phase);
        if self.controller.reconnect_ticket().is_some() {
            trf!(
                "{status} · 等待远控重连",
                "{status} · Waiting for reconnection",
                "{status} · 再接続待ち"
            )
        } else if phase == PhoneScreenPhase::Ready && self.controller.asklink_new_screen() {
            trf!(
                "{status} · 连连控连接后新增了屏幕，请断开后在 15 秒内重连，再选择新屏",
                "{status} · To select the new display, disconnect AskLink and reconnect within 15 seconds.",
                "{status} · AskLink を切断し、15 秒以内に再接続して新しい画面を選んでください。"
            )
        } else if phase == PhoneScreenPhase::Ready && self.controller.crossdesk_new_screen() {
            trf!(
                "{status} · 若 CrossDesk 未列出新屏，请在所有远控断开后重启被控端，再重新选屏",
                "{status} · Display missing? End all remote sessions, restart the CrossDesk host and select it again.",
                "{status} · 画面がない場合はすべての接続を切り、CrossDesk ホストを再起動して選び直してください。"
            )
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
            ctx.on_end_pass(
                "snug-viewport-ime",
                std::sync::Arc::new(|ui| scale_viewport_ime(ui.ctx())),
            );
            self.viewport_scaling_initialized = true;
        }

        if raw.viewport_id == egui::ViewportId::ROOT {
            self.applied_root_zoom = self.root_zoom;
        }
        let size = self
            .secondary
            .iter()
            .find(|(id, _)| secondary::viewport_id(id) == raw.viewport_id)
            .and_then(|(_, pane)| pane.lock().expect("secondary pane").touch_size);
        apply_touch_viewport_zoom(ctx, raw, self.applied_root_zoom, size);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.finish();
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.library
            .lock()
            .expect("library")
            .set_pins(&self.config.pinned_apps);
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
        if self.finished {
            return;
        }
        if self.launch_mode == LaunchMode::Update {
            self.poll_update_check();
            self.poll_install_update();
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
        let quit_flag = self.paths.data_dir().join("quit.request");
        if quit_flag.exists() {
            let _ = std::fs::remove_file(&quit_flag);
            crate::info!("收到退出请求文件，开始收尾");
            self.finish();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        self.apply_desktop_settings(ctx);
        self.apply_secondary_actions(ctx);
        if self.preview.is_none() {
            self.follow_uu_panel(self.controller.uu_streamed_panel());
        }
        self.poll_preview_capture(ctx);
        let state = self.state();
        let phone_id = if state.screen_phase == PhoneScreenPhase::Ready {
            state.display_id
        } else {
            None
        };
        let secondary = self.secondary_screens();
        let mut ids: Vec<_> = phone_id
            .into_iter()
            .chain(secondary.iter().filter_map(|(_, state)| state.display_id))
            .collect();
        ids.sort_unstable();
        ids.dedup();
        self.display_layout
            .refresh(self.desktop_settings.is_open(), &ids);
        let phone_layout = phone_id.and_then(|id| self.display_layout.phone_bounds(id));
        let computer_screen =
            (phone_id.is_some() || self.preview.is_some()) && self.selected_computer_screen();
        if !computer_screen {
            self.computer_library.expanded = false;
        }

        // A selection is eligible only while its owning window is still placed on
        // the same ready display; this prevents sending a stale copy shortcut.
        let selection_target = |at| {
            std::iter::once(&state)
                .chain(secondary.iter().map(|(_, state)| state))
                .find_map(|state| {
                    let layout = state
                        .display_id
                        .and_then(|id| self.display_layout.phone_bounds(id))?;
                    if state.screen_phase == PhoneScreenPhase::Ready
                        && !state.list_visible
                        && layout.0.contains(at)
                    {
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
                    if self.copy_target.is_some() {
                        self.bubble.show_at(at);
                    } else {
                        self.bubble.hide();
                    }
                }
                _ => {
                    self.copy_target = None;
                    self.bubble.hide();
                }
            }
        }
        if let Some(at) = self.bubble.poll(ctx, self.applied_root_zoom) {
            let copied = self
                .copy_target
                .take()
                .filter(|&key| selection_target(at) == Some(key))
                .is_some_and(|key| self.controller.copy_selection_at(at, key));
            crate::info!(
                "复制气泡：{}",
                if copied {
                    "已发送复制快捷键"
                } else {
                    "未能复制（前台窗口不符或注入被挡）"
                }
            );
        }

        // 托盘事件：菜单点击、双击。先把事件收齐再处理，避免与 `apply_setting` 抢借用。
        let tray_commands = self
            .tray
            .as_mut()
            .map(|tray| tray.poll())
            .unwrap_or_default();
        for command in tray_commands {
            if self.launch_mode == LaunchMode::Preview && !command.available_in_preview() {
                continue;
            }
            match command {
                TrayCommand::OpenSettings(tab) => {
                    let tab = if tab == 0 {
                        SettingsTab::Screens
                    } else {
                        SettingsTab::from_index(tab)
                    };
                    self.open_desktop_settings(tab);
                    ctx.request_repaint();
                }
                TrayCommand::RebuildSettings => self.desktop_settings.rebuild(ctx),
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
                    self.apply_settings_change(ctx, &before);
                }
                TrayCommand::Quit => {
                    crate::info!("托盘：退出");
                    // 先收尾再关窗：关窗之后 Rust 侧可能一行都跑不到（真机实测）。
                    self.finish();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return;
                }
            }
        }
        if self.launch_mode == LaunchMode::Normal {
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

        // Keep placement and all non-painting work in `logic`; egui 0.38 invokes this
        // even while the root window is hidden, which is how tray and recovery work.
        self.root_positioned = self.sync_window(ctx, phone_layout, computer_screen);
        if self.finished {
            return;
        }
        self.shots.poll();
        self.poll_update_check();
        self.poll_install_update();
        {
            let mut library = self.library.lock().expect("library");
            library.poll();
            if library.needs_scan(false) {
                library.start_scan();
            }
        }
        for action in self.settings.take_actions() {
            self.apply_setting(action, ctx);
        }
        self.poll_driver_retry();
        self.poll_driver_probe(ctx, self.settings.needs_logs());
        self.poll_display_diagnostics();
        if let Some(trigger) = automatic_capture_trigger(&state, &mut self.captured_display_failure)
        {
            self.start_display_diagnostics(ctx, trigger);
        }
        let desktop_open = self.desktop_settings.is_open();
        if let Some(tray) = &self.tray {
            tray.set_settings_open(desktop_open);
        }
        let settings_open = self.settings.is_open()
            || desktop_open
            || self
                .secondary
                .values()
                .any(|pane| pane.lock().expect("secondary pane").settings.is_open());
        self.poll_autostart(ctx, settings_open);
        if settings_open {
            self.refresh_settings_status(ctx);
        }
        if self.settings.live_screen().is_some_and(|screen| {
            crate::controller::selected_screen_id(&self.config, self.active_screen.as_deref())
                .as_deref()
                != Some(screen)
        }) {
            self.settings.close();
            ctx.request_repaint();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.finished {
            return;
        }
        let ctx = ui.ctx().clone();
        if self.launch_mode == LaunchMode::Update {
            self.settings.show_update_only(ui);
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            self.finish();
        }
        if self.finished {
            return;
        }
        if self.request_exit {
            self.finish();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        self.command_palette.handle_shortcut(&ctx);
        if let Some(command) = self.command_palette.show(&ctx) {
            self.apply_palette_command(command, &ctx);
        }
        let state = self.state();
        let phone_id = if state.screen_phase == PhoneScreenPhase::Ready {
            state.display_id
        } else {
            None
        };
        let secondary = self.secondary_screens();
        let phone_layout = phone_id.and_then(|id| self.display_layout.phone_bounds(id));
        let computer_screen =
            (phone_id.is_some() || self.preview.is_some()) && self.selected_computer_screen();
        let mut touch = self.show_secondary_screens(&ctx, &secondary);
        if !computer_screen
            && let (Some((full, _)), Some(panel)) = (phone_layout, self.last_phone_rect)
            && let Some(region) = crate::controller::TouchPane::for_display(&state, full, panel)
        {
            touch.push(region);
        }
        self.controller.sync_touch(
            &self.config,
            &touch,
            self.bubble.screen_bounds(ctx.pixels_per_point() as f64),
        );
        self.shots.show(&ctx);
        if !self.request_exit && self.desktop_settings.is_open() {
            let display_id = state.display_id.filter(|_| {
                state.screen_phase == PhoneScreenPhase::Ready
                    && self.config.phone_screen_mode() != PhoneScreenMode::Off
            });
            self.desktop_settings
                .show(&ctx, self.display_layout.desktop_monitors(), display_id);
        }
        let showing_settings = self.settings.is_open();
        if showing_settings && !self.root_positioned {
            self.library_ui.hide();
            self.computer_library.hide();
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        }
        if showing_settings {
            let outcome = self.settings.show(ui, &mut self.config);
            self.apply_settings_outcome(&ctx, outcome);
        }
        if self.request_exit {
            self.finish();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if showing_settings || self.settings.is_open() {
            self.library_ui.hide();
            self.computer_library.hide();
            return;
        }
        if self.pill_mode() {
            self.library_ui.hide();
            self.computer_library.hide();
            self.draw_pill(ui);
            return;
        }
        let computer_bounds = phone_layout
            .map(|(full, _)| full)
            .or_else(|| self.preview.as_ref().and(self.last_phone_rect));
        if computer_screen && let Some(screen) = computer_bounds {
            self.library_ui.hide();
            if self.mobile_sheet.is_some() {
                self.computer_library.hide();
                self.draw_screen_picker(ui);
            } else {
                let action = self.computer_library.show(
                    ui,
                    &mut self.library.lock().expect("library"),
                    screen,
                    &state,
                    self.preview.is_some(),
                );
                match action {
                    Some(ComputerAction::Focus(window)) if self.preview.is_none() => {
                        self.controller.focus_window(window.key, screen)
                    }
                    Some(ComputerAction::Return(key)) if self.preview.is_none() => self
                        .controller
                        .return_borrowed(self.active_screen.as_deref(), key),
                    Some(ComputerAction::Focus(_) | ComputerAction::Return(_)) => {}
                    Some(ComputerAction::Library(action)) => {
                        self.apply_library_action(action, &ctx)
                    }
                    None => {}
                }
            }
            return;
        }
        self.computer_library.hide();
        let bar_state = self.state();
        if bar_state.placed.is_some()
            && !bar_state.list_visible
            && !self.settings.is_open()
            && self.mobile_sheet.is_none()
        {
            self.library_ui.hide();
            self.draw_home_bar(ui);
            return;
        }
        self.draw_mobile_home(ui);
    }
}

impl PhoneHomeApp {
    fn selected_computer_screen(&self) -> bool {
        let state = self.state();
        if self.preview.is_none() && state.display_id.is_some() {
            return state.behavior == snug_core::ScreenBehavior::Computer;
        }
        selected_screen_config(
            &self.config,
            displayed_screen(&self.active_screen, &self.preview),
        )
        .is_some_and(|screen| {
            screen.enabled && screen.effective_behavior() == snug_core::ScreenBehavior::Computer
        })
    }

    fn dismiss_active_screen(&mut self, ctx: &egui::Context) {
        if self.preview.is_some() {
            return;
        }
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
            Err(error) => {
                self.report_config_save(&file, Err(error));
                self.primary_retry = Some(PrimaryRetry::Unpin(id.to_owned()));
            }
        }
    }

    fn dismiss_displayed_screen(&mut self, screen: Option<&str>, ctx: &egui::Context) {
        let Some(id) = crate::controller::selected_screen_id(&self.config, screen) else {
            return;
        };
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
                self.primary_retry = Some(PrimaryRetry::Dismiss(id));
                return;
            }
            Ok(false) => {}
        }
        self.mobile_sheet = None;
        self.reentry_pill_hidden = false;
        self.controller.dismiss_screen_of(id);
        ctx.request_repaint();
    }

    fn draw_mobile_bar(&mut self, ui: &mut egui::Ui) {
        let state = self.state();
        let constrained = matches!(
            state.notice,
            Some(snug_core::desk::DeskNotice::WindowTooLarge { .. })
        );
        let mut action = None;
        egui::CentralPanel::default()
            .frame(crate::theme::home_bar_frame(self.palette))
            .show(ui, |ui| {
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
                    self.controller
                        .previous_window(self.active_screen.as_deref(), placed.window.key);
                }
            }
            Some(ReturnBarAction::Zoom(steps)) if self.preview.is_none() => {
                if let Some(placed) = state.placed {
                    self.controller.set_placed_zoom(
                        self.active_screen.as_deref(),
                        placed.window.key,
                        steps,
                    );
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

    fn draw_mobile_home(&mut self, ui: &mut egui::Ui) {
        if self.mobile_sheet.is_some() {
            self.library_ui.hide();
            self.draw_screen_picker(ui);
            return;
        }
        let state = self
            .controller
            .state_of(displayed_screen(&self.active_screen, &self.preview));
        let name = selected_screen_config(
            &self.config,
            displayed_screen(&self.active_screen, &self.preview),
        )
        .map(|screen| crate::controller::screen_label(&screen))
        .unwrap_or_else(|| {
            tr!(
                "没有已启用的屏幕",
                "No displays enabled",
                "有効な画面がありません"
            )
            .into()
        });
        let action = self.library_ui.show(
            ui,
            &mut self.library.lock().expect("library"),
            &state,
            self.palette,
            self.preview.is_some(),
            &name,
        );
        if let Some(action) = action {
            self.apply_library_action(action, ui.ctx());
        }
        self.draw_screen_picker(ui);
    }

    fn apply_palette_command(&mut self, command: PaletteCommand, ctx: &egui::Context) {
        match command {
            PaletteCommand::Settings => self.open_desktop_settings(SettingsTab::Screens),
            PaletteCommand::Screens => self.mobile_sheet = Some(MobileSheet::Screens),
            PaletteCommand::Preview => self.open_preview(ctx),
            PaletteCommand::CheckUpdate => {
                self.open_desktop_settings(SettingsTab::About);
                self.open_update_settings();
            }
            PaletteCommand::ReturnLibrary => {
                self.controller.show_list_of(self.active_screen.as_deref());
            }
            PaletteCommand::ToggleTheme => {
                let before = self.config.clone();
                self.config.theme = if self.dark {
                    AppThemeMode::Light
                } else {
                    AppThemeMode::Dark
                };
                self.apply_settings_change(ctx, &before);
            }
        }
        ctx.request_repaint();
    }

    fn draw_screen_picker(&mut self, ui: &mut egui::Ui) {
        if self.mobile_sheet.is_none() {
            return;
        }
        let ctx = ui.ctx().clone();
        let selected = crate::controller::selected_screen_id(
            &self.config,
            displayed_screen(&self.active_screen, &self.preview),
        );
        let matched = self
            .preview
            .is_none()
            .then(|| self.controller.screen_for_current_uu_device())
            .flatten();
        let Some(choice) = screen_picker(
            ui,
            self.controller.enabled_screens(),
            selected.as_deref(),
            matched.as_deref(),
        ) else {
            return;
        };
        self.mobile_sheet = None;
        match choice {
            ScreenChoice::Cancel => {}
            ScreenChoice::Settings => self.apply_library_action(LibraryAction::Settings, &ctx),
            ScreenChoice::Select(id) => self.select_screen(&ctx, id),
        }
    }

    fn follow_uu_panel(&mut self, target: Option<String>) {
        let target = target.filter(|id| {
            selected_screen_config(&self.config, Some(id)).is_some_and(|screen| screen.enabled)
        });
        if target != self.last_uu_panel {
            self.active_screen = target.clone().or_else(|| self.controller.manual_screen());
            self.last_uu_panel = target;
            self.last_phone_rect = None;
            self.last_offscreen = None;
        }
    }

    fn select_screen(&mut self, ctx: &egui::Context, id: String) {
        if let Some(id) = select_displayed_screen(&mut self.active_screen, &mut self.preview, id) {
            self.controller.set_active_screen(Some(id));
        } else {
            self.computer_library.expanded = self.selected_computer_screen();
        }
        self.last_phone_rect = None;
        self.last_offscreen = None;
        ctx.request_repaint();
    }

    fn apply_library_action(&mut self, action: LibraryAction, ctx: &egui::Context) {
        if self.preview.is_some() && library_action_changes_desktop(&action) {
            crate::info!("预览：只读模式，未执行应用或显示器操作");
            return;
        }
        let screen = displayed_screen(&self.active_screen, &self.preview).map(str::to_owned);
        self.apply_library_action_for(action, ctx, screen.as_deref());
    }

    fn apply_library_action_for(
        &mut self,
        action: LibraryAction,
        ctx: &egui::Context,
        screen: Option<&str>,
    ) {
        match action {
            LibraryAction::TogglePin(app_id) => {
                self.config.pinned_apps = self.library.lock().expect("library").toggle_pin(&app_id);
                self.save_config();
                self.desktop_settings.sync_config(&self.config);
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
                    self.apply_settings_change(ctx, &before);
                }
            }
            LibraryAction::ZoomIn => self.controller.adjust_zoom(screen, 1),
            LibraryAction::ZoomOut => self.controller.adjust_zoom(screen, -1),
            LibraryAction::ForceQuit { pid, app } => self.controller.force_quit(screen, pid, app),
            LibraryAction::DismissNotice => self.controller.dismiss_notice(screen),
            LibraryAction::ConfirmManualZoomReset => {
                self.controller.confirm_manual_zoom_reset(screen)
            }
            LibraryAction::Settings => {
                if let Some(config) = selected_screen_config(&self.config, screen) {
                    self.settings
                        .open_screen_detail(&config, self.preview.is_none());
                    self.last_phone_rect = None;
                } else if self.preview.is_some() {
                    self.settings.open();
                    self.settings.select_tab(SettingsTab::Screens);
                }
            }
            LibraryAction::Screens => {
                self.mobile_sheet = Some(MobileSheet::Screens);
                self.last_phone_rect = None;
            }
            LibraryAction::MovePreview => {
                if let Some(preview) = &mut self.preview {
                    preview.dragging = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
            }
            LibraryAction::Dismiss => self.dismiss_displayed_screen(screen, ctx),
            LibraryAction::ClosePreview => self.close_preview(ctx),
        }
        ctx.request_repaint();
    }
}

/// egui-winit supplies coordinates in the window's native logical points.
/// Keep input, layout and rendering in the same coordinate system for this viewport.
fn apply_touch_viewport_zoom(
    ctx: &egui::Context,
    input: &mut egui::RawInput,
    root_zoom: f32,
    touch_size: Option<(f32, f32)>,
) -> f32 {
    let id = input.viewport_id;
    let zoom = if id == egui::ViewportId::ROOT || id == crate::bubble::CopyBubble::viewport_id() {
        root_zoom
    } else if let Some((width, height)) = touch_size {
        let native = input.viewport().native_pixels_per_point.unwrap_or(1.0);
        touch_zoom(width, height, native)
    } else {
        1.0
    };
    ctx.data_mut(|data| data.insert_temp(egui::Id::unique((VIEWPORT_ZOOM, id)), zoom));
    if zoom == 1.0 {
        return zoom;
    }
    let to_ui = egui::emath::TSTransform::from_scaling(zoom.recip());
    input.screen_rect = input.screen_rect.map(|rect| to_ui * rect);
    if let Some(viewport) = input.viewports.get_mut(&input.viewport_id) {
        viewport.native_pixels_per_point =
            Some(viewport.native_pixels_per_point.unwrap_or(1.0) * zoom);
        viewport.inner_rect = viewport.inner_rect.map(|rect| to_ui * rect);
        viewport.outer_rect = viewport.outer_rect.map(|rect| to_ui * rect);
        viewport.monitor_size = viewport.monitor_size.map(|size| size / zoom);
    }
    for event in &mut input.events {
        match event {
            egui::Event::PointerMoved(position)
            | egui::Event::PointerButton { pos: position, .. }
            | egui::Event::Touch { pos: position, .. } => *position = to_ui * *position,
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta,
                ..
            } => *delta /= zoom,
            _ => {}
        }
    }
    zoom
}

const VIEWPORT_ZOOM: &str = "snug-viewport-zoom";

fn scale_viewport_ime(ctx: &egui::Context) {
    let key = egui::Id::unique((VIEWPORT_ZOOM, ctx.viewport_id()));
    let zoom = ctx.data(|data| data.get_temp::<f32>(key)).unwrap_or(1.0);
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

fn preview_bounds(
    centered: snug_core::Rect,
    work_area: snug_core::Rect,
    position: Option<(f64, f64)>,
) -> snug_core::Rect {
    let (x, y) = position.unwrap_or((centered.x, centered.y));
    let max_x = (work_area.max_x() - centered.width).max(work_area.x);
    let max_y = (work_area.max_y() - centered.height).max(work_area.y);
    snug_core::Rect::new(
        x.clamp(work_area.x, max_x),
        y.clamp(work_area.y, max_y),
        centered.width,
        centered.height,
    )
}

#[cfg(test)]
#[test]
fn preview_bounds_retains_a_dragged_location_and_keeps_the_window_reachable() {
    let area = snug_core::Rect::new(-1920.0, 0.0, 1920.0, 1040.0);
    let centered = snug_core::Rect::new(-1200.0, 170.0, 480.0, 700.0);
    assert_eq!(preview_bounds(centered, area, None), centered);
    assert_eq!(
        preview_bounds(centered, area, Some((-1500.0, 400.0))),
        snug_core::Rect::new(-1500.0, 340.0, 480.0, 700.0),
    );

    let resized = snug_core::Rect::new(-1200.0, 170.0, 1000.0, 600.0);
    assert_eq!(
        preview_bounds(resized, area, Some((-2000.0, 800.0))),
        snug_core::Rect::new(-1920.0, 440.0, 1000.0, 600.0),
    );
}

#[derive(Debug, PartialEq, Eq)]
enum ScreenChoice {
    Select(String),
    Settings,
    Cancel,
}

/// Keep the picker inside the viewport that opened it. Only a row selection commits a switch.
fn screen_picker(
    ui: &mut egui::Ui,
    screens: Vec<(String, String)>,
    selected: Option<&str>,
    uu_match: Option<&str>,
) -> Option<ScreenChoice> {
    let ctx = ui.ctx().clone();
    let mut choice = None;
    let id = egui::Id::unique(("screen-picker", ctx.viewport_id()));
    let response = egui::Modal::new(id).show(&ctx, |ui| {
        let viewport = ctx.viewport_rect();
        ui.set_width((viewport.width() - 56.0).clamp(180.0, 440.0));
        ui.heading(tr!("切换屏幕", "Switch display", "画面を切り替える"));
        ui.add_space(8.0);
        egui::ScrollArea::vertical()
            .max_height((viewport.height() - 156.0).max(60.0))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (id, name) in screens {
                    let check = if selected == Some(&id) { "✓  " } else { "" };
                    let matched = if uu_match == Some(&id) {
                        tr!(
                            " · 当前 UU 设备",
                            " · Current UU device",
                            " · 使用中の UU 端末"
                        )
                    } else {
                        ""
                    };
                    if touch_button(ui, &format!("{check}{name}{matched}")).clicked() {
                        choice = Some(ScreenChoice::Select(id));
                    }
                }
                if touch_button(
                    ui,
                    tr!(
                        "屏幕与分辨率设置",
                        "Displays and resolution",
                        "画面と解像度の設定"
                    ),
                )
                .clicked()
                {
                    choice = Some(ScreenChoice::Settings);
                }
            });
        ui.add_space(8.0);
        if touch_button(ui, tr!("取消", "Cancel", "キャンセル")).clicked() {
            choice = Some(ScreenChoice::Cancel);
        }
    });
    choice.or_else(|| response.should_close().then_some(ScreenChoice::Cancel))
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
        LibraryAction::Settings
            | LibraryAction::Screens
            | LibraryAction::MovePreview
            | LibraryAction::ClosePreview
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
    // Keep the relationship visible instead of rendering one undifferentiated
    // strip: the light safe area owns the gesture handle and the dark rail
    // gives the destination a stable visual anchor.
    let safe_height = (height * 0.52).clamp(32.0, 44.0).min(height);
    let full_rect = ui.max_rect();
    let nav_rect = egui::Rect::from_min_max(
        egui::pos2(
            full_rect.left(),
            full_rect.bottom() - (height - safe_height),
        ),
        full_rect.right_bottom(),
    );
    ui.painter().rect_filled(nav_rect, 0.0, palette.home_nav);
    ui.painter().line_segment(
        [nav_rect.left_top(), nav_rect.right_top()],
        egui::Stroke::new(1.0, palette.separator),
    );
    // Four compact, real actions live in the dark rail.  They mirror the
    // controls that already exist in the light gesture area instead of adding
    // decorative Mac-only destinations: library, capture, previous window,
    // and text-size editing.
    let nav_items = [
        (
            crate::embedded_fonts::icons::APP_WINDOW,
            tr!("应用", "Apps", "アプリ"),
            true,
        ),
        (
            crate::embedded_fonts::icons::CAMERA,
            tr!("截图", "Capture", "撮影"),
            screenshot,
        ),
        (
            crate::embedded_fonts::icons::ARROW_LEFT,
            tr!("上一个", "Previous", "前へ"),
            placed.is_some(),
        ),
        (
            crate::embedded_fonts::icons::TEXT_T,
            tr!("字号", "Text", "文字"),
            placed.is_some_and(|window| window.zoomable()),
        ),
    ];
    let nav_width = nav_rect.width() / nav_items.len() as f32;
    let compact_nav = nav_rect.height() < 32.0;
    let icon_offset = if compact_nav { -4.0 } else { -8.0 };
    let label_offset = if compact_nav { 7.0 } else { 11.0 };
    let icon_size = if compact_nav { 13.0 } else { 16.0 };
    let label_size = if compact_nav { 8.0 } else { 9.0 };
    let mut nav_clicked = [false; 4];
    for (index, (icon, label, enabled)) in nav_items.into_iter().enumerate() {
        let cell = egui::Rect::from_min_max(
            egui::pos2(nav_rect.left() + nav_width * index as f32, nav_rect.top()),
            egui::pos2(
                nav_rect.left() + nav_width * (index + 1) as f32,
                nav_rect.bottom(),
            ),
        );
        let response = ui.interact(
            cell,
            ui.make_persistent_id(("home-nav", index, ui.ctx().viewport_id())),
            egui::Sense::click(),
        );
        nav_clicked[index] = response.clicked() && enabled;
        if response.hovered() && enabled {
            ui.painter()
                .rect_filled(cell.shrink2(egui::vec2(4.0, 3.0)), 10.0, palette.card_hover);
        }
        let color = if enabled {
            palette.home_nav_text
        } else {
            palette.home_nav_text.gamma_multiply(0.42)
        };
        ui.painter().text(
            egui::pos2(cell.center().x, cell.center().y + icon_offset),
            egui::Align2::CENTER_CENTER,
            icon,
            egui::FontId::proportional(icon_size),
            color,
        );
        ui.painter().text(
            egui::pos2(cell.center().x, cell.center().y + label_offset),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(label_size),
            color,
        );
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    }
    ui.spacing_mut().item_spacing.x = 0.0;
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), safe_height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
        if let Some(placed) = placed.filter(|placed| placed.zoomable()) {
            let id = ui.make_persistent_id(("bar-zoom", ui.ctx().viewport_id(), placed.window.key));
            let draft = ui.data(|data| data.get_temp::<i32>(id));
            if let Some(mut steps) = draft {
                if ui.add_sized([48.0, safe_height], egui::Button::new(tr!("原级", "Reset", "標準")))
                    .on_hover_text(tr!("恢复放入窗口时的字号", "Restore original text size", "元の文字サイズに戻す")).clicked() {
                    steps = 0;
                    action = Some(ReturnBarAction::Zoom(0));
                }
                ui.spacing_mut().slider_width = (ui.available_width() - 58.0).clamp(48.0, 220.0);
                let slider = ui.add(egui::Slider::new(&mut steps, snug_core::zoom::MIN_STEPS..=snug_core::zoom::MAX_STEPS)
                    .show_value(false)).on_hover_text(trf!("字号级别 {steps:+}", "Text size {steps:+}", "文字サイズ {steps:+}"));
                if slider.drag_stopped() || (slider.changed() && !slider.dragged()) {
                    action = Some(ReturnBarAction::Zoom(steps));
                }
                if ui.add_sized([48.0, safe_height], egui::Button::new(tr!("完成", "Done", "完了"))).clicked() {
                    ui.data_mut(|data| data.remove::<i32>(id));
                } else {
                    ui.data_mut(|data| data.insert_temp(id, steps));
                }
                return;
            } else if ui.add_sized([48.0, safe_height], egui::Button::new(tr!("字号", "Text", "文字"))).clicked() {
                ui.data_mut(|data| data.insert_temp(id, placed.zoom));
            }
        }
        if screenshot {
            let capture = tr!("截图当前窗口", "Capture this window", "このウィンドウを撮影");
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(56.0, safe_height), egui::Sense::click());
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), capture)
            });
            let surface = egui::Rect::from_center_size(rect.center(), egui::vec2(44.0, 32.0));
            if response.hovered() || response.has_focus() || response.is_pointer_button_down_on() {
                ui.painter().rect_filled(surface, 16.0, palette.card_hover);
            }
            if response.has_focus() {
                ui.painter().rect_stroke(
                    surface,
                    16.0,
                    crate::theme::focus_stroke(palette),
                    egui::StrokeKind::Inside,
                );
            }
            ui.painter().text(
                surface.center(),
                egui::Align2::CENTER_CENTER,
                crate::embedded_fonts::icons::CAMERA,
                egui::FontId::proportional(22.0),
                if response.hovered() { palette.accent } else { palette.text },
            );
            if response.on_hover_text(capture).clicked() {
                action = Some(ReturnBarAction::Capture);
            }
        }
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width().max(1.0), safe_height),
            egui::Sense::click_and_drag(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), tr!("返回应用资源库", "Back to app library", "アプリ一覧に戻る"))
        });
        let center = egui::pos2(rect.center().x, rect.top() + safe_height * 0.5);
        let start_id = response.id.with("swipe-start");
        if response.drag_started() && let Some(start) = ui.input(|i| i.pointer.press_origin()) {
            ui.data_mut(|data| data.insert_temp(start_id, start));
        }
        let drag_delta = ui
            .data(|data| data.get_temp::<egui::Pos2>(start_id))
            .zip(response.interact_pointer_pos())
            .map_or(egui::Vec2::ZERO, |(start, current)| current - start);
        let handle_offset = if response.dragged()
            && drag_delta.y < 0.0
            && -drag_delta.y > drag_delta.x.abs()
        {
            drag_delta.y.clamp(-14.0, 0.0)
        } else {
            0.0
        };
        let handle = egui::Rect::from_center_size(
            center + egui::vec2(0.0, handle_offset),
            egui::vec2(48.0, 28.0),
        );
        let handle_fill = if handle_offset < 0.0 {
            palette.card_hover
        } else {
            palette.field
        };
        ui.painter().rect_filled(handle, 14, handle_fill);
        ui.painter().rect_stroke(
            handle,
            14,
            egui::Stroke::new(1.0, palette.separator),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            handle.center(),
            egui::Align2::CENTER_CENTER,
            crate::embedded_fonts::icons::CARET_UP,
            egui::FontId::proportional(19.0),
            if handle_offset < 0.0 {
                palette.accent
            } else {
                palette.text_weak
            },
        );
        if constrained {
            ui.painter().text(
                rect.right_center() - egui::vec2(18.0, 0.0),
                egui::Align2::CENTER_CENTER,
                "!",
                egui::FontId::proportional(18.0),
                palette.warn,
            );
        }
        let swipe = response.hovered() && ui.input(|input| input.smooth_scroll_delta.y >= 12.0);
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
            tr!("尺寸受限；返回资源库查看详情", "Size limited. See the app library for details.", "サイズ制限あり。詳しくはアプリ一覧で確認してください。")
        } else if placed.is_some_and(|window| !window.zoomable()) {
            tr!("上滑或点按返回应用资源库；浏览器支持 Ctrl + 加号或减号调整字号",
                "Swipe up or tap to return to the library. Use Ctrl + or Ctrl − in a browser to zoom.",
                "上にスワイプまたはタップしてアプリ一覧へ。ブラウザーでは Ctrl と ＋ / − で拡大・縮小します。")
        } else {
            tr!("上滑或点按返回应用资源库，横滑切换上一个窗口",
                "Swipe up or tap for the library. Swipe sideways for the previous window.",
                "上にスワイプまたはタップしてアプリ一覧へ。横にスワイプすると前のウィンドウに戻ります。")
        });
        if previous {
            action = Some(ReturnBarAction::Previous);
        } else if activated {
            action = Some(ReturnBarAction::Library);
        }
        if nav_clicked[0] {
            action = Some(ReturnBarAction::Library);
        } else if nav_clicked[1] {
            action = Some(ReturnBarAction::Capture);
        } else if nav_clicked[2] {
            action = Some(ReturnBarAction::Previous);
        } else if nav_clicked[3]
            && let Some(placed) = placed.filter(|placed| placed.zoomable())
        {
            let id = ui.make_persistent_id(("bar-zoom", ui.ctx().viewport_id(), placed.window.key));
            ui.data_mut(|data| data.insert_temp(id, placed.zoom));
        }
    },
    );
    action
}

#[cfg(test)]
mod mobile_layout_tests {
    use super::*;

    fn isolated_settings_app(ctx: &egui::Context, config: AppConfig) -> PhoneHomeApp {
        let dir =
            std::env::temp_dir().join(format!("snug-settings-{}", snug_core::config::new_guid()));
        let paths = Paths::with_data_dir(&dir);
        let controller =
            Controller::start(&config, &paths, LaunchMode::Preview, || {}, |_| {}).unwrap();
        let layout =
            crate::display_layout::DisplayLayout::start(controller.display_service(), ctx.clone())
                .unwrap();
        let heartbeat = UiHeartbeat::start_with_wake(ctx.clone(), || {}).unwrap();
        PhoneHomeApp::new(
            config,
            paths,
            false,
            controller,
            heartbeat,
            layout,
            LaunchMode::Update,
        )
    }

    #[test]
    fn uu_following_never_overwrites_the_last_manual_choice() {
        let ctx = egui::Context::default();
        let mut config = AppConfig::default().sanitize();
        let screen = config.effective_screens().remove(0);
        config.screens = Some(
            ["a", "b", "c"]
                .map(|id| snug_core::ScreenConfig {
                    id: id.into(),
                    ..screen.clone()
                })
                .to_vec(),
        );
        let mut app = isolated_settings_app(&ctx, config.clone());
        app.select_screen(&ctx, "a".into());
        app.follow_uu_panel(Some("b".into()));
        app.select_screen(&ctx, "c".into());
        app.follow_uu_panel(Some("c".into()));
        app.follow_uu_panel(None);
        assert_eq!(app.active_screen.as_deref(), Some("c"));
        app.follow_uu_panel(Some("b".into()));
        app.select_screen(&ctx, "b".into());
        app.config.screens.as_mut().unwrap()[1].enabled = false;
        app.apply_settings_change(&ctx, &config);
        app.follow_uu_panel(Some("b".into()));
        assert_eq!(app.active_screen.as_deref(), Some("a"));
        assert_eq!(app.active_screen, app.controller.manual_screen());
        let file = app.paths.config_file();
        drop(app);
        std::fs::remove_file(&file).unwrap();
        std::fs::remove_dir(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn retry_saves_and_applies_only_the_latest_failed_primary_operation() {
        let ctx = egui::Context::default();
        let config = AppConfig::default().sanitize();
        let id = config.effective_screens()[0].id.clone();
        let mut app = isolated_settings_app(&ctx, config.clone());
        let path = app.paths.config_file();
        let dir = path.parent().unwrap().to_owned();
        std::fs::create_dir_all(&path).unwrap();
        app.config.windows_primary_screen = Some(id.clone());
        app.apply_settings_change(&ctx, &config);
        app.apply_setting(SettingsAction::RetrySaveConfig, &ctx);
        assert_eq!(app.config, config);
        std::fs::remove_dir(&path).unwrap();
        app.apply_setting(SettingsAction::RetrySaveConfig, &ctx);
        let read = || AppConfig::from_json_or_default(&std::fs::read_to_string(&path).unwrap());
        assert_eq!(read().windows_primary_screen, Some(id.clone()));
        assert_eq!(app.config.windows_primary_screen, Some(id.clone()));
        assert!(app.primary_retry.is_none());

        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        app.clear_primary_screen(&id, &ctx);
        assert_eq!(app.config.windows_primary_screen, Some(id.clone()));
        std::fs::remove_dir(&path).unwrap();
        app.apply_setting(SettingsAction::RetrySaveConfig, &ctx);
        assert_eq!(read().windows_primary_screen, None);
        assert_eq!(app.controller.unpinned_screen(), Some(id.clone()));

        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        app.config.windows_primary_screen = Some(id);
        app.apply_settings_change(&ctx, &config);
        app.config.screenshot = !config.screenshot;
        assert!(!app.save_config());
        std::fs::remove_dir(&path).unwrap();
        app.apply_setting(SettingsAction::RetrySaveConfig, &ctx);
        assert_eq!(read().windows_primary_screen, None);
        assert_eq!(read().screenshot, !config.screenshot);
        drop(app);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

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
            assert_eq!(
                revert_unsaved_primary_edit(&mut config, &before),
                Some(attempted)
            );
            assert_eq!(config, before);
        }
        let mut unrelated = before.clone();
        unrelated.screenshot = !unrelated.screenshot;
        assert!(revert_unsaved_primary_edit(&mut unrelated, &before).is_none());
        assert_ne!(unrelated.screenshot, before.screenshot);
    }

    #[test]
    fn closing_the_primary_requires_a_saved_preference_and_preserves_other_screens() {
        let path =
            std::env::temp_dir().join(format!("snug-unpin-{}", snug_core::config::new_guid()));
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
        fallback.resolution = Some(snug_core::config::ScreenResolution {
            width: 1536,
            height: 2048,
        });
        config.screens = Some(vec![
            snug_core::ScreenConfig {
                enabled: false,
                ..first
            },
            fallback.clone(),
        ]);
        let selected = selected_screen_config(&config, None).unwrap();
        assert_eq!(selected.id, fallback.id);
        let fit = snug_core::ScreenPlan::fit_of(&selected);
        assert_eq!(fit.pixel_size(fit.base_width()), (1536, 2048));
    }

    #[test]
    fn preview_screen_lookup_preserves_explicit_selection_without_implicit_fallback() {
        let config = AppConfig::default().sanitize();
        let first = config.effective_screens()[0].clone();
        assert_eq!(
            selected_screen_config(&config, Some(&first.id)),
            Some(first)
        );
        assert_eq!(
            selected_screen_config(&config, Some("deleted-screen")),
            None
        );
        let mut disabled = config;
        disabled.screens.as_mut().unwrap()[0].enabled = false;
        assert_eq!(selected_screen_config(&disabled, None), None);
    }

    #[test]
    fn preview_falls_back_from_disabled_screen_without_changing_the_live_selection() {
        let mut config = AppConfig::default().sanitize();
        let mut phone = config.effective_screens().remove(0);
        phone.id = "phone".into();
        let tablet = snug_core::ScreenConfig {
            id: "tablet".into(),
            ..phone.clone()
        };
        config.screens = Some(vec![phone, tablet]);
        let active = Some("tablet".to_string());
        assert_eq!(enabled_selection(&config, active.as_deref()), active);
        config.screens.as_mut().unwrap()[1].enabled = false;
        let id = enabled_selection(&config, active.as_deref());
        assert_eq!(id.as_deref(), Some("phone"));
        assert_eq!(
            selected_screen_config(&config, id.as_deref()).unwrap().id,
            "phone"
        );
        assert_eq!(
            crate::controller::selected_screen_id(&config, active.as_deref()),
            active
        );
        config.screens.as_mut().unwrap()[0].enabled = false;
        assert_eq!(enabled_selection(&config, active.as_deref()), None);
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
        assert!(!repair_screen_selection(&mut active, &config));
        assert_eq!(active.as_deref(), Some("first"));
        config = config.with_screen_removed("first");
        assert!(repair_screen_selection(&mut active, &config));
        assert_eq!(active.as_deref(), Some("second"));
        assert!(!repair_screen_selection(&mut active, &config));

        let mut implicit = None;
        assert!(!repair_screen_selection(&mut implicit, &config));
        assert!(implicit.is_none());
        config.screens.as_mut().unwrap()[0].enabled = false;
        assert!(repair_screen_selection(&mut active, &config));
        assert!(active.is_none());
        active = Some("deleted".into());
        assert!(repair_screen_selection(&mut active, &config));
        assert!(active.is_none());
    }

    #[test]
    fn disabled_selection_follows_enabled_primary_and_never_redirects_queued_actions() {
        let mut config = AppConfig::default().sanitize();
        let screen = config.effective_screens().remove(0);
        let enabled = |id: &str| snug_core::ScreenConfig {
            id: id.into(),
            ..screen.clone()
        };
        config.screens = Some(vec![enabled("a"), enabled("b"), enabled("c")]);
        config.windows_primary_screen = Some("c".into());
        let mut active = Some("b".into());
        config.screens.as_mut().unwrap()[1].enabled = false;
        assert!(repair_screen_selection(&mut active, &config));
        assert_eq!(active.as_deref(), Some("c"));
        assert!(!selected_screen_config(&config, Some("b")).unwrap().enabled);
        config.windows_primary_screen = None;
        config.screens.as_mut().unwrap()[2].enabled = false;
        assert!(repair_screen_selection(&mut active, &config));
        assert_eq!(active.as_deref(), Some("a"));
    }

    #[test]
    fn temporary_preview_selection_does_not_leak_after_close_or_phone_takeover() {
        for original in [None, Some("A".to_string())] {
            let mut active = original.clone();
            let mut preview = Some(PreviewState {
                active_screen: active.clone(),
                position: Some((-40.0, 80.0)),
                dragging: false,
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
                ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(400.0, 60.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE)
                            .show(ui, |ui| {
                                action = return_bar(
                                    ui,
                                    screenshot,
                                    false,
                                    None,
                                    crate::theme::Palette::LIGHT,
                                );
                            });
                    },
                )
                .drop_without_applying_deltas();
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
            window: snug_core::windows::WindowInfo {
                key: snug_core::windows::WindowKey::new(12, 34),
                app_name: "Code".into(),
                app_id: Some("Code.exe".into()),
                title: String::new(),
                minimized: false,
            },
            zoom: 2,
        };
        let frame = |events: Vec<egui::Event>| {
            let mut action = None;
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(320.0, 52.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ui, |ui| {
                            action = return_bar(
                                ui,
                                false,
                                false,
                                Some(&placed),
                                crate::theme::Palette::LIGHT,
                            );
                        });
                },
            )
            .drop_without_applying_deltas();
            action
        };
        let at = |x| egui::pos2(x, 26.0);
        let press = |x, pressed| {
            vec![
                egui::Event::PointerMoved(at(x)),
                egui::Event::PointerButton {
                    pos: at(x),
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        for _ in 0..3 {
            frame(vec![]);
        }
        assert!(frame(press(220.0, true)).is_none());
        assert!(frame(vec![egui::Event::PointerMoved(at(170.0))]).is_none());
        assert_eq!(frame(press(145.0, false)), Some(ReturnBarAction::Previous));
        frame(press(24.0, true));
        frame(press(24.0, false));
        for _ in 0..2 {
            frame(vec![]);
        }
        frame(press(24.0, true));
        assert_eq!(frame(press(24.0, false)), Some(ReturnBarAction::Zoom(0)));
        frame(press(130.0, true));
        assert!(frame(vec![egui::Event::PointerMoved(at(225.0))]).is_none());
        assert!(matches!(
            frame(press(225.0, false)),
            Some(ReturnBarAction::Zoom(1..=8))
        ));
    }

    #[test]
    fn return_bar_handle_follows_an_upward_drag_before_opening_the_library() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let frame = |events: Vec<egui::Event>| {
            let mut action = None;
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400.0, 60.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ui, |ui| {
                            action =
                                return_bar(ui, false, false, None, crate::theme::Palette::LIGHT);
                        });
                },
            );
            let handle_center = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Rect(rect)
                        if (rect.rect.width() - 48.0).abs() < 0.01
                            && (rect.rect.height() - 28.0).abs() < 0.01 =>
                    {
                        Some(rect.rect.center())
                    }
                    _ => None,
                })
                .expect("the compact return handle is rendered");
            output.drop_without_applying_deltas();
            (action, handle_center)
        };

        for _ in 0..3 {
            frame(Vec::new());
        }
        let start = egui::pos2(200.0, 30.0);
        let (action, resting) = frame(vec![
            egui::Event::PointerMoved(start),
            egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        assert_eq!(action, None);

        let (action, following) = frame(vec![egui::Event::PointerMoved(egui::pos2(200.0, 15.0))]);
        assert_eq!(action, None);
        assert!(
            following.y < resting.y,
            "the arrow handle should follow the finger"
        );

        let end = egui::pos2(200.0, 15.0);
        let (action, _) = frame(vec![egui::Event::PointerButton {
            pos: end,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert_eq!(action, Some(ReturnBarAction::Library));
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
            LibraryAction::MovePreview,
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
        ctx.on_end_pass(
            "snug-viewport-ime",
            std::sync::Arc::new(|ui| scale_viewport_ime(ui.ctx())),
        );
        let desktop = egui::ViewportId::from_hash_of("snug-desktop-settings");

        let phone = secondary::viewport_id("phone");
        let tablet = secondary::viewport_id("tablet");
        for (viewport, native_dpi, requested_zoom, expected_zoom) in [
            (phone, 1.5, 2.7, 1.2),
            (tablet, 2.0, 2.7, 1.6),
            (secondary::viewport_id("computer"), 1.25, 2.7, 1.0),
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
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    window_size / native_dpi,
                )),
                events: vec![egui::Event::PointerMoved(
                    (pointer_px / native_dpi).to_pos2(),
                )],
                ..Default::default()
            };
            raw.viewports
                .entry(viewport)
                .or_default()
                .native_pixels_per_point = Some(native_dpi);
            let size = if viewport == phone {
                Some((720.0, 1600.0))
            } else if viewport == tablet {
                Some((1920.0, 1280.0))
            } else {
                None
            };
            let zoom = apply_touch_viewport_zoom(&ctx, &mut raw, requested_zoom, size);
            assert_eq!(zoom, expected_zoom);
            let mut output = ctx.run_ui(raw, |_ui| {
                let effective_dpi = ctx.pixels_per_point();
                let pointer = ctx.input(|input| input.pointer.hover_pos()).unwrap();
                assert!((effective_dpi - native_dpi * expected_zoom).abs() < 0.001);
                let screen_rect = ctx.input(|input| input.viewport_rect());
                assert!((screen_rect.size() * effective_dpi - window_size).length() < 0.001);
                assert!((pointer.to_vec2() * effective_dpi - pointer_px).length() < 0.001);
                ctx.output_mut(|output| {
                    let caret = egui::Rect::from_min_size(pointer, egui::vec2(1.0, 20.0));
                    output.ime = Some(egui::output::IMEOutput {
                        purpose: egui::IMEPurpose::Normal,
                        rect: caret,
                        cursor_rect: caret,
                        should_interrupt_composition: false,
                    });
                });
            });
            output.textures_delta.clear();
            let ime_px = output.platform_output.ime.unwrap().rect.min.to_vec2() * native_dpi;
            assert!((ime_px - pointer_px).length() < 0.001);
        }
    }
}
