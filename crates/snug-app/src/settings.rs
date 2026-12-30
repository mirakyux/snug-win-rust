//! 设置窗口（egui），移植自 C# 版 `SnugWin.App.Views.SettingsWindow`。
//!
//! C# 那边是 WPF 窗口 + `AppController` 直连：勾选框直接调控制器改状态、改配置。
//! Rust 这边按职责切开：
//! - 本模块**只改传入的 [`AppConfig`]**，不读写文件、不碰全局状态、不调平台层；
//! - 需要动作（自启、检查更新、开日志目录……）时把 [`SettingsAction`] 排进队列，
//!   由 app 层用 [`SettingsWindow::take_actions`] 取走执行；
//! - “改了要不要重来 / 两个开关是不是互相矛盾”这类判定抽成纯函数
//!   （[`classify_change`]、[`change_hint`]、[`both_off_hint`]），`show()` 只摆控件。
//!
//! 设置分为屏幕、交互、通用三类。每屏编辑进入详情；驱动诊断和更新折叠在通用页。
//! 旧页签索引仍用于外部入口，进入时路由到对应的新分类。
//! 字段全部来自 `snug_core::AppConfig`（对应 C# `SnugWin.Core.Config.AppConfig`），
//! 本模块不新造配置结构。
//!
//! 手动验证（真机）：
//! 1. 屏幕、交互、通用三类可达，旧驱动与更新入口进入对应折叠段；
//! 2. 改“默认字号放大”后关窗再开，值能被控制器写回 config.json；
//! 3. 关掉手势总开关后，四个子项变灰且不可点；
//! 4. 驱动未就绪时可安装修复，通用中的驱动与日志可以展开；
//! 5. 通用切换浅色/深色/跟随系统，界面配色立刻更新。

use crate::theme::tokens;
use eframe::egui;
use snug_core::config::{MAX_ZOOM_STEPS, MIN_ZOOM_STEPS, ScreenResolution};
use snug_core::desk::PhoneScreenErrorKind;
use snug_core::i18n::{Language, screen_name};
use snug_core::{
    AppConfig, AppThemeMode, PhoneChoice, PhoneScreenMode, PhoneScreenSpec, ScreenConfig,
};

mod desktop;
mod models;
mod resolution;

const THEMES: [AppThemeMode; 3] = [AppThemeMode::Light, AppThemeMode::Dark, AppThemeMode::Auto];

fn theme_label(theme: AppThemeMode) -> &'static str {
    match theme {
        AppThemeMode::Light => tr!("浅色", "Light", "ライト"),
        AppThemeMode::Dark => tr!("深色", "Dark", "ダーク"),
        AppThemeMode::Auto => tr!("跟随系统", "System", "システム"),
    }
}

fn language_picker(ui: &mut egui::Ui, cfg: &mut AppConfig) {
    let label = ui.label(tr!("语言", "Language", "言語"));
    let compact = ui.spacing().interact_size.y < tokens::TOUCH_TARGET;
    egui::ComboBox::from_id_salt("settings-language")
        .width(156.0)
        .height((tokens::BUTTON_HEIGHT + tokens::SPACE_S) * Language::ALL.len() as f32)
        .selected_text(cfg.language.label())
        .show_ui(ui, |ui| {
            if compact {
                crate::theme::compact_controls(ui);
            }
            for language in Language::ALL {
                ui.selectable_value(&mut cfg.language, language, language.label());
            }
        })
        .response
        .labelled_by(label.id);
}

fn screen_spec_text(screen: &ScreenConfig) -> String {
    let resolution = screen.applied_resolution();
    format!("{} × {}", resolution.width, resolution.height)
}

fn screen_behavior_controls(ui: &mut egui::Ui, screen: &mut ScreenConfig) -> bool {
    use snug_core::ScreenBehavior::{Computer, TouchScreen};
    let previous = screen.behavior;
    let palette = crate::theme::palette(ui.visuals().dark_mode);
    ui.label(tr!("屏幕模式", "Screen mode", "画面モード"));
    let selected = match screen.behavior {
        None => 0,
        Some(TouchScreen) => 1,
        Some(Computer) => 2,
    };
    let touch = tr!("触摸", "Touch", "タッチ");
    let desktop = tr!("桌面", "Desktop", "デスクトップ");
    let (_, clicked) = crate::theme::segmented_control(
        ui,
        egui::Id::unique(("settings", "screen-behavior")),
        &[tr!("按设备", "Auto", "自動"), touch, desktop],
        selected,
        None,
        palette,
    );
    if let Some(index) = clicked {
        screen.behavior = match index {
            0 => None,
            1 => Some(TouchScreen),
            _ => Some(Computer),
        };
    }
    previous != screen.behavior
}

/// 字号放大档位（C# `ZoomCombo` 的 0~4），与 core 的 `MIN_ZOOM_STEPS`/`MAX_ZOOM_STEPS` 一致。
fn zoom_labels() -> [&'static str; 5] {
    snug_core::i18n::current().select(
        ["0 级（原始字号）", "+1 级", "+2 级", "+3 级", "+4 级"],
        ["0 (original size)", "+1", "+2", "+3", "+4"],
        ["0（元のサイズ）", "+1", "+2", "+3", "+4"],
    )
}

pub(crate) const PHONE_SCREEN_MODES: [PhoneScreenMode; 3] = [
    PhoneScreenMode::Off,
    PhoneScreenMode::WhileConnected,
    PhoneScreenMode::Always,
];

pub(crate) fn phone_screen_mode_label(mode: PhoneScreenMode) -> &'static str {
    match mode {
        PhoneScreenMode::Off => tr!("关闭", "Off", "オフ"),
        PhoneScreenMode::WhileConnected => tr!("连接时显示", "Connected", "接続時"),
        PhoneScreenMode::Always => tr!("始终显示", "Always", "常時"),
    }
}

fn phone_screen_mode_controls(ui: &mut egui::Ui, cfg: &mut AppConfig) {
    ui.strong(tr!(
        "屏幕显示策略",
        "When to show screens",
        "画面の表示タイミング"
    ));
    let palette = crate::theme::palette(ui.visuals().dark_mode);
    let mode = cfg.phone_screen_mode();
    let selected = PHONE_SCREEN_MODES
        .iter()
        .position(|&option| option == mode)
        .expect("every phone-screen mode has a visible option");
    let labels = PHONE_SCREEN_MODES.map(phone_screen_mode_label);
    let (_, clicked) = crate::theme::segmented_control(
        ui,
        egui::Id::unique(("settings", "phone-screen-mode")),
        &labels,
        selected,
        None,
        palette,
    );
    if let Some(index) = clicked {
        cfg.set_phone_screen_mode(PHONE_SCREEN_MODES[index]);
    }
}

fn touch_zoom_control_id(device: &str, direction: &str) -> egui::Id {
    egui::Id::unique(("settings", "touch-zoom", device, direction))
}

fn touch_zoom_controls(ui: &mut egui::Ui, cfg: &mut AppConfig) {
    let palette = crate::theme::palette(ui.visuals().dark_mode);
    for (device, label, steps) in [
        (
            "phone",
            snug_core::DeviceKind::Phone.display_name(),
            &mut cfg.zoom_steps,
        ),
        (
            "tablet",
            snug_core::DeviceKind::Tablet.display_name(),
            &mut cfg.tablet_zoom_steps,
        ),
    ] {
        ui.horizontal(|ui| {
            ui.label(label);
            // Zoom steppers are secondary controls; keep them on the compact
            // field rhythm instead of the full touch target used by primary
            // actions and navigation.
            let target = egui::vec2(tokens::BUTTON_HEIGHT, tokens::BUTTON_HEIGHT);
            let decrement = trf!(
                "减小{label}应用字号",
                "{label}: decrease text size",
                "{label}のアプリの文字を小さくする"
            );
            if ui
                .add_enabled_ui(*steps > 0, |ui| {
                    crate::mobile_library::library_icon_control(
                        ui,
                        touch_zoom_control_id(device, "minus"),
                        &decrement,
                        crate::mobile_library::Glyph::Minus,
                        palette,
                        target,
                        false,
                        false,
                    )
                })
                .inner
                .clicked()
            {
                *steps -= 1;
            }
            let level = if *steps == 0 {
                tr!("0 级", "0", "0")
            } else {
                zoom_label(*steps)
            };
            let level_width = (ui.available_width() - target.x - ui.spacing().item_spacing.x)
                .clamp(1.0, target.x);
            ui.add_sized([level_width, target.y], egui::Label::new(level));
            let increment = trf!(
                "增大{label}应用字号",
                "{label}: increase text size",
                "{label}のアプリの文字を大きくする"
            );
            if ui
                .add_enabled_ui(*steps < 4, |ui| {
                    crate::mobile_library::library_icon_control(
                        ui,
                        touch_zoom_control_id(device, "plus"),
                        &increment,
                        crate::mobile_library::Glyph::Plus,
                        palette,
                        target,
                        false,
                        false,
                    )
                })
                .inner
                .clicked()
            {
                *steps += 1;
            }
        });
    }
}

/// 保留旧五种入口及索引；界面只呈现屏幕、交互、通用三类。
/// `Home` 为通用，`Diagnostics` / `About` 进入通用的对应折叠段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    Home,
    Gestures,
    Diagnostics,
    About,
    Screens,
}

impl SettingsTab {
    pub const ALL: [SettingsTab; 3] = [
        SettingsTab::Screens,
        SettingsTab::Gestures,
        SettingsTab::Home,
    ];

    /// 左侧导航文字。
    pub fn nav_title(self) -> &'static str {
        match self {
            SettingsTab::Home => tr!("通用", "General", "一般"),
            SettingsTab::Gestures => tr!("交互", "Input", "操作"),
            SettingsTab::Diagnostics => tr!("驱动与日志", "Driver & logs", "ドライバーとログ"),
            SettingsTab::About => tr!("关于与更新", "About & updates", "Snug について・更新"),
            SettingsTab::Screens => tr!("屏幕", "Screens", "画面"),
        }
    }

    /// 页面标题（对应 C# 子页顶部标题；首页是品牌行，用程序名）。
    pub fn page_title(self) -> &'static str {
        match self {
            SettingsTab::Home => tr!("通用", "General", "一般"),
            SettingsTab::Gestures => tr!("交互", "Input", "操作"),
            SettingsTab::Diagnostics => tr!(
                "驱动状态与实时日志",
                "Driver status & live logs",
                "ドライバーの状態とリアルタイムログ"
            ),
            SettingsTab::About => tr!("关于与版本更新", "About & updates", "Snug について・更新"),
            SettingsTab::Screens => tr!("屏幕", "Screens", "画面"),
        }
    }

    pub fn index(self) -> usize {
        match self {
            SettingsTab::Home => 0,
            SettingsTab::Gestures => 1,
            SettingsTab::Diagnostics => 2,
            SettingsTab::About => 3,
            SettingsTab::Screens => 4,
        }
    }

    /// C# `SelectTab(index)`：越界落回首页。
    pub fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Gestures,
            2 => Self::Diagnostics,
            3 => Self::About,
            4 => Self::Screens,
            _ => Self::Home,
        }
    }
}

/// 只在提交编辑时交回原配置，供调用方同步其他窗口或回滚。
#[derive(Debug, PartialEq)]
pub enum SettingsOutcome {
    Idle,
    Changed(Box<AppConfig>),
    CloseRequested,
}

/// 需要 app 层去执行的动作（本模块不做任何副作用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsAction {
    /// 开机自启（C# `SetAutoStartEnabled` → `StartupTaskService`），会真实建计划任务。
    SetAutoStart(bool),
    /// 检查更新（C# `OnCheckUpdate`）。
    CheckUpdate,
    RestartCrossDesk((u32, String)),
    /// 下载并重启升级（C# `OnInstallUpdate`）。
    InstallUpdate,
    /// 打开日志目录（C# `OnOpenLogDir`，资源管理器）。
    OpenLogDirectory,
    StartDisplayDiagnostics,
    StopDisplayDiagnostics,
    RetryPhoneScreen(Option<String>),
    OpenWindowsDisplaySettings,
    /// 安装 / 修复虚拟显示器驱动（C# `OnInstallDriver`）。
    InstallDriver,
    RetryDriverConnection,
    RetryResolution(String),
    DismissScreenById(String),
    UnpinScreenById(String),
    RetrySaveConfig,
    /// 打开 GitHub 仓库主页（C# `OnOpenRepo`）。
    OpenRepository,
    /// 以管理员身份重启（C# `OnRestartElevated`）。
    RestartElevated,
    /// 首页的「进入手机屏」（C# `HeroReentryBtn` → `ReenterScreen`）。
    ReenterScreen,
    /// 首页的「预览界面」（C# `OpenScreenPreview`）。
    OpenPreview,
    OpenProjection,
    /// 用户明确确认后收起本次手机屏，不关闭应用或修改自动开屏配置。
    DismissScreen,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum DisplayDiagnosticsStatus {
    #[default]
    Idle,
    Capturing {
        automatic: bool,
    },
    Saving,
    Saved {
        file_name: String,
        partial: bool,
    },
    Failed(String),
}

/// 运行态快照：由 app 层喂进来，界面只读（对应 C# 里从 `_controller` 读的那些字段）。
#[derive(Debug, Clone)]
pub struct StatusInfo {
    pub autostart: Option<bool>,
    pub autostart_changing: bool,
    pub autostart_error: Option<String>,
    /// `snug_win::vdd::is_driver_pipe_available`：`\\.\pipe\virtualdisplaydriver` 是否在。
    pub pipe_available: bool,
    pub driver_health: Option<snug_win::driver_health::DriverHealth>,
    pub driver_broker_connected: bool,
    pub driver_reconnecting: bool,
    pub driver_connection_result: Option<String>,
    pub screen_failure: Option<PhoneScreenErrorKind>,
    pub screen_retry_exhausted: bool,
    pub failed_resolution_screens: Vec<String>,
    pub windows_primary_status: Option<String>,
    pub crossdesk_restart: (Option<(u32, String)>, Option<String>),
    pub rustdesk_viewport: Option<(u32, u32)>,
    /// 当前进程是否管理员。
    pub elevated: bool,
    pub protected_login_copy: bool,
    /// 手机屏是否已就绪（决定状态灯颜色）。
    pub phone_screen_ready: bool,
    /// UU 近期确认正在投射的屏幕；其他远控或过期信号留空。
    pub watched_screen: Option<String>,
    pub phone_scale_percent: Option<i32>,
    pub phone_target_scale_percent: Option<i32>,
    /// 能不能tr!("重新进入手机屏", "Reopen phone screen", "スマホ画面を再表示")（C# `CanReenterPhoneScreen`：会话中且被收起过）。
    pub can_reenter: bool,
    /// 一句话状态（C# `GetStatusSummary()`）。
    pub status_summary: String,
    /// 当前版本（C# `CurrentVersion`）。
    pub current_version: String,
    /// 包形态（C# `PackageKind`）：Rust 版恒为自包含。
    pub self_contained: bool,
}

impl Default for StatusInfo {
    fn default() -> Self {
        Self {
            autostart: None,
            autostart_changing: false,
            autostart_error: None,
            pipe_available: false,
            driver_health: None,
            driver_broker_connected: false,
            driver_reconnecting: false,
            driver_connection_result: None,
            screen_failure: None,
            screen_retry_exhausted: false,
            failed_resolution_screens: Vec::new(),
            windows_primary_status: None,
            crossdesk_restart: Default::default(),
            rustdesk_viewport: None,
            elevated: false,
            protected_login_copy: false,
            phone_screen_ready: false,
            watched_screen: None,
            phone_scale_percent: None,
            phone_target_scale_percent: None,
            can_reenter: false,
            status_summary: tr!("待机中", "Standby", "待機中").to_string(),
            current_version: snug_core::version::APP_VERSION.to_string(),
            self_contained: true,
        }
    }
}

/// 更新检查/下载的界面状态（C# `RefreshUpdateUi` + 下载进度回调）。
#[derive(Debug, Clone, PartialEq)]
pub enum UpdateUiState {
    /// 还没查过（C# `upd is null`）。
    Idle,
    /// 正在查 GitHub。
    Checking,
    /// 已是最新。
    UpToDate,
    /// 有新版本；`downloadable` 对应 C# 的“资产里有下载地址”。
    Available { version: String, downloadable: bool },
    /// 正在下载。
    Downloading { version: String, progress: f32 },
    /// 校验通过，准备重启升级。
    Ready,
    /// 检查失败。
    CheckFailed(String),
    /// 下载/校验/替换失败（可以重试）。
    InstallFailed { version: String, message: String },
}

impl UpdateUiState {
    /// 页面上的状态文案（逐字对齐 C# `RefreshUpdateUi` / `OnCheckUpdate` / `OnInstallUpdate`）。
    pub fn status_text(&self, current_version: &str) -> String {
        match self {
            UpdateUiState::Idle => tr!(
                "点击右侧按钮检查 GitHub 最新正式版",
                "Check GitHub for the latest stable release.",
                "GitHub で最新の正式版を確認できます。",
            )
            .to_string(),
            UpdateUiState::Checking => tr!(
                "正在向 GitHub 查询最新版本...",
                "Checking GitHub for updates…",
                "GitHub で更新を確認中…"
            )
            .to_string(),
            UpdateUiState::UpToDate => trf!(
                "已是最新版本（v{current_version}）",
                "Up to date (v{current_version})",
                "最新バージョンです（v{current_version}）"
            ),
            UpdateUiState::Available { version, .. } => {
                trf!(
                    "发现新版本 v{version}（点击可直接下载、校验 SHA-256 并重启升级）",
                    "v{version} is available. Download, verify the SHA-256 checksum and restart to update.",
                    "v{version} が利用できます。ダウンロード後、SHA-256 を検証して再起動します。"
                )
            }
            UpdateUiState::Downloading { version, progress } => trf!(
                "正在下载 v{version}... {:.0}%",
                "Downloading v{version}… {:.0}%",
                "v{version} をダウンロード中… {:.0}%",
                progress * 100.0,
            ),
            UpdateUiState::Ready => tr!(
                "校验通过，正在还原窗口并重启更新...",
                "Verified. Restoring windows and restarting to update…",
                "検証が完了しました。ウィンドウを元に戻し、再起動して更新しています…",
            )
            .to_string(),
            UpdateUiState::CheckFailed(message) => trf!(
                "检查更新失败：{message}",
                "Could not check for updates: {message}",
                "更新を確認できませんでした：{message}"
            ),
            UpdateUiState::InstallFailed { message, .. } => trf!(
                "更新失败：{message}",
                "Update failed: {message}",
                "更新に失敗しました：{message}"
            ),
        }
    }

    /// “下载并更新重启”按钮是否可用（C#：有更新且资产带下载地址，且不在下载/重启中）。
    pub fn install_enabled(&self) -> bool {
        match self {
            UpdateUiState::Available { downloadable, .. } => *downloadable,
            UpdateUiState::InstallFailed { .. } => true,
            _ => false,
        }
    }

    /// “检查更新”按钮是否可用（C# 在查询/下载期间禁用）。
    pub fn check_enabled(&self) -> bool {
        !matches!(
            self,
            UpdateUiState::Checking | UpdateUiState::Downloading { .. } | UpdateUiState::Ready
        )
    }

    /// “关于与更新”导航上的小绿点（C# `UpdateDot`）。
    pub fn has_update_dot(&self) -> bool {
        matches!(self, UpdateUiState::Available { .. })
    }

    /// 下载进度条是否可见。
    pub fn progress(&self) -> Option<f32> {
        match self {
            UpdateUiState::Downloading { progress, .. } => Some(progress.clamp(0.0, 1.0)),
            _ => None,
        }
    }
}

/// 改动的影响面：决定要不要提示“重来一次”。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeImpact {
    None,
    /// 底部条/相机键：下一帧重画即可。
    RefreshHomeBar,
    /// 手势钩子要按新配置刷新（C# 是 `SetGesturesEnabled` 等实时生效）。
    ReloadGestures,
    /// 机型或字号变了：手机屏要以新比例重建并重新铺窗。
    RebuildPhoneScreen,
    /// 明暗主题变了：只换配色，不重建屏。
    Theme,
    /// 多屏配置增删改：屏列表发给状态机，由它建/撤屏。
    Screens,
}

/// 对比两份配置，得出影响面。判定顺序从“最重”到“最轻”。
pub fn classify_change(before: &AppConfig, after: &AppConfig) -> ChangeImpact {
    if before.screens != after.screens
        || before.crossdesk_enabled != after.crossdesk_enabled
        || before.asklink_enabled != after.asklink_enabled
        || before.crossdesk_restart_when_idle != after.crossdesk_restart_when_idle
        || before.simultaneous_screens != after.simultaneous_screens
        || before.phone_safe_area != after.phone_safe_area
        || before.keep_windows_between_sessions != after.keep_windows_between_sessions
        || before.windows_primary_screen != after.windows_primary_screen
        || before.rustdesk_enabled != after.rustdesk_enabled
        || before.sunlogin_enabled != after.sunlogin_enabled
        || before.todesk_enabled != after.todesk_enabled
        || before.uu_background_wait != after.uu_background_wait
    {
        return ChangeImpact::Screens;
    }
    if before.phone != after.phone
        || before.zoom_steps != after.zoom_steps
        || before.tablet_zoom_steps != after.tablet_zoom_steps
    {
        return ChangeImpact::RebuildPhoneScreen;
    }
    if gestures_changed(before, after) {
        return ChangeImpact::ReloadGestures;
    }
    if before.screenshot != after.screenshot {
        return ChangeImpact::RefreshHomeBar;
    }
    if before.theme != after.theme {
        return ChangeImpact::Theme;
    }
    // 手机屏显示模式和自动更新检查在运行中生效。
    ChangeImpact::None
}

pub(crate) fn gestures_changed(before: &AppConfig, after: &AppConfig) -> bool {
    before.gestures != after.gestures
        || before.gesture_scroll != after.gesture_scroll
        || before.gesture_long_press_right_click != after.gesture_long_press_right_click
        || before.copy_after_selection != after.copy_after_selection
        || before.gestures_injected_only != after.gestures_injected_only
}

/// 供界面显示的“你需要做什么”提示；`None` 表示无需打扰用户。
pub fn change_hint(impact: ChangeImpact) -> Option<&'static str> {
    match impact {
        ChangeImpact::None => None,
        ChangeImpact::RefreshHomeBar => Some(tr!(
            "截图按钮会在底栏即时刷新。",
            "The screenshot button updates immediately.",
            "下部バーのスクリーンショットボタンにすぐに反映されます。",
        )),
        ChangeImpact::ReloadGestures => Some(tr!(
            "手势设置会在下一次接管触控时生效。",
            "Gesture settings take effect the next time Snug handles touch input.",
            "次にタッチ入力を受け付ける際にジェスチャー設定が反映されます。",
        )),
        ChangeImpact::RebuildPhoneScreen => Some(tr!(
            "显示与字号设置已保存。",
            "Display and text size settings saved.",
            "表示と文字サイズの設定を保存しました。",
        )),
        ChangeImpact::Theme => None,
        ChangeImpact::Screens => Some(tr!(
            "屏幕设置已保存。切换应用不会更改分辨率。",
            "Screen settings saved. Switching apps keeps the same resolution.",
            "画面設定を保存しました。アプリを切り替えても解像度は変わりません。",
        )),
    }
}

/// 两个“自动化”都关掉时的提醒：程序既不随登录启动、也不主动发现新版本。
///
/// C# 允许这么配（没有拦截），这里同样不阻止，只提示——否则用户会以为更新坏了。
pub fn both_off_hint(cfg: &AppConfig, autostart: bool) -> Option<&'static str> {
    if !autostart && !cfg.auto_check_updates {
        Some(tr!(
            "自启与自动检查更新都已关闭：程序不会随登录启动，也不会主动发现新版本。",
            "Snug won’t start at sign-in or check for updates automatically.",
            "サインイン時の自動起動と更新の自動確認はどちらもオフです。",
        ))
    } else {
        None
    }
}

/// 关于页的版本行（C# `AboutVersionText`）。
pub fn version_line(current_version: &str, self_contained: bool) -> String {
    let kind = if self_contained {
        tr!("自包含版", "standalone", "自己完結型")
    } else {
        tr!("框架依赖版", "framework-dependent", "フレームワーク依存型")
    };
    trf!(
        "当前版本：v{current_version}（{kind}）",
        "Current version: v{current_version} ({kind})",
        "現在のバージョン：v{current_version}（{kind}）"
    )
}

fn virtual_display_status(status: &StatusInfo) -> &str {
    use snug_win::VddProtocol;
    use snug_win::driver_health::PipeAccess;

    if status.driver_reconnecting {
        return tr!(
            "正在准备虚拟屏…",
            "Preparing virtual display…",
            "仮想ディスプレイを準備中…"
        );
    }
    let detected = tr!(
        "已检测到，可尝试连接",
        "Driver detected. Try connecting.",
        "ドライバーを検出しました。接続をお試しください。",
    );
    if let Some(health) = &status.driver_health {
        if !health.installed {
            return tr!("尚未安装", "Not installed", "未インストール");
        }
        if health.problem_code.is_some() || health.started == Some(false) {
            return tr!(
                "Windows 设备异常，可尝试修复",
                "Windows reported a device problem. Try repairing the driver.",
                "Windows がデバイスの異常を検出しました。ドライバーを修復してください。",
            );
        }
        return match health.access {
            PipeAccess::Direct(VddProtocol::Legacy) => {
                tr!("需要修复", "Repair needed", "修復が必要です")
            }
            PipeAccess::Direct(VddProtocol::V2) => detected,
            PipeAccess::RequiresElevation if status.driver_broker_connected => {
                tr!("连接成功", "Connected", "接続済み")
            }
            PipeAccess::RequiresElevation => tr!(
                "连接需要管理员权限",
                "Administrator access required to connect",
                "接続には管理者権限が必要です",
            ),
            PipeAccess::Busy => tr!(
                "连接繁忙，可稍后重试",
                "Connection busy. Try again later.",
                "使用中です。しばらくしてから再試行してください。"
            ),
            PipeAccess::ElevatedAccessDenied | PipeAccess::Missing | PipeAccess::Unavailable => {
                tr!(
                "暂不可用",
                "Temporarily unavailable",
                "一時的に利用できません",
                )
            }
        };
    }
    if status.pipe_available {
        detected
    } else {
        tr!("尚未检测到", "Not detected", "未検出")
    }
}

/// 提权文案（C# `ElevationText`）。
pub fn elevation_text(elevated: bool) -> &'static str {
    if elevated {
        tr!(
            "管理员权限运行中",
            "Running as administrator",
            "管理者として実行中"
        )
    } else {
        tr!(
            "当前权限：普通用户",
            "Running as a standard user",
            "標準ユーザーとして実行中"
        )
    }
}

/// 字号档位 → 下拉选项下标（越界夹回 0~4）。
pub fn zoom_index(steps: i32) -> usize {
    steps.clamp(MIN_ZOOM_STEPS, MAX_ZOOM_STEPS) as usize
}

/// 档位 → 下拉文字。
pub fn zoom_label(steps: i32) -> &'static str {
    zoom_labels()[zoom_index(steps)]
}

/// 仅在用户点应用时写入配置的分辨率草稿。
fn resolution_presets() -> [(i32, i32, &'static str); 10] {
    [
        (
            720,
            1280,
            tr!(
                "720 × 1280 · 轻量竖屏",
                "720 × 1280 · Light portrait",
                "720 × 1280 · 縦・軽量"
            ),
        ),
        (
            900,
            1600,
            tr!(
                "900 × 1600 · 均衡竖屏",
                "900 × 1600 · Balanced",
                "900 × 1600 · 縦・標準"
            ),
        ),
        (
            1080,
            1920,
            tr!(
                "1080 × 1920 · 默认",
                "1080 × 1920 · Default",
                "1080 × 1920 · 既定"
            ),
        ),
        (
            1080,
            2400,
            tr!(
                "1080 × 2400 · 长屏",
                "1080 × 2400 · Tall",
                "1080 × 2400 · 縦長"
            ),
        ),
        (
            1440,
            2560,
            tr!(
                "1440 × 2560 · 高清竖屏",
                "1440 × 2560 · HD portrait",
                "1440 × 2560 · 縦・高精細"
            ),
        ),
        (
            1280,
            720,
            tr!(
                "1280 × 720 · 轻量横屏",
                "1280 × 720 · Light landscape",
                "1280 × 720 · 横・軽量"
            ),
        ),
        (
            1920,
            1080,
            tr!(
                "1920 × 1080 · 全高清横屏",
                "1920 × 1080 · Full HD",
                "1920 × 1080 · 横・フルHD"
            ),
        ),
        (
            1200,
            1920,
            tr!(
                "1200 × 1920 · 平板竖屏",
                "1200 × 1920 · Tablet portrait",
                "1200 × 1920 · タブレット縦"
            ),
        ),
        (
            1536,
            2048,
            tr!(
                "1536 × 2048 · 平板 4:3",
                "1536 × 2048 · Tablet 4:3",
                "1536 × 2048 · タブレット 4:3"
            ),
        ),
        (
            1600,
            1200,
            tr!(
                "1600 × 1200 · 平板横屏",
                "1600 × 1200 · Tablet landscape",
                "1600 × 1200 · タブレット横"
            ),
        ),
    ]
}

#[derive(Clone, Copy, PartialEq)]
struct DirectionDraft {
    size: ScreenResolution,
    custom: bool,
    scale_basis: Option<(ScreenResolution, ScreenResolution)>,
}

#[derive(Clone, PartialEq)]
pub(super) struct ResolutionDraft {
    fit_remote: Option<snug_core::remote_viewport::FitRemote>,
    width: String,
    height: String,
    // Keep the editing direction while a custom width or height is incomplete.
    last_direction: snug_core::ScreenOrientation,
    custom: bool,
    // Keep the same ratio while successive slider updates round to driver-compatible pixels.
    scale_basis: Option<(ScreenResolution, ScreenResolution)>,
    other: Option<DirectionDraft>,
}

impl ResolutionDraft {
    fn from_screen(screen: &ScreenConfig) -> Self {
        let resolution = screen.applied_resolution();
        Self {
            fit_remote: screen.fit_remote,
            ..Self::from_resolution(resolution)
        }
    }

    fn from_resolution(resolution: ScreenResolution) -> Self {
        Self {
            fit_remote: None,
            scale_basis: None,
            other: None,
            width: resolution.width.to_string(),
            height: resolution.height.to_string(),
            last_direction: resolution.orientation(),
            custom: !resolution_presets()
                .iter()
                .any(|&(width, height, _)| resolution == ScreenResolution { width, height }),
        }
    }

    fn fill_size(&mut self, size: ScreenResolution) {
        if let Some(previous) = self.resolution()
            && previous.orientation() != size.orientation()
        {
            self.other = Some(DirectionDraft {
                size: previous,
                custom: self.custom,
                scale_basis: self.scale_basis,
            });
        }
        *self = Self {
            fit_remote: self.fit_remote,
            other: self.other,
            ..Self::from_resolution(size)
        };
    }

    fn select_direction(
        &mut self,
        screen: &ScreenConfig,
        direction: snug_core::ScreenOrientation,
    ) -> ScreenResolution {
        if let Some(other) = self
            .other
            .filter(|other| other.size.orientation() == direction)
        {
            self.fill_size(other.size);
            self.custom = other.custom;
            self.scale_basis = other.scale_basis;
            other.size
        } else {
            let size = screen.resolution_for(direction);
            self.fill_size(size);
            size
        }
    }

    fn select_preset(&mut self, index: usize) {
        let (width, height, _) = resolution_presets()[index];
        self.fill_size(ScreenResolution { width, height });
    }

    fn model_suggestion(
        &mut self,
        ui: &mut egui::Ui,
        device: &PhoneChoice,
        fallback: snug_core::ScreenOrientation,
        target_height: f32,
    ) {
        let candidate = self.resolution();
        let direction = candidate.map_or(fallback, ScreenResolution::orientation);
        let suggested = ScreenResolution::for_device(device, direction);
        let label = trf!(
            "填入机型建议 · {} × {}",
            "Use suggested size · {} × {}",
            "機種の推奨値を入力 · {} × {}",
            suggested.width,
            suggested.height,
        );
        let response = ui.add_enabled_ui(candidate != Some(suggested), |ui| {
            ui.add_sized(
                [ui.available_width(), target_height],
                egui::Button::new(label).wrap(),
            )
        });
        if response.inner.clicked() {
            self.fill_size(suggested);
        }
    }

    fn label(&self) -> &'static str {
        if self.custom {
            return tr!("自定义", "Custom", "カスタム");
        }
        resolution_presets()
            .iter()
            .find_map(|&(width, height, label)| {
            (self.resolution() == Some(ScreenResolution { width, height })).then_some(label)
            })
            .unwrap_or(tr!("自定义", "Custom", "カスタム"))
    }

    fn resolution(&self) -> Option<ScreenResolution> {
        let resolution = ScreenResolution {
            width: self.width.trim().parse().ok()?,
            height: self.height.trim().parse().ok()?,
        };
        resolution.is_valid().then_some(resolution)
    }

    fn differs_from_screen(&self, screen: &ScreenConfig) -> bool {
        self.resolution() != Some(screen.applied_resolution())
            || self.fit_remote != screen.fit_remote
    }

    fn pending_other(&self, screen: &ScreenConfig) -> Option<ScreenResolution> {
        let size = self.other?.size;
        (screen.device.kind.is_touch()
            && self.resolution()?.orientation() != size.orientation()
            && screen.resolution_for(size.orientation()) != size)
            .then_some(size)
    }

    fn has_pending_changes(&self, screen: &ScreenConfig) -> bool {
        self.differs_from_screen(screen) || self.pending_other(screen).is_some()
    }

    fn load_default_for_screen(&mut self, screen: &ScreenConfig) {
        let orientation = self
            .resolution()
            .map_or(self.last_direction, ScreenResolution::orientation);
        self.fill_size(screen.default_resolution_for_editor(orientation));
    }

    fn apply(&mut self, screen: &mut ScreenConfig) -> bool {
        let Some(resolution) = self.resolution() else {
            return false;
        };
        // 不把另一方向从旧尺寸推导出的默认值误当成用户编辑过的草稿。
        if self.pending_other(screen).is_none() {
            self.other = None;
        }
        let changed = screen.apply_resolution(resolution);
        let profile_changed = screen.fit_remote != self.fit_remote;
        screen.fit_remote = self.fit_remote;
        changed || profile_changed
    }
}

fn resolution_fields(ui: &mut egui::Ui, draft: &mut ResolutionDraft, id: &str) {
    ui.label(tr!(
        "分辨率（物理像素）",
        "Resolution (pixels)",
        "解像度（物理ピクセル）"
    ));
    egui::ComboBox::from_id_salt(("resolution-preset", id))
        .selected_text(draft.label())
        .width(ui.available_width())
        .truncate()
        .show_ui(ui, |ui| {
            for (index, &(_, _, label)) in resolution_presets().iter().enumerate() {
                if ui
                    .add_sized(
                        [ui.available_width(), tokens::BUTTON_HEIGHT],
                        egui::Button::new(label),
                    )
                    .clicked()
                {
                    draft.select_preset(index);
                }
            }
            if ui
                .add_sized(
                    [ui.available_width(), tokens::BUTTON_HEIGHT],
                    egui::Button::new(tr!("自定义", "Custom", "カスタム",)),
                )
                .clicked()
            {
                draft.custom = true;
            }
        });
    if draft.custom {
        let field_width = ((ui.available_width() - ui.spacing().item_spacing.x) / 2.0).max(48.0);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(tr!("宽", "Width", "幅"));
                ui.add_sized(
                    [field_width, tokens::FIELD_HEIGHT],
                    egui::TextEdit::singleline(&mut draft.width)
                        .align(egui::Align2::LEFT_CENTER),
                );
            });
            ui.vertical(|ui| {
                ui.label(tr!("高", "Height", "高さ"));
                ui.add_sized(
                    [field_width, tokens::FIELD_HEIGHT],
                    egui::TextEdit::singleline(&mut draft.height)
                        .align(egui::Align2::LEFT_CENTER),
                );
            });
        });
        if let Some(size) = draft.resolution() {
            draft.last_direction = size.orientation();
        } else {
            ui.label(tr!(
                "宽高需为 320–8192 之间的偶数。",
                "Use even numbers from 320 to 8192 for both dimensions.",
                "幅と高さには320～8192の偶数を入力してください。",
            ));
        }
    }
}

/// One screen row is the navigation target; its summary, chevron, hover and
/// keyboard focus all belong to the same control. Per-screen toggles stay next
/// to it as separate controls in the desktop layout.
pub(super) fn screen_list_row(
    ui: &mut egui::Ui,
    screen: &ScreenConfig,
    details: &str,
    height: f32,
    has_unapplied_resolution: bool,
) -> bool {
    let palette = crate::theme::palette(ui.visuals().dark_mode);
    let arrow_width = 24.0;
    let pending = has_unapplied_resolution.then(|| {
        ui.painter().layout_no_wrap(
            tr!("待应用", "Pending", "未適用").to_owned(),
            egui::FontId::proportional(tokens::FONT_CAPTION),
            palette.warn,
        )
    });
    let pending_width = pending
        .as_ref()
        .map_or(0.0, |text| text.size().x + tokens::SPACE_S);
    let name = screen_name(&screen.name);
    let text_width =
        (ui.available_width() - 2.0 * tokens::SPACE_M - arrow_width - pending_width).max(1.0);
    let mut title = egui::text::LayoutJob::simple(
        name.to_owned(),
        egui::FontId::proportional(tokens::FONT_TOUCH_LABEL),
        palette.text,
        text_width,
    );
    title.wrap.max_rows = 1;
    let title = ui.painter().layout_job(title);
    let short_name = screen.effective_display_name();
    let summary = format!("{short_name} · {details}");
    let caption_font = egui::FontId::proportional(tokens::FONT_CAPTION);
    let mut caption =
        ui.painter()
            .layout_no_wrap(summary.clone(), caption_font.clone(), palette.text_weak);
    if caption.size().x > text_width {
        // Keep the resolution together when the Windows/UU name needs its own line.
        caption = ui.painter().layout(
            format!("{short_name}\n{details}"),
            caption_font,
            palette.text_weak,
            text_width,
        );
    }
    let text_height = title.size().y + caption.size().y;
    let row_height = height.max(text_height + 2.0 * tokens::SPACE_XS);
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), row_height),
        egui::Sense::hover(),
    );
    let response = ui.interact(
        rect,
        ui.make_persistent_id(("screen-list-row", &screen.id)),
        egui::Sense::click(),
    );
    let radius = if height >= tokens::TOUCH_TARGET {
        tokens::CARD_RADIUS
    } else {
        tokens::DESKTOP_CONTROL_RADIUS
    };
    let description = trf!(
        "编辑屏幕设置：{name}，{summary}",
        "Edit screen: {name}, {summary}",
        "画面設定を編集：{name}、{summary}"
    );
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, description.clone()));
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, radius, palette.card_hover);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            radius,
            crate::theme::focus_stroke(palette),
            egui::StrokeKind::Inside,
        );
    }

    let left = rect.left() + tokens::SPACE_M;
    let center_y = rect.center().y;
    let title_pos = egui::pos2(left, center_y - text_height / 2.0);
    let caption_pos = title_pos + egui::vec2(0.0, title.size().y);
    ui.painter().galley(title_pos, title, palette.text);
    ui.painter().galley(caption_pos, caption, palette.text_weak);
    if let Some(pending) = pending {
        let right = rect.right() - tokens::SPACE_M - arrow_width;
        let pos = egui::pos2(right - pending.size().x, center_y - pending.size().y / 2.0);
        ui.painter().galley(pos, pending, palette.warn);
    }
    crate::mobile_library::paint_glyph(
        ui.painter(),
        egui::Rect::from_center_size(
            egui::pos2(rect.right() - tokens::SPACE_M, center_y),
            egui::vec2(24.0, 24.0),
        ),
        crate::mobile_library::Glyph::ArrowRight,
        palette.text_weak,
    );
    response.clicked()
}

/// The resolution and fit settings share one draft in both the touch and
/// desktop layouts. Applying is explicit; leaving the page keeps the draft.
pub(super) fn screen_resolution_editor(
    ui: &mut egui::Ui,
    draft: &mut ResolutionDraft,
    screen: &mut ScreenConfig,
    failed: bool,
    actions: &mut Vec<SettingsAction>,
    reset_notice: &mut Option<String>,
    target_height: f32,
    rustdesk_viewport: Option<(u32, u32)>,
) -> bool {
    let id = screen.id.clone();
    let before = draft.clone();
    let mut changed = false;
    let mut reset_clicked = false;
    let palette = crate::theme::palette(ui.visuals().dark_mode);

    crate::theme::card_frame(palette, tokens::CARD_PADDING).show(ui, |ui| {
        ui.label(
            egui::RichText::new(tr!("分辨率与画面", "Resolution & scaling", "解像度と表示"))
                .size(tokens::FONT_SECTION)
                .strong(),
        );
        let current = screen.applied_resolution();
        let candidate = draft.resolution();
        ui.horizontal_wrapped(|ui| {
            ui.label(trf!(
                "当前 {} × {}",
                "Current: {} × {}",
                "現在 {} × {}",
                current.width,
                current.height
            ));
            if draft.differs_from_screen(screen) {
                if let Some(candidate) = candidate {
                    ui.label(
                        egui::RichText::new(trf!(
                            "→ 待应用 {} × {}",
                            "→ Pending: {} × {}",
                            "→ 未適用 {} × {}",
                            candidate.width,
                            candidate.height
                        ))
                        .color(palette.accent),
                    );
                }
            }
        });

        if screen.device.model.is_some() {
            draft.model_suggestion(ui, &screen.device, draft.last_direction, target_height);
        }
        resolution_fields(ui, draft, &id);
        let candidate = draft.resolution();
        let dirty = draft.differs_from_screen(screen);
        let can_apply = candidate.is_some() && (dirty || failed);
        ui.horizontal_wrapped(|ui| {
            let apply_label = if failed && !dirty {
                tr!("重新应用", "Reapply", "再適用")
            } else {
                tr!("应用分辨率", "Apply", "適用")
            };
            let mut apply_clicked = false;
            ui.add_enabled_ui(can_apply, |ui| {
                let control_height = if target_height >= tokens::TOUCH_TARGET {
                    tokens::BUTTON_HEIGHT
                } else {
                    target_height
                };
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(112.0, control_height),
                    egui::Sense::hover(),
                );
                let response = ui.interact(
                    rect,
                    egui::Id::unique((
                        "settings",
                        if target_height >= tokens::TOUCH_TARGET {
                            "mobile"
                        } else {
                            "desktop"
                        },
                        "apply-resolution",
                        id.as_str(),
                    )),
                    egui::Sense::click(),
                );
                let visuals = ui.style().interact(&response);
                let painted_rect = rect.expand(visuals.expansion);
                ui.painter().rect(
                    painted_rect,
                    visuals.corner_radius,
                    visuals.weak_bg_fill,
                    visuals.bg_stroke,
                    egui::StrokeKind::Inside,
                );
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), apply_label)
                });
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    apply_label,
                    egui::TextStyle::Button.resolve(ui.style()),
                    visuals.fg_stroke.color,
                );
                apply_clicked = response.clicked();
                response.on_hover_text(tr!(
                    "将预览中的分辨率与画面设置应用到这块屏",
                    "Apply the previewed resolution and display settings to this screen",
                    "プレビューの解像度と表示設定をこの画面に適用",
                ));
            });
            if apply_clicked {
                if draft.apply(screen) {
                    changed = true;
                    if reset_notice.as_deref() == Some(id.as_str()) {
                        *reset_notice = None;
                    }
                } else {
                    actions.push(SettingsAction::RetryResolution(id.clone()));
                }
            }

            let default = crate::mobile_library::library_icon_control(
                ui,
                egui::Id::unique((
                    "settings",
                    if target_height >= tokens::TOUCH_TARGET {
                        "mobile"
                    } else {
                        "desktop"
                    },
                    "resolution-default",
                    id.as_str(),
                )),
                tr!(
                    "载入默认分辨率到草稿；点击应用后才生效",
                    "Load the default resolution. Select Apply to use it.",
                    "既定の解像度を入力します。「適用」で反映します。",
                ),
                crate::mobile_library::Glyph::Restore,
                palette,
                egui::vec2(target_height, target_height),
                false,
                false,
            );
            if default.clicked() {
                reset_clicked = true;
                draft.load_default_for_screen(screen);
                *reset_notice = Some(id.clone());
            }

            if draft.has_pending_changes(screen) {
                let undo = crate::mobile_library::library_icon_control(
                    ui,
                    egui::Id::unique((
                        "settings",
                        if target_height >= tokens::TOUCH_TARGET {
                            "mobile"
                        } else {
                            "desktop"
                        },
                        "resolution-undo",
                        id.as_str(),
                    )),
                    tr!(
                        "撤销尚未应用的分辨率和画面更改",
                        "Undo pending resolution and display changes",
                        "解像度と表示の未適用の変更を取り消す"
                    ),
                    crate::mobile_library::Glyph::Undo,
                    palette,
                    egui::vec2(target_height, target_height),
                    false,
                    false,
                );
                if undo.clicked() {
                    *draft = ResolutionDraft::from_screen(screen);
                    if reset_notice.as_deref() == Some(id.as_str()) {
                        *reset_notice = None;
                    }
                }
            }
        });

        if draft.differs_from_screen(screen) {
            if candidate.is_none() {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    tr!(
                        "分辨率草稿无效，修正后再应用。",
                        "Enter a valid resolution before applying.",
                        "解像度を修正してから適用してください。"
                    ),
                );
            }
        }
        if reset_notice.as_deref() == Some(id.as_str()) {
            ui.label(
                egui::RichText::new(tr!(
                "默认分辨率已载入草稿；点击应用后生效。",
                "Default resolution loaded. Select Apply to use it.",
                "既定の解像度を入力しました。「適用」で反映します。",
            ))
                .small()
                .color(palette.accent),
            );
        }
        if failed {
            ui.colored_label(
                ui.visuals().error_fg_color,
                tr!(
                    "Windows 未确认目标分辨率，请重新应用。",
                    "Windows didn’t confirm this resolution. Try applying it again.",
                    "Windows で解像度の変更を確認できません。もう一度適用してください。",
                ),
            );
        }

        resolution::remote_controls(ui, draft, screen, rustdesk_viewport);
        resolution::clarity_controls(ui, draft, screen);
    });

    if *draft != before && !reset_clicked && reset_notice.as_deref() == Some(id.as_str()) {
        *reset_notice = None;
    }
    changed
}

/// 设置窗口本体。字段都是界面自己的状态，不持有控制器/平台层。
pub struct SettingsWindow {
    open: bool,
    read_only: bool,
    tab: SettingsTab,
    status: StatusInfo,
    update: UpdateUiState,
    release_notes: String,
    /// 计划任务状态（由 `StartupService` 查询后喂进来，不在 `AppConfig` 里）。
    /// 诊断页的日志文本（app 层追加）。
    logs: String,
    display_diagnostics_status: DisplayDiagnosticsStatus,
    /// 待执行动作队列。
    actions: Vec<SettingsAction>,
    /// 最近一次改动的提示，换页/关窗后清空。
    last_hint: Option<&'static str>,
    config_save_error: Option<String>,
    new_screen_kind: snug_core::DeviceKind,
    new_screen_model: Option<PhoneChoice>,
    new_screen_name: String,
    new_screen_display_name: String,
    new_screen_resolution: ResolutionDraft,
    resolution_drafts: std::collections::HashMap<String, ResolutionDraft>,
    resolution_reset_notice: Option<String>,
    screen_detail: Option<String>,
    on_screen_detail: Option<String>,
    screen_name_draft: String,
    screen_display_name_draft: String,
    adding_screen: bool,
    confirm_delete: bool,
    show_updates: bool,
    show_diagnostics: bool,
    reset_scroll: bool,
    /// 只在设置页内确认本次收屏，避免与手机屏显示模式混淆。
    confirm_dismiss: bool,
}

impl Default for SettingsWindow {
    fn default() -> Self {
        Self::new()
    }
}

impl SettingsWindow {
    pub fn new() -> Self {
        Self {
            open: false,
            read_only: false,
            tab: SettingsTab::Screens,
            status: StatusInfo::default(),
            update: UpdateUiState::Idle,
            release_notes: String::new(),
            logs: String::new(),
            display_diagnostics_status: DisplayDiagnosticsStatus::default(),
            actions: Vec::new(),
            last_hint: None,
            config_save_error: None,
            new_screen_kind: snug_core::DeviceKind::Phone,
            new_screen_model: None,
            new_screen_name: String::new(),
            new_screen_display_name: String::new(),
            new_screen_resolution: ResolutionDraft::from_resolution(ScreenResolution::DEFAULT),
            resolution_drafts: std::collections::HashMap::new(),
            resolution_reset_notice: None,
            screen_detail: None,
            on_screen_detail: None,
            screen_name_draft: String::new(),
            screen_display_name_draft: String::new(),
            adding_screen: false,
            confirm_delete: false,
            show_updates: false,
            show_diagnostics: false,
            reset_scroll: true,
            confirm_dismiss: false,
        }
    }

    /// 打开窗口（C# 里是 `new SettingsWindow(...)` + `Show()`）。
    pub fn open(&mut self) {
        self.on_screen_detail = None;
        self.open = true;
        self.last_hint = None;
        self.confirm_dismiss = false;
        self.confirm_delete = false;
        self.screen_detail = None;
        self.adding_screen = false;
        self.reset_scroll = true;
    }

    /// 用代码切页（C# `SelectTab`）。
    pub fn select_tab(&mut self, tab: SettingsTab) {
        self.on_screen_detail = None;
        self.tab = match tab {
            SettingsTab::Diagnostics => {
                self.show_diagnostics = true;
                self.show_updates = false;
                SettingsTab::Home
            }
            SettingsTab::About => {
                self.show_updates = true;
                self.show_diagnostics = false;
                SettingsTab::Home
            }
            _ => tab,
        };
        self.screen_detail = None;
        self.adding_screen = false;
        self.confirm_delete = false;
        self.confirm_dismiss = false;
        self.last_hint = None;
        self.reset_scroll = true;
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn live_screen(&self) -> Option<&str> {
        self.on_screen_detail.as_deref().filter(|_| self.open)
    }

    pub fn open_screen_detail(&mut self, screen: &ScreenConfig, live: bool) {
        self.open();
        self.select_tab(SettingsTab::Screens);
        self.select_screen_detail(screen);
        self.on_screen_detail = live.then(|| screen.id.clone());
    }

    fn select_screen_detail(&mut self, screen: &ScreenConfig) {
        self.screen_detail = Some(screen.id.clone());
        self.last_hint = None;
        self.reset_name_draft(screen);
        self.screen_display_name_draft = screen.display_name.clone().unwrap_or_default();
        self.confirm_delete = false;
        self.reset_scroll = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.last_hint = None;
    }

    /// Both windows display the same runtime status while keeping their own navigation.
    pub fn sync_runtime_from(&mut self, source: &Self) {
        self.status = source.status.clone();
        self.update = source.update.clone();
        self.release_notes.clone_from(&source.release_notes);
        self.config_save_error.clone_from(&source.config_save_error);
        self.display_diagnostics_status
            .clone_from(&source.display_diagnostics_status);
        if self.needs_logs() && self.logs != source.logs {
            self.logs.clone_from(&source.logs);
        }
    }

    pub fn sync_committed_screens(&mut self, before: &AppConfig, after: &AppConfig) {
        if before.screens == after.screens && before.phone == after.phone {
            return;
        }
        let previous = before.effective_screens();
        let current = after.effective_screens();
        self.resolution_drafts.retain(|id, draft| {
            let old = previous.iter().find(|screen| screen.id == *id);
            let new = current.iter().find(|screen| screen.id == *id);
            old.zip(new).is_some_and(|(old, new)| {
                (old.resolution == new.resolution
                    && old.alternate_resolution == new.alternate_resolution
                    && old.fit_remote == new.fit_remote)
                    || (!draft.differs_from_screen(new)
                        && draft.pending_other(old).is_some()
                        && draft.pending_other(new).is_some())
            })
        });
        if self
            .resolution_reset_notice
            .as_ref()
            .is_some_and(|id| !self.resolution_drafts.contains_key(id))
        {
            self.resolution_reset_notice = None;
        }
        if let Some(id) = &self.screen_detail
            && let Some(screen) = current.iter().find(|screen| screen.id == *id)
            && let Some(old) = previous.iter().find(|old| old.id == *id)
        {
            if old.name != screen.name {
                self.reset_name_draft(screen);
            }
            if old.display_name != screen.display_name {
                self.screen_display_name_draft = screen.display_name.clone().unwrap_or_default();
            }
        }
    }

    #[cfg(test)]
    pub fn tab(&self) -> SettingsTab {
        self.tab
    }

    pub fn needs_logs(&self) -> bool {
        self.open && self.tab == SettingsTab::Home && self.show_diagnostics
    }

    /// app 层喂运行态（每帧或每次状态变化时调用都行）。
    pub fn set_status(&mut self, status: StatusInfo) {
        self.status = status;
    }

    pub fn set_release_notes(&mut self, notes: &str) {
        self.release_notes = notes.to_owned();
    }

    pub fn set_update_state(&mut self, update: UpdateUiState) {
        self.update = update;
    }

    pub fn set_config_save_error(&mut self, error: Option<String>) {
        self.config_save_error = error;
    }

    pub fn set_logs(&mut self, logs: impl Into<String>) {
        self.logs = logs.into();
    }

    pub(crate) fn set_display_diagnostics_status(&mut self, status: DisplayDiagnosticsStatus) {
        self.display_diagnostics_status = status;
    }

    /// 追加一行日志（对应 C# `LogAppended` 事件）。
    pub fn append_log(&mut self, line: &str) {
        if !self.logs.is_empty() && !self.logs.ends_with('\n') {
            self.logs.push('\n');
        }
        self.logs.push_str(line);
        self.logs.push('\n');
    }

    /// 取走队列里的动作。app 层每帧调一次，按需分发。
    pub fn take_actions(&mut self) -> Vec<SettingsAction> {
        if self.read_only {
            self.actions.clear();
        }
        std::mem::take(&mut self.actions)
    }

    pub fn set_read_only(&mut self, read_only: bool) {
        if self.read_only != read_only {
            self.close();
            self.actions.clear();
            self.read_only = read_only;
        }
    }

    // Keep scrolling, navigation and disclosure headers outside the disabled area.
    fn editing_controls(&self, ui: &mut egui::Ui) {
        if self.read_only {
            ui.disable();
            ui.set_opacity(0.82);
        }
    }

    /// 屏幕内的设置铺满当前视口，桌面设置另用侧栏布局。
    pub fn show(&mut self, ui: &mut egui::Ui, cfg: &mut AppConfig) -> SettingsOutcome {
        self.show_on_surface(ui, cfg, false)
    }

    pub fn show_desktop(&mut self, ui: &mut egui::Ui, cfg: &mut AppConfig) -> SettingsOutcome {
        self.show_on_surface(ui, cfg, true)
    }

    pub fn show_update_only(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().show(ui, |ui| {
            Self::card(
                ui,
                tr!("软件更新", "Software update", "ソフトウェア更新"),
                |ui| self.update_controls(ui),
            );
        });
    }

    fn show_on_surface(
        &mut self,
        ui: &mut egui::Ui,
        cfg: &mut AppConfig,
        desktop: bool,
    ) -> SettingsOutcome {
        if !self.open {
            return SettingsOutcome::Idle;
        }
        // A preview can browse even if a newly added editor forgets to disable a control.
        let mut edited = cfg.clone();

        if desktop {
            self.desktop_layout(ui, &mut edited);
        } else {
            self.show_mobile(ui, &mut edited);
        }

        if !self.open {
            self.last_hint = None;
            return SettingsOutcome::CloseRequested;
        }

        if !self.read_only && edited != *cfg {
            self.last_hint = change_hint(classify_change(cfg, &edited));
            return SettingsOutcome::Changed(Box::new(std::mem::replace(cfg, edited)));
        }
        SettingsOutcome::Idle
    }

    // -----------------------------------------------------------------------

    fn show_mobile(&mut self, ui: &mut egui::Ui, cfg: &mut AppConfig) {
        let palette = crate::theme::palette(ui.visuals().dark_mode);
        egui::Panel::top("snug-mobile-settings-header")
            .frame(
                egui::Frame::default()
                    .fill(palette.bg)
                    .inner_margin(egui::Margin::symmetric(tokens::PAGE_MARGIN as i8, tokens::SPACE_S as i8)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let live_screen = self.on_screen_detail.is_some();
                    let back_to_screen = live_screen && self.tab != SettingsTab::Screens;
                    let screen_form = !live_screen
                        && (self.screen_detail.is_some() || self.adding_screen);
                    let back_label = if back_to_screen || screen_form {
                        tr!("‹ 屏幕设置", "‹ Screen settings", "‹ 画面設定")
                    } else {
                        tr!("‹ 应用", "‹ Apps", "‹ アプリ")
                    };
                    if crate::mobile_library::library_icon_control(
                        ui,
                        egui::Id::unique(("settings", "mobile", "back")),
                        back_label,
                        crate::mobile_library::Glyph::ArrowLeft,
                        palette,
                        egui::vec2(tokens::TOUCH_TARGET, tokens::TOUCH_TARGET),
                        false,
                        false,
                    )
                    .clicked()
                    {
                        if back_to_screen || screen_form {
                            self.navigate_mobile(SettingsTab::Screens);
                        } else {
                            self.close();
                        }
                    }
                    let title = if self.adding_screen {
                        tr!("添加屏幕", "Add screen", "画面を追加")
                    } else if self.tab == SettingsTab::Screens && self.screen_detail.is_some() {
                        tr!("屏幕设置", "Screen settings", "画面設定")
                    } else {
                        tr!("设置", "Settings", "設定")
                    };
                    ui.label(
                        egui::RichText::new(title)
                            .size(tokens::FONT_TITLE_COMPACT)
                            .strong(),
                    );
                    if self.read_only {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new(tr!("只读预览", "Read-only", "プレビュー"))
                                    .color(palette.accent),
                            );
                        });
                    }
                });
                self.tab_bar(ui);
            });
        egui::CentralPanel::default()
            .frame(
                egui::Frame::default()
                    .fill(palette.bg)
                    .inner_margin(tokens::PAGE_MARGIN),
            )
            .show(ui, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                // Touch settings keep the original 56pt hit areas, while a
                // compact 16pt body scale restores a clear title/control
                // hierarchy in the phone-sized viewport.
                for style in [egui::TextStyle::Body, egui::TextStyle::Button] {
                    ui.style_mut()
                        .text_styles
                        .insert(style, egui::FontId::proportional(tokens::FONT_BODY));
                }
                // Text buttons, inputs and combo boxes share the compact
                // field rhythm. Icon controls opt into the larger target
                // explicitly, so the whole page no longer inflates to 56pt.
                ui.spacing_mut().interact_size.y = tokens::FIELD_HEIGHT;
                self.scroll_page(ui, cfg);
            });
    }

    fn tab_bar(&mut self, ui: &mut egui::Ui) {
        let palette = crate::theme::palette(ui.visuals().dark_mode);
        let labels = SettingsTab::ALL.map(SettingsTab::nav_title);
        let active_tab = match self.tab {
            SettingsTab::Diagnostics | SettingsTab::About => SettingsTab::Home,
            tab => tab,
        };
        let selected = SettingsTab::ALL
            .iter()
            .position(|&tab| tab == active_tab)
            .expect("the visible settings tab is in the navigation");
        let accented = self.update.has_update_dot().then_some(2);
        let (_, clicked) = crate::theme::segmented_control(
            ui,
            egui::Id::unique(("settings", "navigation")),
            &labels,
            selected,
            accented,
            palette,
        );
        if let Some(index) = clicked {
            self.navigate_mobile(SettingsTab::ALL[index]);
        }
    }

    fn navigate_mobile(&mut self, tab: SettingsTab) {
        if self.on_screen_detail.is_some() {
            // The gear belongs to this particular screen, including on secondary displays.
            self.tab = tab;
            self.confirm_dismiss = false;
            self.last_hint = None;
            self.reset_scroll = true;
        } else {
            self.select_tab(tab);
        }
    }

    fn scroll_page(&mut self, ui: &mut egui::Ui, cfg: &mut AppConfig) {
        let reset_scroll = std::mem::take(&mut self.reset_scroll);
        let scroll_to_diagnostics =
            reset_scroll && self.tab == SettingsTab::Home && self.show_diagnostics;
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt((
                "snug-settings-page",
                self.tab.index(),
                self.screen_detail.clone(),
                self.adding_screen,
            ))
            .auto_shrink([false, false]);
        if reset_scroll {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        let content_width = ui.available_width();
        scroll.show(ui, |ui| {
            ui.set_max_width(content_width);
            match self.tab {
                SettingsTab::Screens => self.page_screens(ui, cfg),
                SettingsTab::Gestures => self.page_gestures(ui, cfg),
                SettingsTab::Home | SettingsTab::Diagnostics | SettingsTab::About => {
                    self.page_home(ui, cfg, scroll_to_diagnostics)
                }
            }
        });
    }

    /// 一页的公共收尾：影响提示 + 自动化都关掉的提醒。
    fn page_footer(&mut self, ui: &mut egui::Ui, cfg: &AppConfig) {
        let palette = crate::theme::palette(ui.visuals().dark_mode);
        if self.read_only {
            return;
        }
        if self.config_save_error.is_some() {
            self.show_config_save_error(ui);
        } else if let Some(hint) = self.last_hint {
            ui.add_space(tokens::SPACE_S);
            ui.label(egui::RichText::new(hint).small().color(palette.accent));
        }
        if matches!(
            self.tab,
            SettingsTab::Home | SettingsTab::Diagnostics | SettingsTab::About
        ) && let Some(hint) = self
            .status
            .autostart
            .and_then(|enabled| both_off_hint(cfg, enabled))
        {
            ui.add_space(tokens::SPACE_XS);
            ui.label(egui::RichText::new(hint).small().color(palette.warn));
        }
    }

    fn show_config_save_error(&mut self, ui: &mut egui::Ui) {
        if let Some(error) = &self.config_save_error {
            ui.add_space(tokens::SPACE_XS);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(trf!(
                        "配置保存失败：{error}。当前设置尚未保存，退出或重启后可能丢失。",
                        "Could not save settings: {error}. Changes may be lost when you exit or restart.",
                        "設定を保存できませんでした：{error}。終了や再起動で変更が失われる可能性があります。"
                    ))
                    .color(ui.visuals().error_fg_color),
                )
                .wrap(),
            );
            if ui
                .button(tr!("重试保存", "Retry save", "保存を再試行"))
                .clicked()
            {
                self.actions.push(SettingsAction::RetrySaveConfig);
            }
        }
    }

    /// The label and track share a 56-point target, even when the title wraps.
    fn labeled_checkbox(
        ui: &mut egui::Ui,
        checked: &mut bool,
        title: &str,
        _description: &str,
    ) -> bool {
        let palette = crate::theme::palette(ui.visuals().dark_mode);
        let width = ui.available_width();
        let track_size = egui::vec2(tokens::SWITCH_TRACK_WIDTH, tokens::SWITCH_TRACK_HEIGHT);
        let text_width = (width - track_size.x - tokens::SPACE_S).max(1.0);
        let label = ui.painter().layout(
            title.to_owned(),
            egui::TextStyle::Button.resolve(ui.style()),
            palette.text,
            text_width,
        );
        // The control label is self-sufficient; explanatory copy made every
        // switch a two-line block and pushed the next setting below the fold.
        let text_height = label.size().y;
        let size = egui::vec2(width, tokens::FIELD_HEIGHT.max(text_height));
        let (rect, mut response) = ui.allocate_exact_size(size, egui::Sense::click());
        if response.clicked() {
            *checked = !*checked;
            response.mark_changed();
        }
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *checked, title)
        });
        let track = egui::Rect::from_center_size(
            rect.right_center() - egui::vec2(track_size.x * 0.5, 0.0),
            track_size,
        );
        let text_top = rect.center().y - text_height * 0.5;
        let label_pos = egui::pos2(rect.left(), text_top);
        ui.painter().galley(label_pos, label, palette.text);
        let fill = if *checked {
            palette.tint
        } else {
            palette.text_weak
        };
        ui.painter()
            .rect_filled(track, tokens::SWITCH_TRACK_HEIGHT as u8 / 2, fill);
        let knob = track.center()
            + egui::vec2(
                if *checked {
                    tokens::SWITCH_KNOB_OFFSET
                } else {
                    -tokens::SWITCH_KNOB_OFFSET
                },
                0.0,
            );
        ui.painter()
            .circle_filled(knob, tokens::SWITCH_KNOB * 0.5, egui::Color32::WHITE);
        if response.has_focus() {
            ui.painter().rect_stroke(
                track.expand(tokens::SPACE_XS),
                tokens::SWITCH_TRACK_HEIGHT as u8 / 2 + tokens::SPACE_XS as u8,
                crate::theme::focus_stroke(palette),
                egui::StrokeKind::Outside,
            );
        }
        response.changed()
    }

    /// 一张卡片（C# bento 首页的 `Border` 卡片）：标题小字 + 内容。
    fn card<R>(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
        let palette = crate::theme::palette(ui.visuals().dark_mode);
        crate::theme::card_frame(palette, crate::theme::tokens::SPACE_M)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = crate::theme::tokens::SPACE_XS;
                ui.label(
                    egui::RichText::new(title)
                        .size(crate::theme::tokens::FONT_CAPTION)
                        .weak(),
                );
                ui.add_space(crate::theme::tokens::SPACE_XS);
                add(ui)
            })
            .inner
    }

    /// 通用：常用设置在前，更新与驱动诊断按需展开。
    fn page_home(&mut self, ui: &mut egui::Ui, cfg: &mut AppConfig, scroll_to_diagnostics: bool) {
        let palette = crate::theme::palette(ui.visuals().dark_mode);
        Self::card(ui, tr!("启动", "Startup", "起動"), |ui| {
            self.editing_controls(ui);
            let mut enabled = self.status.autostart.unwrap_or(false);
            let label = self.autostart_label();
            let response = ui.add_enabled_ui(self.autostart_editable(), |ui| {
                Self::labeled_checkbox(ui, &mut enabled, label, "")
            });
            if response.inner {
                self.actions.push(SettingsAction::SetAutoStart(enabled));
            }
            self.show_autostart_error(ui);
        });
        ui.add_space(tokens::SPACE_S);
        Self::card(ui, tr!("外观", "Appearance", "外観"), |ui| {
            self.editing_controls(ui);
            let selected = THEMES
                .iter()
                .position(|&mode| mode == cfg.theme)
                .expect("every theme mode has a visible option");
            let (_, clicked) = crate::theme::segmented_control(
                ui,
                egui::Id::unique(("settings", "theme")),
                &THEMES.map(theme_label),
                selected,
                None,
                palette,
            );
            if let Some(index) = clicked {
                cfg.theme = THEMES[index];
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().interact_size.y = tokens::BUTTON_HEIGHT;
                language_picker(ui, cfg);
            });
        });
        ui.add_space(tokens::SPACE_S);
        if crate::theme::dense_controls(ui, |ui| {
            ui.add_sized(
                [ui.available_width(), tokens::BUTTON_HEIGHT],
                egui::Button::new(tr!("更新与关于", "Updates & about", "更新とアプリ情報"))
                    .selected(self.show_updates),
            )
        })
        .clicked()
        {
            self.show_updates = !self.show_updates;
        }
        if self.show_updates {
            Self::card(
                ui,
                tr!("软件更新", "Software update", "ソフトウェア更新"),
                |ui| {
                self.editing_controls(ui);
                self.page_about(ui, cfg);
                },
            );
        }
        ui.add_space(tokens::SPACE_S);
        let diagnostics_header = crate::theme::dense_controls(ui, |ui| {
            ui.add_sized(
                [ui.available_width(), tokens::BUTTON_HEIGHT],
                egui::Button::new(tr!("驱动与日志", "Driver & logs", "ドライバーとログ"))
                    .selected(self.show_diagnostics),
            )
        });
        if diagnostics_header.clicked() {
            self.show_diagnostics = !self.show_diagnostics;
        }
        let diagnostics_card_top = ui.cursor().top();
        if self.show_diagnostics {
            Self::card(
                ui,
                tr!("驱动诊断", "Driver diagnostics", "ドライバーの診断"),
                |ui| {
                    self.page_diagnostics(ui);
                },
            );
            if scroll_to_diagnostics {
                let diagnostics_card = egui::Rect::from_min_max(
                    egui::pos2(ui.min_rect().left(), diagnostics_card_top),
                    egui::pos2(ui.max_rect().right(), ui.cursor().top()),
                );
            ui.scroll_to_rect_animation(
                    diagnostics_card.translate(egui::vec2(0.0, -tokens::SPACE_S)),
                Some(egui::Align::Min),
                egui::style::ScrollAnimation::none(),
            );
        }
        }
        ui.collapsing(tr!("Windows 专属远控", "Remote access on Windows", "Windows のリモート接続"), |ui| {
            self.editing_controls(ui);
            Self::labeled_checkbox(ui, &mut cfg.uu_background_wait, tr!(
                "UU 切后台时保留屏幕",
                "Keep screens when UU is in the background",
                "UU がバックグラウンドでも画面を維持",
            ),
                tr!(
                    "会话信号暂失时最多等待 10 分钟；可从托盘立即结束。",
                    "Wait up to 10 minutes if the signal drops. End the session sooner from the tray.",
                    "接続信号が途切れても最大10分待ちます。トレイからすぐに終了できます。",
                ));
            Self::labeled_checkbox(
                ui,
                &mut cfg.crossdesk_enabled,
                tr!("启用 CrossDesk（实验性）", "Enable CrossDesk (experimental)", "CrossDesk を有効にする（試験機能）"),
                tr!(
                    "识别 CrossDesk 被控端；手机端请使用绝对鼠标。",
                    "Detect CrossDesk host sessions. Use absolute mouse mode on your phone.",
                    "CrossDesk のホスト接続を検出します。スマホではマウスの絶対座標モードをお使いください。",
                ),
            );
            self.crossdesk_restart_controls(ui, cfg);
            Self::labeled_checkbox(
                ui,
                &mut cfg.rustdesk_enabled,
                tr!("启用 RustDesk（实验性）", "Enable RustDesk (experimental)", "RustDesk を有効にする（試験機能）"),
                tr!(
                    "检测 Windows 受控会话；画布适配需要支持 Snug 视口协议。",
                    "Detect incoming Windows sessions. Canvas sizing requires Snug viewport support.",
                    "Windows への接続を検出します。キャンバスの調整には Snug のビューポート機能への対応が必要です。",
                ),
            );
            Self::labeled_checkbox(
                ui,
                &mut cfg.asklink_enabled,
                tr!("启用连连控（实验性）", "Enable AskLink (experimental)", "AskLink を有効にする（試験機能）"),
                tr!(
                    "识别被控悬浮窗；建议始终显示，并在手机端选择触控。",
                    "Detect the host overlay. Use Always and select Touch after connecting.",
                    "ホストのフローティングウィンドウを検出します。「常時」を選び、接続後にタッチモードをお使いください。",
                ),
            );
            Self::labeled_checkbox(
                ui,
                &mut cfg.sunlogin_enabled,
                tr!("启用向日葵（实验性）", "Enable Sunlogin (experimental)", "Sunlogin を有効にする（試験機能）"),
                tr!(
                    "检测被控会话，并按手机屏设置建屏或收屏。",
                    "Detect incoming sessions and show or hide screens based on your settings.",
                    "リモート接続を検出し、スマホ画面の設定に合わせて画面を表示・非表示にします。",
                ),
            );
        });
        self.page_footer(ui, cfg);
    }

    fn autostart_label(&self) -> &'static str {
        if self.status.autostart_changing {
            tr!(
                "正在保存登录自启设置…",
                "Saving startup settings…",
                "自動起動の設定を保存中…"
            )
        } else if self.status.autostart.is_none() {
            tr!(
                "正在读取登录自启状态…",
                "Checking startup settings…",
                "自動起動の設定を確認中…"
            )
        } else {
            tr!(
                "登录后以管理员身份启动",
                "Start as administrator at sign-in",
                "サインイン時に管理者として起動"
            )
        }
    }

    fn autostart_editable(&self) -> bool {
        self.status.elevated && self.status.autostart.is_some() && !self.status.autostart_changing
    }

    fn show_autostart_error(&self, ui: &mut egui::Ui) {
        if let Some(error) = &self.status.autostart_error {
            let color = crate::theme::palette(ui.visuals().dark_mode).warn;
            ui.colored_label(color, error);
        }
    }

    /// 屏幕列表只显示摘要，编辑和添加分别进入自己的表单。
    fn page_screens(&mut self, ui: &mut egui::Ui, cfg: &mut AppConfig) {
        if self.adding_screen {
            self.page_add_screen(ui, cfg);
            return;
        }
        if let Some(id) = self.screen_detail.clone() {
            self.page_screen_detail(ui, cfg, &id);
            return;
        }
        let palette = crate::theme::palette(ui.visuals().dark_mode);
        let screens = cfg.effective_screens();
        crate::theme::card_frame(palette, tokens::CARD_PADDING).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                egui::RichText::new(trf!(
                    "当前状态　{}",
                    "Status: {}",
                    "状態：{}",
                    self.status.status_summary
                ))
                    .strong()
                    .color(palette.accent),
            );
            if let Some(watched_id) = self.status.watched_screen.as_deref() {
                let watched_name = screens
                    .iter()
                    .find(|screen| screen.id == watched_id)
                    .map_or_else(
                        || watched_id.to_owned(),
                        ScreenConfig::effective_display_name,
                    );
                ui.label(
                    egui::RichText::new(trf!(
                    "正在看「{watched_name}」",
                    "Viewing “{watched_name}”",
                    "「{watched_name}」を表示中"
                ))
                    .small()
                    .weak(),
                );
            }
        });
        ui.add_space(tokens::SPACE_XS);
        self.show_windows_display_scale(ui, cfg.use_uu_super_screen);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(tr!("屏幕列表", "Screens", "画面一覧"))
                    .size(tokens::FONT_SECTION)
                    .strong(),
            );
            if self.read_only {
                return;
            }
            let add = ui.add_enabled_ui(screens.len() < ScreenConfig::LIMIT, |ui| {
                crate::mobile_library::library_icon_control(
                    ui,
                    egui::Id::unique(("settings", "mobile", "add-screen")),
                    tr!("添加屏幕", "Add screen", "画面を追加"),
                    crate::mobile_library::Glyph::Plus,
                    palette,
                    egui::vec2(tokens::ICON_CONTROL_TARGET, tokens::ICON_CONTROL_TARGET),
                    false,
                    false,
                )
            });
            if add.inner.clicked() {
                self.last_hint = None;
                self.adding_screen = true;
            }
            if crate::mobile_library::library_icon_control(
                ui,
                egui::Id::unique(("settings", "mobile", "preview-screen")),
                tr!("预览界面", "Preview", "プレビュー"),
                crate::mobile_library::Glyph::Eye,
                palette,
                egui::vec2(tokens::ICON_CONTROL_TARGET, tokens::ICON_CONTROL_TARGET),
                false,
                false,
            )
            .clicked()
            {
                self.actions.push(SettingsAction::OpenPreview);
            }
        });
        for screen in &screens {
            let watching = self.status.watched_screen.as_deref() == Some(screen.id.as_str());
            let summary = format!(
                "{} · {}{}",
                screen.device.kind.display_name(),
                screen_spec_text(screen),
                if watching {
                    tr!(" · 正在看", " · Viewing", " · 表示中")
                } else {
                    ""
                }
            );
            let pending = self
                .resolution_drafts
                .get(&screen.id)
                .is_some_and(|draft| draft.has_pending_changes(screen));
            // Keep the common route (open details) and enable switch together;
            // don't bury enable/active state in a second settings page.
            ui.push_id(("mobile-screen-row", &screen.id), |ui| {
                crate::theme::card_frame(palette, 0.0).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let checkbox_width = 72.0;
                        let detail_width =
                            (ui.available_width() - checkbox_width - ui.spacing().item_spacing.x)
                            .max(0.0);
                        let clicked = ui
                            .allocate_ui_with_layout(
                                egui::vec2(detail_width, tokens::TOUCH_TARGET),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    screen_list_row(
                                    ui,
                                    screen,
                                    &summary,
                                    tokens::TOUCH_TARGET,
                                    pending,
                                    )
                                },
                            )
                            .inner;
                        if clicked {
                            self.select_screen_detail(screen);
                        }
                        if self.read_only {
                            let status = if screen.enabled {
                                tr!("已启用", "Enabled", "有効")
                            } else {
                                tr!("已停用", "Disabled", "無効")
                            };
                            let color = if screen.enabled {
                                palette.accent
                            } else {
                                palette.text_weak
                            };
                            ui.add_sized(
                                [checkbox_width, tokens::TOUCH_TARGET],
                                egui::Label::new(egui::RichText::new(status).color(color)),
                            );
                            return;
                        }
                        let mut enabled = screen.enabled;
                        if ui
                            .add_sized(
                                [checkbox_width, tokens::TOUCH_TARGET],
                                egui::Checkbox::new(&mut enabled, tr!("启用", "Enable", "有効")),
                            )
                            .changed()
                        {
                            let id = screen.id.clone();
                            *cfg = cfg.with_screen_updated(&id, |mut current| {
                                current.enabled = enabled;
                                current
                            });
                        }
                    });
                });
            });
            ui.add_space(tokens::SPACE_S);
        }
        ui.add_space(tokens::SPACE_S);
        ui.scope(|ui| {
            self.editing_controls(ui);
            phone_screen_mode_controls(ui, cfg);
        });
        if !cfg.use_uu_super_screen && !self.status.pipe_available {
            ui.label(tr!(
                "虚拟显示器驱动未就绪",
                "Virtual display driver not ready",
                "仮想ディスプレイドライバーの準備ができていません"
            ));
            if ui
                .add_enabled(
                    !self.read_only,
                    egui::Button::new(tr!(
                "安装 / 修复驱动",
                "Install or repair driver",
                "ドライバーをインストール・修復",
                    )),
                )
                .clicked()
            {
                self.actions.push(SettingsAction::InstallDriver);
            }
        }
        ui.add_space(tokens::SPACE_S);
        ui.collapsing(
            tr!(
                "Windows 专属显示行为",
                "Windows display options",
                "Windows の表示オプション"
            ),
            |ui| {
                self.editing_controls(ui);
                self.windows_behavior_controls(ui, cfg);
            },
        );
        self.editing_controls(ui);
        self.show_windows_primary_status(ui);
        self.screen_session_actions(ui);
        self.page_footer(ui, cfg);
    }

    fn windows_behavior_controls(&mut self, ui: &mut egui::Ui, cfg: &mut AppConfig) {
        if cfg.phone_screen_mode() == PhoneScreenMode::Always {
            ui.checkbox(
                &mut cfg.keep_windows_between_sessions,
                tr!(
                    "远控断开后，将窗口留在当前虚拟屏",
                    "Keep windows on the virtual screen after disconnecting",
                    "切断後もウィンドウを仮想画面に残す"
                ),
            );
        }
        ui.checkbox(
            &mut cfg.simultaneous_screens,
            tr!(
            "同时显示已启用的屏幕",
            "Show all enabled screens at once",
            "有効な画面をすべて同時に表示",
            ),
        );
        ui.checkbox(
            &mut cfg.phone_safe_area,
            tr!(
                "下次建屏时避让竖屏手机刘海和底部工具栏",
                "Leave room for the notch and bottom toolbar on new portrait phone screens",
                "次回からスマホの縦画面でノッチと下部ツールバーを避ける",
            ),
        );
        self.windows_primary_controls(ui, cfg);
    }

    fn show_windows_display_scale(&mut self, ui: &mut egui::Ui, use_uu_super_screen: bool) {
        if !self.status.phone_screen_ready {
            return;
        }
        ui.add_space(tokens::SPACE_S);
        if !use_uu_super_screen && let Some(percent) = self.status.phone_scale_percent {
            if self.status.phone_target_scale_percent == Some(200) && percent < 200 {
                ui.colored_label(
                    crate::theme::palette(ui.visuals().dark_mode).warn,
                    trf!(
                        "当前缩放 {percent}% · 建议 Snug 手机屏设为 200%",
                        "Scale: {percent}% · Recommended for the Snug phone screen: 200%",
                        "現在の拡大率：{percent}% · Snug スマホ画面の推奨値：200%"
                    ),
                );
            } else {
                ui.label(trf!(
                    "Snug 屏幕缩放 {percent}%",
                    "Snug screen scale: {percent}%",
                    "Snug 画面の拡大率：{percent}%"
                ));
            }
        }
        if !use_uu_super_screen
            && ui
                .add_sized(
                        [ui.available_width(), tokens::BUTTON_HEIGHT],
                    egui::Button::new(tr!(
                        "打开 Windows 显示设置",
                        "Open Windows display settings",
                        "Windows のディスプレイ設定を開く"
                    )),
                )
                .clicked()
        {
            self.actions
                .push(SettingsAction::OpenWindowsDisplaySettings);
        }
    }

    fn windows_primary_controls(&self, ui: &mut egui::Ui, cfg: &mut AppConfig) {
        ui.checkbox(
            &mut cfg.use_uu_super_screen,
            tr!(
            "复用现有 UU 超级屏（重启 Snug 生效）",
            "Use an existing UU Super Screen (restart Snug to apply)",
            "既存の UU スーパー画面を使う（Snug の再起動後に反映）",
            ),
        );
        if cfg.use_uu_super_screen {
            cfg.windows_primary_screen = None;
            return;
        }
        let screens = cfg.effective_screens();
        let enabled = screens.iter().filter(|screen| screen.enabled);
        let mut selected = cfg.windows_primary_screen.clone();
        let option_label = |screen: &ScreenConfig| {
            format!(
                "{} · {}",
                screen.effective_display_name(),
                screen_name(&screen.name)
            )
        };
        let label = enabled
            .clone()
            .find(|screen| selected.as_deref() == Some(&screen.id))
            .map_or_else(
                || tr!("不指定", "None", "指定しない").to_owned(),
                option_label,
            );
        ui.label(tr!(
            "Windows 系统主屏",
            "Windows main display",
            "Windows のメイン画面"
        ));
        let mode_off = cfg.phone_screen_mode() == PhoneScreenMode::Off;
        let has_screen = enabled.clone().next().is_some();
        ui.add_enabled_ui(!mode_off && has_screen, |ui| {
            ui.spacing_mut().interact_size.y = crate::theme::tokens::FIELD_HEIGHT;
            egui::ComboBox::from_id_salt("windows-primary-screen")
                .selected_text(label)
                .width(ui.available_width().min(320.0))
                .truncate()
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut selected, None, tr!("不指定", "None", "指定しない"));
                    for screen in enabled {
                        ui.selectable_value(
                            &mut selected,
                            Some(screen.id.clone()),
                            option_label(screen),
                        );
                    }
                });
        });
        cfg.windows_primary_screen = selected;
    }

    fn show_windows_primary_status(&self, ui: &mut egui::Ui) {
        if let Some(message) = &self.status.windows_primary_status {
            ui.add(egui::Label::new(message).wrap());
        }
    }

    fn crossdesk_restart_controls(&mut self, ui: &mut egui::Ui, cfg: &mut AppConfig) {
        if !cfg.crossdesk_enabled {
            return;
        }
        ui.checkbox(
            &mut cfg.crossdesk_restart_when_idle,
            tr!(
            "新屏无法选中时，空闲后自动重启 CrossDesk",
            "Restart CrossDesk when idle if a new screen can’t be selected",
            "新しい画面を選べない場合、待機時に CrossDesk を自動再起動",
            ),
        );
        let (host, message) = &self.status.crossdesk_restart;
        if ui
            .add_enabled(
                host.is_some(),
                egui::Button::new(tr!(
            "重启 CrossDesk 被控端",
            "Restart CrossDesk host",
            "CrossDesk ホストを再起動",
                )),
            )
            .clicked()
            && let Some(host) = host
        {
            self.actions
                .push(SettingsAction::RestartCrossDesk(host.clone()));
        }
        if let Some(message) = message {
            ui.weak(message);
        }
    }

    fn edit_screen_options(
        &mut self,
        ui: &mut egui::Ui,
        cfg: &mut AppConfig,
        screen: &mut ScreenConfig,
        mut changed: bool,
        target_height: f32,
    ) {
        ui.label(
            egui::RichText::new(tr!("方向与使用模式", "Orientation & mode", "向きとモード"))
                .strong(),
        );
        changed |= screen_behavior_controls(ui, screen);
        ui.add_space(tokens::SPACE_S);
        ui.label(egui::RichText::new(tr!("设备型号", "Device model", "機種")).strong());
        changed |= self.edit_model(ui, screen);
        let draft = self
            .resolution_drafts
            .entry(screen.id.clone())
            .or_insert_with(|| ResolutionDraft::from_screen(screen));
        changed |= screen_resolution_editor(
            ui,
            draft,
            screen,
            self.status.failed_resolution_screens.contains(&screen.id),
            &mut self.actions,
            &mut self.resolution_reset_notice,
            target_height,
            self.status.rustdesk_viewport,
        );
        if changed {
            *cfg = cfg.with_screen_updated(&screen.id, |_| screen.clone());
        }
    }

    fn page_screen_detail(&mut self, ui: &mut egui::Ui, cfg: &mut AppConfig, id: &str) {
        self.editing_controls(ui);
        let on_screen = self.on_screen_detail.as_deref() == Some(id);
        let Some(mut screen) = cfg
            .effective_screens()
            .into_iter()
            .find(|screen| screen.id == id)
        else {
            self.select_tab(SettingsTab::Screens);
            return;
        };
        ui.add(
            egui::Label::new(
                egui::RichText::new(screen_name(&screen.name))
                    .size(tokens::FONT_TITLE_COMPACT)
                    .strong(),
            )
            .wrap(),
        );
        ui.label(
            egui::RichText::new(format!(
                "{} · {}",
                screen.device.kind.display_name(),
                screen_spec_text(&screen)
            ))
            .small()
            .weak(),
        );
        ui.add_space(tokens::SPACE_M);
        let mut changed = false;
        if !on_screen {
            changed |= self.edit_screen_name(ui, &mut screen, false);
            changed |= self.edit_display_name(ui, cfg, &mut screen, false);
            ui.add_space(tokens::SPACE_S);
            changed |= ui
                .checkbox(
                    &mut screen.enabled,
                    tr!("启用这块屏", "Enable this screen", "この画面を有効にする"),
                )
                .changed();
        }
        ui.add_space(tokens::SPACE_M);
        // Keep the mobile route marker at 56pt; the editor itself paints text
        // actions at the compact button height.
        self.edit_screen_options(ui, cfg, &mut screen, changed, tokens::TOUCH_TARGET);
        if !on_screen {
            Self::add_other_direction(ui, cfg, &screen);
            ui.add_space(tokens::SPACE_L);
            if self.confirm_delete {
                ui.label(
                    egui::RichText::new(tr!(
                        "删除这块屏？",
                        "Remove this screen?",
                        "この画面を削除しますか？"
                    ))
                    .strong(),
                );
                ui.label(tr!(
                    "屏幕会撤除，上面的窗口放回原处；应用保持打开。",
                    "Windows return to their original screens. Apps stay open.",
                    "この画面を削除し、ウィンドウを元の位置に戻します。アプリは閉じません。",
                ));
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(
                            egui::Button::new(tr!("确认删除", "Remove", "削除する"))
                                .min_size(egui::vec2(112.0, tokens::BUTTON_HEIGHT)),
                        )
                        .clicked()
                    {
                        self.remove_screen(cfg, id);
                    }
                    if ui
                        .add(
                            egui::Button::new(tr!("取消删除", "Cancel", "キャンセル"))
                                .min_size(egui::vec2(112.0, tokens::BUTTON_HEIGHT)),
                        )
                        .clicked()
                    {
                        self.confirm_delete = false;
                    }
                });
            } else if ui
                .add(
                    egui::Button::new(
                        egui::RichText::new(tr!("删除这块屏", "Remove screen", "この画面を削除"))
                            .color(crate::theme::palette(ui.visuals().dark_mode).warn),
                    )
                    .min_size(egui::vec2(120.0, tokens::BUTTON_HEIGHT)),
                )
                .clicked()
            {
                self.confirm_delete = true;
            }
        }
        if on_screen {
            ui.separator();
            if cfg.windows_primary_screen.as_deref() == Some(id) {
                ui.label(tr!(
                    "取消后将尝试恢复原来的 Windows 主屏，这块屏仍可继续使用。",
                    "Snug will try to restore your previous Windows main display. You can still use this screen.",
                    "以前の Windows メイン画面に戻します。この画面は引き続き使えます。",
                ));
                let unpin = egui::Button::new(tr!(
                    "取消主屏",
                    "Unset main display",
                    "メイン画面の指定を解除"
                ));
                if ui
                    .add(unpin.min_size(egui::vec2(116.0, tokens::BUTTON_HEIGHT)))
                    .clicked()
                {
                    self.actions
                        .push(SettingsAction::UnpinScreenById(id.into()));
                }
            }
            ui.label(tr!(
                "退出会归还这块屏上的窗口。使用 CrossDesk 或连连控时，会保留显示器供重新选择。",
                "Leaving returns your windows. With CrossDesk or AskLink, the display stays available to select again.",
                "退出するとウィンドウを元に戻します。CrossDesk と AskLink では、再選択できるように画面を残します。",
            ));
            let exit = if self.confirm_dismiss {
                tr!("确认退出此屏幕", "Confirm exit", "退出する")
            } else {
                tr!("退出此屏幕", "Leave screen", "この画面を終了")
            };
            if ui
                .add(egui::Button::new(exit).min_size(egui::vec2(116.0, tokens::BUTTON_HEIGHT)))
                .clicked()
            {
                if self.confirm_dismiss {
                    self.actions
                        .push(SettingsAction::DismissScreenById(id.into()));
                    self.close();
                } else {
                    self.confirm_dismiss = true;
                }
            }
            if self.confirm_dismiss && ui.button(tr!("取消退出", "Cancel", "キャンセル")).clicked()
            {
                self.confirm_dismiss = false;
            }
        }
        self.page_footer(ui, cfg);
    }

    fn page_add_screen(&mut self, ui: &mut egui::Ui, cfg: &mut AppConfig) {
        ui.label(
            egui::RichText::new(tr!("添加屏幕", "Add screen", "画面を追加"))
                .size(tokens::FONT_TITLE_COMPACT)
                .strong(),
        );
        ui.add_space(tokens::SPACE_M);
        let previous_kind = self.new_screen_kind;
        ui.label(tr!("设备", "Device", "デバイス"));
        let kinds = [
            snug_core::DeviceKind::Phone,
            snug_core::DeviceKind::Tablet,
            snug_core::DeviceKind::Computer,
        ];
        let selected = kinds
            .iter()
            .position(|&kind| kind == self.new_screen_kind)
            .expect("every screen device kind has a visible option");
        let palette = crate::theme::palette(ui.visuals().dark_mode);
        let (_, clicked) = crate::theme::segmented_control(
            ui,
            egui::Id::unique(("settings", "new-screen-kind")),
            &kinds.map(snug_core::DeviceKind::display_name),
            selected,
            None,
            palette,
        );
        if let Some(index) = clicked {
            self.new_screen_kind = kinds[index];
        }
        self.sync_new_screen_kind(previous_kind);
        ui.add_space(tokens::SPACE_S);
        resolution_fields(ui, &mut self.new_screen_resolution, "new-screen");
        self.new_model_controls(ui, tokens::BUTTON_HEIGHT);
        ui.add_space(tokens::SPACE_S);
        ui.label(tr!("名字（可选）", "Name (optional)", "名前（任意）"));
        ui.add_sized(
            [ui.available_width(), tokens::FIELD_HEIGHT],
            egui::TextEdit::singleline(&mut self.new_screen_name)
                .align(egui::Align2::LEFT_CENTER)
                .hint_text(tr!(
                "例如：手机工作区",
                "e.g. Work phone",
                "例：仕事用スマホ",
                )),
        );
        let display_name = self.new_display_name_field(ui, cfg, false);
        ui.add_space(tokens::SPACE_M);
        let add = egui::Button::new(tr!("确认添加", "Add", "追加する"))
            .min_size(egui::vec2(ui.available_width(), tokens::BUTTON_HEIGHT));
        self.confirm_add_screen(ui, cfg, display_name, add);
    }

    fn screen_session_actions(&mut self, ui: &mut egui::Ui) {
        ui.add_space(tokens::SPACE_S);
        if self.confirm_dismiss {
            ui.label(
                egui::RichText::new(tr!(
                    "收起手机屏？",
                    "Hide the phone screen?",
                    "スマホ画面を隠しますか？"
                ))
                .strong(),
            );
            ui.label(tr!(
                "窗口还原，应用保持打开，可从胶囊或托盘重新进入。",
                "Windows return to their original screens. Apps stay open. Reopen from the floating button or tray.",
                "ウィンドウを元に戻します。アプリは閉じません。フローティングボタンやトレイから再表示できます。",
            ));
            if ui
                .add_sized(
                    [ui.available_width(), tokens::BUTTON_HEIGHT],
                    egui::Button::new(tr!(
                        "收起并还原窗口",
                        "Hide and restore windows",
                        "隠してウィンドウを元に戻す"
                    )),
                )
                .clicked()
            {
                self.actions.push(SettingsAction::DismissScreen);
                self.confirm_dismiss = false;
                self.open = false;
            }
            if ui
                .add_sized(
                    [ui.available_width(), tokens::BUTTON_HEIGHT],
                    egui::Button::new(tr!("继续使用", "Keep using", "使い続ける",)),
                )
                .clicked()
            {
                self.confirm_dismiss = false;
            }
        } else if self.status.phone_screen_ready {
            if ui
                .add_sized(
                    [ui.available_width(), tokens::BUTTON_HEIGHT],
                    egui::Button::new(tr!("收起手机屏", "Hide phone screen", "スマホ画面を隠す")),
                )
                .clicked()
            {
                self.confirm_dismiss = true;
            }
        } else if self.status.can_reenter
            && ui
                .add_sized(
                    [ui.available_width(), tokens::BUTTON_HEIGHT],
                    egui::Button::new(tr!(
                        "重新进入手机屏",
                        "Reopen phone screen",
                        "スマホ画面を再表示"
                    )),
                )
                .clicked()
        {
            self.actions.push(SettingsAction::ReenterScreen);
        }
    }

    fn page_gestures(&mut self, ui: &mut egui::Ui, cfg: &mut AppConfig) {
        Self::card(
            ui,
            tr!("触控手势", "Touch gestures", "タッチジェスチャー"),
            |ui| {
            self.editing_controls(ui);
            Self::labeled_checkbox(
                ui,
                &mut cfg.gestures,
                    tr!(
                        "开启触控手势",
                        "Enable touch gestures",
                        "タッチジェスチャーを有効にする"
                    ),
                tr!(
                    "将滑动、长按转换为桌面滚动、选字拖拽和右键。",
                    "Swipe or hold to scroll, select text, drag or right-click.",
                    "スワイプや長押しでスクロール、文字選択、ドラッグ、右クリックができます。",
                ),
            );
            ui.add_space(tokens::SPACE_XS);
            Self::labeled_checkbox(
                ui,
                &mut cfg.screenshot,
                    tr!(
                        "显示截图按钮",
                        "Show screenshot button",
                        "スクリーンショットボタンを表示"
                    ),
                tr!(
                    "截取当前窗口，可继续裁剪或复制。",
                    "Capture the current window, then crop or copy it.",
                    "現在のウィンドウを撮影し、切り抜きやコピーができます。",
                ),
            );
            },
        );
        ui.add_space(tokens::SPACE_S);
        Self::card(
            ui,
            tr!("字号放大", "Text size", "文字サイズ"),
            |ui| {
            self.editing_controls(ui);
            touch_zoom_controls(ui, cfg);
            },
        );
        ui.add_space(tokens::SPACE_S);

        // These controls are Windows-specific additions to the common touch
        // controls, so keep them available without crowding the first screen.
        ui.collapsing(tr!("Windows 专属手势选项", "Windows gesture options", "Windows のジェスチャー設定"), |ui| {
            self.editing_controls(ui);
            if !cfg.gestures {
                ui.disable();
            }
            Self::labeled_checkbox(
                ui,
                &mut cfg.gesture_scroll,
                tr!(
                    "单指滑动转为平滑滚动与 60fps 惯性",
                    "Smooth one-finger scrolling with 60 fps inertia",
                    "1本指でなめらかにスクロール（60 fps の慣性付き）",
                ),
                tr!(
                    "长按半秒后拖动可划选；浏览器标签栏仍可直接点击。",
                    "Hold for half a second and drag to select text. You can still tap browser tabs directly.",
                    "0.5秒長押ししてドラッグすると文字を選択できます。ブラウザーのタブは直接タップできます。",
                ),
            );
            Self::labeled_checkbox(
                ui,
                &mut cfg.copy_after_selection,
                tr!("划选后显示复制、粘贴、删除操作条", "Show Copy, Paste and Delete after selecting text", "文字選択後にコピー、貼り付け、削除を表示"),
                tr!(
                    "终端用 Ctrl+Shift+C / V；删除用 Backspace。",
                    "Terminals use Ctrl+Shift+C or Ctrl+Shift+V. Delete uses Backspace.",
                    "ターミナルでは Ctrl+Shift+C と Ctrl+Shift+V、削除には Backspace を使います。",
                ),
            );
            Self::labeled_checkbox(
                ui,
                &mut cfg.gesture_long_press_right_click,
                tr!("长按松开触发鼠标右键", "Right-click when you release a long press", "長押しして離すと右クリック"),
                tr!("终端内可关闭，避免右键粘贴。", "Turn this off to avoid pasting in terminals.", "オフにするとターミナルでの意図しない貼り付けを防げます。"),
            );
            Self::labeled_checkbox(
                ui,
                &mut cfg.gestures_injected_only,
                tr!("仅接管 UU 注入的触控事件", "Handle only touch input from UU", "UU からのタッチ入力だけを処理"),
                tr!(
                    "本机物理鼠标仍可正常点击和拖拽。",
                    "You can still click and drag with a local mouse.",
                    "パソコンのマウスでは通常どおりクリックやドラッグができます。",
                ),
            );
        });
        self.page_footer(ui, cfg);
    }

    fn page_diagnostics(&mut self, ui: &mut egui::Ui) {
        ui.scope(|ui| {
            self.editing_controls(ui);
            self.driver_controls(ui);
        });
        ui.collapsing(
            tr!("高级与权限", "Advanced & permissions", "詳細設定と権限"),
            |ui| {
            self.editing_controls(ui);
            ui.label(elevation_text(self.status.elevated));
                if !self.status.elevated && crate::theme::dense_controls(ui, |ui| {
                    ui.button(tr!(
                            "以管理员身份重启",
                            "Restart as administrator",
                            "管理者として再起動"
                        ))
                }).clicked() {
                self.actions.push(SettingsAction::RestartElevated);
            }
            },
        );
        ui.add_space(tokens::SPACE_S);
        self.runtime_log(ui);
    }

    fn driver_controls(&mut self, ui: &mut egui::Ui) {
        self.show_virtual_display_status(ui);
        ui.add_space(tokens::SPACE_XS);
        crate::theme::dense_controls(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                    !self.status.driver_reconnecting,
                    egui::Button::new(if self.status.driver_reconnecting {
                        tr!("正在连接…", "Connecting…", "接続中…")
                    } else {
                        tr!(
                            "重试驱动连接",
                            "Retry driver connection",
                            "ドライバーに再接続"
                        )
                    }),
                    )
                    .clicked()
                {
                    self.actions.push(SettingsAction::RetryDriverConnection);
                }
                if ui
                    .button(tr!(
                        "安装 / 修复驱动",
                        "Install or repair driver",
                        "ドライバーをインストール・修復"
                    ))
                    .clicked()
                {
                    self.actions.push(SettingsAction::InstallDriver);
                }
            });
        });
        self.show_display_diagnostics(ui);
    }

    fn runtime_log(&self, ui: &mut egui::Ui) {
        ui.collapsing(tr!("运行日志", "Activity log", "動作ログ"), |ui| {
            let mut logs = self.logs.as_str();
            ui.add(
                egui::TextEdit::multiline(&mut logs)
                    .code_editor()
                    .desired_rows(8)
                    .desired_width(ui.available_width()),
            );
        });
    }

    fn show_display_diagnostics(&mut self, ui: &mut egui::Ui) {
        if let Some(failure) = self.status.screen_failure {
            let message = match (failure, self.status.screen_retry_exhausted) {
                (PhoneScreenErrorKind::NeverOnline, false) => tr!(
                    "Windows 尚未将虚拟屏上线，Snug 将自动重试。",
                    "Windows hasn’t activated the virtual display yet. Snug will retry.",
                    "Windows で仮想ディスプレイがまだ有効になっていません。自動で再試行します。",
                ),
                (PhoneScreenErrorKind::NeverOnline, true) => tr!(
                    "虚拟屏未上线，已停止自动重试。",
                    "Virtual display offline. Automatic retries stopped.",
                    "仮想ディスプレイはオフラインです。自動再試行を停止しました。",
                ),
                (PhoneScreenErrorKind::TargetInactive, false) => tr!(
                    "Windows 已识别虚拟屏，但尚未扩展桌面。Snug 将自动重试。",
                    "Windows detected the virtual display but hasn’t extended the desktop yet. Snug will retry.",
                    "Windows が仮想ディスプレイを検出しましたが、デスクトップはまだ拡張されていません。自動で再試行します。",
                ),
                (PhoneScreenErrorKind::TargetInactive, true) => tr!(
                    "Windows 已识别虚拟屏，但尚未扩展桌面。已停止自动重试。",
                    "Windows detected the virtual display but didn’t extend the desktop. Automatic retries stopped.",
                    "Windows が仮想ディスプレイを検出しましたが、デスクトップは拡張されませんでした。自動再試行を停止しました。",
                ),
                (PhoneScreenErrorKind::SharedSource, false) => tr!(
                    "Windows 将手机屏与其他显示目标设为共享桌面源，尚未成为独立扩展屏。Snug 将自动重试。",
                    "Windows is mirroring the phone screen instead of extending the desktop. Snug will retry.",
                    "Windows がスマホ画面を拡張せず、ほかの画面と複製しています。自動で再試行します。",
                ),
                (PhoneScreenErrorKind::SharedSource, true) => tr!(
                    "Windows 将手机屏与其他显示目标设为共享桌面源，已停止自动重试。可核对 Windows 显示设置后重试建屏。",
                    "Windows is mirroring the phone screen. Automatic retries stopped. Check display settings, then retry.",
                    "Windows がスマホ画面を複製しています。自動再試行を停止しました。ディスプレイ設定を確認して再試行してください。",
                ),
                (PhoneScreenErrorKind::PhysicalDisplayLost, _) => tr!(
                    "原有实体屏已离开桌面。请确认连接和显示设置后手动重试。",
                    "A physical display left the desktop. Check its connection and display settings, then retry.",
                    "物理ディスプレイがデスクトップから外れました。接続と表示設定を確認して再試行してください。",
                ),
                (PhoneScreenErrorKind::PrimaryChanged, _) => tr!(
                    "主显示器已改变。请核对 Windows 主显示器设置后手动重试。",
                    "The main display changed. Check the Windows main display setting, then retry.",
                    "メイン画面が変わりました。Windows のメイン画面の設定を確認して再試行してください。",
                ),
                (PhoneScreenErrorKind::PhysicalIdentityUncertain, _) => tr!(
                    "无法确认原有实体屏的身份。请核对显示设置后手动重试。",
                    "Couldn’t verify the original physical display. Check display settings, then retry.",
                    "元の物理ディスプレイを識別できません。ディスプレイ設定を確認して再試行してください。",
                ),
                (PhoneScreenErrorKind::CreateFailed, false) => tr!(
                    "虚拟屏创建失败，Snug 将自动重试。",
                    "Couldn’t create the virtual display. Snug will retry.",
                    "仮想ディスプレイを作成できませんでした。自動で再試行します。",
                ),
                (PhoneScreenErrorKind::CreateFailed, true) => tr!(
                    "虚拟屏创建失败，已停止自动重试。",
                    "Couldn’t create the virtual display. Automatic retries stopped.",
                    "仮想ディスプレイを作成できませんでした。自動再試行を停止しました。",
                ),
            };
            ui.add(egui::Label::new(message).wrap());
        }
        crate::theme::dense_controls(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if self.status.screen_retry_exhausted
                    && ui
                        .button(tr!(
                        "重试建屏",
                        "Retry creating screen",
                        "画面の作成を再試行"
                        ))
                        .clicked()
                {
                    self.actions.push(SettingsAction::RetryPhoneScreen(
                        self.on_screen_detail.clone(),
                    ));
                }
                if ui
                    .button(tr!(
                        "打开日志目录",
                        "Open log folder",
                        "ログフォルダーを開く"
                    ))
                    .clicked()
                {
                    self.actions.push(SettingsAction::OpenLogDirectory);
                }
                let (label, action) = match self.display_diagnostics_status {
                DisplayDiagnosticsStatus::Capturing { .. } => (
                    tr!("停止并保存", "Stop and save", "停止して保存"),
                    Some(SettingsAction::StopDisplayDiagnostics),
                ),
                DisplayDiagnosticsStatus::Saving => {
                    (tr!("停止并保存", "Stop and save", "停止して保存"), None)
                }
                _ => (
                    tr!(
                        "采集显示诊断",
                        "Collect display diagnostics",
                        "ディスプレイの診断情報を収集"
                    ),
                    Some(SettingsAction::StartDisplayDiagnostics),
                ),
            };
                if ui
                    .add_enabled(action.is_some(), egui::Button::new(label))
                    .clicked()
                    && let Some(action) = action
                {
                    self.actions.push(action);
                }
            });
        });
        let message = match &self.display_diagnostics_status {
            DisplayDiagnosticsStatus::Idle => {
                let seconds = snug_win::display_diagnostics::CAPTURE_DURATION.as_secs();
                egui::RichText::new(trf!(
                    "最多采集 {seconds} 秒，可提前停止并保存。建屏失败时会自动采集。",
                    "Collect data for up to {seconds} seconds, or stop and save early. Collection starts automatically if screen creation fails.",
                    "最長{seconds}秒間収集します。途中で停止して保存できます。画面の作成に失敗すると自動で収集を開始します。"
                ))
                .weak()
            }
            DisplayDiagnosticsStatus::Capturing { automatic: false } => egui::RichText::new(tr!(
                    "正在采集显示诊断。复现后可点「停止并保存」。",
                    "Collecting display diagnostics. Select Stop and save after reproducing the issue.",
                    "ディスプレイの診断情報を収集中です。問題を再現したら「停止して保存」を選びます。",
            )),
            DisplayDiagnosticsStatus::Capturing { automatic: true } => egui::RichText::new(tr!(
                    "建屏失败，正在自动采集诊断。可提前停止并保存。",
                    "Screen creation failed. Collecting diagnostics automatically. You can stop and save early.",
                    "画面の作成に失敗したため、自動で診断情報を収集しています。途中で停止して保存できます。",
            )),
            DisplayDiagnosticsStatus::Saving => egui::RichText::new(tr!(
                "正在保存显示诊断…",
                "Saving display diagnostics…",
                "ディスプレイの診断情報を保存中…"
            )),
            DisplayDiagnosticsStatus::Saved { file_name, partial } => {
                let summary = if *partial {
                    tr!(
                        "部分数据未能采集。报告已保存到日志目录。",
                        "Some data was unavailable. Report saved to the log folder.",
                        "一部のデータを取得できませんでした。レポートはログフォルダーに保存しました。",
                    )
                } else {
                    tr!(
                        "显示诊断已保存到日志目录。",
                        "Display diagnostics saved to the log folder.",
                        "ディスプレイの診断情報をログフォルダーに保存しました。",
                    )
                };
                egui::RichText::new(format!("{summary}\n{file_name}"))
            }
            DisplayDiagnosticsStatus::Failed(reason) => egui::RichText::new(trf!(
                    "显示诊断采集失败。{reason}",
                    "Couldn’t collect display diagnostics. {reason}",
                    "ディスプレイの診断情報を収集できませんでした。{reason}"
                ))
            .color(ui.visuals().error_fg_color),
        };
        ui.add(egui::Label::new(message).wrap());
    }

    fn show_virtual_display_status(&self, ui: &mut egui::Ui) {
        ui.strong(tr!(
            "虚拟屏组件",
            "Virtual display driver",
            "仮想ディスプレイドライバー"
        ));
        ui.label(virtual_display_status(&self.status));
        if !self.status.driver_reconnecting
            && let Some(result) = &self.status.driver_connection_result
        {
            ui.label(result);
        }
    }

    fn update_controls(&mut self, ui: &mut egui::Ui) {
        ui.label(
            egui::RichText::new(version_line(
                &self.status.current_version,
                self.status.self_contained,
            ))
            .size(15.0)
            .strong(),
        );
        let status_text = match &self.update {
            UpdateUiState::Available { version, .. } if self.status.protected_login_copy => {
                trf!(
                    "发现新版本 v{version}",
                    "v{version} is available",
                    "v{version} が利用できます"
                )
            }
            _ => self.update.status_text(&self.status.current_version),
        };
        ui.label(egui::RichText::new(status_text).small().weak());
        if matches!(self.update, UpdateUiState::Available { .. }) && !self.release_notes.is_empty()
        {
            ui.collapsing(
                tr!("各版本更新说明", "Release notes", "リリースノート"),
                |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(200.0)
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(&self.release_notes)
                                    .wrap()
                                    .selectable(true),
                            );
            });
                },
            );
        }
        if let Some(progress) = self.update.progress() {
            ui.add(egui::ProgressBar::new(progress).desired_width(ui.available_width().min(320.0)));
        }
        ui.add_space(tokens::SPACE_S);
        let install_label = if self.status.protected_login_copy {
            tr!("打开发布页", "Open releases", "リリースページを開く")
        } else {
            tr!("下载并更新重启", "Update and restart", "更新して再起動")
        };
        let install_enabled = self.update.install_enabled()
            || self.status.protected_login_copy
                && matches!(self.update, UpdateUiState::Available { .. });
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    self.update.check_enabled(),
                    egui::Button::new(tr!("检查更新", "Check for updates", "更新を確認")),
                )
                .clicked()
            {
                self.actions.push(SettingsAction::CheckUpdate);
            }
            if ui
                .add_enabled(install_enabled, egui::Button::new(install_label))
                .clicked()
            {
                self.actions.push(SettingsAction::InstallUpdate);
            }
        });
        if self.status.protected_login_copy {
            ui.label(tr!(
                "退出此后台实例，再打开平时使用的 Snug 程序进行更新。下次手动打开时会同步登录自启的副本。",
                "Exit this background instance and open your usual copy of Snug to update. The startup copy syncs the next time you open Snug manually.",
                "バックグラウンドの Snug を終了し、普段使っている Snug を起動して更新してください。手動起動時に自動起動用のコピーも同期されます。",
            ));
        }
    }

    fn page_about(&mut self, ui: &mut egui::Ui, cfg: &mut AppConfig) {
        self.update_controls(ui);

        ui.add_space(tokens::SPACE_M);
        if Self::labeled_checkbox(
            ui,
            &mut cfg.auto_check_updates,
            tr!(
                "启动时自动检查新版本",
                "Check for updates at startup",
                "起動時に更新を自動で確認"
            ),
            tr!(
                "自动下载前会先校对 SHA-256 校验和，确保更新包完整安全",
                "Snug verifies the update package using its SHA-256 checksum.",
                "更新パッケージの SHA-256 チェックサムを検証します。",
            ),
        ) {
            ui.ctx().request_repaint();
        }

        ui.separator();
        ui.label(
            egui::RichText::new(tr!("开源信息", "Open source", "オープンソース情報")).strong(),
        );
        ui.label(
            egui::RichText::new(tr!(
                    "• 本项目基于 MIT License 开源，参考 nicocart/snug-win 与 zephyr4123/snug",
                    "• MIT License. Based on nicocart/snug-win and zephyr4123/snug.",
                    "• MIT ライセンス。nicocart/snug-win と zephyr4123/snug を参考にしています。",
            ))
            .small()
            .weak(),
        );
        ui.label(
            egui::RichText::new(tr!(
                "• 虚拟屏组件源自 MolotovCherry/virtual-display-rs",
                "• Virtual display driver: MolotovCherry/virtual-display-rs",
                "• 仮想ディスプレイドライバー：MolotovCherry/virtual-display-rs",
            ))
                .small()
                .weak(),
        );
        ui.collapsing(
            tr!(
                "随附字体与图标许可",
                "Font and icon licenses",
                "フォントとアイコンのライセンス"
            ),
            |ui| {
            for (name, license) in [
                (
                    "Hack-Regular",
                    include_str!("../assets/fonts/licenses/Hack-Regular.txt"),
                ),
                (
                    "Ubuntu-Light",
                    include_str!("../assets/fonts/licenses/UFL.txt"),
                ),
                (
                    "Google Noto Emoji — copyright and attribution",
                    include_str!("../assets/fonts/licenses/Noto-Emoji-attribution.txt"),
                ),
                (
                    "Google Noto Emoji — SIL Open Font License 1.1",
                    include_str!("../assets/fonts/licenses/OFL.txt"),
                ),
                (
                    "emoji-icon-font",
                    include_str!("../assets/fonts/licenses/emoji-icon-font-mit-license.txt"),
                ),
                (
                    "egui-phosphor — MIT",
                    include_str!("../assets/fonts/licenses/egui-phosphor-MIT.txt"),
                ),
                (
                    "Phosphor Icons — MIT",
                    include_str!("../assets/fonts/licenses/Phosphor-Icons-MIT.txt"),
                ),
            ] {
                ui.label(egui::RichText::new(name).strong());
                egui::ScrollArea::vertical()
                    .max_height(140.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(egui::RichText::new(license).small().monospace())
                                .wrap(),
                        );
                    });
            }
            },
        );
        ui.add_space(tokens::SPACE_XS);
        if ui
            .button(tr!(
                "访问 GitHub 仓库主页",
                "View on GitHub",
                "GitHub で開く"
            ))
            .clicked()
        {
            self.actions.push(SettingsAction::OpenRepository);
        }
    }
}

#[cfg(test)]
fn test_frame(
    ctx: &egui::Context,
    mut input: egui::RawInput,
    draw: impl FnMut(&mut egui::Ui),
) -> egui::FullOutput {
    if let Some(rect) = input.screen_rect {
        let viewport = input.viewports.entry(input.viewport_id).or_default();
        viewport.inner_rect = Some(rect);
        viewport.outer_rect = Some(rect);
    }
    let mut output = ctx.run_ui(input, draw);
    // These interaction tests inspect shapes and responses without a renderer.
    output.textures_delta.clear();
    output
}

#[cfg(test)]
mod tests {

    #[test]
    fn desktop_screen_list_heading_is_aligned_with_its_actions() {
        let ctx = egui::Context::default();
        crate::embedded_fonts::install(&ctx).unwrap();
        crate::theme::apply(&ctx, false);
        let mut window = SettingsWindow::new();
        window.select_tab(SettingsTab::Screens);
        window.open();
        let mut cfg = standard().sanitize();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1080.0, 900.0));
        let mut output = egui::FullOutput::default();
        for _ in 0..3 {
            output = crate::settings::test_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    window.show_desktop(ui, &mut cfg);
                },
            );
        }
        let configured_heading = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text() == "已配置屏幕" => {
                Some(drawn_bounds(&shape.shape))
            }
            _ => None,
            })
            .expect("screen list has a distinct heading");
        let page_titles = output
            .shapes
            .iter()
            .filter(|shape| match &shape.shape {
            egui::Shape::Text(text) => {
                text.galley.text() == "屏幕" && drawn_bounds(&shape.shape).left() > 140.0
            }
            _ => false,
            })
            .count();
        assert_eq!(page_titles, 1, "the page title is not repeated in its list");
        for id in ["add-screen", "preview-screen"] {
            let button = ctx
                .read_response(egui::Id::unique(("settings", "desktop", id)))
                .expect("screen action is rendered")
                .rect;
            assert!(
                (configured_heading.center().y - button.center().y).abs() <= 2.0,
                "heading and action should share a center line: heading={configured_heading:?}, action={button:?}"
            );
        }
    }

    #[test]
    fn display_diagnostics_button_starts_capture_and_can_stop_it_before_saving() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut window = SettingsWindow::new();
        window.select_tab(SettingsTab::Diagnostics);
        window.open();
        let mut cfg = standard().sanitize();

        for (status, message, label, actions) in [
            (
                DisplayDiagnosticsStatus::Idle,
                "最多采集 120 秒",
                "采集显示诊断",
                vec![SettingsAction::StartDisplayDiagnostics],
            ),
            (
                DisplayDiagnosticsStatus::Capturing { automatic: false },
                "正在采集显示诊断",
                "停止并保存",
                vec![SettingsAction::StopDisplayDiagnostics],
            ),
            (
                DisplayDiagnosticsStatus::Capturing { automatic: true },
                "建屏失败，正在自动采集诊断",
                "停止并保存",
                vec![SettingsAction::StopDisplayDiagnostics],
            ),
            (
                DisplayDiagnosticsStatus::Saving,
                "正在保存显示诊断",
                "停止并保存",
                vec![],
            ),
            (
                DisplayDiagnosticsStatus::Saved {
                    file_name: "display-diagnostics.json".into(),
                    partial: true,
                },
                "部分数据未能采集",
                "采集显示诊断",
                vec![SettingsAction::StartDisplayDiagnostics],
            ),
            (
                DisplayDiagnosticsStatus::Failed("无法写入日志目录".into()),
                "无法写入日志目录",
                "采集显示诊断",
                vec![SettingsAction::StartDisplayDiagnostics],
            ),
        ] {
            let mut source = SettingsWindow::new();
            source.set_display_diagnostics_status(status);
            window.sync_runtime_from(&source);
            let output = settle_settings(&ctx, &mut window, &mut cfg);
            assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.text().contains(message))));
            click_settings_label(&ctx, &output, label, &mut window, &mut cfg);
            assert_eq!(window.take_actions(), actions);
        }
    }

    #[test]
    fn display_diagnostics_offers_manual_creation_after_automatic_retries_stop() {
        for (failure, message) in [
            (
                PhoneScreenErrorKind::NeverOnline,
                "虚拟屏未上线，已停止自动重试。",
            ),
            (
                PhoneScreenErrorKind::TargetInactive,
                "Windows 已识别虚拟屏，但尚未扩展桌面。已停止自动重试。",
            ),
            (
                PhoneScreenErrorKind::PhysicalDisplayLost,
                "原有实体屏已离开桌面。请确认连接和显示设置后手动重试。",
            ),
            (
                PhoneScreenErrorKind::PrimaryChanged,
                "主显示器已改变。请核对 Windows 主显示器设置后手动重试。",
            ),
            (
                PhoneScreenErrorKind::PhysicalIdentityUncertain,
                "无法确认原有实体屏的身份。请核对显示设置后手动重试。",
            ),
            (
                PhoneScreenErrorKind::SharedSource,
                "Windows 将手机屏与其他显示目标设为共享桌面源，已停止自动重试。可核对 Windows 显示设置后重试建屏。",
            ),
        ] {
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx, false);
            let mut window = SettingsWindow::new();
            window.select_tab(SettingsTab::Diagnostics);
            window.open();
            let mut cfg = standard().sanitize();

            window.set_status(StatusInfo {
                screen_failure: Some(failure),
                ..StatusInfo::default()
            });
            let output = settle_settings(&ctx, &mut window, &mut cfg);
            assert!(!output.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.text() == "重试建屏")));

            window.status.screen_retry_exhausted = true;
            let output = settle_settings(&ctx, &mut window, &mut cfg);
            assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.text() == message)));
            click_settings_label(&ctx, &output, "重试建屏", &mut window, &mut cfg);
            assert_eq!(
                window.take_actions(),
                vec![SettingsAction::RetryPhoneScreen(None)]
            );
        }
    }

    #[test]
    fn config_save_errors_survive_close_and_sync_between_windows() {
        let mut source = SettingsWindow::new();
        let mut other = SettingsWindow::new();
        source.set_config_save_error(Some("磁盘只读".into()));
        other.sync_runtime_from(&source);
        other.close();
        other.open();
        assert_eq!(other.config_save_error.as_deref(), Some("磁盘只读"));
        source.set_config_save_error(None);
        other.sync_runtime_from(&source);
        assert!(other.config_save_error.is_none());
    }

    #[test]
    fn config_save_error_retry_is_visible_on_both_surfaces_and_preserves_drafts() {
        for desktop in [false, true] {
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx, false);
            let mut window = SettingsWindow::new();
            window.select_tab(SettingsTab::Home);
            window.open();
            window.last_hint = change_hint(ChangeImpact::Screens);
            window.set_config_save_error(Some("磁盘只读".into()));
            let mut cfg = standard().sanitize();
            let before = cfg.clone();
            let id = cfg.effective_screens()[0].id.clone();
            window.resolution_drafts.insert(
                id.clone(),
                ResolutionDraft::from_resolution(ScreenResolution {
                    width: 800,
                    height: 600,
                }),
            );
            let mut frame = |window: &mut SettingsWindow, events| {
                crate::settings::test_frame(
                    &ctx,
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(if desktop { 720.0 } else { 400.0 }, 1800.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        if desktop {
                            window.show_desktop(ui, &mut cfg);
                        } else {
                            window.show(ui, &mut cfg);
                        }
                    },
                )
            };
            let mut output = frame(&mut window, Vec::new());
            for _ in 0..2 {
                output = frame(&mut window, Vec::new());
            }
            assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.text().contains("配置保存失败：磁盘只读"))));
            assert!(!output.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.text().contains("设置已保存"))));
            let target = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == "重试保存" => {
                        Some(drawn_bounds(&shape.shape).center())
                    }
                    _ => None,
                })
                .expect("save retry must be visible");
            for pressed in [true, false] {
                frame(
                    &mut window,
                    vec![
                        egui::Event::PointerMoved(target),
                        egui::Event::PointerButton {
                            pos: target,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
            assert_eq!(window.take_actions(), vec![SettingsAction::RetrySaveConfig]);
            window.set_config_save_error(None);
            let output = frame(&mut window, Vec::new());
            assert!(!output.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.text().contains("配置保存失败")
                    || text.galley.text() == "重试保存")));
            assert_eq!(cfg, before);
            assert_eq!(
                window.resolution_drafts[&id].resolution(),
                Some(ScreenResolution {
                    width: 800,
                    height: 600
                })
            );
        }
    }

    #[test]
    fn committed_screen_edits_refresh_the_other_views_draft() {
        let before = standard().sanitize();
        let mut after = before.clone();
        let screens = after.screens.as_mut().unwrap();
        let original = screens.first_mut().unwrap();
        let id = original.id.clone();
        let mut desktop = SettingsWindow::new();
        desktop.screen_detail = Some(id.clone());
        desktop.screen_name_draft = original.name.clone();
        desktop
            .resolution_drafts
            .insert(id.clone(), ResolutionDraft::from_screen(original));

        original.name = "桌面修改后的名称".into();
        original.resolution = Some(ScreenResolution {
            width: 1080,
            height: 1900,
        });
        desktop.sync_committed_screens(&before, &after);

        assert_eq!(desktop.screen_name_draft, "桌面修改后的名称");
        assert!(!desktop.resolution_drafts.contains_key(&id));
    }
    fn settle_settings(
        ctx: &egui::Context,
        window: &mut SettingsWindow,
        cfg: &mut AppConfig,
    ) -> egui::FullOutput {
        let mut output = egui::FullOutput::default();
        for _ in 0..3 {
            output = crate::settings::test_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400.0, 1800.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    window.show(ui, cfg);
                },
            );
        }
        output
    }

    #[test]
    fn fused_settings_show_three_classes_and_reach_each_with_real_buttons() {
        assert_eq!(
            SettingsTab::ALL.as_slice(),
            [
                SettingsTab::Screens,
                SettingsTab::Gestures,
                SettingsTab::Home
            ]
            .as_slice()
        );
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut window = SettingsWindow::new();
        window.open();
        assert_eq!(window.tab(), SettingsTab::Screens);
        let mut cfg = standard().sanitize();
        let before = cfg.clone();
        let mut output = settle_settings(&ctx, &mut window, &mut cfg);
        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text().contains("Snug 手机屏"))));
        for (label, tab) in [
            ("交互", SettingsTab::Gestures),
            ("通用", SettingsTab::Home),
            ("屏幕", SettingsTab::Screens),
        ] {
            click_settings_label(&ctx, &output, label, &mut window, &mut cfg);
            output = settle_settings(&ctx, &mut window, &mut cfg);
            assert_eq!(window.tab(), tab);
        }
        assert_eq!(
            cfg, before,
            "navigation alone must not rewrite configuration"
        );
    }

    #[test]
    fn touch_settings_keep_common_screen_actions_visible_and_stateful() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut window = SettingsWindow::new();
        window.open();
        let mut cfg = standard().sanitize();
        let screen = cfg.effective_screens()[0].clone();
        window.status = StatusInfo {
            status_summary: "远程中 · iPhone 17 Pro Max".into(),
            watched_screen: Some(screen.id.clone()),
            ..StatusInfo::default()
        };

        let output = settle_settings(&ctx, &mut window, &mut cfg);
        for label in ["远程中 · iPhone 17 Pro Max", "正在看", "屏幕列表", "启用"] {
            assert!(
                output.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.text().contains(label))),
                "screen list exposes {label}"
            );
        }
        assert!(cfg.effective_screens()[0].enabled);
        click_settings_label(&ctx, &output, "启用", &mut window, &mut cfg);
        assert!(!cfg.effective_screens()[0].enabled);
    }

    #[test]
    fn narrow_screen_rows_keep_short_names_and_resolutions_visible() {
        let mut cfg = standard().sanitize();
        let mut screens = cfg.effective_screens();
        let mut second = screens[0].clone();
        second.id = "tablet".into();
        second.name = "外出办公时使用的平板电脑横屏".repeat(3);
        second.device.kind = snug_core::DeviceKind::Tablet;
        second.display_name = Some("My-Travel-Pad".into());
        second.resolution = Some(ScreenResolution {
            width: 2048,
            height: 1536,
        });
        screens.push(second);
        cfg.screens = Some(screens);
        let mut window = SettingsWindow::new();
        window.open();
        let output = draw_settings_at(320.0, &mut window, &mut cfg);
        for (name, kind, resolution) in [
            ("snug1", "手机", "1080 × 1920"),
            ("My-Travel-Pad", "平板", "2048 × 1536"),
        ] {
            assert!(
                output.shapes.iter().any(|shape| matches!(&shape.shape,
                    egui::Shape::Text(text) if text.galley.text().starts_with(name)
                        && text.galley.text().contains(kind)
                        && text.galley.text().contains(resolution)
                        && !text.galley.elided
                        && shape.clip_rect.expand(1.0).contains_rect(drawn_bounds(&shape.shape))
                )),
                "screen details must be fully visible for {name}"
            );
        }
        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text().starts_with("外出办公")
                && text.galley.elided && text.galley.rows.len() == 1
        )));
    }

    #[test]
    fn touch_interaction_groups_zoom_with_touch_controls_and_hides_windows_extras() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut window = SettingsWindow::new();
        window.open();
        window.select_tab(SettingsTab::Gestures);
        let mut cfg = standard().sanitize();
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        for label in ["触控手势", "显示截图按钮", "字号放大", "手机", "平板"] {
            assert!(
                output.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.text().contains(label))),
                "common touch control {label} remains on the interaction page"
            );
        }
        assert!(!output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text().contains("UU 注入的触控事件"))));

        let _ = click_settings_label(&ctx, &output, "Windows 专属手势选项", &mut window, &mut cfg);
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text().contains("UU 注入的触控事件"))));
    }

    #[test]
    fn general_page_keeps_windows_remote_integrations_collapsed_until_requested() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut window = SettingsWindow::new();
        window.open();
        window.select_tab(SettingsTab::Home);
        let mut cfg = standard().sanitize();
        cfg.crossdesk_enabled = true;
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text() == "启动")));
        assert!(!output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text().contains("启用 CrossDesk"))));

        let _ = click_settings_label(&ctx, &output, "Windows 专属远控", &mut window, &mut cfg);
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        for label in [
            "UU 切后台时保留屏幕",
            "启用 CrossDesk（实验性）",
            "重启 CrossDesk 被控端",
            "启用 RustDesk（实验性）",
            "启用连连控（实验性）",
            "启用向日葵（实验性）",
        ] {
            assert!(
                output.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.text().contains(label))),
                "Windows remote integration {label} stays available when expanded"
            );
        }
    }

    #[test]
    fn windows_primary_selector_applies_and_clears_the_requested_screen() {
        for desktop in [false, true] {
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx, desktop);
            ctx.style_mut_of(ctx.theme(), |style| style.animation_time = 0.0);
            let mut window = SettingsWindow::new();
            window.open();
            let mut cfg = standard().sanitize();
            let before = cfg.clone();
            let screen = cfg.effective_screens().remove(0);
            let option = format!("{} · {}", screen.effective_display_name(), screen.name);
            window.status.windows_primary_status = Some("当前驱动无法确认目标屏幕".into());
            let width = if desktop { 760.0 } else { 320.0 };
            let mut frame = |cfg: &mut AppConfig, events| {
                crate::settings::test_frame(
                    &ctx,
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, 1800.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        if desktop {
                            window.show_desktop(ui, cfg);
                        } else {
                            window.show(ui, cfg);
                        }
                    },
                )
            };
            let _ = frame(&mut cfg, Vec::new());
            let output = frame(&mut cfg, Vec::new());
            if desktop {
                assert!(
                    output.shapes.iter().any(|shape| matches!(&shape.shape,
                        egui::Shape::Text(t) if t.galley.text() == "当前驱动无法确认目标屏幕")),
                    "Windows primary status remains visible while its controls are collapsed"
                );
            }
            let pos = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(t) if t.galley.text() == "Windows 专属显示行为" => {
                        Some(drawn_bounds(&shape.shape).center())
                    }
                    _ => None,
                })
                .expect("Windows-specific controls start collapsed");
            for pressed in [true, false] {
                let _ = frame(
                    &mut cfg,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
            for (text, expected) in [
                ("不指定", None),
                (option.as_str(), Some(screen.id.as_str())),
                (option.as_str(), Some(screen.id.as_str())),
                ("不指定", None),
            ] {
                let _ = frame(&mut cfg, Vec::new());
                let output = frame(&mut cfg, Vec::new());
                assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
                    egui::Shape::Text(t) if t.galley.text() == "当前驱动无法确认目标屏幕")));
                let pos = output
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Text(t) if t.galley.text() == text => {
                            Some(drawn_bounds(&shape.shape).center())
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("missing {text} at {width} points"));
                for pressed in [true, false] {
                    let _ = frame(
                        &mut cfg,
                        vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                    );
                }
                assert_eq!(cfg.windows_primary_screen.as_deref(), expected);
                if expected.is_some() {
                    assert_eq!(classify_change(&before, &cfg), ChangeImpact::Screens);
                }
            }
            assert_eq!(cfg, before);
        }
    }

    #[test]
    fn narrow_screen_list_precedes_collapsed_windows_specific_controls() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        ctx.style_mut_of(ctx.theme(), |style| style.animation_time = 0.0);
        let mut window = SettingsWindow::new();
        window.open();
        let mut cfg = standard().sanitize();
        let before = cfg.clone();
        let mut frame = |events: Vec<egui::Event>| {
            crate::settings::test_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(320.0, 1200.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    window.show(ui, &mut cfg);
                },
            )
        };
        let mut output = egui::FullOutput::default();
        for _ in 0..3 {
            output = frame(Vec::new());
        }
        let position = |output: &egui::FullOutput, label: &str| {
            output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(drawn_bounds(&shape.shape).center())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing visible {label}"))
        };
        assert!(position(&output, "Snug 手机屏").y < position(&output, "Windows 专属显示行为").y);
        assert!(!output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text() == "Windows 系统主屏")));
        assert!(!output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text() == "同时显示已启用的屏幕")));
        let fold = position(&output, "Windows 专属显示行为");
        for pressed in [true, false] {
            let _ = frame(vec![
                egui::Event::PointerMoved(fold),
                egui::Event::PointerButton {
                    pos: fold,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        for _ in 0..2 {
            output = frame(Vec::new());
        }
        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text() == "Windows 系统主屏")));
        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text() == "同时显示已启用的屏幕")));
        drop(frame);
        assert_eq!(
            cfg, before,
            "expanding the advanced section must be read-only"
        );
    }

    #[test]
    fn changing_tablet_zoom_keeps_the_phone_setting_on_both_surfaces() {
        for desktop in [true, false] {
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx, desktop);
            ctx.style_mut_of(ctx.theme(), |style| style.animation_time = 0.0);
            let mut window = SettingsWindow::new();
            window.open();
            window.select_tab(if desktop {
                SettingsTab::Home
            } else {
                SettingsTab::Gestures
            });
            let mut cfg = standard().sanitize();
            let before = cfg.clone();
            let width = if desktop { 760.0 } else { 320.0 };
            let mut frame = |cfg: &mut AppConfig, events| {
                crate::settings::test_frame(
                    &ctx,
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, 1800.0),
                        )),
                events,
                ..Default::default()
                    },
                    |ui| {
                        if desktop {
                            window.show_desktop(ui, cfg);
                        } else {
                            window.show(ui, cfg);
                        }
                    },
                )
            };
            if desktop {
                for (label, index) in [(zoom_label(0), 0), (zoom_label(1), 0)] {
                    let _ = frame(&mut cfg, Vec::new());
                    let output = frame(&mut cfg, Vec::new());
                    let position = output
                        .shapes
                        .iter()
                        .filter_map(|shape| match &shape.shape {
                            egui::Shape::Text(text) if text.galley.text() == label => {
                                Some(drawn_bounds(&shape.shape).center())
                            }
                        _ => None,
                        })
                        .nth(index)
                        .unwrap_or_else(|| panic!("missing {label} on {width}-point surface"));
                    for pressed in [true, false] {
                        let _ = frame(
                            &mut cfg,
                            vec![
                                egui::Event::PointerMoved(position),
                                egui::Event::PointerButton {
                                    pos: position,
                                    button: egui::PointerButton::Primary,
                                    pressed,
                                    modifiers: egui::Modifiers::NONE,
                                },
                            ],
                        );
                    }
                }
            } else {
                let _ = frame(&mut cfg, Vec::new());
                let _ = frame(&mut cfg, Vec::new());
                let target = ctx
                    .read_response(touch_zoom_control_id("tablet", "plus"))
                    .expect("tablet zoom increase button stays reachable")
                    .rect
                    .center();
                for pressed in [true, false] {
                    let _ = frame(
                        &mut cfg,
                        vec![
                            egui::Event::PointerMoved(target),
                            egui::Event::PointerButton {
                                pos: target,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                    );
                }
            }
            assert_eq!((cfg.zoom_steps, cfg.tablet_zoom_steps), (2, 1));
            assert_eq!(
                classify_change(&before, &cfg),
                ChangeImpact::RebuildPhoneScreen
            );
        }
    }

    #[test]
    fn touch_zoom_icons_step_independently_and_ignore_disabled_bounds() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut window = SettingsWindow::new();
        window.open();
        window.select_tab(SettingsTab::Gestures);
        let mut cfg = standard().sanitize();
        cfg.zoom_steps = 0;
        cfg.tablet_zoom_steps = 4;
        let mut output = settle_settings(&ctx, &mut window, &mut cfg);

        for id in [
            touch_zoom_control_id("phone", "minus"),
            touch_zoom_control_id("phone", "plus"),
            touch_zoom_control_id("tablet", "minus"),
            touch_zoom_control_id("tablet", "plus"),
        ] {
            assert_eq!(
                ctx.read_response(id)
                    .expect("zoom control is rendered")
                    .rect
                    .size(),
                egui::vec2(tokens::BUTTON_HEIGHT, tokens::BUTTON_HEIGHT),
            );
        }

        for (device, direction, expected) in
            [("phone", "minus", (0, 4)), ("tablet", "plus", (0, 4))]
        {
            click_settings_id(
                &ctx,
                &output,
                touch_zoom_control_id(device, direction),
                &mut window,
                &mut cfg,
            );
            assert_eq!((cfg.zoom_steps, cfg.tablet_zoom_steps), expected);
            output = settle_settings(&ctx, &mut window, &mut cfg);
        }

        click_settings_id(
            &ctx,
            &output,
            touch_zoom_control_id("phone", "plus"),
            &mut window,
            &mut cfg,
        );
        assert_eq!((cfg.zoom_steps, cfg.tablet_zoom_steps), (1, 4));
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_id(
            &ctx,
            &output,
            touch_zoom_control_id("tablet", "minus"),
            &mut window,
            &mut cfg,
        );
        assert_eq!((cfg.zoom_steps, cfg.tablet_zoom_steps), (1, 3));
    }

    #[test]
    fn desktop_and_touch_language_picker_only_changes_the_language() {
        for desktop in [true, false] {
            let ctx = egui::Context::default();
            crate::embedded_fonts::install(&ctx).unwrap();
            crate::theme::apply(&ctx, false);
            ctx.style_mut_of(ctx.theme(), |style| style.animation_time = 0.0);
            let width = if desktop { 760.0 } else { 320.0 };
            let mut cfg = standard().sanitize();
            cfg.language = Language::English;
            let mut window = SettingsWindow::new();
            window.open();
            window.select_tab(SettingsTab::Home);
            let mut changed = None;
            let mut frame = |cfg: &mut AppConfig, events| {
                snug_core::i18n::with_language(cfg.language, || {
                    crate::settings::test_frame(
                        &ctx,
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(width, 760.0),
                            )),
                            events,
                            ..Default::default()
                        },
                        |ui| {
                            if let SettingsOutcome::Changed(before) =
                                window.show_on_surface(ui, cfg, desktop)
                            {
                                changed = Some(*before);
                            }
                        },
                    )
                })
            };
            let before = cfg.clone();
            for label in ["English", "日本語", "言語"] {
                frame(&mut cfg, vec![]);
                let output = frame(&mut cfg, vec![]);
                let pos = output
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        let rect = drawn_bounds(&shape.shape);
                        shape.clip_rect.contains_rect(rect).then_some(rect.center())
                    }
                    _ => None,
                    })
                    .unwrap_or_else(|| panic!("missing {label} on {width}-point screen"));
                if label == "言語" {
                    break;
                }
                for pressed in [true, false] {
                    frame(
                        &mut cfg,
                        vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                    );
                }
            }
            assert_eq!(changed.as_ref(), Some(&before));
            assert_eq!(classify_change(&before, &cfg), ChangeImpact::None);
            let mut expected = before;
            expected.language = Language::Japanese;
            assert_eq!(cfg, expected);
        }
    }

    #[test]
    fn switching_languages_keeps_the_default_screen_name_out_of_the_edit_buffer() {
        let mut cfg = standard().sanitize();
        let mut window = SettingsWindow::new();
        window.open_screen_detail(&cfg.effective_screens()[0], false);
        let before = cfg.clone();
        for language in [Language::English, Language::Japanese] {
            snug_core::i18n::with_language(language, || {
                let output = draw_settings_at(320.0, &mut window, &mut cfg);
                let name = screen_name(snug_core::PHONE_SCREEN_NAME);
                assert!(
                    output
                        .shapes
                        .iter()
                        .filter(|shape| matches!(&shape.shape,
                    egui::Shape::Text(text) if text.galley.text() == name
                        ))
                        .count()
                        >= 2,
                    "both the heading and hint should show {name}"
                );
                assert!(!output.shapes.iter().any(|shape| matches!(&shape.shape,
                    egui::Shape::Text(text) if text.galley.text() == snug_core::PHONE_SCREEN_NAME
                )));
                assert!(window.screen_name_draft.is_empty());
                assert_eq!(cfg, before);
            });
        }
        window.screen_name_draft = "手动编辑 My phone".into();
        snug_core::i18n::with_language(Language::Japanese, || {
            draw_settings_at(320.0, &mut window, &mut cfg);
        });
        assert_eq!(window.screen_name_draft, "手动编辑 My phone");
        assert_eq!(cfg, before);
    }

    #[test]
    fn opening_diagnostics_scrolls_to_that_section_but_general_starts_at_top() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        ctx.style_mut_of(ctx.theme(), |style| style.animation_time = 0.0);
        let mut window = SettingsWindow::new();
        window.open();
        window.select_tab(SettingsTab::Home);
        let mut cfg = standard().sanitize();
        let render = |window: &mut SettingsWindow, cfg: &mut AppConfig| {
            let mut output = egui::FullOutput::default();
            for _ in 0..4 {
                output = crate::settings::test_frame(
                    &ctx,
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(400.0, 760.0),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        window.show(ui, cfg);
                    },
                );
            }
            output
        };

        let output = render(&mut window, &mut cfg);
        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text() == "外观")));
        assert!(!output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text() == "虚拟屏组件")));

        window.select_tab(SettingsTab::Diagnostics);
        let output = render(&mut window, &mut cfg);
        assert!(
            output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text() == "虚拟屏组件")),
            "diagnostics preview opens with its section in view"
        );
        assert!(
            output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text() == "采集显示诊断")),
            "diagnostic capture action is visible without manual scrolling"
        );
    }

    #[test]
    fn fused_screen_detail_requires_confirmation_before_deleting() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut cfg = standard().sanitize();
        let before = cfg.clone();
        let mut window = SettingsWindow::new();
        window.open();
        window.select_tab(SettingsTab::Screens);
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(&ctx, &output, "Snug 手机屏", &mut window, &mut cfg);
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(&ctx, &output, "删除这块屏", &mut window, &mut cfg);
        assert_eq!(
            cfg, before,
            "opening delete confirmation must not remove a screen"
        );
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(&ctx, &output, "取消删除", &mut window, &mut cfg);
        assert_eq!(cfg, before);
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(&ctx, &output, "删除这块屏", &mut window, &mut cfg);
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(&ctx, &output, "确认删除", &mut window, &mut cfg);
        assert!(cfg.effective_screens().is_empty());
        assert!(window.is_open(), "deletion returns to the screen list");
    }

    #[test]
    fn desktop_and_narrow_phone_apply_the_preview_only_after_confirmation() {
        for desktop in [false, true] {
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx, false);
            ctx.style_mut_of(ctx.theme(), |style| style.animation_time = 0.0);
            let width = if desktop { 760.0 } else { 320.0 };
            let mut cfg = standard().sanitize();
            let before = cfg.clone();
            let mut window = SettingsWindow::new();
            window.open();
            window.screen_detail = Some(cfg.effective_screens()[0].id.clone());
            let mut frame = |cfg: &mut AppConfig, events: Vec<egui::Event>| {
                crate::settings::test_frame(
                    &ctx,
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, 1800.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        if desktop {
                            window.show_desktop(ui, cfg);
                        } else {
                            window.show(ui, cfg);
                        }
                    },
                )
            };
            let mut click = |cfg: &mut AppConfig, label: &str| {
                let _ = frame(cfg, vec![]);
                let mut output = frame(cfg, vec![]);
                let visible_position = |output: &egui::FullOutput| {
                    output.shapes.iter().find_map(|shape| match &shape.shape {
                    egui::Shape::Text(t) if t.galley.text() == label => {
                        let center = drawn_bounds(&shape.shape).center();
                        shape.clip_rect.contains(center).then_some(center)
                    }
                    _ => None,
                    })
                };
                if !desktop && visible_position(&output).is_none() {
                    let pointer = egui::pos2(width / 2.0, 1600.0);
                    for _ in 0..8 {
                        let _ = frame(cfg, vec![egui::Event::PointerMoved(pointer)]);
                        let _ = frame(
                            cfg,
                            vec![egui::Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: egui::vec2(0.0, -600.0),
                            phase: egui::TouchPhase::Move,
                            source: egui::MouseWheelSource::Wheel,
                            modifiers: egui::Modifiers::NONE,
                            }],
                        );
                        output = frame(cfg, vec![]);
                        if visible_position(&output).is_some() {
                            break;
                        }
                    }
                }
                let overflow = output
                    .shapes
                    .iter()
                    .map(|shape| {
                        drawn_bounds(&shape.shape)
                            .intersect(shape.clip_rect)
                            .right()
                    })
                    .fold(0.0_f32, f32::max);
                assert!(
                    overflow <= width + 1.0,
                    "{label} drew to {overflow} at {width}"
                );
                let pos = visible_position(&output).unwrap_or_else(|| {
                    panic!(
                        "missing visible {label} on {}-point surface; rendered: {:?}",
                        width,
                        output
                            .shapes
                            .iter()
                            .filter_map(|shape| match &shape.shape {
                                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                                _ => None,
                            })
                            .collect::<Vec<_>>()
                    )
                });
                for pressed in [true, false] {
                    let _ = frame(
                        cfg,
                        vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                    );
                }
            };
            click(&mut cfg, "调整清晰度");
            click(&mut cfg, "横屏");
            click(&mut cfg, "最清晰 · 2346 × 1320（按机型）");
            click(&mut cfg, "竖屏");
            click(&mut cfg, "横屏");
            assert_eq!(
                cfg, before,
                "preview must keep the active display untouched"
            );
            click(&mut cfg, "应用分辨率");
            let screen = cfg.effective_screens().remove(0);
            assert_eq!(
                screen.applied_resolution(),
                ScreenResolution {
                    width: 2346,
                    height: 1320
                }
            );
            assert_eq!(screen.alternate_resolution, Some(ScreenResolution::DEFAULT));
            click(&mut cfg, "竖屏");
            click(&mut cfg, "应用分辨率");
            assert_eq!(
                cfg.effective_screens()[0].applied_resolution(),
                ScreenResolution::DEFAULT
            );
        }
    }

    #[test]
    fn desktop_and_phone_can_pick_a_brand_change_model_and_add_its_other_direction() {
        for desktop in [true, false] {
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx, desktop);
            ctx.style_mut_of(ctx.theme(), |style| style.animation_time = 0.0);
            let width = if desktop { 760.0 } else { 320.0 };
            let mut cfg = standard().sanitize();
            let mut window = SettingsWindow::new();
            window.open();
            let chosen_size = ScreenResolution {
                width: 1120,
                height: 2016,
            };
            window.new_screen_resolution = ResolutionDraft::from_resolution(chosen_size);
            let mut frame = |cfg: &mut AppConfig, events| {
                crate::settings::test_frame(
                    &ctx,
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, 1900.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        if desktop {
                            window.show_desktop(ui, cfg);
                        } else {
                            window.show(ui, cfg);
                        }
                    },
                )
            };
            let mut click = |cfg: &mut AppConfig, label: &str| {
                let _ = frame(cfg, vec![]);
                let mut output = frame(cfg, vec![]);
                let visible =
                    |output: &egui::FullOutput| {
                    output.shapes.iter().any(|shape| matches!(
                        &shape.shape,
                        egui::Shape::Text(text)
                            if text.galley.text() == label
                                && shape.clip_rect.contains(drawn_bounds(&shape.shape).center())
                    ))
                };
                if !desktop && label != "添加屏幕" && !visible(&output) {
                    let pointer = egui::pos2(width / 2.0, 1600.0);
                    for _ in 0..8 {
                        let _ = frame(cfg, vec![egui::Event::PointerMoved(pointer)]);
                        let _ = frame(
                            cfg,
                            vec![egui::Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: egui::vec2(0.0, -600.0),
                            phase: egui::TouchPhase::Move,
                            source: egui::MouseWheelSource::Wheel,
                            modifiers: egui::Modifiers::NONE,
                            }],
                        );
                        output = frame(cfg, vec![]);
                        if visible(&output) {
                            break;
                        }
                    }
                }
                let pos = if label == "添加屏幕" {
                    let surface = if desktop { "desktop" } else { "mobile" };
                    ctx.read_response(egui::Id::unique(("settings", surface, "add-screen")))
                        .unwrap_or_else(|| panic!("missing {label} on {width}-point screen"))
                        .rect
                        .center()
                } else {
                    output
                        .shapes
                        .iter()
                        .rev()
                        .find_map(|shape| match &shape.shape {
                            egui::Shape::Text(t) if t.galley.text() == label => {
                                Some(drawn_bounds(&shape.shape).center())
                            }
                            _ => None,
                        })
                        .unwrap_or_else(|| {
                            panic!(
                                "missing {label} on {width}-point screen; visible labels: {:?}",
                                output
                                    .shapes
                                    .iter()
                                    .filter_map(|shape| match &shape.shape {
                                        egui::Shape::Text(text) =>
                                            Some(text.galley.text().to_owned()),
                        _ => None,
                                    })
                                    .collect::<Vec<_>>()
                            )
                        })
                };
                assert!(pos.x >= 0.0 && pos.x < width);
                for pressed in [true, false] {
                    let _ = frame(
                        cfg,
                        vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                    );
                }
            };
            for label in [
                "添加屏幕",
                "机型 · 自定义",
                "Apple",
                "华为",
                "选择型号",
                "Pura X View",
                "确认添加",
            ] {
                click(&mut cfg, label);
            }
            let screens = cfg.effective_screens();
            assert_eq!(screens.len(), 2);
            let id = screens[1].id.clone();
            assert_eq!(screens[1].device.model.as_deref(), Some("华为 Pura X View"));
            assert_eq!(screens[1].applied_resolution(), chosen_size);
            click(&mut cfg, &screens[1].name);
            for label in [
                "机型 · 华为 Pura X View",
                "华为",
                "Apple",
                "选择型号",
                "iPhone Duo 内屏",
            ] {
                click(&mut cfg, label);
            }
            let selected = AppConfig::from_json_or_default(&cfg.to_json()).effective_screens();
            assert_eq!(
                selected[1].device.model.as_deref(),
                Some("Apple iPhone Duo 内屏")
            );
            assert_eq!(selected[1].resolution, screens[1].resolution);
            let before = cfg.clone();
            click(&mut cfg, "填入机型建议 · 1878 × 2670");
            assert_eq!(cfg, before, "filling the suggestion only edits the draft");
            click(&mut cfg, "应用分辨率");
            click(&mut cfg, "添加同设备横屏");
            let saved = AppConfig::from_json_or_default(&cfg.to_json()).effective_screens();
            assert_eq!(saved.len(), 3);
            assert_eq!(saved[1].id, id);
            assert_ne!(saved[1].id, saved[2].id);
            assert_eq!(
                saved[1].device.model.as_deref(),
                Some("Apple iPhone Duo 内屏")
            );
            assert_eq!(saved[1].device, saved[2].device);
            assert_eq!(
                saved[1].applied_resolution(),
                ScreenResolution {
                    width: 1878,
                    height: 2670
                }
            );
            assert_eq!(
                saved[2].applied_resolution(),
                ScreenResolution {
                    width: 2670,
                    height: 1878
                }
            );
            click(&mut cfg, "添加同设备横屏");
            assert_eq!(cfg.effective_screens().len(), 3);

            // The other direction has its own saved size. Select it as a draft, then
            // change the model again without replacing either size or that draft.
            let other = ScreenResolution {
                width: 2000,
                height: 1200,
            };
            cfg.screens.as_mut().unwrap()[1].alternate_resolution = Some(other);
            click(&mut cfg, "调整清晰度");
            click(&mut cfg, "横屏");
            click(&mut cfg, "iPhone Duo 内屏");
            click(&mut cfg, "iPhone Duo 外屏");
            let selected = AppConfig::from_json_or_default(&cfg.to_json()).effective_screens();
            assert_eq!(
                selected[1].device.model.as_deref(),
                Some("Apple iPhone Duo 外屏")
            );
            assert_eq!(selected[1].resolution, saved[1].resolution);
            assert_eq!(selected[1].alternate_resolution, Some(other));
            click(&mut cfg, "应用分辨率");
            assert_eq!(cfg.effective_screens()[1].resolution, Some(other));
            assert_eq!(
                cfg.effective_screens()[1].alternate_resolution,
                saved[1].resolution
            );
        }
    }

    #[test]
    fn applying_one_direction_keeps_the_other_draft_until_undo() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        ctx.style_mut_of(ctx.theme(), |style| style.animation_time = 0.0);
        let mut cfg = standard().sanitize();
        let before = cfg.clone();
        let screen = &before.effective_screens()[0];
        let mut window = SettingsWindow::new();
        window.open_screen_detail(screen, true);
        let pending = ScreenResolution {
            width: 1440,
            height: 2560,
        };
        let mut draft = ResolutionDraft::from_resolution(pending);
        draft.custom = true;
        window.resolution_drafts.insert(screen.id.clone(), draft);
        for label in ["调整清晰度", "横屏", "应用分辨率"] {
            let output = settle_settings(&ctx, &mut window, &mut cfg);
            click_settings_label(&ctx, &output, label, &mut window, &mut cfg);
        }
        window.sync_committed_screens(&before, &cfg);
        let applied = cfg.effective_screens().remove(0);
        assert_eq!(
            applied.applied_resolution(),
            ScreenResolution::DEFAULT.rotated()
        );
        assert_eq!(
            applied.alternate_resolution,
            Some(ScreenResolution::DEFAULT)
        );
        assert_eq!(
            window.resolution_drafts[&screen.id].pending_other(&applied),
            Some(pending)
        );
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(&ctx, &output, "竖屏", &mut window, &mut cfg);
        let draft = &window.resolution_drafts[&screen.id];
        assert!(draft.custom);
        assert_eq!(draft.resolution(), Some(pending));
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_id(
            &ctx,
            &output,
            egui::Id::unique(("settings", "mobile", "resolution-undo", screen.id.as_str())),
            &mut window,
            &mut cfg,
        );
        assert!(!window.resolution_drafts[&screen.id].has_pending_changes(&applied));
        assert_eq!(cfg.effective_screens()[0], applied);
    }

    #[test]
    fn changing_model_in_another_view_preserves_unfinished_custom_input() {
        let before = standard().sanitize();
        let screen = &before.effective_screens()[0];
        let after = before.with_screen_updated(&screen.id, |mut screen| {
            screen.device.model = None;
            screen
        });
        let mut window = SettingsWindow::new();
        let mut draft = ResolutionDraft::from_screen(screen);
        draft.custom = true;
        draft.width.clear();
        draft.fit_remote = Some(snug_core::remote_viewport::FitRemote::RustDesk);
        window
            .resolution_drafts
            .insert(screen.id.clone(), draft.clone());
        window.sync_committed_screens(&before, &after);
        assert!(window.resolution_drafts.get(&screen.id) == Some(&draft));
    }

    #[test]
    fn fused_screen_detail_keeps_resolution_drafts_until_apply() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut cfg = standard().sanitize();
        cfg.screens.as_mut().unwrap()[0].resolution = Some(ScreenResolution {
            width: 720,
            height: 1280,
        });
        let screen_id = cfg.effective_screens()[0].id.clone();
        let before = cfg.clone();
        let mut window = SettingsWindow::new();
        window.open();
        window.select_tab(SettingsTab::Screens);
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(&ctx, &output, "Snug 手机屏", &mut window, &mut cfg);
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        let output = click_settings_id(
            &ctx,
            &output,
            egui::Id::unique((
                "settings",
                "mobile",
                "resolution-default",
                screen_id.as_str(),
            )),
            &mut window,
            &mut cfg,
        );
        assert_eq!(cfg, before);
        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text().contains("默认分辨率已载入草稿"))));
        let output = click_settings_id(
            &ctx,
            &output,
            egui::Id::unique(("settings", "mobile", "back")),
            &mut window,
            &mut cfg,
        );
        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text() == "待应用")));
        assert!(
            window.resolution_drafts[&screen_id].differs_from_screen(&cfg.effective_screens()[0])
        );
        click_settings_label(&ctx, &output, "Snug 手机屏", &mut window, &mut cfg);
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(&ctx, &output, "应用分辨率", &mut window, &mut cfg);
        assert_eq!(
            cfg.effective_screens()[0].resolution,
            Some(ScreenResolution::DEFAULT)
        );
        assert_eq!(window.last_hint, change_hint(ChangeImpact::Screens));
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_id(
            &ctx,
            &output,
            egui::Id::unique(("settings", "mobile", "back")),
            &mut window,
            &mut cfg,
        );
        assert_eq!(window.last_hint, None);
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text() == "Snug 手机屏")));
    }

    #[test]
    fn fused_legacy_routes_keep_driver_and_update_actions_reachable() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        ctx.style_mut_of(ctx.theme(), |style| style.animation_time = 0.0);
        let mut cfg = standard().sanitize();
        let mut window = SettingsWindow::new();
        window.select_tab(SettingsTab::from_index(2));
        window.open();
        window.status.driver_health = Some(snug_win::driver_health::DriverHealth {
            installed: true,
            version: Some("0.4.0.13".into()),
            started: Some(true),
            problem_code: None,
            access: snug_win::driver_health::PipeAccess::Direct(snug_win::VddProtocol::V2),
        });
        window.logs = "驱动诊断：0.4.0.13".into();
        assert_eq!(window.tab(), SettingsTab::Home);
        assert!(window.needs_logs());
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text() == "已检测到，可尝试连接")));
        assert!(!output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text().contains("0.4.0.13"))));
        click_settings_label(&ctx, &output, "重试驱动连接", &mut window, &mut cfg);
        assert_eq!(
            window.take_actions(),
            vec![SettingsAction::RetryDriverConnection]
        );
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(&ctx, &output, "安装 / 修复驱动", &mut window, &mut cfg);
        assert_eq!(window.take_actions(), vec![SettingsAction::InstallDriver]);
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(&ctx, &output, "打开日志目录", &mut window, &mut cfg);
        assert_eq!(
            window.take_actions(),
            vec![SettingsAction::OpenLogDirectory]
        );
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(&ctx, &output, "高级与权限", &mut window, &mut cfg);
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(&ctx, &output, "以管理员身份重启", &mut window, &mut cfg);
        assert_eq!(window.take_actions(), vec![SettingsAction::RestartElevated]);
        window.select_tab(SettingsTab::from_index(3));
        assert_eq!(window.tab(), SettingsTab::Home);
        assert!(!window.needs_logs());
        window.set_update_state(UpdateUiState::Available {
            version: "9.0.0".into(),
            downloadable: true,
        });
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(&ctx, &output, "检查更新", &mut window, &mut cfg);
        assert_eq!(window.take_actions(), vec![SettingsAction::CheckUpdate]);
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(&ctx, &output, "下载并更新重启", &mut window, &mut cfg);
        assert_eq!(window.take_actions(), vec![SettingsAction::InstallUpdate]);
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(&ctx, &output, "访问 GitHub 仓库主页", &mut window, &mut cfg);
        assert_eq!(window.take_actions(), vec![SettingsAction::OpenRepository]);
    }

    #[test]
    fn fused_screen_detail_saves_name_and_enabled_state() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut cfg = standard().sanitize();
        let mut window = SettingsWindow::new();
        window.open();
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(&ctx, &output, "Snug 手机屏", &mut window, &mut cfg);
        window.screen_name_draft = "重命名后的手机屏".into();
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(&ctx, &output, "保存名字", &mut window, &mut cfg);
        assert_eq!(cfg.effective_screens()[0].name, "重命名后的手机屏");
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(&ctx, &output, "启用这块屏", &mut window, &mut cfg);
        assert!(!cfg.effective_screens()[0].enabled);
    }

    #[test]
    fn narrow_model_picker_shows_the_full_model_name() {
        let mut cfg = standard().sanitize();
        let mut window = SettingsWindow::new();
        window.open();
        window.adding_screen = true;
        let name = "Samsung Galaxy Z Fold Special Edition 内屏";
        window.new_screen_model = Some(PhoneChoice {
            model: Some(name.into()),
            ..PhoneChoice::standard()
        });

        let output = draw_settings_at(320.0, &mut window, &mut cfg);
        let label = format!("机型 · {name}");
        let header = output.shapes.iter().find(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == label)
        }).expect("model header must show the full name");
        let bounds = drawn_bounds(&header.shape);
        assert!(
            header.clip_rect.expand(1.0).contains_rect(bounds),
            "{bounds:?} exceeds {:?}",
            header.clip_rect
        );
    }

    #[test]
    fn fused_editor_and_expanded_general_fit_narrow_screens_with_long_text() {
        for width in [320.0, 400.0, 540.0] {
            for page in 0..5 {
                let mut cfg = standard().sanitize();
                cfg.screens.as_mut().unwrap()[0].name =
                    "这是很长的屏幕名字用来检查设置列表详情和输入框".repeat(4);
                let mut window = SettingsWindow::new();
                window.open();
                match page {
                    1 => {
                        window.screen_detail = Some(cfg.effective_screens()[0].id.clone());
                        window.screen_name_draft = cfg.effective_screens()[0].name.clone();
                    }
                    2 => {
                        window.adding_screen = true;
                        window.new_screen_resolution.custom = true;
                    }
                    3 => {
                        window.select_tab(SettingsTab::Home);
                        window.show_updates = true;
                        window.show_diagnostics = true;
                        window.set_update_state(UpdateUiState::CheckFailed(
                            "用于测试窄屏换行的长错误说明".repeat(12),
                        ));
                        window.set_logs("a deliberately long diagnostic line ".repeat(60));
                    }
                    4 => window.select_tab(SettingsTab::Gestures),
                    _ => {}
                }
                let output = draw_settings_at(width, &mut window, &mut cfg);
                for shape in &output.shapes {
                    let painted = drawn_bounds(&shape.shape).intersect(shape.clip_rect);
                    assert!(
                        painted.right() <= width + 1.0,
                        "page {page} painted outside {width} points: {painted:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn restoring_default_keeps_the_other_draft_even_during_invalid_input() {
        for pending in [
            ScreenResolution {
                width: 1440,
                height: 2560,
            },
            ScreenResolution {
                width: 2560,
                height: 1440,
            },
        ] {
            let mut screen = ScreenConfig::default();
            let applied = ScreenResolution::default_for(pending.orientation());
            screen.apply_resolution(applied);
            let editing = pending.rotated().orientation();
            let mut draft = ResolutionDraft::from_resolution(pending);
            draft.select_direction(&screen, editing);
            for invalid in [false, true] {
                draft.fill_size(pending.rotated());
                if invalid {
                    draft.width.clear();
                    assert!(draft.resolution().is_none());
                }
                draft.load_default_for_screen(&screen);
                let expected = ScreenResolution::default_for(editing);
                assert_eq!(draft.resolution(), Some(expected));
                assert_eq!(
                    draft.select_direction(&screen, pending.orientation()),
                    pending
                );
                assert_eq!(draft.select_direction(&screen, editing), expected);
                assert_eq!(screen.applied_resolution(), applied);
            }
        }
    }

    #[test]
    fn restoring_default_preserves_applied_orientation_and_waits_for_apply() {
        for (width, height, expected) in [
            (720, 1280, ScreenResolution::DEFAULT),
            (
                1280,
                720,
                ScreenResolution {
                    width: 1920,
                    height: 1080,
                },
            ),
        ] {
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx, false);
            let mut cfg = standard().sanitize();
            let screen = &mut cfg.screens.as_mut().unwrap()[0];
            // Applying a landscape preset can leave the legacy orientation unchanged.
            screen.orientation = snug_core::ScreenOrientation::Portrait;
            screen.resolution = Some(ScreenResolution { width, height });
            let before = cfg.clone();
            let mut window = SettingsWindow::new();
            window.open();
            window.select_tab(SettingsTab::Screens);
            let mut output = egui::FullOutput::default();
            for _ in 0..3 {
                output = crate::settings::test_frame(
                    &ctx,
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(400.0, 1800.0),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        window.show(ui, &mut cfg);
                    },
                );
            }
            click_settings_label(&ctx, &output, "Snug 手机屏", &mut window, &mut cfg);
            let output = settle_settings(&ctx, &mut window, &mut cfg);
            let screen_id = cfg.effective_screens()[0].id.clone();
            click_settings_id(
                &ctx,
                &output,
                egui::Id::unique((
                    "settings",
                    "mobile",
                    "resolution-default",
                    screen_id.as_str(),
                )),
                &mut window,
                &mut cfg,
            );
            assert_eq!(cfg, before, "restoring the draft must not apply it");
            assert_eq!(
                window.resolution_drafts[&screen_id].resolution(),
                Some(expected),
                "the default action loads the expected value into the draft"
            );
            let output = settle_settings(&ctx, &mut window, &mut cfg);
            click_settings_id(
                &ctx,
                &output,
                egui::Id::unique(("settings", "mobile", "apply-resolution", screen_id.as_str())),
                &mut window,
                &mut cfg,
            );
            assert_eq!(cfg.effective_screens()[0].resolution, Some(expected));
        }
    }

    #[test]
    fn resolution_presets_and_default_are_only_applied_by_explicit_action() {
        let mut screen = ScreenConfig::default();
        let before = screen.clone();
        let mut draft = super::ResolutionDraft::from_screen(&screen);
        draft.select_preset(0);
        assert_eq!(screen, before, "choosing a preset is not applying");
        assert!(draft.apply(&mut screen));
        assert_eq!(super::screen_spec_text(&screen), "720 × 1280");
        let applied = screen.clone();
        draft.width = "721".into();
        assert!(!draft.apply(&mut screen));
        assert_eq!(
            screen, applied,
            "invalid input must not alter the applied mode"
        );
        draft = super::ResolutionDraft::from_resolution(ScreenResolution::DEFAULT);
        assert_eq!(
            screen, applied,
            "resetting draft must not change the current resolution"
        );
        assert!(draft.apply(&mut screen));
        assert_eq!(
            (draft.width.as_str(), draft.height.as_str()),
            ("1080", "1920")
        );
    }

    #[test]
    fn preset_and_default_drafts_keep_the_selected_remote_profile() {
        use snug_core::remote_viewport::FitRemote;

        let mut screen = ScreenConfig::default();
        screen.resolution = Some(ScreenResolution {
            width: 720,
            height: 1280,
        });
        screen.fit_remote = Some(FitRemote::RustDesk);
        let before = screen.clone();
        let mut draft = ResolutionDraft::from_screen(&screen);
        draft.select_preset(6);
        assert_eq!(draft.fit_remote, Some(FitRemote::RustDesk));
        assert_eq!(screen, before, "a preset only changes the draft");

        draft.load_default_for_screen(&screen);
        assert_eq!(draft.fit_remote, Some(FitRemote::RustDesk));
        assert_eq!(screen, before, "loading a default only changes the draft");
        assert!(draft.apply(&mut screen));
        assert_eq!(screen.fit_remote, Some(FitRemote::RustDesk));
    }

    #[test]
    fn landscape_and_existing_custom_dimensions_are_not_normalised_to_a_model() {
        let mut screen = ScreenConfig::default();
        screen.resolution = Some(ScreenResolution {
            width: 1080,
            height: 1900,
        });
        let mut draft = ResolutionDraft::from_screen(&screen);
        assert!(draft.custom);
        assert_eq!(draft.label(), "自定义");
        assert!(!draft.apply(&mut screen));
        draft.select_preset(6);
        assert_eq!(
            draft.resolution(),
            Some(ScreenResolution {
                width: 1920,
                height: 1080
            })
        );
        draft.custom = true;
        draft.width = "1280".into();
        draft.height = "720".into();
        assert!(draft.apply(&mut screen));
        assert_eq!(screen_spec_text(&screen), "1280 × 720");
    }

    #[test]
    fn screen_can_be_added_with_the_default_resolution_without_a_model_catalog() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut cfg = standard();
        cfg.screens = Some(Vec::new());
        let mut window = SettingsWindow::new();
        window.open();
        window.select_tab(SettingsTab::Screens);
        let mut output = egui::FullOutput::default();
        for _ in 0..3 {
            output = crate::settings::test_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400.0, 1000.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    window.show(ui, &mut cfg);
                },
            );
        }
        click_settings_id(
            &ctx,
            &output,
            egui::Id::unique(("settings", "mobile", "add-screen")),
            &mut window,
            &mut cfg,
        );
        assert!(
            cfg.effective_screens().is_empty(),
            "opening the add form must not add a screen"
        );
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(&ctx, &output, "确认添加", &mut window, &mut cfg);
        let screens = cfg.effective_screens();
        assert_eq!(screens.len(), 1);
        assert_eq!(screens[0].resolution, Some(ScreenResolution::DEFAULT));
        assert_eq!(screens[0].device.model, None);
    }

    use super::*;

    #[test]
    fn about_page_bundles_full_font_licenses() {
        assert!(
            include_str!("../assets/fonts/licenses/Hack-Regular.txt")
                .contains("BITSTREAM VERA LICENSE")
        );
        assert!(
            include_str!("../assets/fonts/licenses/UFL.txt")
                .contains("UBUNTU FONT LICENCE Version 1.0")
        );
        assert!(
            include_str!("../assets/fonts/licenses/OFL.txt")
                .contains("SIL OPEN FONT LICENSE Version 1.1")
        );
        assert!(
            include_str!("../assets/fonts/licenses/Noto-Emoji-attribution.txt")
                .contains("Copyright 2013 Google Inc.")
        );
        assert!(
            include_str!("../assets/fonts/licenses/emoji-icon-font-mit-license.txt")
                .contains("MIT License")
        );
    }

    fn standard() -> AppConfig {
        AppConfig::default()
    }

    // Before GPU tessellation a galley's mesh bounds can be empty. Logical text
    // bounds still describe its real layout and provide valid pointer targets.
    fn drawn_bounds(shape: &egui::Shape) -> egui::Rect {
        match shape {
            egui::Shape::Text(text) => text.galley.rect.translate(text.pos.to_vec2()),
            _ => shape.visual_bounding_rect(),
        }
    }

    fn draw_settings_at(
        width: f32,
        window: &mut SettingsWindow,
        cfg: &mut AppConfig,
    ) -> egui::FullOutput {
        let ctx = egui::Context::default();
        crate::embedded_fonts::install(&ctx).unwrap();
        crate::theme::apply(&ctx, false);
        let mut result = egui::FullOutput::default();
        for _ in 0..3 {
            result = crate::settings::test_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 760.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    window.show(ui, cfg);
                },
            );
        }
        result
    }

    fn click_settings_label(
        ctx: &egui::Context,
        output: &egui::FullOutput,
        label: &str,
        window: &mut SettingsWindow,
        cfg: &mut AppConfig,
    ) -> egui::FullOutput {
        let target = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(drawn_bounds(&shape.shape).center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing visible control {label}"));
        let mut output = egui::FullOutput::default();
        for pressed in [true, false] {
            output = crate::settings::test_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400.0, 1800.0),
                    )),
                    events: vec![
                        egui::Event::PointerMoved(target),
                        egui::Event::PointerButton {
                            pos: target,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    window.show(ui, cfg);
                },
            );
        }
        output
    }

    fn click_settings_id(
        ctx: &egui::Context,
        _output: &egui::FullOutput,
        id: egui::Id,
        window: &mut SettingsWindow,
        cfg: &mut AppConfig,
    ) -> egui::FullOutput {
        let target = ctx
            .read_response(id)
            .unwrap_or_else(|| panic!("missing accessible control {id:?}"))
            .rect
            .center();
        let mut output = egui::FullOutput::default();
        for pressed in [true, false] {
            output = crate::settings::test_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400.0, 1800.0),
                    )),
                    events: vec![
                        egui::Event::PointerMoved(target),
                        egui::Event::PointerButton {
                            pos: target,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    window.show(ui, cfg);
                },
            );
        }
        output
    }

    #[test]
    fn mobile_settings_home_stays_inside_phone_width() {
        for width in [320.0, 400.0, 540.0] {
            let mut window = SettingsWindow::new();
            window.open();
            let output = draw_settings_at(width, &mut window, &mut standard());
            assert!(
                output
                    .shapes
                    .iter()
                    .all(|shape| drawn_bounds(&shape.shape).right() <= width + 1.0),
                "settings must not draw a desktop-width window at {width} points"
            );
        }
    }

    #[test]
    fn preview_browses_screens_and_tabs_without_editing_or_dispatching() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut window = SettingsWindow::new();
        window.set_read_only(true);
        window.open();
        let mut cfg = standard().sanitize();
        let before = cfg.clone();
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        assert!(
            ctx.read_response(egui::Id::unique(("settings", "mobile", "preview-screen")))
                .is_none()
        );
        assert!(
            ctx.read_response(egui::Id::unique(("settings", "mobile", "add-screen")))
                .is_none()
        );
        click_settings_label(&ctx, &output, "已启用", &mut window, &mut cfg);
        for label in ["安装 / 修复驱动", "Snug 手机屏", "启用这块屏", "删除这块屏"]
        {
            let output = settle_settings(&ctx, &mut window, &mut cfg);
            click_settings_label(&ctx, &output, label, &mut window, &mut cfg);
        }
        assert!(window.screen_detail.is_some());
        assert!(!window.confirm_delete);
        assert!(window.actions.is_empty());
        for label in [
            "交互",
            "开启触控手势",
            "显示截图按钮",
            "通用",
            "深色",
            "驱动与日志",
        ] {
            let output = settle_settings(&ctx, &mut window, &mut cfg);
            click_settings_label(&ctx, &output, label, &mut window, &mut cfg);
        }
        assert!(window.show_diagnostics);
        assert_eq!(cfg, before);
        assert!(window.actions.is_empty());
        window.actions.push(SettingsAction::InstallDriver);
        assert!(window.take_actions().is_empty());
        window.set_read_only(false);
        assert!(!window.is_open());
        window.open_screen_detail(&before.effective_screens()[0], true);
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(&ctx, &output, "交互", &mut window, &mut cfg);
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(&ctx, &output, "显示截图按钮", &mut window, &mut cfg);
        assert_ne!(cfg.screenshot, before.screenshot);
    }

    #[test]
    fn only_the_failed_screen_retries_its_unchanged_resolution() {
        let cfg = standard().sanitize().with_screen_added(
            snug_core::ScreenOrientation::Landscape,
            PhoneChoice::standard(),
            Some("副屏"),
        );
        let screens = cfg.effective_screens();
        for desktop in [false, true] {
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx, desktop);
            let mut window = SettingsWindow::new();
            let mut edited = cfg.clone();
            window.status.failed_resolution_screens = vec![screens[1].id.clone()];
            for screen in &screens {
                window.open_screen_detail(screen, !desktop);
                let mut frame = |events| {
                    crate::settings::test_frame(
                        &ctx,
                        egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(if desktop { 760.0 } else { 400.0 }, 1800.0),
                    )),
                            events,
                            ..Default::default()
                        },
                        |ui| {
                            if desktop {
                                window.show_desktop(ui, &mut edited);
                            } else {
                                window.show(ui, &mut edited);
                            }
                        },
                    )
                };
                let _ = frame(vec![]);
                let output = frame(vec![]);
                let failed = screen.id == screens[1].id;
                let label = if failed {
                    "重新应用"
                } else {
                    "应用分辨率"
                };
                let pos = output
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Text(text) if text.galley.text() == label => {
                            Some(drawn_bounds(&shape.shape).center())
                        }
                    _ => None,
                    })
                    .unwrap_or_else(|| panic!("missing {label} on {}", screen.name));
                for pressed in [true, false] {
                    let _ = frame(vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ]);
                }
                if failed {
                    assert_eq!(
                        window.take_actions(),
                        vec![SettingsAction::RetryResolution(screen.id.clone())]
                    );
                } else {
                    assert!(window.take_actions().is_empty());
                }
                assert_eq!(edited, cfg);
            }
        }
    }

    #[test]
    fn touch_screen_settings_target_the_opened_screen_for_modes_and_session_actions() {
        let ctx = egui::Context::default();
        let mut window = SettingsWindow::new();
        let initial = standard().sanitize();
        let first = initial.effective_screens()[0].clone();
        let mut cfg = initial.with_screen_added(
            snug_core::ScreenOrientation::Landscape,
            first.device.clone(),
            Some("测试副屏"),
        );
        let second = cfg.effective_screens()[1].clone();
        cfg.windows_primary_screen = Some(second.id.clone());
        window.open_screen_detail(&second, true);
        for label in ["触摸", "交互", "显示截图按钮"] {
            let output = settle_settings(&ctx, &mut window, &mut cfg);
            click_settings_label(&ctx, &output, label, &mut window, &mut cfg);
        }
        assert_eq!(window.last_hint, change_hint(ChangeImpact::RefreshHomeBar));
        assert_eq!(window.tab(), SettingsTab::Gestures);
        assert_eq!(window.live_screen(), Some(second.id.as_str()));
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_id(
            &ctx,
            &output,
            egui::Id::unique(("settings", "mobile", "back")),
            &mut window,
            &mut cfg,
        );
        assert_eq!(window.tab(), SettingsTab::Screens);
        assert_eq!(window.live_screen(), Some(second.id.as_str()));
        assert_eq!(window.last_hint, None);
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(&ctx, &output, "交互", &mut window, &mut cfg);
        let before = cfg.clone();
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(&ctx, &output, "开启触控手势", &mut window, &mut cfg);
        assert_eq!(classify_change(&before, &cfg), ChangeImpact::ReloadGestures);
        assert!(
            window.take_actions().is_empty(),
            "手势变化已由配置提交处理，不能再排队"
        );
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_id(
            &ctx,
            &output,
            touch_zoom_control_id("phone", "plus"),
            &mut window,
            &mut cfg,
        );
        assert_eq!(
            (cfg.gestures, cfg.zoom_steps, cfg.tablet_zoom_steps),
            (
                !before.gestures,
                before.zoom_steps + 1,
                before.tablet_zoom_steps
            )
        );
        assert!(window.take_actions().is_empty());
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(&ctx, &output, "通用", &mut window, &mut cfg);
        assert_eq!(window.tab(), SettingsTab::Home);
        assert_eq!(window.live_screen(), Some(second.id.as_str()));
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_id(
            &ctx,
            &output,
            egui::Id::unique(("settings", "mobile", "back")),
            &mut window,
            &mut cfg,
        );
        assert_eq!(window.tab(), SettingsTab::Screens);
        assert_eq!(window.live_screen(), Some(second.id.as_str()));
        for label in ["桌面", "取消主屏", "退出此屏幕", "确认退出此屏幕"] {
            let output = settle_settings(&ctx, &mut window, &mut cfg);
            click_settings_label(&ctx, &output, label, &mut window, &mut cfg);
        }
        let screens = cfg.effective_screens();
        assert_eq!(screens[0].behavior, first.behavior);
        assert_eq!(
            screens[1].behavior,
            Some(snug_core::ScreenBehavior::Computer)
        );
        assert_eq!(
            window.take_actions(),
            vec![
                SettingsAction::UnpinScreenById(second.id.clone()),
                SettingsAction::DismissScreenById(second.id),
            ]
        );
        assert!(!window.is_open());
    }

    #[test]
    fn mobile_settings_and_custom_resolution_do_not_overflow_with_long_labels() {
        for (width, language) in [
            (320.0, Language::Chinese),
            (400.0, Language::Chinese),
            (540.0, Language::Chinese),
            (320.0, Language::English),
            (320.0, Language::Japanese),
        ] {
            for tab in SettingsTab::ALL {
                let mut cfg = standard();
                cfg.language = language;
                let mut window = SettingsWindow::new();
                window.open();
                window.select_tab(tab);
                window.set_update_state(UpdateUiState::Downloading {
                    version: "1.0.1".into(),
                    progress: 0.42,
                });
                window.new_screen_resolution.custom = true;
                let output = snug_core::i18n::with_language(language, || {
                    draw_settings_at(width, &mut window, &mut cfg)
                });
                let overflow = output
                    .shapes
                    .iter()
                    .map(|shape| drawn_bounds(&shape.shape).right())
                    .fold(0.0_f32, f32::max);
                assert!(
                    overflow <= width + 1.0,
                    "{language:?} {tab:?} drew to {overflow} at width {width}"
                );
            }
        }
    }

    #[test]
    fn mobile_settings_back_returns_to_apps_from_each_class() {
        for tab in SettingsTab::ALL {
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx, false);
            let mut cfg = standard();
            let mut window = SettingsWindow::new();
            window.open();
            window.select_tab(tab);
            let mut output = egui::FullOutput::default();
            for _ in 0..3 {
                output = crate::settings::test_frame(
                    &ctx,
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(400.0, 1800.0),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        window.show(ui, &mut cfg);
                    },
                );
            }
            click_settings_id(
                &ctx,
                &output,
                egui::Id::unique(("settings", "mobile", "back")),
                &mut window,
                &mut cfg,
            );
            assert!(!window.is_open());
        }
    }

    #[test]
    fn mobile_screen_mode_changes_take_effect_without_editing_screen_profiles() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut cfg = standard().sanitize();
        let profiles = cfg.effective_screens();
        let mut window = SettingsWindow::new();
        window.open();

        for mode in [
            PhoneScreenMode::Always,
            PhoneScreenMode::Off,
            PhoneScreenMode::WhileConnected,
        ] {
            let output = settle_settings(&ctx, &mut window, &mut cfg);
            click_settings_label(
                &ctx,
                &output,
                phone_screen_mode_label(mode),
                &mut window,
                &mut cfg,
            );
            assert_eq!(cfg.phone_screen_mode(), mode);
            assert_eq!(cfg.effective_screens(), profiles);
            assert!(window.take_actions().is_empty());
        }
    }

    #[test]
    fn online_screen_scale_is_read_only_and_opens_windows_settings() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut cfg = standard().sanitize();
        let before = cfg.clone();
        let mut window = SettingsWindow::new();
        window.status.phone_screen_ready = true;
        window.status.phone_scale_percent = Some(175);
        window.status.phone_target_scale_percent = Some(200);
        window.open();

        let output = settle_settings(&ctx, &mut window, &mut cfg);
        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text().contains("当前缩放 175%"))));
        click_settings_label(
            &ctx,
            &output,
            "打开 Windows 显示设置",
            &mut window,
            &mut cfg,
        );
        assert_eq!(
            window.take_actions(),
            vec![SettingsAction::OpenWindowsDisplaySettings]
        );
        assert_eq!(cfg, before);
    }

    #[test]
    fn recommended_display_scale_is_visible_when_windows_reports_one_hundred_percent() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut cfg = standard().sanitize();
        let mut window = SettingsWindow::new();
        window.status.phone_screen_ready = true;
        window.status.phone_scale_percent = Some(100);
        window.status.phone_target_scale_percent = Some(200);
        window.open();

        let output = settle_settings(&ctx, &mut window, &mut cfg);
        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text().contains("当前缩放 100%") && text.galley.text().contains("建议 Snug 手机屏设为 200%"))));
    }

    #[test]
    fn matching_display_scale_shows_the_reading_without_a_manual_adjustment_prompt() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut cfg = standard().sanitize();
        let mut window = SettingsWindow::new();
        window.status.phone_screen_ready = true;
        window.open();
        for percent in [100, 200] {
            window.status.phone_scale_percent = Some(percent);
            window.status.phone_target_scale_percent = Some(percent);
            let output = settle_settings(&ctx, &mut window, &mut cfg);
            assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.text().contains(&format!("Snug 屏幕缩放 {percent}%")))));
            assert!(!output.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.text().contains("建议 Snug 手机屏"))));
        }
    }

    #[test]
    fn mobile_dismiss_requires_confirmation_and_preserves_screen_mode() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut cfg = standard();
        cfg.set_phone_screen_mode(PhoneScreenMode::Always);
        let mut window = SettingsWindow::new();
        window.status.phone_screen_ready = true;
        window.open();
        let mut output = egui::FullOutput::default();
        for _ in 0..3 {
            output = crate::settings::test_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400.0, 1800.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    window.show(ui, &mut cfg);
                },
            );
        }
        click_settings_label(&ctx, &output, "收起手机屏", &mut window, &mut cfg);
        assert!(
            window.take_actions().is_empty(),
            "opening confirmation must not dismiss"
        );
        assert!(window.is_open());
        let output = crate::settings::test_frame(&ctx,egui::RawInput::default(), |ui| {
            window.show(ui, &mut cfg);
        });
        click_settings_label(&ctx, &output, "收起并还原窗口", &mut window, &mut cfg);
        assert_eq!(window.take_actions(), vec![SettingsAction::DismissScreen]);
        assert!(!window.is_open());
        assert_eq!(cfg.phone_screen_mode(), PhoneScreenMode::Always);
    }
    #[test]
    fn zoom_index_and_label_clamp() {
        for steps in 0..=4 {
            assert_eq!(zoom_index(steps) as i32, steps);
        }
        assert_eq!(zoom_index(-3), 0);
        assert_eq!(zoom_index(99), 4);
        assert_eq!(zoom_label(0), "0 级（原始字号）");
        assert_eq!(zoom_label(9), "+4 级");
    }

    #[test]
    fn version_line_mentions_package_kind() {
        assert_eq!(version_line("1.2.0", true), "当前版本：v1.2.0（自包含版）");
        assert_eq!(
            version_line("1.2.0", false),
            "当前版本：v1.2.0（框架依赖版）"
        );
    }

    #[test]
    fn elevation_text_matches_csharp() {
        assert_eq!(elevation_text(true), "管理员权限运行中");
        assert_eq!(elevation_text(false), "当前权限：普通用户");
    }

    #[test]
    fn tabs_map_to_csharp_order() {
        assert_eq!(SettingsTab::from_index(0), SettingsTab::Home);
        assert_eq!(SettingsTab::from_index(3), SettingsTab::About);
        assert_eq!(SettingsTab::from_index(4), SettingsTab::Screens);
        assert_eq!(SettingsTab::from_index(99), SettingsTab::Home);
        for (index, tab) in [
            SettingsTab::Home,
            SettingsTab::Gestures,
            SettingsTab::Diagnostics,
            SettingsTab::About,
            SettingsTab::Screens,
        ]
        .iter()
        .enumerate()
        {
            assert_eq!(tab.index(), index);
            assert_eq!(SettingsTab::from_index(index), *tab);
        }
    }

    #[test]
    fn uu_background_wait_is_opt_in_and_applies_immediately() {
        let before = AppConfig::from_json_or_default("{}");
        assert!(!before.uu_background_wait);
        let mut after = before.clone();
        after.uu_background_wait = true;
        assert_eq!(classify_change(&before, &after), ChangeImpact::Screens);
        assert!(AppConfig::from_json_or_default(&after.to_json()).uu_background_wait);
    }

    #[test]
    fn sunlogin_setting_is_opt_in_and_applies_immediately() {
        let before = AppConfig::from_json_or_default("{}");
        assert!(!before.sunlogin_enabled);
        let mut after = before.clone();
        after.sunlogin_enabled = true;
        assert_eq!(classify_change(&before, &after), ChangeImpact::Screens);
        assert!(AppConfig::from_json_or_default(&after.to_json()).sunlogin_enabled);
    }

    #[test]
    fn todesk_setting_is_opt_in_and_applies_immediately() {
        let before = AppConfig::from_json_or_default("{}");
        assert!(!before.todesk_enabled);
        let mut after = before.clone();
        after.todesk_enabled = true;
        assert_eq!(classify_change(&before, &after), ChangeImpact::Screens);
        assert!(AppConfig::from_json_or_default(&after.to_json()).todesk_enabled);
    }

    #[test]
    fn theme_change_only_recolors() {
        let before = standard();
        let mut after = before.clone();
        after.theme = AppThemeMode::Dark;
        assert_eq!(classify_change(&before, &after), ChangeImpact::Theme);
        // 换主题不该弹"需要重来"的提示。
        assert_eq!(change_hint(ChangeImpact::Theme), None);
    }

    #[test]
    fn portrait_safe_area_is_opt_in_and_notifies_the_display_policy() {
        let before = AppConfig::from_json_or_default("{}");
        assert!(!before.phone_safe_area);
        let mut after = before.clone();
        after.phone_safe_area = true;
        assert_eq!(classify_change(&before, &after), ChangeImpact::Screens);
        assert!(AppConfig::from_json_or_default(&after.to_json()).phone_safe_area);
    }

    #[test]
    fn toggling_simultaneous_screens_reapplies_the_display_policy() {
        let before = standard();
        let mut after = before.clone();
        after.simultaneous_screens = !before.simultaneous_screens;
        assert_eq!(classify_change(&before, &after), ChangeImpact::Screens);
        assert_eq!(classify_change(&after, &before), ChangeImpact::Screens);
    }

    #[test]
    fn screen_list_change_is_reported() {
        let before = standard();
        let mut after = before.clone();
        let mut screens = after.effective_screens();
        screens[0].enabled = false;
        after.screens = Some(screens);
        assert_eq!(classify_change(&before, &after), ChangeImpact::Screens);
        assert!(change_hint(ChangeImpact::Screens).is_some());
    }

    #[test]
    fn phone_screen_mode_and_updates_need_no_restart() {
        let before = standard();
        let mut after = before.clone();
        after.set_phone_screen_mode(PhoneScreenMode::Always);
        after.auto_check_updates = false;
        assert_eq!(classify_change(&before, &after), ChangeImpact::None);
        assert_eq!(change_hint(ChangeImpact::None), None);
    }

    #[test]
    fn screenshot_only_refreshes_the_home_bar() {
        let before = standard();
        let mut after = before.clone();
        after.screenshot = true;
        assert_eq!(
            classify_change(&before, &after),
            ChangeImpact::RefreshHomeBar
        );
        assert!(change_hint(ChangeImpact::RefreshHomeBar).is_some());
    }

    #[test]
    fn gesture_changes_reload_the_hook() {
        for mutate in [
            (|cfg: &mut AppConfig| cfg.gestures = !cfg.gestures) as fn(&mut AppConfig),
            |cfg: &mut AppConfig| cfg.gesture_scroll = !cfg.gesture_scroll,
            |cfg: &mut AppConfig| cfg.copy_after_selection = !cfg.copy_after_selection,
            |cfg: &mut AppConfig| {
                cfg.gesture_long_press_right_click = !cfg.gesture_long_press_right_click
            },
            |cfg: &mut AppConfig| cfg.gestures_injected_only = !cfg.gestures_injected_only,
        ] {
            let before = standard();
            let mut after = before.clone();
            mutate(&mut after);
            assert_eq!(
                classify_change(&before, &after),
                ChangeImpact::ReloadGestures
            );
        }
    }

    #[test]
    fn model_or_zoom_rebuilds_the_phone_screen() {
        let before = standard();

        let mut by_model = before.clone();
        by_model.phone = PhoneChoice {
            model: Some("Xiaomi 15".to_string()),
            screen: snug_core::PhoneScreenSpec::new(1200, 2400, Some(400)),
            kind: snug_core::DeviceKind::Phone,
        };
        assert_eq!(
            classify_change(&before, &by_model),
            ChangeImpact::RebuildPhoneScreen
        );

        let mut by_zoom = before.clone();
        by_zoom.zoom_steps = 4;
        assert_eq!(
            classify_change(&before, &by_zoom),
            ChangeImpact::RebuildPhoneScreen
        );
    }

    #[test]
    fn rebuild_outranks_gestures_which_outranks_home_bar() {
        let before = standard();
        let mut after = before.clone();
        after.screenshot = true;
        after.gestures = !before.gestures;
        after.zoom_steps = 3;
        assert_eq!(
            classify_change(&before, &after),
            ChangeImpact::RebuildPhoneScreen
        );
        assert!(gestures_changed(&before, &after));
    }

    #[test]
    fn both_automations_off_is_only_a_hint() {
        let mut cfg = standard();
        cfg.auto_check_updates = false;
        assert!(both_off_hint(&cfg, false).is_some());
        assert!(both_off_hint(&cfg, true).is_none());
        cfg.auto_check_updates = true;
        assert!(both_off_hint(&cfg, false).is_none());
    }

    #[test]
    fn login_start_toggle_requires_an_administrator_session() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut cfg = standard().sanitize();
        let mut window = SettingsWindow::new();
        window.open();
        window.select_tab(SettingsTab::Home);
        window.set_status(StatusInfo {
            autostart: Some(false),
            ..Default::default()
        });
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(
            &ctx,
            &output,
            "登录后以管理员身份启动",
            &mut window,
            &mut cfg,
        );
        assert!(window.take_actions().is_empty());

        window.set_status(StatusInfo {
            autostart: Some(false),
            elevated: true,
            ..Default::default()
        });
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(
            &ctx,
            &output,
            "登录后以管理员身份启动",
            &mut window,
            &mut cfg,
        );
        assert_eq!(
            window.take_actions(),
            vec![SettingsAction::SetAutoStart(true)]
        );
    }

    #[test]
    fn protected_login_exposes_release_page_even_without_a_download_asset() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut cfg = standard().sanitize();
        let mut window = SettingsWindow::new();
        window.open();
        window.select_tab(SettingsTab::About);
        window.set_status(StatusInfo {
            protected_login_copy: true,
            elevated: true,
            ..Default::default()
        });
        window.set_update_state(UpdateUiState::Available {
            version: "9.0.0".into(),
            downloadable: false,
        });
        let output = settle_settings(&ctx, &mut window, &mut cfg);
        click_settings_label(&ctx, &output, "打开发布页", &mut window, &mut cfg);
        assert_eq!(window.take_actions(), vec![SettingsAction::InstallUpdate]);
    }

    #[test]
    fn update_status_text_matches_csharp_wording() {
        assert_eq!(
            UpdateUiState::Idle.status_text("1.2.0"),
            "点击右侧按钮检查 GitHub 最新正式版"
        );
        assert_eq!(
            UpdateUiState::UpToDate.status_text("1.2.0"),
            "已是最新版本（v1.2.0）"
        );
        assert_eq!(
            UpdateUiState::Available {
                version: "1.3.0".into(),
                downloadable: true
            }
                .status_text("1.2.0"),
            "发现新版本 v1.3.0（点击可直接下载、校验 SHA-256 并重启升级）"
        );
        assert_eq!(
            UpdateUiState::Downloading {
                version: "1.3.0".into(),
                progress: 0.42
            }
                .status_text("1.2.0"),
            "正在下载 v1.3.0... 42%"
        );
        assert_eq!(
            UpdateUiState::CheckFailed("network".into()).status_text("1.2.0"),
            "检查更新失败：network"
        );
        assert_eq!(
            UpdateUiState::InstallFailed {
                version: "1.3.0".into(),
                message: "checksum".into()
            }
                .status_text("1.2.0"),
            "更新失败：checksum"
        );
    }

    #[test]
    fn update_buttons_follow_the_state() {
        assert!(
            UpdateUiState::Available {
                version: "1.3.0".into(),
                downloadable: true
            }
            .install_enabled()
        );
        assert!(
            !UpdateUiState::Available {
                version: "1.3.0".into(),
                downloadable: false
            }
            .install_enabled()
        );
        assert!(
            UpdateUiState::InstallFailed {
                version: "1.3.0".into(),
                message: "x".into()
            }
            .install_enabled()
        );
        assert!(!UpdateUiState::Idle.install_enabled());

        assert!(!UpdateUiState::Checking.check_enabled());
        assert!(
            !UpdateUiState::Downloading {
                version: "1.3.0".into(),
                progress: 0.5
            }
            .check_enabled()
        );
        assert!(!UpdateUiState::Ready.check_enabled());
        assert!(UpdateUiState::Idle.check_enabled());
        assert!(UpdateUiState::UpToDate.check_enabled());
    }

    #[test]
    fn update_dot_only_for_available_release() {
        assert!(
            UpdateUiState::Available {
                version: "1.3.0".into(),
                downloadable: true
            }
            .has_update_dot()
        );
        assert!(!UpdateUiState::UpToDate.has_update_dot());
        assert_eq!(
            UpdateUiState::Downloading {
                version: "1.3.0".into(),
                progress: 1.5
            }
            .progress(),
            Some(1.0)
        );
        assert_eq!(UpdateUiState::Idle.progress(), None);
    }

    #[test]
    fn actions_are_drained_once() {
        let mut window = SettingsWindow::new();
        window.actions.push(SettingsAction::CheckUpdate);
        window.actions.push(SettingsAction::OpenLogDirectory);
        assert_eq!(
            window.take_actions(),
            vec![
                SettingsAction::CheckUpdate,
                SettingsAction::OpenLogDirectory
            ]
        );
        assert!(window.take_actions().is_empty());
    }

    #[test]
    fn open_close_state_machine() {
        let mut window = SettingsWindow::new();
        assert!(!window.is_open());
        window.open();
        assert!(window.is_open());
        window.select_tab(SettingsTab::Diagnostics);
        assert_eq!(window.tab(), SettingsTab::Home);
        assert!(window.needs_logs());
    }

    #[test]
    fn append_log_keeps_one_line_per_entry() {
        let mut window = SettingsWindow::new();
        window.append_log("a");
        window.append_log("b");
        assert_eq!(window.logs, "a\nb\n");
        window.set_logs("全部换掉");
        assert_eq!(window.logs, "全部换掉");
    }

    #[test]
    fn renders_one_frame_and_leaves_config_untouched() {
        // egui 不需要真窗口：默认 Context 跑一帧就够了。界面在这一帧里只画控件，
        // 没有鼠标交互，所以配置不会被改动、也不该排队任何动作。
        let ctx = egui::Context::default();
        let mut window = SettingsWindow::new();
        window.open();
        let mut cfg = standard();
        let before = cfg.clone();
        let mut outcome = SettingsOutcome::Idle;
        let mut actions = Vec::new();
        let _ = crate::settings::test_frame(&ctx,egui::RawInput::default(), |ui| {
            outcome = window.show(ui, &mut cfg);
            actions = window.take_actions();
        });
        assert_eq!(outcome, SettingsOutcome::Idle);
        assert_eq!(cfg, before);
        assert!(actions.is_empty(), "无交互时不该有动作：{actions:?}");
        assert!(window.is_open());
    }
}
