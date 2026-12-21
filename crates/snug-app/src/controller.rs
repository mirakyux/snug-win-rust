//! 应用控制器：把 `snug-core` 的手机屏状态机接到 `snug-win` 的平台实现上。
//!
//! 对应 C# 版 `SnugWin.App.AppController`。区别在于本移植不引 async 运行时：
//! `snug-core::desk::Desk` 的方法只入队，真正的动作在它自己的工作线程里串行执行（对应 C# `SerialLane`）。
//! 控制线程处理界面动作和屏幕愿望；UU 探测在独立线程运行，只发布最新结果。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use snug_core::desk::{
    DeskSet, DeskSetEvents, DeskSetOptions, DeskState, PhoneDisplays, PhoneScreenPhase,
};
use snug_core::session::{ControllerTable, UUSignals};
use snug_core::touch::{TouchOptions, TouchRegion};
use snug_core::windows::{AppInfo, WindowInfo, WindowKey};
use snug_core::{AppConfig, Paths, PhoneScreenMode, Rect};
use snug_win::WinPhoneDisplays;
use snug_win::crossdesk::CrossDeskActivity;
use crate::host_session::{self, HostSession};
use crate::ui::LaunchMode;

/// `snug-win` 的 `WinApps` 已经实现了 core 的 [`AppControl`]
/// （`apps.rs` 的 `impl<S: AppSystem> AppControl for Apps<S>`），控制器直接用真机实现。
mod platform;
mod remote_session;
mod restart;
mod screen_policy;

use platform::PlatformServices;
pub(crate) use remote_session::ReconnectTicket;
use remote_session::{
    CrossDeskScreenNotice, CrossDeskSession, ReconnectControl, asklink_new_display,
    input_session_reset, remote_episode_replaced,
};
pub(crate) use screen_policy::selected_screen_id;
use screen_policy::{active_wishes, match_uu_device_screen, wants_phone_display};

/// 手势钩子抛给**界面**的事件（对应 C# `TouchHookService` 的选区两个事件）。
///
/// 关闭窗口那一路不在这里：它由后台线程直接 `desk.close_placed(handle)` 处理，
/// 不经过界面（界面关掉也没关系）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TouchEvent {
    /// 选区结束（物理像素坐标）→ 界面在选区上方弹"复制"气泡。
    SelectionCompleted(snug_core::Point),
    /// 选区被取消 → 收起气泡。
    SelectionDismissed,
}

/// 钩子线程把事件塞进队列，应用侧每帧取走（对应 C# 里 `Dispatcher.BeginInvoke`）。
#[derive(Default)]
struct TouchEventQueue {
    close: std::sync::Mutex<Vec<u64>>,
    selection: std::sync::Mutex<Vec<TouchEvent>>,
}

impl TouchEventQueue {
    fn push_close(&self, handle: u64) {
        self.close
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(handle);
    }

    fn push(&self, event: TouchEvent) {
        self.selection
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(event);
    }

    fn take_close(&self) -> Vec<u64> {
        std::mem::take(&mut *self.close.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn take_selection(&self) -> Vec<TouchEvent> {
        std::mem::take(&mut *self.selection.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// 给 `TouchHook` 用的事件接收端。
struct HookEvents {
    queue: Arc<TouchEventQueue>,
}

impl snug_win::touch::TouchEvents for HookEvents {
    fn close_window_requested(&self, handle: u64) {
        self.queue.push_close(handle);
    }

    fn selection_completed(&self, at: snug_core::Point) {
        self.queue.push(TouchEvent::SelectionCompleted(at));
    }

    fn selection_dismissed(&self) {
        self.queue.push(TouchEvent::SelectionDismissed);
    }
}

/// 界面线程排给后台线程的 desk 操作。
///
/// 界面线程不直接 `lock()` 那个 `DeskSet`（后台可能正在里面建屏），
/// 而是把要做的动作塞进队列，由后台线程在两次 `idle()` 之间执行。
type DeskAction = Box<dyn FnOnce(&mut DeskSet) + Send>;

const UU_SAMPLE_INTERVAL: Duration = Duration::from_secs(1);
const UU_SAMPLE_MAX_AGE: f64 = 5.0;

struct UuSample {
    sampled_at: f64,
    signals: snug_win::UuSignalSet,
}

type LatestUuSample = Arc<std::sync::Mutex<Option<UuSample>>>;

enum UuReading {
    Fresh(snug_win::UuSignalSet),
    Pending,
    Stale,
}

fn fresh_uu_panel_target(
    connected: bool,
    target: Option<(std::time::Instant, String)>,
) -> Option<String> {
    if !connected {
        return None;
    }
    let (sampled_at, screen_id) = target?;
    (sampled_at.elapsed().as_secs_f64() <= UU_SAMPLE_MAX_AGE).then_some(screen_id)
}

fn read_uu_sample(
    latest: &std::sync::Mutex<Option<UuSample>>,
    now: f64,
    last_sample_at: &mut f64,
) -> UuReading {
    let sample = latest.lock().unwrap_or_else(|e| e.into_inner()).take();
    match sample {
        Some(mut sample) if now - sample.sampled_at <= UU_SAMPLE_MAX_AGE => {
            *last_sample_at = sample.sampled_at;
            if now - sample.sampled_at > 1.5 {
                sample.signals.capture_evidence = Default::default();
                sample.signals.captured_display = None;
            }
            UuReading::Fresh(sample.signals)
        }
        _ if now - *last_sample_at > UU_SAMPLE_MAX_AGE => UuReading::Stale,
        _ => UuReading::Pending,
    }
}

/// One touch screen whose panel has been placed on its verified display.
pub(crate) struct TouchPane {
    display: u32,
    region: TouchRegion,
    panel: Rect,
    browser: bool,
    application: bool,
}

impl TouchPane {
    pub(crate) fn for_display(state: &DeskState, full: Rect, panel: Rect) -> Option<Self> {
        let display = state.display_id?;
        if state.screen_phase != PhoneScreenPhase::Ready
            || state.behavior == snug_core::ScreenBehavior::Computer
        {
            return None;
        }
        let application = !state.list_visible && state.placed.is_some();
        let browser = application
            && state
                .placed
                .as_ref()
                .and_then(|placed| placed.window.app_id.as_deref())
                .is_some_and(snug_win::touch::is_browser_exe);
        Some(Self {
            display,
            region: TouchRegion::for_phone_screen(full, state.close_button),
            panel,
            browser,
            application,
        })
    }
}

struct DeskWorker {
    /// 多屏管理器（对应 C# `DeskSet`）：一块屏一个 desk，共用一条串行队列。
    ///
    /// `DeskSet` 的写操作（`set_wishes`/`set_remote`/`shutdown`）要 `&mut self`，
    /// 所以外面套了 `Mutex`。
    ///
    /// **锁的纪律**（很重要，别破坏）：
    /// - 后台线程在 `idle()` 里会**执行队列里的慢操作**（建屏最长 8 秒 × 4 个候选），
    ///   这段期间锁是被它占着的；
    /// - 所以界面线程**绝不能**在锁上等：读走 [`Controller::snapshots`]（后台每拍刷新），
    ///   写走 [`Controller::pending`] 队列由后台线程代劳。
    ///   之前直接在界面线程 `lock()` 过一次，结果是建屏期间界面整块卡死。
    desks: Arc<std::sync::Mutex<DeskSet>>,
    retain_primary_on_exit: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

/// 控制器：界面读取状态快照。命令行预览只使用配置和显示器查询，不启动后台控制。
pub struct Controller {
    /// 后台线程每拍刷新的状态快照（屏 id → 状态），界面读它就不必碰 `desks` 的锁。
    snapshots: Arc<std::sync::Mutex<std::collections::HashMap<String, DeskState>>>,
    /// 界面线程排给后台线程的 desk 操作（`pull`/`open`/`set_wishes` …）。
    pending: Arc<std::sync::Mutex<Vec<DeskAction>>>,
    /// 最近一次屏配置（wishes 由它算，写屏列表时更新）。
    config: Arc<std::sync::Mutex<AppConfig>>,
    /// 屏配置或当前选择发生变化，唤醒下一次控制循环重新计算愿望。
    screen_policy_changed: Arc<AtomicBool>,
    // Process close requests only after the worker has restored a pinned desktop.
    dismissals: Arc<std::sync::Mutex<PendingDismissals>>,
    /// 安装或授权任务结束后，控制线程才清理残留屏并应用配置。
    driver_startup_pending: Arc<AtomicBool>,
    /// 界面当前显示哪块屏（`None` = 主触控屏）。
    ///
    /// 默认只创建主面板选中的屏。并行显示时，各副屏有独立面板。
    active_screen: Arc<std::sync::Mutex<Option<String>>>,
    /// 手机屏（界面窗口要搬到它的位置上，所以留一份）。
    displays: Arc<WinPhoneDisplays>,
    /// DeskSet 与直接聚焦操作共用同一个 Windows 窗口适配器。
    windows: Arc<snug_win::WinWindows>,
    /// 手势钩子（C# `TouchHookService`）。
    touch: Arc<snug_win::TouchHook>,
    /// UU 远程会话状态机（控制线程消费采样结果，界面读它判断"在不在会话里"）。
    session: Arc<std::sync::Mutex<snug_core::session::RemoteSession>>,
    uu_panel_target: Arc<std::sync::Mutex<Option<(std::time::Instant, String)>>>,
    observed_uu_device: Arc<std::sync::Mutex<Option<(std::time::Instant, String)>>>,
    other_remote_in_episode: Arc<AtomicBool>,
    sunlogin: Arc<std::sync::Mutex<HostSession>>,
    todesk: Arc<std::sync::Mutex<HostSession>>,
    rustdesk: Arc<std::sync::Mutex<crate::rustdesk_session::RustDeskSession>>,
    clock: std::time::Instant,
    reconnect: Arc<std::sync::Mutex<ReconnectControl>>,
    crossdesk_new_screen: Arc<AtomicBool>,
    crossdesk_restart: Arc<std::sync::Mutex<restart::Restart>>,
    keep_screen_on_dismiss: Arc<AtomicBool>,
    asklink_new_screen: Arc<AtomicBool>,
    windows_primary_status: Arc<std::sync::Mutex<Option<crate::primary_session::PrimaryStatus>>>,
    /// 上一次真的装到钩子上的区域；`set_region` 会起线程，不能每帧重复装。
    touch_region: Arc<std::sync::Mutex<Vec<(u32, TouchRegion)>>>,
    /// 钩子抛出的事件队列（关闭窗口 / 选区结束 / 选区取消）。
    touch_events: Arc<TouchEventQueue>,
    /// "选后复制"真正按快捷键的那一层（C# `WindowService.PerformSelectionActionAsync`）。
    selection_actions: Arc<snug_win::WinSelectionActions>,
    running: Arc<AtomicBool>,
    worker: Option<DeskWorker>,
}

impl Controller {
    /// 按配置建起状态机与平台实现，并启动后台线程。
    ///
    /// `on_change` 在状态机每次推送新状态时被调用（界面据此重绘）。
    pub fn start(
        config: &AppConfig,
        paths: &Paths,
        launch_mode: LaunchMode,
        on_change: impl Fn() + Send + Sync + 'static,
        log: impl Fn(&str) + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let borrow_uu = config.use_uu_super_screen;
        // Compose concrete Windows services once; the remainder of this method only
        // orchestrates their lifetimes and preserves the existing worker ordering.
        let touch_events = Arc::new(TouchEventQueue::default());
        let platform = PlatformServices::from_windows(paths, config, touch_events.clone());
        let clock = std::time::Instant::now();
        let mut controller = Self {
            snapshots: Arc::default(),
            pending: Arc::default(),
            config: Arc::new(std::sync::Mutex::new(config.clone())),
            screen_policy_changed: Arc::new(AtomicBool::new(true)),
            dismissals: Arc::default(),
            driver_startup_pending: Arc::new(AtomicBool::new(!borrow_uu)),
            active_screen: Arc::default(),
            displays: platform.displays,
            windows: platform.windows,
            touch: platform.touch,
            session: Arc::default(),
            observed_uu_device: Arc::default(),
            uu_panel_target: Arc::default(),
            other_remote_in_episode: Arc::default(),
            sunlogin: Arc::default(),
            todesk: Arc::default(),
            rustdesk: Arc::default(),
            clock,
            reconnect: Arc::default(),
            crossdesk_new_screen: Arc::default(),
            crossdesk_restart: Arc::default(),
            keep_screen_on_dismiss: Arc::default(),
            asklink_new_screen: Arc::default(),
            windows_primary_status: Arc::default(),
            touch_region: Arc::default(),
            touch_events,
            selection_actions: platform.selection_actions,
            running: Arc::new(AtomicBool::new(launch_mode != LaunchMode::Preview)),
            worker: None,
        };
        // 即使屏幕列表为空，DeskSet 也会发现并处理上次会话的恢复记录。
        // 在创建它和启动任何远控探测线程之前就结束预览初始化。
        if launch_mode == LaunchMode::Preview {
            log("只读预览，跳过桌面恢复和远控探测");
            return Ok(controller);
        }
        let manage_system_primary = launch_mode == LaunchMode::Normal;

        // 会话状态机与它用的时钟：`DeskSetEvents::topology_changing` 回调也要用到
        // （C# `_desks.TopologyChanging += () => _session.NoteSelfInducedChange(now)`），
        // 所以两边必须是同一个 `RemoteSession`、同一根时间轴。
        let on_change = Arc::new(on_change);
        let ui_changed = on_change.clone();
        let events = DeskSetEvents {
            state_changed: Some(Arc::new(move || ui_changed())),
            gone: None,
            topology_changing: Some(Arc::new({
                let session = controller.session.clone();
                move || {
                    if let Ok(mut session) = session.lock() {
                        session.note_self_induced_change(clock.elapsed().as_secs_f64());
                    }
                }
            })),
            log: Some(Arc::new(log)),
        };
        let options = DeskSetOptions {
            timeline: None,
            default_zoom: config.zoom_steps,
            tablet_default_zoom: config.tablet_zoom_steps,
            events,
        };

        let desks = Arc::new(std::sync::Mutex::new(DeskSet::new(
            controller.displays.clone(),
            controller.windows.clone(),
            platform.apps,
            paths,
            options,
        )));
        let startup_displays = controller.displays.clone();
        let mut primary = crate::primary_session::PrimarySession::new(paths, startup_displays.clone());
        controller.windows_primary_status = primary.status.clone();
        let retain_primary_on_exit = Arc::new(AtomicBool::new(false));
        let retain_on_exit = retain_primary_on_exit.clone();
        let driver_startup_worker = controller.driver_startup_pending.clone();
        let running = controller.running.clone();
        let stop = running.clone();
        let desks_worker = desks.clone();
        let latest_uu: LatestUuSample = Arc::new(std::sync::Mutex::new(None));
        let target_worker = controller.uu_panel_target.clone();
        let uu_sensor_factory = platform.uu_sensor_factory;
        {
            let observed_device = controller.observed_uu_device.clone();
            let capture_paths = paths.clone();
            let latest = latest_uu.clone();
            let stop = running.clone();
            // UIA 调用可能被外部进程卡住：控制线程读最新结果，退出时也不等待探测线程。
            std::thread::Builder::new()
                .name("snug-uu-sampler".to_string())
                .spawn(move || {
                    let sensor = uu_sensor_factory();
                    let mut had_target = false;
                    while stop.load(Ordering::Relaxed) {
                        let began = std::time::Instant::now();
                        let sampled_at = began.duration_since(clock).as_secs_f64();
                        let signals = sensor.sample(sampled_at);
                        let elapsed = began.elapsed();
                        if !stop.load(Ordering::Relaxed) {
                            break;
                        }
                        snug_win::uu::publish_capture_target(
                            &capture_paths,
                            &signals,
                            &mut had_target,
                        );
                        *observed_device.lock().unwrap_or_else(|e| e.into_inner()) = signals
                            .controllers
                            .single_named_controller()
                            .filter(|_| signals.client_running)
                            .map(|name| (began, name.to_owned()));
                        *latest.lock().unwrap_or_else(|e| e.into_inner()) = Some(UuSample {
                            sampled_at,
                            signals,
                        });
                        if elapsed > UU_SAMPLE_INTERVAL {
                            crate::warn!("UU：一次探测耗时 {} ms", elapsed.as_millis());
                        }
                        std::thread::sleep(UU_SAMPLE_INTERVAL.saturating_sub(elapsed));
                    }
                })
                .map_err(|error| {
                    std::io::Error::new(error.kind(), trf!(
                        "无法启动 UU 探测线程：{error}",
                        "Could not start UU detection: {error}",
                        "UU の検出を開始できませんでした：{error}"
                    ))
                })?;
        }
        let session_worker = controller.session.clone();
        let initial_mode = config.phone_screen_mode();
        let config_worker = controller.config.clone();
        let dismissals_worker = controller.dismissals.clone();
        let screen_policy_worker = controller.screen_policy_changed.clone();
        let other_remote_worker = controller.other_remote_in_episode.clone();
        controller.sunlogin = host_session::start(
            host_session::SUNLOGIN, config.sunlogin_enabled, clock, running.clone(),
        );
        let sunlogin_worker = controller.sunlogin.clone();
        controller.todesk = host_session::start(
            host_session::TODESK, config.todesk_enabled, clock, running.clone(),
        );
        let todesk_worker = controller.todesk.clone();
        controller.rustdesk = crate::rustdesk_session::start(config.rustdesk_enabled, clock, running.clone());
        let rustdesk_worker = controller.rustdesk.clone();
        let reconnect_worker = controller.reconnect.clone();
        let crossdesk_new_screen_worker = controller.crossdesk_new_screen.clone();
        let restart_worker = controller.crossdesk_restart.clone();
        let keep_on_dismiss_worker = controller.keep_screen_on_dismiss.clone();
        let asklink_new_worker = controller.asklink_new_screen.clone();
        let latest_crossdesk = Arc::new(std::sync::Mutex::new(None));
        let crossdesk_sensor_factory = platform.crossdesk_sensor_factory;
        {
            let latest = latest_crossdesk.clone();
            let config = controller.config.clone();
            let stop = running.clone();
            let sampler = std::thread::Builder::new()
                .name("snug-crossdesk-sampler".into())
                .spawn(move || {
                    let sensor = crossdesk_sensor_factory();
                    while stop.load(Ordering::Relaxed) {
                        let began = std::time::Instant::now();
                        let enabled = config
                            .lock()
                            .map(|cfg| cfg.crossdesk_enabled)
                            .unwrap_or(false);
                        let value = enabled
                            .then(|| (began.duration_since(clock).as_secs_f64(), sensor.read()));
                        *latest.lock().unwrap_or_else(|e| e.into_inner()) = value;
                        std::thread::sleep(UU_SAMPLE_INTERVAL.saturating_sub(began.elapsed()));
                    }
                });
            if let Err(error) = sampler {
                crate::warn!("无法启动 CrossDesk 探测线程：{error}");
            }
        }
        let active_screen_worker = controller.active_screen.clone();
        let snapshots_worker = controller.snapshots.clone();
        let pending_worker = controller.pending.clone();
        let touch_region_worker = controller.touch_region.clone();
        let touch_worker = controller.touch.clone();
        let touch_events_worker = controller.touch_events.clone();
        let worker = match std::thread::Builder::new()
            .name("snug-desk-idle".to_string())
            .spawn(move || {
                // 显示设置变化：C# 用 `SystemEvents.DisplaySettingsChanged`，
                // 我们轮询显示器拓扑签名（更省事，也不需要消息窗）。
                use snug_win::display::DisplayApi;
                let display = snug_win::WinDisplay::new();
                let mut last_topology: Option<Vec<(u32, i32, i32, i32, i32)>> = None;
                // 与 `topology_changing` 回调共用同一根时间轴（会话状态机内部按秒比较）。
                let started = clock;
                let mut last_session_poll = -1.0_f64;
                let mut last_uu_sample = 0.0_f64;
                let mut uu_sample_stale = false;
                let mut crossdesk_session = CrossDeskSession::default();
                let mut crossdesk_screen_notice = CrossDeskScreenNotice::default();
                let mut last_crossdesk_activity = CrossDeskActivity::Unknown;
                let mut asklink_session = CrossDeskSession::default();
                let mut asklink_screens = None;
                let mut previous_sources = [false; 6];
                let mut previous_interruptions = [false; 6];
                let mut previous_crossdesk_host = None;
                let mut replaced_episode = false;
                let mut in_episode = false;
                let mut was_in_episode = false;
                let mut last_mode = initial_mode;
                let mut previously_kept_windows = false;
                let mut released_primary = 0;
                let mut last_topology_check = -1.0_f64;
                let mut last_check_returns = -1.0_f64;
                let mut last_connected = false;
                let mut last_signals = None;
                let mut last_capture_display = None;
                let mut panel_handle = None;
                let mut startup_recovered = false;
                let mut next_primary_recovery = 0.0;
                let mut next_orphan_retry = None;
                while stop.load(Ordering::Relaxed) {
                    // 界面排过来的动作先做（只是入队，很快）：这样界面线程永远不用在
                    // `DeskSet` 的锁上等——那把锁在 `idle()` 里可能被建屏占住好几秒。
                    let actions: Vec<DeskAction> = pending_worker
                        .lock()
                        .map(|mut queue| std::mem::take(&mut *queue))
                        .unwrap_or_default();
                    if !actions.is_empty()
                        && let Ok(mut desks) = desks_worker.lock()
                    {
                        for action in actions {
                            action(&mut desks);
                        }
                    }
                    // 状态快照：发一份给界面（后台线程是唯一的发布者）。
                    publish_snapshots(&desks_worker, &snapshots_worker, on_change.as_ref());
                    if clear_touch_region_if_offline(&snapshots_worker, &touch_region_worker, &|regions| {
                        if regions.is_empty() { touch_worker.set_passthrough_regions(Vec::new(), None); }
                        touch_worker.set_regions(regions);
                    }) {
                        crate::info!("手势钩子：已移除离线屏幕");
                    }
                    // **不要在这里调 `DeskSet::idle()`**（砌复查的结论）：
                    // 它不是"排空队列"，而是"等到所有 desk 都 quiet"——
                    // 有 watch 在跑时要等到 watch 结束（打开窗口 30s、退出 10s、
                    // 卡死跟随再 60s），而且期间是忙等、吃满一个核。
                    // 更糟的是这期间 `set_wishes` 进不去，会话结束时撤屏会被推迟，
                    // "退出远控后虚拟屏还挂着"那个 bug 会原样复现。
                    // 重试与 watch 都是独立线程、自己会推进；`check_returns` 只是入队。
                    // `check_returns` 在有 left-behind 条目时要枚举窗口、读标题，
                    // 单次真机实测 **3 秒**。原先每拍（500ms）入队 → 生产 2 个/秒、
                    // 消费 0.33 个/秒 → 共享队列无限积压（`[lane] 动作排队 219.8s`），
                    // 用户点 App 要排几分钟才执行。现在 5 秒一次：被接管的窗口晚几秒
                    // 回来用户无感，队列也不会被堵。
                    let now = started.elapsed().as_secs_f64();
                    if now - last_check_returns >= 5.0 {
                        last_check_returns = now;
                        if let Ok(desks) = desks_worker.lock() {
                            desks.check_returns();
                        }
                    }
                    publish_snapshots(&desks_worker, &snapshots_worker, on_change.as_ref());
                    // 用户点了窗口自带的关闭按钮（C# `_desks.ClosePlaced(handle)`）。
                    for handle in touch_events_worker.take_close() {
                        crate::info!("手势：点了窗口关闭按钮，关掉 {handle:#x}");
                        if let Ok(desks) = desks_worker.lock() {
                            desks.close_placed(handle);
                        }
                    }
                    let now = started.elapsed().as_secs_f64();
                    let poll_session = now - last_session_poll >= 1.0;
                    if poll_session {
                        last_session_poll = now;
                        let signals = match read_uu_sample(&latest_uu, now, &mut last_uu_sample) {
                            UuReading::Fresh(sampled) => {
                                if uu_sample_stale {
                                    crate::info!("UU：探测已恢复");
                                    uu_sample_stale = false;
                                }
                                let display = sampled.captured_display;
                                if last_capture_display != Some(display) {
                                    crate::info!("UU：当前捕获显示器={display:?}");
                                    last_capture_display = Some(display);
                                }
                                let panel = display.and_then(|target| {
                                    let ready = snapshots_worker.lock().ok()?.clone();
                                    let mut matches = ready.iter().filter(|(_, s)| {
                                        s.screen_phase == PhoneScreenPhase::Ready && s.display_id
                                            .and_then(|id| startup_displays.projection_monitor(id)).is_some_and(|m| m.stable_id == target)
                                    }).map(|(id, _)| id.clone());
                                    let id = matches.next()?;
                                    matches.next().is_none().then_some(id)
                                });
                                if let Ok(mut previous) = target_worker.lock() {
                                    let changed = previous.as_ref().map(|(_, id)| id) != panel.as_ref();
                                    *previous = panel.map(|id| (clock + Duration::from_secs_f64(last_uu_sample), id));
                                    if changed { on_change(); }
                                }
                                let summary = (
                                    sampled.client_running,
                                    sampled.client_visible,
                                    sampled.capture_active,
                                    sampled.peer_active,
                                    sampled.controllers.names.len(),
                                    sampled.controllers.readable,
                                    matches!(sampled.capture_evidence, snug_core::session::UuCaptureEvidence::HardwareEncoding),
                                );
                                if last_signals != Some(summary) {
                                    crate::info!(
                                        "UU 探测：客户端={} 服务端可见窗候选={} 推流={:?} 对端={} 控制端={}（{}）视频编码={}",
                                        summary.0,
                                        summary.1,
                                        summary.2,
                                        summary.3,
                                        summary.4,
                                        if summary.5 { "可读" } else { "读不到" },
                                        summary.6,
                                    );
                                    last_signals = Some(summary);
                                }
                                Some((sampled.to_signals(), sampled.client_running || sampled.server_running))
                            }
                            UuReading::Pending => None,
                            UuReading::Stale => {
                                if !uu_sample_stale {
                                    crate::warn!(
                                        "UU：超过 {UU_SAMPLE_MAX_AGE} 秒没有新鲜探测结果，按无新证据推进会话"
                                    );
                                    uu_sample_stale = true;
                                }
                                Some((UUSignals {
                                    overlay_visible: false,
                                    controllers: ControllerTable::unreadable(),
                                    capture_active: None,
                                    capture_evidence: Default::default(),
                                }, true)) // The sampler cannot currently tell whether UU exited.
                            }
                        };
                        // 会话判定用 `RemoteSession`（不只是 ConnectionTracker）：C# 的
                        // `_session.InEpisode` 决定"该不该有屏"，中断后还有一段重连窗口，
                        // 单用 `ConnectionTracker` 会把这段丢掉。
                        let (background_wait, crossdesk_enabled, asklink_enabled, auto_restart) = {
                            let cfg = config_worker.lock().unwrap_or_else(|e| e.into_inner());
                            (cfg.uu_background_wait, cfg.crossdesk_enabled, cfg.asklink_enabled, cfg.crossdesk_restart_when_idle)
                        };
                        let (connected, controllers_len, ended) = {
                            let mut session =
                                session_worker.lock().unwrap_or_else(|e| e.into_inner());
                            let ended = signals.is_some_and(|(signals, host_may_be_running)| {
                                session.update_with_background_wait(&signals, now, background_wait && host_may_be_running).iter().any(|t| {
                                    matches!(t, snug_core::session::SessionTransition::Ended)
                                })
                            });
                            (
                                session.is_connected(),
                                session.controllers().len(),
                                ended,
                            )
                        };
                        if connected != last_connected {
                            last_connected = connected;
                            crate::info!(
                                "远程会话：{}（控制端 {} 个）",
                                if connected { "已连入" } else { "已断开" },
                                controllers_len
                            );
                        }
                        if ended {
                            crate::info!("UU：本次远程会话结束");
                        }
                        let crossdesk_reading = latest_crossdesk.lock().ok().and_then(|sample| sample.clone())
                            .filter(|(at, _)| crossdesk_enabled && now - *at <= UU_SAMPLE_MAX_AGE)
                            .map(|(_, reading)| reading);
                        let crossdesk_activity = crossdesk_reading.as_ref().map_or(CrossDeskActivity::Unknown, |r| r.activity);
                        // Missing one sample is routine. Log only explicit results or a sustained loss
                        // of the episode so the diagnostic log does not oscillate every poll.
                        let crossdesk_ended = crossdesk_session.update(crossdesk_enabled, crossdesk_activity, now);
                        let asklink_reading = if asklink_enabled { snug_win::asklink::sample() } else { CrossDeskActivity::Inactive };
                        let asklink_ended = asklink_session.update(asklink_enabled, asklink_reading, now);
                        let mut sunlogin = sunlogin_worker.lock().unwrap_or_else(|e| e.into_inner());
                        let sunlogin_ended = sunlogin.take_ended(now);
                        let mut todesk = todesk_worker.lock().unwrap_or_else(|e| e.into_inner());
                        let todesk_ended = todesk.take_ended(now);
                        let mut rustdesk = rustdesk_worker.lock().unwrap_or_else(|e| e.into_inner());
                        let rustdesk_ended = rustdesk.take_ended(now);
                        let rustdesk_replaced = rustdesk.take_replaced();
                        let rustdesk_interrupted = rustdesk.take_interrupted();
                        let (uu_in_episode, reconnect_ticket) = {
                            let mut uu = session_worker.lock().unwrap_or_else(|e| e.into_inner());
                            let mut reconnect = reconnect_worker.lock().unwrap_or_else(|e| e.into_inner());
                            if reconnect.reconcile(&mut uu, &mut crossdesk_session, &mut sunlogin.episode, &mut asklink_session.episode, &mut rustdesk.episode, &mut todesk.episode) {
                                crate::info!("用户在等待重连时结束了本次远程");
                            }
                            (uu.in_episode(), reconnect.offered)
                        };
                        let crossdesk_active = crossdesk_session.episode.is_active();
                        let sunlogin_active = sunlogin.episode.is_active();
                        let todesk_active = todesk.episode.is_active();
                        let rustdesk_active = rustdesk.episode.is_active();
                        let interruptions = [
                            session_worker.lock().unwrap_or_else(|e| e.into_inner()).episode().interrupted_since().is_some(),
                            crossdesk_session.episode.interrupted_since().is_some(),
                            sunlogin.episode.interrupted_since().is_some(),
                            asklink_session.episode.interrupted_since().is_some(),
                            rustdesk.episode.interrupted_since().is_some(),
                            todesk.episode.interrupted_since().is_some(),
                        ];
                        let crossdesk_host = crossdesk_reading.as_ref().and_then(|r| r.host.clone());
                        let host_replaced = crossdesk_host.as_ref().is_some_and(|host| previous_crossdesk_host.as_ref().is_some_and(|old| old != host));
                        if crossdesk_host.is_some() { previous_crossdesk_host = crossdesk_host; }
                        let ended_sources = [ended, crossdesk_ended, sunlogin_ended, asklink_ended, rustdesk_ended, todesk_ended];
                        if input_session_reset(previous_interruptions, interruptions, ended_sources)
                            || rustdesk_replaced || rustdesk_interrupted || host_replaced
                        {
                            touch_worker.reset_session();
                        }
                        previous_interruptions = interruptions;
                        drop(rustdesk);
                        drop(todesk);
                        drop(sunlogin);
                        // The cursor can drift back onto a hidden screen during the reconnect window.
                        if should_return_interrupted_cursor(
                            manage_system_primary && !borrow_uu,
                            reconnect_ticket,
                            &config_worker.lock().unwrap_or_else(|e| e.into_inner()),
                        ) {
                            startup_displays.return_interrupted_cursor();
                        }
                        let asklink_active = asklink_session.episode.is_active();
                        let crossdesk_exclusive = crossdesk_activity == CrossDeskActivity::Active && !uu_in_episode && !sunlogin_active && !asklink_active && !rustdesk_active && !todesk_active;
                        let asklink_exclusive = asklink_reading == CrossDeskActivity::Active && !uu_in_episode && !sunlogin_active && !crossdesk_active && !rustdesk_active && !todesk_active;
                        keep_on_dismiss_worker.store(crossdesk_active || asklink_active, Ordering::Release);
                        let ready_screens = if crossdesk_enabled || asklink_enabled {
                            let states = snapshots_worker.lock().unwrap_or_else(|e| e.into_inner());
                            states.iter().filter_map(|(id, state)| {
                                if state.screen_phase != PhoneScreenPhase::Ready { return None; }
                                state.display_id.map(|display_id| (id.clone(), display_id))
                            }).collect::<Vec<_>>()
                        } else {
                            Vec::new()
                        };
                        let asklink_late = asklink_new_display(&mut asklink_screens, asklink_reading, &ready_screens);
                        if asklink_new_worker.swap(asklink_late && asklink_exclusive, Ordering::Relaxed) != (asklink_late && asklink_exclusive) { on_change(); }
                        touch_worker.set_asklink_enabled(asklink_exclusive);
                        let late_screen = crossdesk_screen_notice.observe(crossdesk_enabled, crossdesk_reading.as_ref(), &ready_screens, now);
                        let confirmed_unreachable = crossdesk_reading.as_ref().and_then(|r| r.slots.as_deref()).and_then(|slots| {
                            let ready = ready_screens.iter().map(|(id, display_id)| {
                                let monitor = startup_displays.projection_monitor(*display_id)?;
                                Some((id.clone(), monitor.stable_id))
                            }).collect::<Option<Vec<_>>>()?;
                            snug_win::crossdesk::any_unreachable(slots, &display.active_monitors(), &ready)
                        });
                        let show_notice = confirmed_unreachable.unwrap_or(late_screen) && !uu_in_episode && !sunlogin_active && !asklink_active && !rustdesk_active && !todesk_active;
                        if crossdesk_new_screen_worker.swap(show_notice, Ordering::Relaxed) != show_notice {
                            on_change();
                        }
                        other_remote_worker.store(crossdesk_active || sunlogin_active || asklink_active || rustdesk_active || todesk_active, Ordering::Relaxed);
                        if asklink_active != previous_sources[3] || asklink_ended && asklink_active {
                            crate::info!("连连控：{}", if asklink_active { "检测到被控桌面会话" } else { "本次远程会话结束" });
                        }
                        if sunlogin_active != previous_sources[2] || sunlogin_ended && sunlogin_active {
                            crate::info!("向日葵：{}", if sunlogin_active { "检测到被控桌面会话" } else { "本次远程会话结束" });
                        }
                        if (crossdesk_activity != CrossDeskActivity::Unknown || crossdesk_ended)
                            && crossdesk_activity != last_crossdesk_activity
                        {
                            crate::info!("CrossDesk：会话观测={crossdesk_activity:?}");
                            last_crossdesk_activity = crossdesk_activity;
                        }
                        touch_worker.set_crossdesk_enabled(crossdesk_exclusive);
                        if rustdesk_active != previous_sources[4] || rustdesk_ended && rustdesk_active {
                            crate::info!("RustDesk：{}", if rustdesk_active { "检测到被控桌面会话" } else { "本次远程会话结束" });
                        }
                        if todesk_active != previous_sources[5] || todesk_ended && todesk_active {
                            crate::info!("ToDesk：{}", if todesk_active { "检测到被控桌面会话" } else { "本次远程会话结束" });
                        }
                        let sources = [uu_in_episode, crossdesk_active, sunlogin_active, asklink_active, rustdesk_active, todesk_active];
                        in_episode = sources.contains(&true);
                        let restart = restart_worker.lock().unwrap_or_else(|e| e.into_inner()).observe(
                            crossdesk_reading.as_ref(), manage_system_primary && !in_episode
                                && last_uu_sample > 0.0 && now - last_uu_sample <= UU_SAMPLE_MAX_AGE,
                            auto_restart, confirmed_unreachable, &ready_screens,
                        );
                        if let Some(host) = restart { restart::Restart::launch(&restart_worker, host); }
                        replaced_episode |= remote_episode_replaced(previous_sources, sources, [ended, crossdesk_ended, sunlogin_ended, asklink_ended, rustdesk_ended, todesk_ended]);
                        previous_sources = sources;
                        if let Ok(desks) = desks_worker.lock() {
                            desks.verify_input_placement(crossdesk_exclusive);
                        }
                    }
                    // 授权由独立任务处理。期间继续探测会话，等授权任务完成后先清残留屏，
                    // 再按最新的会话和设置建立屏幕。
                    let changed = screen_policy_worker.swap(false, Ordering::AcqRel);
                    let authorization_pending = driver_startup_worker.load(Ordering::Acquire);
                    if !authorization_pending && primary.can_cleanup_orphans()
                        && next_orphan_retry.is_some_and(|deadline| now >= deadline)
                    {
                        next_orphan_retry = startup_displays.retry_startup_orphans().then_some(now + 5.0);
                    }
                    if should_apply_screen_policy(
                        authorization_pending,
                        startup_recovered,
                        poll_session || changed,
                    ) {
                        if !startup_recovered {
                            if manage_system_primary {
                                if now < next_primary_recovery {
                                    std::thread::sleep(Duration::from_millis(50));
                                    continue;
                                }
                                if let Ok(desks) = desks_worker.lock() && !primary.startup(&desks) {
                                    next_primary_recovery = now + 5.0;
                                    retain_on_exit.store(true, Ordering::Release);
                                    continue;
                                }
                                retain_on_exit.store(false, Ordering::Release);
                            }
                            if manage_system_primary && primary.can_cleanup_orphans() {
                                next_orphan_retry = startup_displays.cleanup_orphans().then_some(now + 5.0);
                            }
                            if let Ok(desks) = desks_worker.lock() {
                                desks.recover();
                            }
                            startup_recovered = true;
                            if !stop.load(Ordering::Relaxed) {
                                break;
                            }
                        }
                        let active = active_screen_worker
                            .lock()
                            .ok()
                            .and_then(|guard| guard.clone());
                        let external_ready = !borrow_uu || startup_displays.uu_super_available();
                        let (mode, keep_windows, pin, primary_release, wishes) = {
                            let config =
                                config_worker.lock().unwrap_or_else(|e| e.into_inner());
                            let mode = config.phone_screen_mode();
                            let mut requests = dismissals_worker.lock().unwrap_or_else(|e| e.into_inner());
                            if replaced_episode || was_in_episode && !in_episode || mode == PhoneScreenMode::Off
                                || requests.keep_online.as_ref().is_some_and(|id| !config.effective_screens().iter()
                                    .any(|screen| screen.enabled && &screen.id == id)) {
                                requests.keep_online = None;
                            }
                            let release = requests.primary_release;
                            let mut wishes = active_wishes(&config, in_episode, active.as_deref());
                            if !borrow_uu && let Some(id) = &requests.keep_online
                                && !wishes.iter().any(|wish| &wish.id == id)
                                && let Some(wish) = snug_core::screen_plan::ScreenPlan::wishes(&config, true, false)
                                    .into_iter().find(|wish| &wish.id == id) {
                                wishes.push(wish);
                            }
                            (mode, config.keep_windows_between_sessions, config.windows_primary_screen.clone(), release,
                                if manage_system_primary && external_ready { wishes }
                                else { Vec::new() })
                        };
                        if let Ok(mut desks) = desks_worker.lock() {
                            if manage_system_primary && !reconcile_primary_selection(
                                &mut released_primary, primary_release, pin.as_deref(),
                                |screen| {
                                    if screen.is_some() && screen_policy_worker.load(Ordering::Acquire) {
                                        return false;
                                    }
                                    primary.reconcile(&desks, screen)
                                },
                            ) {
                                // Let outstanding return operations finish before retiring their display.
                                continue;
                            }
                            let to_dismiss = {
                                let latest = config_worker.lock().unwrap_or_else(|e| e.into_inner());
                                if screen_policy_worker.load(Ordering::Acquire) {
                                    continue;
                                }
                                let mut requests = dismissals_worker.lock().unwrap_or_else(|e| e.into_inner());
                                let Some(ids) = requests.after_reconcile(pin.as_deref(), latest.windows_primary_screen.as_deref()) else {
                                    // The user picked another primary while Windows was restoring.
                                    // Recompute wishes before retiring any of the existing desks.
                                    continue;
                                };
                                ids
                            };
                            if replaced_episode && mode != PhoneScreenMode::Always && pin.is_none() {
                                desks.set_remote(false);
                                desks.set_wishes(Vec::new());
                            }
                            desks.set_remote(in_episode);
                            desks.set_wishes(wishes);
                            let episode_ended = replaced_episode || was_in_episode && !in_episode;
                            let retention_disabled = mode == PhoneScreenMode::Always && !in_episode
                                && previously_kept_windows && !keep_windows;
                            let screens_retained = mode == PhoneScreenMode::Always
                                || mode == PhoneScreenMode::WhileConnected && pin.is_some();
                            if screens_retained && (episode_ended || retention_disabled) {
                                let keep_all = mode == PhoneScreenMode::Always && keep_windows;
                                if !replaced_episode && !retention_disabled {
                                    desks.finish_disconnected_session(keep_all, pin.as_deref());
                                } else if let Some(pin) = pin.as_deref() && !keep_all {
                                    desks.finish_pinned_session(pin);
                                } else {
                                    desks.finish_retained_screen_session(keep_all);
                                }
                            } else if mode == PhoneScreenMode::Always && (was_in_episode != in_episode || last_mode != mode) {
                                desks.reset_retained_screen_session(false);
                            }
                            for id in to_dismiss {
                                if desks.state_of(&id).is_some() { desks.dismiss_screen(&id); }
                            }
                        }
                        was_in_episode = in_episode;
                        replaced_episode = false;
                        last_mode = mode;
                        previously_kept_windows = mode == PhoneScreenMode::Always && keep_windows;
                    }
                    if now - last_topology_check >= 2.0 {
                        last_topology_check = now;
                        // 删除请求失败时拓扑不会变化，善后仍需定时推进。
                        let monitors = display.active_monitors();
                        if let Ok(desks) = desks_worker.lock() {
                            desks.settle_displays();
                            desks.check_ready_displays(monitors.iter().filter_map(|monitor| {
                                Some((monitor.virtual_display_id?, monitor.device_name.clone()))
                            }).collect());
                        }
                        let topology: Vec<(u32, i32, i32, i32, i32)> = monitors
                            .iter()
                            .map(|monitor| {
                                (
                                    monitor.stable_id,
                                    monitor.bounds.x as i32,
                                    monitor.bounds.y as i32,
                                    monitor.bounds.width as i32,
                                    monitor.bounds.height as i32,
                                )
                            })
                            .collect();
                        if let Some(previous) = &last_topology
                            && *previous != topology
                        {
                            if manage_system_primary { primary.topology_changed(); }
                            crate::info!(
                                "显示器拓扑变化（{} → {} 块屏），通知状态机重新核对",
                                previous.len(),
                                topology.len()
                            );
                            if let Ok(desks) = desks_worker.lock() {
                                desks.displays_changed();
                            }
                        }
                        last_topology = Some(topology);

                        // 不依赖 egui 出帧：屏幕已就绪但窗口仍在屏外时由后台搬回。
                        // 只恢复本进程的面板；已在屏内的底栏/设置不被改成整屏。
                        let selected = active_screen_worker.lock().ok().and_then(|s| s.clone());
                        let primary = config_worker.lock().ok()
                            .and_then(|cfg| selected_screen_id(&cfg, selected.as_deref()));
                        let ready = primary.and_then(|id| snapshots_worker.lock().ok()
                            .and_then(|states| states.get(&id).cloned()))
                            .filter(|s| s.screen_phase == PhoneScreenPhase::Ready);
                        if let Some(state) = ready
                            && let Some(screen) = state.display_id.and_then(|id| startup_displays.projection_monitor(id))
                        {
                            if panel_handle.is_none() {
                                panel_handle = snug_win::find_own_window(crate::ui::window_title());
                            }
                            if let Some(hwnd) = panel_handle {
                                match snug_win::frame_of(hwnd) {
                                    Some(frame) => {
                                        if let Some(bounds) = panel_recovery_bounds(&state, frame, screen.bounds) {
                                            let mut request = snug_win::PlacementRequest::new(bounds);
                                            request.no_activate = true;
                                            if snug_win::apply_placement(hwnd, &request) {
                                                crate::info!("面板恢复：手机屏已就绪，将屏外窗口搬回 {}", bounds.short());
                                                on_change();
                                            }
                                        }
                                    }
                                    None => panel_handle = None,
                                }
                            }
                        }
                    }
                    // UI 动作和状态快照不应各等半秒；较重探测仍由各自的秒级门限控制。
                    std::thread::sleep(Duration::from_millis(50));
                }
                if manage_system_primary && startup_recovered && let Ok(desks) = desks_worker.lock() {
                    retain_on_exit.store(!primary.finish(&desks), Ordering::Release);
                }
            })
        {
            Ok(worker) => worker,
            Err(error) => {
                // The sampler may be blocked inside an external UIA provider; signal it
                // to stop, but do not block startup cleanup waiting for an uncancellable COM call.
                running.store(false, Ordering::Relaxed);
                return Err(std::io::Error::new(
                    error.kind(),
                    trf!(
                        "无法启动手机屏控制线程：{error}",
                        "Could not start the phone display controller: {error}",
                        "スマホ画面の制御を開始できませんでした：{error}"
                    ),
                ));
            }
        };

        controller.worker = Some(DeskWorker {
            desks,
            retain_primary_on_exit,
            handle: worker,
        });
        Ok(controller)
    }

    /// 主触控屏的 id（单屏界面默认操作的那块）。
    fn primary_screen_id(&self) -> Option<String> {
        let config = self.config.lock().ok()?;
        selected_screen_id(&config, None)
    }

    pub fn uu_streamed_panel(&self) -> Option<String> {
        let connected = self.session.lock().ok()?.is_connected();
        fresh_uu_panel_target(connected, self.uu_panel_target.lock().ok()?.clone())
    }

    pub fn screen_for_current_uu_device(&self) -> Option<String> {
        if !self.session.lock().ok()?.is_connected() {
            return None;
        }
        let device = self.observed_uu_device.lock().ok()?.clone()?;
        if device.0.elapsed().as_secs_f64() > UU_SAMPLE_MAX_AGE {
            return None;
        }
        match_uu_device_screen(&self.config.lock().ok()?.effective_screens(), &device.1)
    }

    /// 所有已启用屏幕的 `(id, Windows/UU 短名 · 界面名)`，按配置顺序。
    pub fn enabled_screens(&self) -> Vec<(String, String)> {
        let Ok(config) = self.config.lock() else {
            return Vec::new();
        };
        config
            .effective_screens()
            .into_iter()
            .filter(|screen| screen.enabled)
            .map(|screen| {
                let label = screen_label(&screen);
                (screen.id, label)
            })
            .collect()
    }

    /// Read all desks from one snapshot so a second failure cannot hide the first.
    pub fn failed_resolution_screens(&self) -> Vec<String> {
        let states = self.snapshots.lock().unwrap_or_else(|e| e.into_inner());
        states.iter()
            .filter(|(_, state)| state.notice == Some(snug_core::desk::DeskNotice::ReshapeFailed))
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// 指定屏的状态快照；`None` 表示"主触控屏"。
    ///
    /// **只读后台线程发布的快照**，绝不在 `DeskSet` 的锁上等：那把锁属于后台线程，
    /// 而它可能在等一条慢动作（建屏/等窗口），界面每帧都要读状态（见字段上的锁纪律）。
    ///
    /// 指定了 id 却查不到时返回默认值，**不要**退到"随便拿一块屏"：
    /// `HashMap` 的迭代顺序是随机的，多块 desk 时会静默显示错的那块。
    pub fn state_of(&self, screen_id: Option<&str>) -> DeskState {
        let id = screen_id
            .map(str::to_string)
            .or_else(|| self.primary_screen_id());
        let Ok(snap) = self.snapshots.lock() else {
            return DeskState::default();
        };
        match id {
            Some(id) => snap.get(&id).cloned().unwrap_or_default(),
            // 一张屏配置都没有（异常配置）：只能拿任意一块，总比空白好。
            None => snap.values().next().cloned().unwrap_or_default(),
        }
    }

    /// 屏列表变了（设置里增删改屏，对应 C# `_desks.SetWishes(ScreenPlan.Wishes(...))`）。
    ///
    /// 配置当场存下，后台线程结合当时的会话和屏幕选择执行 `set_wishes`。
    pub fn apply_screens(&self, config: &AppConfig) {
        // The driver authorization decision belongs to this process's startup.
        let mut config = config.clone();
        config.use_uu_super_screen = self.displays.borrows_existing_screen();
        if config.use_uu_super_screen {
            config.windows_primary_screen = None;
        }
        self.displays.set_phone_safe_area(config.phone_safe_area);
        self.sunlogin
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_enabled(config.sunlogin_enabled);
        self.todesk
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_enabled(config.todesk_enabled);
        self.rustdesk
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_enabled(config.rustdesk_enabled);
        if let Ok(mut stored) = self.config.lock() {
            if stored.windows_primary_screen != config.windows_primary_screen {
                self.dismissals
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .primary_changed(
                        stored.windows_primary_screen.as_deref(),
                        config.windows_primary_screen.as_deref(),
                    );
                if let Some(pin) = config.windows_primary_screen.as_ref() {
                    self.enqueue_screen(pin.clone(), |desks, id| desks.reenter_screen(Some(id)));
                }
            }
            *stored = config.clone();
            self.screen_policy_changed.store(true, Ordering::Release);
        }
        let phone_zoom = config.zoom_steps;
        let tablet_zoom = config.tablet_zoom_steps;
        self.enqueue(move |desks| {
            desks.set_default_zoom(phone_zoom);
            desks.set_tablet_default_zoom(tablet_zoom);
        });
    }

    pub(crate) fn unpin_screen(&self, config: &AppConfig, id: &str) {
        self.dismissals
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keep_online = Some(id.into());
        self.apply_screens(config);
    }

    pub(crate) fn unpinned_screen(&self) -> Option<String> {
        self.dismissals
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keep_online
            .clone()
    }

    /// 手动选择的建屏目标，独立于 UU 暂时显示的面板。
    pub(crate) fn manual_screen(&self) -> Option<String> {
        self.active_screen.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// 切换界面当前显示哪块屏（`None` = 主触控屏）。
    ///
    /// 默认切换建屏目标；启用多屏时只切换主面板。
    pub fn set_active_screen(&self, screen_id: Option<String>) {
        if let Some(id) = screen_id.as_deref() {
            self.dismissals
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .cancel(id);
            self.enqueue_screen(id.to_owned(), |desks, id| desks.reenter_screen(Some(id)));
        }
        if let Ok(mut active) = self.active_screen.lock() {
            if *active == screen_id {
                return;
            }
            *active = screen_id.clone();
        }
        crate::info!("切换屏幕：{}", screen_id.as_deref().unwrap_or("主触控屏"));
        self.screen_policy_changed.store(true, Ordering::Release);
    }

    /// 重新进入手机屏：撤销用户按下的"收起"（C# `ReenterAllDismissedTouch`）。
    pub fn reenter(&self) {
        self.dismissals
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .screens
            .clear();
        if !self.wants_phone_display() {
            return;
        }
        crate::info!("重新进入手机屏");
        self.enqueue(|desks| desks.reset_retained_screen_session(false));
    }

    /// 当前这一段远程会话还在不在（对应 C# `_session.InEpisode`）。
    pub fn in_session(&self) -> bool {
        self.other_remote_in_episode.load(Ordering::Relaxed)
            || self
                .session
                .lock()
                .map(|session| session.in_episode())
                .unwrap_or(false)
    }

    pub(crate) fn reconnect_ticket(&self) -> Option<ReconnectTicket> {
        self.reconnect.lock().ok()?.offered
    }

    pub(crate) fn asklink_new_screen(&self) -> bool {
        self.asklink_new_screen.load(Ordering::Relaxed)
    }

    pub(crate) fn restart_status(&self) -> (Option<(u32, String)>, Option<String>) {
        let state = self
            .crossdesk_restart
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        (state.offered.clone(), state.status())
    }

    pub(crate) fn rustdesk_viewport(&self) -> Option<(u32, u32)> {
        self.rustdesk
            .lock()
            .ok()?
            .viewport(self.clock.elapsed().as_secs_f64())?
            .display_mode()
    }

    pub(crate) fn request_crossdesk_restart(&self, host: (u32, String)) {
        self.crossdesk_restart
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .requested = Some(host);
    }

    pub(crate) fn restore_if_display_is_cached(&self, id: &str) -> bool {
        if !self.keep_screen_on_dismiss.load(Ordering::Acquire) {
            return false;
        }
        self.enqueue_screen(id.to_owned(), |desks, id| desks.restore_cached_screen(id));
        true
    }

    pub(crate) fn crossdesk_new_screen(&self) -> bool {
        self.crossdesk_new_screen.load(Ordering::Relaxed)
    }

    pub(crate) fn windows_primary_status(&self) -> Option<String> {
        self.windows_primary_status.lock().ok()?.as_ref().map(|status| status.text())
    }

    pub(crate) fn end_interrupted_remote(&self, ticket: ReconnectTicket) {
        if let Ok(mut reconnect) = self.reconnect.lock() {
            reconnect.requested = Some(ticket);
        }
    }

    /// 当前模式需要创建手机屏，且有触控屏被用户临时收起过。
    ///
    /// 读快照（`dismissed` 是屏状态的一部分），不碰 `DeskSet` 的锁。
    pub fn can_reenter(&self) -> bool {
        let dismissed = self
            .snapshots
            .lock()
            .map(|snap| snap.values().any(|state| state.dismissed))
            .unwrap_or(false);
        dismissed && self.wants_phone_display()
    }

    pub fn set_phone_screen_mode(&self, mode: PhoneScreenMode) {
        if let Ok(mut config) = self.config.lock()
            && config.phone_screen_mode() != mode
        {
            let previous = config.windows_primary_screen.clone();
            config.set_phone_screen_mode(mode);
            self.dismissals
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .primary_changed(
                    previous.as_deref(),
                    config.windows_primary_screen.as_deref(),
                );
            self.screen_policy_changed.store(true, Ordering::Release);
            crate::info!("手机屏显示模式 = {mode:?}");
        }
    }

    pub fn complete_driver_startup(&self) {
        self.driver_startup_pending.store(false, Ordering::Release);
    }

    fn wants_phone_display(&self) -> bool {
        let mode = self.config.lock().map(|config| config.phone_screen_mode());
        mode.is_ok_and(|mode| wants_phone_display(mode, self.in_session()))
    }

    pub fn restore_placed(&self, screen_id: Option<&str>) {
        let Some(id) = self.resolve_screen(screen_id) else {
            return;
        };
        self.enqueue(move |desks| desks.put_back(Some(&id)));
    }

    pub fn retry_failed_screen(&self, screen_id: Option<&str>) {
        if let Some(id) = self.resolve_screen(screen_id) {
            self.enqueue(move |desks| {
                if let Some(desk) = desks.desk_for_screen(Some(&id)) {
                    desk.retry_failed_screen();
                }
            });
        }
    }

    pub fn retry_exhausted_screen(&self, screen_id: Option<&str>) {
        if let Some(id) = self.resolve_screen(screen_id) {
            self.enqueue_screen(id, move |desks, id| {
                if let Some(desk) = desks.desk_for_screen(Some(id)) {
                    desk.retry_exhausted_screen();
                }
            });
        }
    }

    pub fn retry_resolution(&self, screen_id: String) {
        self.enqueue_screen(screen_id, move |desks, id| {
            if let Some(desk) = desks.desk_for_screen(Some(id)) {
                desk.retry_resolution();
            }
        });
    }

    pub fn adjust_zoom(&self, screen_id: Option<&str>, delta: i32) {
        let Some(id) = self.resolve_screen(screen_id) else {
            return;
        };
        self.enqueue_screen(id, move |desks, id| desks.zoom(id, delta));
    }

    pub fn set_placed_zoom(&self, screen_id: Option<&str>, key: WindowKey, steps: i32) {
        if let Some(id) = self.resolve_screen(screen_id) {
            self.enqueue_screen(id, move |desks, id| {
                if let Some(desk) = desks.desk_for_screen(Some(id)) {
                    desk.set_placed_zoom(key, steps);
                }
            });
        }
    }

    pub fn previous_window(&self, screen_id: Option<&str>, key: WindowKey) {
        if let Some(id) = self.resolve_screen(screen_id) {
            self.enqueue_screen(id, move |desks, id| desks.previous_window(id, key));
        }
    }

    pub fn force_quit(&self, screen_id: Option<&str>, pid: i32, app: String) {
        let Some(id) = self.resolve_screen(screen_id) else {
            return;
        };
        self.enqueue_screen(id, move |desks, id| desks.force_quit(id, pid, &app));
    }

    pub fn dismiss_notice(&self, screen_id: Option<&str>) {
        let Some(id) = self.resolve_screen(screen_id) else {
            return;
        };
        self.enqueue_screen(id, move |desks, id| desks.dismiss_notice(id));
    }

    pub fn confirm_manual_zoom_reset(&self, screen_id: Option<&str>) {
        let Some(id) = self.resolve_screen(screen_id) else {
            return;
        };
        self.enqueue_screen(id, move |desks, id| {
            if let Some(desk) = desks.desk_for_screen(Some(id)) {
                desk.confirm_manual_zoom_reset();
            }
        });
    }

    // A deferred action can outlive the screen that originated it.
    fn enqueue_screen(&self, id: String, action: impl FnOnce(&mut DeskSet, &str) + Send + 'static) {
        self.enqueue(move |desks| {
            if desks.state_of(&id).is_some() {
                action(desks, &id);
            }
        });
    }

    /// 把一个 desk 操作排给后台线程（界面线程不在这把锁上等）。
    fn enqueue(&self, action: impl FnOnce(&mut DeskSet) + Send + 'static) {
        if self.worker.is_none() {
            return;
        }
        match self.pending.lock() {
            Ok(mut queue) => queue.push(Box::new(action)),
            Err(poisoned) => poisoned.into_inner().push(Box::new(action)),
        }
    }

    pub(crate) fn display_service(&self) -> Arc<WinPhoneDisplays> {
        Arc::clone(&self.displays)
    }

    /// 主屏（非手机屏）的可用区域（物理像素），桌面预览要按它摆放。
    pub fn main_area(&self) -> Option<Rect> {
        self.displays.main_area()
    }

    /// 把 `Option<&str>` 屏 id 解析成具体 id（`None` = 主触控屏）。
    fn resolve_screen(&self, screen_id: Option<&str>) -> Option<String> {
        screen_id
            .map(str::to_string)
            .or_else(|| self.primary_screen_id())
    }

    /// 回到资源库（C# `ShowList`）：界面切回列表，但铺着的窗口**仍留在手机屏上**
    /// （`state.placed` 不清），所以列表里要留一个"回到它"的入口，见 [`Self::return_to_placed`]。
    pub fn show_list_of(&self, screen_id: Option<&str>) {
        if let Some(id) = self.resolve_screen(screen_id) {
            crate::info!("应用列表：请求显示（屏 {id}）");
            self.enqueue_screen(id, move |desks, id| desks.show_list(Some(id)));
        } else {
            crate::warn!("应用列表：当前没有可用屏幕");
        }
    }

    /// 回到手机屏上铺着的那个窗口（C# `ReturnToPlaced`）。
    pub fn return_to_placed_of(&self, screen_id: Option<&str>) {
        if let Some(id) = self.resolve_screen(screen_id) {
            crate::info!("应用列表：返回当前窗口（屏 {id}）");
            self.enqueue_screen(id, move |desks, id| desks.return_to_placed(Some(id)));
        }
    }

    /// 收起手机屏（C# `DismissScreen`）：把铺着的窗口还回去、撤屏，并且**这次远程
    /// 不再自动弹屏**（`dismissed`），要重进得点重入胶囊或托盘菜单。
    pub fn dismiss_screen_of(&self, id: String) {
        crate::info!("收起手机屏：{id}");
        let mut config = self.config.lock().unwrap_or_else(|e| e.into_inner());
        self.dismissals
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .request(&mut config, id);
        self.screen_policy_changed.store(true, Ordering::Release);
    }

    /// 取走钩子抛出的选区事件（界面每帧调一次）。
    pub fn take_selection_events(&self) -> Vec<TouchEvent> {
        self.touch_events.take_selection()
    }

    /// 在选区处按一次"复制"（C# `CopySelectionAtAsync`）。
    ///
    /// 走平台层的 `perform_selection_action`：它会先确认前台已经是目标窗口，
    /// 不是就拒发——选区在别人窗口里，乱按 Ctrl+C 是有副作用的。
    pub fn copy_selection_at(
        &self,
        point: snug_core::Point,
        expected: snug_core::windows::WindowKey,
    ) -> bool {
        if self.worker.is_none() {
            return false;
        }
        self.selection_actions.perform_selection_action_for(
            point,
            snug_core::selection::SelectionBubbleAction::Copy,
            Some(expected),
        )
    }

    /// 把某个窗口铺到手机屏上（资源库里点已有窗口）。
    pub fn pull(&self, screen_id: Option<&str>, window: WindowInfo) {
        let Some(id) = self.resolve_screen(screen_id) else {
            crate::warn!("资源库：当前没有屏幕，忽略铺窗");
            return;
        };
        self.enqueue_screen(id, move |desks, id| desks.pull(id, window));
    }

    pub fn return_borrowed(&self, screen_id: Option<&str>, window: snug_core::windows::WindowKey) {
        if let Some(id) = self.resolve_screen(screen_id) {
            self.enqueue_screen(id, move |desks, id| desks.return_borrowed(id, window));
        }
    }

    pub fn focus_window(&self, key: snug_core::windows::WindowKey, screen: Rect) {
        use snug_core::desk::services::WindowControl;
        use snug_win::window::{WinDesktop, WindowApi};
        let windows = self.windows.clone();
        self.enqueue(move |_| {
            if windows.look(key).is_some_and(|window| !window.minimized)
                && WinDesktop
                    .monitor_rect_of(key.handle)
                    .is_some_and(|bounds| screen.contains(bounds.center()))
            {
                windows.focus(key);
            }
        });
    }

    /// 启动一个 App（资源库里点没在跑的 App）。
    pub fn open(&self, screen_id: Option<&str>, app: AppInfo) {
        let Some(id) = self.resolve_screen(screen_id) else {
            return;
        };
        self.enqueue_screen(id, move |desks, id| desks.open(id, app));
    }

    /// 给一个已经在跑的 App 再开一个窗口（资源库行右侧的「+」）。
    pub fn new_window(&self, screen_id: Option<&str>, app: snug_core::windows::RunningApp) {
        let Some(id) = self.resolve_screen(screen_id) else {
            return;
        };
        self.enqueue_screen(id, move |desks, id| desks.new_window(id, app));
    }

    /// 关掉这个 App 的全部窗口（资源库行右侧的「×」）。
    pub fn quit(&self, screen_id: Option<&str>, app: snug_core::windows::RunningApp) {
        let Some(id) = self.resolve_screen(screen_id) else {
            return;
        };
        self.enqueue_screen(id, move |desks, id| desks.quit(id, app));
    }

    /// 关掉某一个窗口（展开的窗口行右侧的「×」）。
    pub fn close_window(&self, screen_id: Option<&str>, window: WindowInfo) {
        let Some(id) = self.resolve_screen(screen_id) else {
            return;
        };
        self.enqueue_screen(id, move |desks, id| desks.close(id, window));
    }

    /// 手势配置变了，钩子要按新配置重建（C# `SetGesturesEnabled` 等四个 setter + `TouchHook.Options`）。
    pub fn apply_gesture_settings(&self, config: &AppConfig) {
        crate::info!(
            "设置：手势配置更新（总开关={} 滚动={} 长按右键={} 选后复制={} 仅注入={}）",
            config.gestures,
            config.gesture_scroll,
            config.gesture_long_press_right_click,
            config.copy_after_selection,
            config.gestures_injected_only
        );
        // 立刻按新配置重算一次：关掉总开关会当场把钩子摘下来。
        if !config.gestures {
            self.sync_touch(config, &[], None);
        }
    }

    /// All coordinates published to the hook are verified physical display coordinates.
    pub(crate) fn sync_touch(
        &self,
        config: &AppConfig,
        panes: &[TouchPane],
        copy_bubble: Option<Rect>,
    ) {
        if self.worker.is_none() {
            return;
        }
        let mut passthrough = Vec::new();
        let mut regions = Vec::new();
        for pane in panes.iter().filter(|_| config.gestures) {
            regions.push((pane.display, pane.region));
            passthrough.push(pane.panel);
            if pane.browser {
                let frame = pane.region.frame;
                passthrough.push(Rect::new(
                    frame.x,
                    frame.y,
                    frame.width,
                    snug_win::touch::BROWSER_CHROME_POINTS * pane.region.scale.max(1.0),
                ));
            }
        }
        self.touch.set_passthrough_regions(passthrough, copy_bubble);
        regions.sort_by_key(|(id, _)| *id);
        let mut applied = self.touch_region.lock().unwrap_or_else(|e| e.into_inner());
        if *applied != regions {
            let running = self
                .touch
                .set_regions(regions.iter().map(|(_, region)| *region).collect());
            if running {
                *applied = regions;
            }
        }
        drop(applied);
        self.touch.set_options(TouchOptions {
            allow_scroll: config.gestures && config.gesture_scroll,
            allow_right_click: config.gestures && config.gesture_long_press_right_click,
            notify_selection_ended: config.copy_after_selection
                && panes.iter().any(|pane| pane.application),
        });
        self.touch
            .set_require_injected_flag(config.gestures_injected_only);
    }

    /// 撤屏并停掉后台线程；返回前会把状态机收干净。
    pub fn shutdown(&mut self) {
        self.running.store(false, Ordering::Relaxed);
        let Some(worker) = self.worker.take() else { return };
        let _ = worker.handle.join();
        if !worker.retain_primary_on_exit.load(Ordering::Acquire)
            && let Ok(mut desks) = worker.desks.lock()
        {
            desks.shutdown();
        }
    }
}

impl Drop for Controller {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
    }
}
fn panel_recovery_bounds(state: &DeskState, frame: Rect, screen: Rect) -> Option<Rect> {
    (state.screen_phase == PhoneScreenPhase::Ready && !screen.contains(frame.center()))
        .then_some(screen)
}

pub(crate) fn screen_label(screen: &snug_core::ScreenConfig) -> String {
    format!("{} · {}", screen.effective_display_name(), snug_core::i18n::screen_name(&screen.name))
}

fn should_return_interrupted_cursor(
    manages_virtual_displays: bool,
    ticket: Option<ReconnectTicket>,
    config: &AppConfig,
) -> bool {
    manages_virtual_displays
        && ticket.is_some()
        && config.phone_screen_mode() == PhoneScreenMode::WhileConnected
        && config.windows_primary_screen.is_none()
        && !config.use_uu_super_screen
}

fn should_apply_screen_policy(
    authorization_pending: bool,
    startup_recovered: bool,
    policy_changed: bool,
) -> bool {
    !authorization_pending && (!startup_recovered || policy_changed)
}

/// 把当前所有屏的状态拷一份给界面线程。
///
/// 后台线程调用；锁只持有到拷完就放掉，界面那边读的是自己的快照，不会等它。
fn publish_snapshots(
    desks: &Arc<std::sync::Mutex<DeskSet>>,
    snapshots: &Arc<std::sync::Mutex<std::collections::HashMap<String, DeskState>>>,
    on_change: &dyn Fn(),
) {
    let states = match desks.lock() {
        Ok(desks) => desks.all_states(),
        Err(_) => return,
    };
    replace_snapshots(snapshots, states, on_change);
}

fn replace_snapshots(
    snapshots: &std::sync::Mutex<std::collections::HashMap<String, DeskState>>,
    states: std::collections::HashMap<String, DeskState>,
    on_change: &dyn Fn(),
) {
    let Ok(mut snap) = snapshots.lock() else {
        return;
    };
    if *snap == states {
        return;
    }
    *snap = states;
    // 界面只读这份快照；写入后再通知，并先释放锁，让观察者立刻读到新状态。
    drop(snap);
    on_change();
}

fn clear_touch_region_if_offline(
    snapshots: &std::sync::Mutex<std::collections::HashMap<String, DeskState>>,
    touch_region: &std::sync::Mutex<Vec<(u32, TouchRegion)>>,
    update: &dyn Fn(Vec<TouchRegion>),
) -> bool {
    let ready: Vec<_> = snapshots
        .lock()
        .map(|states| {
            states
                .values()
                .filter(|state| state.screen_phase == PhoneScreenPhase::Ready)
                .filter_map(|state| state.display_id)
                .collect()
        })
        .unwrap_or_default();
    let mut applied = touch_region.lock().unwrap_or_else(|e| e.into_inner());
    let previous = applied.len();
    applied.retain(|(id, _)| ready.contains(id));
    if previous == applied.len() {
        return false;
    }
    update(applied.iter().map(|(_, region)| *region).collect());
    true
}

/// Defer retiring a desk until Windows has released its primary display.
#[derive(Default)]
struct PendingDismissals {
    screens: std::collections::BTreeSet<String>,
    primary_release: u64,
    keep_online: Option<String>,
}

impl PendingDismissals {
    fn primary_changed(&mut self, previous: Option<&str>, selected: Option<&str>) {
        if previous == selected {
            return;
        }
        if previous.is_some() {
            self.primary_release = self.primary_release.wrapping_add(1);
        }
        if let Some(pin) = selected {
            self.cancel(pin);
        }
    }

    fn request(&mut self, config: &mut AppConfig, id: String) {
        if self.keep_online.as_ref() == Some(&id) {
            self.keep_online = None;
        }
        if config.windows_primary_screen.as_ref() == Some(&id) {
            self.primary_changed(Some(&id), None);
            config.windows_primary_screen = None;
        }
        self.screens.insert(id);
    }

    fn cancel(&mut self, id: &str) {
        self.screens.remove(id);
    }

    fn after_reconcile(
        &mut self,
        reconciled: Option<&str>,
        current: Option<&str>,
    ) -> Option<std::collections::BTreeSet<String>> {
        if reconciled != current {
            return None;
        }
        if let Some(pin) = current {
            self.cancel(pin);
        }
        Some(std::mem::take(&mut self.screens))
    }
}

/// A user can cancel and pick the same primary before the next session sample.
/// Keep that explicit release pending until its journal has been reconciled.
fn reconcile_primary_selection(
    released: &mut u64,
    requested_release: u64,
    selected: Option<&str>,
    mut reconcile: impl FnMut(Option<&str>) -> bool,
) -> bool {
    if *released != requested_release {
        if !reconcile(None) {
            return false;
        }
        *released = requested_release;
        if selected.is_none() {
            return true;
        }
    }
    reconcile(selected)
}

#[cfg(test)]
mod tests {

    use super::{UuReading, fresh_uu_panel_target, panel_recovery_bounds, read_uu_sample};

    #[test]
    fn cursor_guard_runs_on_every_interrupted_poll_and_stops_for_live_or_permanent_screens() {
        use super::screen_policy::tests::config_with_two_screens;
        use super::{CrossDeskSession, PhoneScreenMode, ReconnectControl, should_return_interrupted_cursor};
        use snug_core::session::SessionEpisode;

        let mut config = config_with_two_screens();
        config.simultaneous_screens = true;
        config.set_phone_screen_mode(PhoneScreenMode::WhileConnected);
        let mut control = ReconnectControl::default();
        let mut sun = SessionEpisode::default();
        let mut todesk = SessionEpisode::default();
        let poll = |control: &mut ReconnectControl, sun: &mut SessionEpisode, todesk: &mut SessionEpisode| {
            control.reconcile(
                &mut snug_core::RemoteSession::default(),
                &mut CrossDeskSession::default(),
                sun,
                &mut SessionEpisode::default(),
                &mut SessionEpisode::default(),
                todesk,
            );
            control.offered
        };
        sun.connected(0.);
        sun.disconnected(1.);
        let first = poll(&mut control, &mut sun, &mut todesk);
        assert!(should_return_interrupted_cursor(true, first, &config));
        let next = poll(&mut control, &mut sun, &mut todesk);
        assert!(should_return_interrupted_cursor(true, next, &config));
        assert!(!should_return_interrupted_cursor(false, next, &config));

        todesk.connected(2.);
        let other_live = poll(&mut control, &mut sun, &mut todesk);
        assert!(!should_return_interrupted_cursor(true, other_live, &config));
        todesk.disconnected(3.);
        sun.connected(4.);
        let reconnected = poll(&mut control, &mut sun, &mut todesk);
        assert!(!should_return_interrupted_cursor(true, reconnected, &config));
        sun.disconnected(5.);
        control.requested = poll(&mut control, &mut sun, &mut todesk);
        let ended = poll(&mut control, &mut sun, &mut todesk);
        assert!(!should_return_interrupted_cursor(true, ended, &config));

        config.use_uu_super_screen = true;
        assert!(!should_return_interrupted_cursor(true, next, &config));
        config.use_uu_super_screen = false;
        config.windows_primary_screen = Some("tablet-1".into());
        assert!(!should_return_interrupted_cursor(true, next, &config));
        config.windows_primary_screen = None;
        for mode in [PhoneScreenMode::Always, PhoneScreenMode::Off] {
            config.set_phone_screen_mode(mode);
            assert!(!should_return_interrupted_cursor(true, next, &config));
        }
    }

    #[test]
    fn cli_preview_lists_screens_without_starting_desktop_or_remote_workers() {
        let dir = std::env::temp_dir().join(format!("snug-preview-{}", snug_core::config::new_guid()));
        std::fs::create_dir(&dir).unwrap();
        let paths = snug_core::Paths::with_data_dir(&dir);
        let record = dir.join("borrowed-removed.json");
        std::fs::write(&record, b"[]").unwrap();
        let mut config = snug_core::AppConfig::default();
        config.crossdesk_enabled = true;
        config.sunlogin_enabled = true;
        config.rustdesk_enabled = true;
        let mut controller = super::Controller::start(
            &config,
            &paths,
            super::LaunchMode::Preview,
            || {},
            |_| {},
        ).unwrap();
        assert!(controller.worker.is_none());
        assert!(!controller.running.load(std::sync::atomic::Ordering::Relaxed));
        assert_eq!(controller.enabled_screens().len(), 1);
        controller.show_list_of(None);
        assert!(controller.pending.lock().unwrap().is_empty());
        controller.shutdown();
        assert_eq!(std::fs::read(&record).unwrap(), b"[]");
        std::fs::remove_file(record).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn resolution_failures_stay_attached_to_each_desk_until_its_own_recovery() {
        let paths = snug_core::Paths::with_data_dir(std::env::temp_dir());
        let mut controller = super::Controller::start(
            &snug_core::AppConfig::default(), &paths, super::LaunchMode::Preview, || {}, |_| {},
        ).unwrap();
        {
            let mut snapshots = controller.snapshots.lock().unwrap();
            for id in ["phone", "tablet"] {
                snapshots.insert(id.into(), snug_core::desk::DeskState {
                    notice: Some(snug_core::desk::DeskNotice::ReshapeFailed),
                    ..Default::default()
                });
            }
            snapshots.insert("pc".into(), Default::default());
        }
        let mut failed = controller.failed_resolution_screens();
        failed.sort();
        assert_eq!(failed, ["phone", "tablet"]);
        controller.snapshots.lock().unwrap().get_mut("phone").unwrap().notice = None;
        assert_eq!(controller.failed_resolution_screens(), ["tablet"]);
        controller.shutdown();
    }

    #[test]
    fn streamed_panel_requires_a_connected_session_and_fresh_exact_target() {
        use std::time::{Duration, Instant};

        assert_eq!(
            fresh_uu_panel_target(true, Some((Instant::now(), "second-screen".into()))),
            Some("second-screen".into())
        );
        assert_eq!(
            fresh_uu_panel_target(false, Some((Instant::now(), "second-screen".into()))),
            None
        );
        assert_eq!(fresh_uu_panel_target(true, None), None);
        assert_eq!(
            fresh_uu_panel_target(
                true,
                Some((
                    Instant::now().checked_sub(Duration::from_secs(6)).unwrap(),
                    "second-screen".into(),
                )),
            ),
            None
        );
    }

    #[test]
    fn screen_labels_keep_the_windows_display_name_first_when_truncated() {
        let mut screen = snug_core::ScreenConfig::legacy_phone(
            snug_core::PhoneChoice::standard(),
            true,
        );

        screen.display_number = 2;
        assert_eq!(
            super::screen_label(&screen),
            format!("snug2 · {}", screen.name)
        );

        screen.display_name = Some("Desk".into());
        assert_eq!(
            super::screen_label(&screen),
            format!("Desk · {}", screen.name)
        );
        use snug_core::i18n::{Language, with_language};
        for (language, expected) in [
            (Language::English, "Desk · Snug Phone"),
            (Language::Japanese, "Desk · Snug スマホ画面"),
        ] {
            with_language(language, || {
                assert_eq!(super::screen_label(&screen), expected);
                let mut custom = screen.clone();
                custom.name = "我的手机".into();
                assert_eq!(super::screen_label(&custom), "Desk · 我的手机");
            });
        }
    }

    #[test]
    fn closing_the_primary_waits_for_restore_and_respects_reselection() {
        let mut requests = super::PendingDismissals::default();
        let mut config = config_with_two_screens();
        config.windows_primary_screen = Some("a".into());
        requests.request(&mut config, "b".into());
        assert_eq!(config.windows_primary_screen.as_deref(), Some("a"));
        requests.request(&mut config, "a".into());
        assert!(config.windows_primary_screen.is_none());
        assert!(requests.after_reconcile(Some("a"), None).is_none());
        requests.cancel("b"); // The user entered the other display before restore finished.
        config.windows_primary_screen = Some("a".into());
        assert!(requests.after_reconcile(None, Some("a")).is_none());
        assert!(
            requests
                .after_reconcile(Some("a"), Some("a"))
                .unwrap()
                .is_empty()
        );
        requests.request(&mut config, "a".into());
        assert_eq!(
            requests
                .after_reconcile(None, None)
                .unwrap()
                .into_iter()
                .collect::<Vec<_>>(),
            ["a"]
        );
        assert!(requests.after_reconcile(None, None).unwrap().is_empty());
    }

    #[test]
    fn reselecting_the_same_primary_retries_after_a_successful_release() {
        let mut requests = super::PendingDismissals::default();
        requests.primary_changed(Some("a"), None);
        requests.primary_changed(None, Some("a"));
        let release = requests.primary_release;
        let mut completed = 0;
        let mut seen = Vec::new();
        let mut allow_release = false;
        for expected in [false, true, true] {
            assert_eq!(
                super::reconcile_primary_selection(&mut completed, release, Some("a"), |id| {
                    seen.push(id.map(str::to_owned));
                    id.is_some() || allow_release
                }),
                expected
            );
            allow_release = true;
        }
        assert_eq!(seen, [None, None, Some("a".into()), Some("a".into())]);
        requests.primary_changed(Some("a"), Some("a"));
        assert_eq!(requests.primary_release, completed);
    }

    #[test]
    fn screen_policy_waits_for_driver_startup_then_runs_without_a_new_session_sample() {
        assert!(!super::should_apply_screen_policy(true, false, true));
        assert!(super::should_apply_screen_policy(false, false, false));
        assert!(!super::should_apply_screen_policy(false, true, false));
        assert!(super::should_apply_screen_policy(false, true, true));
    }

    #[test]
    fn snapshot_removal_notifies_after_offline_state_is_published() {
        use snug_core::desk::{DeskState, PhoneScreenPhase};
        use std::cell::Cell;
        use std::collections::HashMap;
        use std::sync::Mutex;

        let ready = DeskState::default()
            .with_screen_phase(PhoneScreenPhase::Ready)
            .with_display(Some(0));
        let snapshots = Mutex::new(HashMap::from([("phone".to_string(), ready)]));
        let notified = Cell::new(false);
        super::replace_snapshots(&snapshots, HashMap::new(), &|| {
            let published = snapshots
                .try_lock()
                .expect("notification must release the snapshot lock");
            let state = published.get("phone").cloned().unwrap_or_default();
            assert_eq!(state.screen_phase, PhoneScreenPhase::Off);
            assert_eq!(state.display_id, None);
            notified.set(true);
        });
        assert!(
            notified.get(),
            "removing the last ready screen must wake the observer"
        );
    }

    #[test]
    fn snapshot_publication_only_notifies_for_changed_states() {
        use snug_core::desk::{DeskState, PhoneScreenPhase};
        use std::cell::Cell;
        use std::collections::HashMap;
        use std::sync::Mutex;

        let snapshots = Mutex::new(HashMap::new());
        let calls = Cell::new(0);
        let on_change = || calls.set(calls.get() + 1);
        super::replace_snapshots(&snapshots, HashMap::new(), &on_change);
        assert_eq!(calls.get(), 0);
        let states = HashMap::from([(
            "phone".to_string(),
            DeskState::default()
                .with_screen_phase(PhoneScreenPhase::Ready)
                .with_display(Some(0)),
        )]);
        super::replace_snapshots(&snapshots, states.clone(), &on_change);
        assert_eq!(calls.get(), 1);
        super::replace_snapshots(&snapshots, states, &on_change);
        assert_eq!(
            calls.get(),
            1,
            "unchanged snapshots must not repeatedly wake the observer"
        );
    }

    #[test]
    fn offline_screen_stops_touch_without_a_ui_frame_and_clears_reinstall_cache() {
        use snug_core::Rect;
        use snug_core::desk::{DeskState, PhoneScreenPhase};
        use snug_core::touch::TouchRegion;
        use std::cell::Cell;
        use std::collections::HashMap;
        use std::sync::Mutex;

        let snapshots = Mutex::new(HashMap::new());
        let region = TouchRegion::for_phone_screen(Rect::new(3840.0, 0.0, 1080.0, 1900.0), None);
        let applied = Mutex::new(vec![(0, region)]);
        let stops = Cell::new(0);
        let stop = |remaining: Vec<TouchRegion>| {
            assert!(snapshots.try_lock().is_ok());
            assert!(remaining.is_empty());
            stops.set(stops.get() + 1);
        };
        assert!(super::clear_touch_region_if_offline(
            &snapshots, &applied, &stop
        ));
        assert!(applied.lock().unwrap().is_empty());
        assert!(!super::clear_touch_region_if_offline(
            &snapshots, &applied, &stop
        ));
        assert_eq!(stops.get(), 1);

        snapshots.lock().unwrap().insert(
            "phone".into(),
            DeskState::default()
                .with_screen_phase(PhoneScreenPhase::Ready)
                .with_display(Some(0)),
        );
        *applied.lock().unwrap() = vec![(0, region), (1, region)];
        assert!(super::clear_touch_region_if_offline(
            &snapshots,
            &applied,
            &|remaining| {
                assert_eq!(remaining, vec![region]);
            }
        ));
        assert_eq!(*applied.lock().unwrap(), vec![(0, region)]);
        assert!(!super::clear_touch_region_if_offline(
            &snapshots, &applied, &stop
        ));
        snapshots.lock().unwrap().clear();
        assert!(super::clear_touch_region_if_offline(
            &snapshots, &applied, &stop
        ));
        assert_eq!(stops.get(), 2);
    }

    #[test]
    fn ready_display_can_restore_an_offscreen_panel_without_a_ui_frame() {
        use snug_core::Rect;
        use snug_core::desk::{DeskState, PhoneScreenPhase};

        let screen = Rect::new(3840.0, 0.0, 1080.0, 1900.0);
        let waiting = Rect::new(-30_000.0, -30_000.0, 540.0, 800.0);
        let off = DeskState::default();
        assert_eq!(panel_recovery_bounds(&off, waiting, screen), None);
        let ready = off
            .with_screen_phase(PhoneScreenPhase::Ready)
            .with_display(Some(0));
        assert_eq!(panel_recovery_bounds(&ready, waiting, screen), Some(screen));
        assert_eq!(panel_recovery_bounds(&ready, screen, screen), None);
        let bar = Rect::new(3840.0, 1738.0, 1080.0, 162.0);
        assert_eq!(
            panel_recovery_bounds(&ready, bar, screen),
            None,
            "后台恢复不能把已正常显示的底栏反复撑成整屏"
        );
    }
    use super::screen_policy::tests::config_with_two_screens;

    #[test]
    fn uu_sample_reader_uses_latest_fresh_result_and_expires_old_data() {
        let latest = std::sync::Mutex::new(Some(super::UuSample {
            sampled_at: 4.0,
            signals: snug_win::UuSignalSet::empty(),
        }));
        let mut last = 0.0;
        assert!(matches!(
            read_uu_sample(&latest, 5.0, &mut last),
            UuReading::Fresh(_)
        ));
        assert_eq!(last, 4.0);
        assert!(matches!(
            read_uu_sample(&latest, 6.0, &mut last),
            UuReading::Pending
        ));
        assert!(matches!(
            read_uu_sample(&latest, 10.0, &mut last),
            UuReading::Stale
        ));
    }

    #[test]
    fn uu_sample_reader_does_not_accept_a_result_that_arrived_too_late() {
        let latest = std::sync::Mutex::new(Some(super::UuSample {
            sampled_at: 1.0,
            signals: snug_win::UuSignalSet::empty(),
        }));
        let mut last = 0.0;
        assert!(matches!(
            read_uu_sample(&latest, 7.0, &mut last),
            UuReading::Stale
        ));
        assert_eq!(
            last, 0.0,
            "stale observation must not reset the expiry clock"
        );
    }
}
