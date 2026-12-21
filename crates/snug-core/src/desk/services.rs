//! PhoneDesk 依赖的平台接口与时间线。
//!
//! 对应 C# 文件 `SnugWin.Core/PhoneScreen/PhoneServices.cs`：`IPhoneDisplays`、
//! `IWindowControl`、`IAppControl`、`ITimeline`、`WindowLook`、`PhoneScreenException`。
//!
//! 与 C# 的差别只在"异步"的表达：C# 每个方法返回 `Task`（参数还带 `CancellationToken`），
//! 这里改成**阻塞**方法 + [`CancelToken`]。原因是本移植不引入 async 运行时依赖：
//! PhoneDesk 把动作排进一个单线程串行队列执行（对应 C# 的 `SerialLane`），
//! 等待与轮询都发生在那个工作线程上，界面线程不受影响。
//! 语义（调用顺序、返回值、取消时机）与 C# 版一致。

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::geometry::Rect;
use crate::screen_fit::ScreenFit;
use crate::windows::{AppInfo, OtherDisplay, WindowInfo, WindowKey};

/// Win32 workspace coordinates must round-trip through WINDOWPLACEMENT, including
/// the normal size to use when a maximized window is later restored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SavedWindowPlacement {
    pub normal: [i32; 4],
    pub minimized_at: [i32; 2],
    pub maximized_at: [i32; 2],
    pub show: u32,
    pub flags: u32,
}

impl SavedWindowPlacement {
    pub(crate) fn offset_by(mut self, [dx, dy]: [i32; 2]) -> Option<Self> {
        for (value, delta) in self.normal.iter_mut().zip([dx, dy, dx, dy]) {
            *value = value.checked_add(delta)?;
        }
        for point in [&mut self.minimized_at, &mut self.maximized_at] {
            if *point != [-1, -1] {
                *point = [point[0].checked_add(dx)?, point[1].checked_add(dy)?];
            }
        }
        Some(self)
    }
}

/// 窗口当前的位置与状态（对应 C# `WindowLook`）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowLook {
    pub frame: Rect,
    pub full_screen: bool,
    pub minimized: bool,
}

impl WindowLook {
    pub fn new(frame: Rect) -> Self {
        Self { frame, full_screen: false, minimized: false }
    }
}

/// 可取消的等待令牌，对应 C# 的 `CancellationTokenSource`/`CancellationToken`。
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// 两个令牌是否是同一份（对应 C# 里 `ReferenceEquals` 比较令牌源）。
    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// 手机屏创建失败的原因（对应 C# `PhoneScreenErrorKind`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhoneScreenErrorKind {
    CreateFailed,
    NeverOnline,
    SharedSource,
    PhysicalDisplayLost,
    PrimaryChanged,
    PhysicalIdentityUncertain,
    TargetInactive,
}

impl PhoneScreenErrorKind {
    /// Driver readiness does not establish that the original physical desktop is safe.
    pub(crate) fn requires_manual_retry(self) -> bool {
        matches!(
            self,
            Self::PhysicalDisplayLost | Self::PrimaryChanged | Self::PhysicalIdentityUncertain
        )
    }
}

/// 加手机屏失败（对应 C# `PhoneScreenException`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhoneScreenException {
    pub kind: PhoneScreenErrorKind,
    pub detail: String,
    /// A verified screen whose failed creation still needs retirement or topology settlement.
    pub pending_display_id: Option<u32>,
}

impl PhoneScreenException {
    /// 默认文案与 C# 构造函数一致。
    pub fn new(kind: PhoneScreenErrorKind) -> Self {
        let detail = match kind {
            PhoneScreenErrorKind::CreateFailed => {
                "虚拟显示器创建失败，请检查 virtual-display-rs 驱动是否已安装并运行"
            }
            PhoneScreenErrorKind::NeverOnline => "手机屏已创建但系统未将其上线",
            PhoneScreenErrorKind::SharedSource => "手机屏与其他显示目标共享桌面源，未能确认为独立扩展屏",
            PhoneScreenErrorKind::PhysicalDisplayLost => "原有实体屏已离开活动桌面",
            PhoneScreenErrorKind::PrimaryChanged => "主显示器已改变",
            PhoneScreenErrorKind::PhysicalIdentityUncertain => "无法确认原有实体屏的身份",
            PhoneScreenErrorKind::TargetInactive => "Windows 已识别虚拟屏，但尚未将其加入桌面",
        };
        Self {
            kind,
            detail: detail.to_string(),
            pending_display_id: None,
        }
    }

    pub fn with_detail(kind: PhoneScreenErrorKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
            pending_display_id: None,
        }
    }

    pub fn with_pending_display(mut self, display_id: u32) -> Self {
        self.pending_display_id = Some(display_id);
        self
    }
}

impl std::fmt::Display for PhoneScreenException {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.detail)
    }
}

impl std::error::Error for PhoneScreenException {}

/// 仅用于本次加撤屏，等其它屏的模式恢复后再核对布局。提交前调用传入的
/// 拓扑变更通知；提交后即使未能确认结果，也返回 true 让桌面先稳定再还原窗口。
pub type LayoutRepair<'a> = Box<dyn FnOnce(&dyn Fn()) -> bool + 'a>;

/// 虚拟手机屏（对应 C# `IPhoneDisplays`）。
pub trait PhoneDisplays: Send + Sync {
    /// An existing external display may host Snug without a desktop topology change.
    fn borrows_existing_screen(&self) -> bool { false }
    fn capture_anchor(&self, _rect: Rect) -> Option<crate::record::DisplayAnchor> { None }
    fn anchor_offset(&self, _anchor: &crate::record::DisplayAnchor) -> Option<[i32; 2]> { None }
    /// 建一块手机屏，返回显示器编号。
    fn create(&self, fit: ScreenFit) -> Result<u32, PhoneScreenException>;

    /// 建一块带名字的手机屏（C# v1.3 `IScreenService.CreateAsync(fit, displayName, ct)`）。
    ///
    /// 默认实现忽略名字、转调 [`Self::create`]——平台/协议不支持命名时行为不变；
    /// Windows 实现会把这个名字写进驱动的 `VddMonitor.name`（v2 协议才带）。
    fn create_named(&self, fit: ScreenFit, name: &str) -> Result<u32, PhoneScreenException> {
        let _ = name;
        self.create(fit)
    }

    fn create_with_layout(
        &self,
        fit: ScreenFit,
        name: &str,
    ) -> Result<(u32, Option<LayoutRepair<'_>>), PhoneScreenException> {
        self.create_named(fit, name).map(|id| (id, None))
    }

    /// 把已有手机屏改成新的比例。
    fn reshape(&self, display_id: u32, fit: ScreenFit) -> bool;
    fn fit_of(&self, display_id: u32) -> Option<ScreenFit>;
    /// 撤掉手机屏，返回桌面输出是否已经下线、可以开始新的会话。
    /// 平台可以继续保留未获驱动确认的归属记录，并避免复用这些编号。
    fn retire(&self, display_id: u32) -> bool;
    fn retire_with_layout(&self, display_id: u32) -> (bool, Option<LayoutRepair<'_>>) {
        (self.retire(display_id), None)
    }
    fn is_online(&self, display_id: u32) -> bool;
    /// Periodic maintenance only for a previously ready, still wanted display.
    fn check_ready_display(&self, _display_id: u32, _observed: &[(u32, String)]) {}
    fn width_of(&self, display_id: u32) -> Option<i32>;
    fn set_width(&self, display_id: u32, width: i32);
    fn bounds_of(&self, display_id: u32) -> Option<Rect>;
    /// 屏幕上能放窗口的区域（去掉底部 Home Bar）。
    fn window_area_of(&self, display_id: u32) -> Option<Rect>;
    fn main_area(&self) -> Option<Rect>;
    fn other_displays(&self) -> Vec<OtherDisplay>;
    fn set_mode(&self, saved: &OtherDisplay, permanently: bool);
}

/// Relative input cannot always prove whether the application consumed every step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoomOutcome {
    Applied,
    NotApplied,
    Uncertain,
}

/// 窗口控制（对应 C# `IWindowControl`）。
pub trait WindowControl: Send + Sync {
    fn exists(&self, window: WindowKey) -> bool;
    /// OS process creation time distinguishes recycled PIDs across recovery.
    fn process_start_stamp(&self, pid: i32) -> Option<u64>;
    /// A verified foreground HWND and its owning process. None if unavailable.
    fn foreground_window(&self) -> Option<WindowKey> { None }
    /// Includes hidden top-level windows. An incomplete scan cannot establish newness.
    fn top_level_windows(&self, _pid: i32) -> Option<Vec<WindowKey>> { None }
    fn focused_text_input(&self, _window: WindowKey) -> bool { false }
    fn saved_placement(&self, _window: WindowKey) -> Option<SavedWindowPlacement> { None }
    fn restore_placement(&self, _window: WindowKey, _saved: SavedWindowPlacement) -> bool { false }
    fn is_shown(&self, window: WindowKey) -> bool;
    /// The application hid this live window (e.g. closed it to the tray).
    fn is_withdrawn(&self, window: WindowKey) -> bool;
    fn look(&self, window: WindowKey) -> Option<WindowLook>;
    /// 把窗口挪到指定位置，返回系统实际给的位置。
    fn move_window(&self, window: WindowKey, frame: Rect) -> Option<Rect>;
    fn set_full_screen(&self, window: WindowKey, on: bool);
    fn set_minimized(&self, window: WindowKey, on: bool);
    fn focus(&self, window: WindowKey);
    fn zoom(&self, window: WindowKey, steps: i32) -> bool;
    fn zoom_outcome(&self, window: WindowKey, steps: i32) -> ZoomOutcome {
        if self.zoom(window, steps) { ZoomOutcome::Applied } else { ZoomOutcome::Uncertain }
    }
    fn shown_windows(&self, pid: i32) -> Vec<WindowInfo>;
    /// 正在弹"要不要保存"之类询问的窗口。
    fn asking_window(&self, pid: i32) -> Option<WindowInfo>;
    fn close(&self, window: WindowKey) -> bool;
    /// 窗口自带关闭按钮的位置（用于把点击翻译成"先归位再关"）。
    fn close_button(&self, window: WindowKey) -> Option<Rect>;
    fn frames(&self, pid: i32) -> HashMap<WindowKey, Rect>;
    fn snapshot(&self) -> HashMap<WindowKey, Rect>;
    /// 把快照里的窗口挪回去，`except` 是本次正在摆的窗口。
    fn restore(&self, snapshot: &HashMap<WindowKey, Rect>, except: Option<WindowKey>);
}

/// App 控制（对应 C# `IAppControl`）。
pub trait AppControl: Send + Sync {
    fn pid_of(&self, app: &AppInfo) -> Option<i32>;
    fn pids(&self, app_id: &str) -> Vec<i32>;
    fn open(&self, app: &AppInfo) -> Option<i32>;
    fn new_window(&self, pid: i32) -> bool;
    /// 从指定窗口新建。该窗口消失时不改用同一进程的其他窗口。
    fn new_window_from(&self, window: WindowKey) -> bool;
    fn quit(&self, pid: i32) -> bool;
    fn force_quit(&self, pid: i32) -> bool;
    fn is_running(&self, pid: i32) -> bool;

    /// 找出该 App 已有的窗口；C# 接口此方法有默认空实现，这里照搬。
    fn app_windows(&self, _app: &AppInfo, _launched_pid: Option<i32>) -> Vec<WindowInfo> {
        Vec::new()
    }

    /// Confirms a candidate from `app_windows` may be reused after an app launch.
    fn can_reuse_window(&self, _app: &AppInfo, _window: &WindowInfo) -> bool {
        true
    }
}

/// 时间线与等待（对应 C# `ITimeline`）。
pub trait Timeline: Send + Sync {
    fn now(&self) -> f64;

    /// 睡一段时间；被取消时提前返回（对应 C# 吞掉 `OperationCanceledException` 的写法）。
    /// 调用方睡醒后自己检查 [`CancelToken::is_cancelled`]。
    fn sleep(&self, seconds: f64, cancel: &CancelToken);
}

/// 真实时间线（对应 C# `SystemTimeline`）：`Instant` + 分片睡眠以便响应取消。
#[derive(Debug, Default)]
pub struct SystemTimeline {
    start: Option<Instant>,
}

impl SystemTimeline {
    pub fn new() -> Self {
        Self { start: Some(Instant::now()) }
    }
}

impl Timeline for SystemTimeline {
    fn now(&self) -> f64 {
        // C# 用进程启动后的秒数；这里以本对象创建时刻为零点。
        self.start.unwrap_or_else(Instant::now).elapsed().as_secs_f64()
    }

    fn sleep(&self, seconds: f64, cancel: &CancelToken) {
        if seconds <= 0.0 {
            return;
        }
        let deadline = Instant::now() + Duration::from_secs_f64(seconds);
        // 分片睡，取消能及时生效（C# 由 Task.Delay 的 token 承担同样职责）。
        while Instant::now() < deadline {
            if cancel.is_cancelled() {
                return;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            std::thread::sleep(left.min(Duration::from_millis(20)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_token_flips_once_cancelled() {
        let token = CancelToken::new();
        assert!(!token.is_cancelled());
        let clone = token.clone();
        clone.cancel();
        assert!(token.is_cancelled(), "克隆共享同一状态");
    }

    #[test]
    fn phone_screen_exception_uses_csharp_default_messages() {
        let failed = PhoneScreenException::new(PhoneScreenErrorKind::CreateFailed);
        assert!(failed.detail.contains("virtual-display-rs"));
        let online = PhoneScreenException::new(PhoneScreenErrorKind::NeverOnline);
        assert!(online.detail.contains("未将其上线"));
        assert_eq!(online.to_string(), online.detail);
        let shared = PhoneScreenException::new(PhoneScreenErrorKind::SharedSource);
        assert!(shared.detail.contains("共享桌面源"));
        assert!(shared.detail.contains("独立扩展屏"));
    }

    #[test]
    fn system_timeline_sleeps_but_stops_early_when_cancelled() {
        let timeline = SystemTimeline::new();
        let start = Instant::now();
        timeline.sleep(0.001, &CancelToken::new());
        assert!(start.elapsed() >= Duration::from_millis(1));

        let token = CancelToken::new();
        token.cancel();
        let start = Instant::now();
        timeline.sleep(5.0, &token);
        assert!(start.elapsed() < Duration::from_secs(1), "取消后应立刻返回");
        // 非正数时长直接返回。
        timeline.sleep(0.0, &CancelToken::new());
    }

    #[test]
    fn window_look_defaults_match_csharp_optional_parameters() {
        let look = WindowLook::new(Rect::new(1.0, 2.0, 3.0, 4.0));
        assert!(!look.full_screen);
        assert!(!look.minimized);
    }
}
