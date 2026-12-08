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
    AppControl, DeskSet, DeskSetEvents, DeskSetOptions, DeskState, PhoneDisplays, PhoneScreenPhase,
};
use snug_core::session::{ControllerTable, EpisodeChange, SessionEpisode, UUSignals};
use snug_core::touch::{TouchOptions, TouchRegion};
use snug_core::windows::{AppInfo, WindowInfo, WindowKey};
use snug_core::{AppConfig, Paths, PhoneScreenMode, Rect};
use snug_win::{WinPhoneDisplays, WinWindows};
use snug_win::crossdesk::{CrossDeskActivity, CrossDeskReading, CrossDeskSensor};

/// `snug-win` 的 `WinApps` 已经实现了 core 的 [`AppControl`]
/// （`apps.rs` 的 `impl<S: AppSystem> AppControl for Apps<S>`），控制器直接用真机实现。
use snug_win::WinApps;
mod restart;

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
        self.close.lock().unwrap_or_else(|e| e.into_inner()).push(handle);
    }

    fn push(&self, event: TouchEvent) {
        self.selection.lock().unwrap_or_else(|e| e.into_inner()).push(event);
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

fn remote_episode_replaced<const N: usize>(previous: [bool; N], current: [bool; N], ended: [bool; N]) -> bool {
    previous.contains(&true) && current.contains(&true)
        && !(0..N).any(|i| previous[i] && current[i] && !ended[i])
}

/// Input continuity ends immediately, independently of the display's reconnect grace.
fn input_session_reset<const N: usize>(
    previous: [bool; N],
    interrupted: [bool; N],
    ended: [bool; N],
) -> bool {
    ended.contains(&true) || (0..N).any(|i| interrupted[i] && !previous[i])
}

#[derive(Default)]
struct CrossDeskSession {
    episode: SessionEpisode,
    last_active_at: Option<f64>,
}

/// Identifies the exact interruptions the tray offered to end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ReconnectTicket {
    since: [Option<f64>; 5],
}

impl ReconnectTicket {
    fn current(episodes: [&SessionEpisode; 5]) -> Option<Self> {
        if episodes
            .iter()
            .any(|e| e.is_active() && e.interrupted_since().is_none())
        {
            return None;
        }
        let since = episodes.map(SessionEpisode::interrupted_since);
        since.iter().any(Option::is_some).then_some(Self { since })
    }
}

#[derive(Default)]
struct ReconnectControl {
    offered: Option<ReconnectTicket>,
    requested: Option<ReconnectTicket>,
}

impl ReconnectControl {
    /// Recheck every source so a queued click cannot end a resumed connection.
    fn reconcile(
        &mut self,
        uu: &mut snug_core::RemoteSession,
        crossdesk: &mut CrossDeskSession,
        sunlogin: &mut SessionEpisode,
        asklink: &mut SessionEpisode,
        rustdesk: &mut SessionEpisode,
    ) -> bool {
        self.offered = ReconnectTicket::current([
            uu.episode(),
            &crossdesk.episode,
            sunlogin,
            asklink,
            rustdesk,
        ]);
        let Some(requested) = self.requested.take() else {
            return false;
        };
        if self.offered != Some(requested) {
            return false;
        }
        uu.end_if_interrupted();
        crossdesk.episode.end_if_interrupted();
        sunlogin.end_if_interrupted();
        asklink.end_if_interrupted();
        rustdesk.end_if_interrupted();
        self.offered = None;
        true
    }
}

#[derive(Default)]
struct CrossDeskScreenNotice {
    generation: Option<(u32, String)>,
    ready_at_start: Vec<(String, u32)>,
    late_screens: Vec<(String, u32)>,
    last_seen: f64,
}

impl CrossDeskScreenNotice {
    fn observe(&mut self, enabled: bool, reading: Option<&CrossDeskReading>, ready: &[(String, u32)], now: f64) -> bool {
        if !enabled || now - self.last_seen > UU_SAMPLE_MAX_AGE {
            *self = Self::default();
        }
        if !enabled { return false; }
        if let Some(reading) = reading {
            let Some(host) = &reading.host else {
                if reading.activity == CrossDeskActivity::Inactive {
                    *self = Self::default();
                } else {
                    self.late_screens.clear();
                }
                return false;
            };
            if self.generation.as_ref() != Some(host) {
                self.generation = Some(host.clone());
                self.ready_at_start = ready.to_vec();
            }
            self.last_seen = now;
            self.ready_at_start.retain(|screen| ready.contains(screen));
            self.late_screens = ready.iter().filter(|screen| !self.ready_at_start.contains(screen)).cloned().collect();
        } else if self.generation.is_none() {
            return false;
        }
        self.late_screens.iter().any(|screen| ready.contains(screen))
    }
}

fn asklink_new_display(at_connect: &mut Option<Vec<(String, u32)>>, activity: CrossDeskActivity, ready: &[(String, u32)]) -> bool {
    match activity {
        CrossDeskActivity::Active => {
            let initial = at_connect.get_or_insert_with(|| ready.to_vec());
            initial.retain(|screen| ready.contains(screen));
            ready.iter().any(|screen| !initial.contains(screen))
        }
        CrossDeskActivity::Inactive => { *at_connect = None; false }
        CrossDeskActivity::Unknown => false,
    }
}

impl CrossDeskSession {
    fn update(&mut self, enabled: bool, activity: CrossDeskActivity, now: f64) -> bool {
        if !enabled {
            let ended = self.episode.is_active();
            *self = Self::default();
            return ended;
        }
        let ended = self.episode.advance(now) == Some(EpisodeChange::Ended);
        match activity {
            CrossDeskActivity::Active => {
                self.last_active_at = Some(now);
                self.episode.connected(now);
            }
            CrossDeskActivity::Inactive => {
                self.last_active_at = None;
                self.episode.disconnected(now);
            }
            CrossDeskActivity::Unknown => {
                if self.last_active_at.is_some_and(|at| now - at > UU_SAMPLE_MAX_AGE) {
                    self.last_active_at = None;
                    self.episode.disconnected(now);
                }
            }
        }
        ended
    }
}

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
        if state.screen_phase != PhoneScreenPhase::Ready || state.behavior == snug_core::ScreenBehavior::Computer { return None; }
        let application = !state.list_visible && state.placed.is_some();
        let browser = application && state.placed.as_ref().and_then(|placed| placed.window.app_id.as_deref())
            .is_some_and(snug_win::touch::is_browser_exe);
        Some(Self { display, region: TouchRegion::for_phone_screen(full, state.close_button), panel, browser, application })
    }
}

/// 控制器：持有状态机与后台线程，界面只读它。
pub struct Controller {
    /// 多屏管理器（对应 C# `DeskSet`）：一块屏一个 desk，共用一条串行队列。
    ///
    /// `DeskSet` 的写操作（`set_wishes`/`set_remote`/`shutdown`）要 `&mut self`，
    /// 所以外面套了 `Mutex`。
    ///
    /// **锁的纪律**（很重要，别破坏）：
    /// - 后台线程在 `idle()` 里会**执行队列里的慢操作**（建屏最长 8 秒 × 4 个候选），
    ///   这段期间锁是被它占着的；
    /// - 所以界面线程**绝不能**在锁上等：读走 [`Self::snapshots`]（后台每拍刷新），
    ///   写走 [`Self::pending`] 队列由后台线程代劳。
    ///   之前直接在界面线程 `lock()` 过一次，结果是建屏期间界面整块卡死。
    desks: Arc<std::sync::Mutex<snug_core::desk::DeskSet>>,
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
    /// 手势钩子（C# `TouchHookService`）。
    touch: Arc<snug_win::TouchHook>,
    /// UU 远程会话状态机（控制线程消费采样结果，界面读它判断"在不在会话里"）。
    session: Arc<std::sync::Mutex<snug_core::session::RemoteSession>>,
    uu_panel_target: Arc<std::sync::Mutex<Option<(std::time::Instant, String)>>>,
    observed_uu_device: Arc<std::sync::Mutex<Option<(std::time::Instant, String)>>>,
    other_remote_in_episode: Arc<AtomicBool>,
    sunlogin: Arc<std::sync::Mutex<crate::sunlogin_session::SunloginSession>>,
    rustdesk: Arc<std::sync::Mutex<crate::rustdesk_session::RustDeskSession>>,
    clock: std::time::Instant,
    reconnect: Arc<std::sync::Mutex<ReconnectControl>>,
    crossdesk_new_screen: Arc<AtomicBool>,
    crossdesk_restart: Arc<std::sync::Mutex<restart::Restart>>,
    keep_screen_on_dismiss: Arc<AtomicBool>,
    asklink_new_screen: Arc<AtomicBool>,
    windows_primary_status: Arc<std::sync::Mutex<Option<String>>>,
    retain_primary_on_exit: Arc<AtomicBool>,
    /// 上一次真的装到钩子上的区域；`set_region` 会起线程，不能每帧重复装。
    touch_region: Arc<std::sync::Mutex<Vec<(u32, TouchRegion)>>>,
    /// 钩子抛出的事件队列（关闭窗口 / 选区结束 / 选区取消）。
    touch_events: Arc<TouchEventQueue>,
    /// "选后复制"真正按快捷键的那一层（C# `WindowService.PerformSelectionActionAsync`）。
    selection_actions: Arc<snug_win::WinSelectionActions>,
    #[allow(dead_code)] // 后续设置界面/诊断要用
    paths: Paths,
    running: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Controller {
    /// 按配置建起状态机与平台实现，并启动后台线程。
    ///
    /// `on_change` 在状态机每次推送新状态时被调用（界面据此重绘）。
    pub fn start(
        config: &AppConfig,
        paths: &Paths,
        driver_startup_pending: bool,
        manage_system_primary: bool,
        on_change: impl Fn() + Send + Sync + 'static,
        log: impl Fn(&str) + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let borrow_uu = config.use_uu_super_screen;
        let displays = Arc::new(WinPhoneDisplays::with_screen_source(paths, borrow_uu));
        displays.set_phone_safe_area(config.phone_safe_area);
        let windows = Arc::new(WinWindows::new());
        let apps: Arc<dyn AppControl> = Arc::new(WinApps::new());

        // 会话状态机与它用的时钟：`DeskSetEvents::topology_changing` 回调也要用到
        // （C# `_desks.TopologyChanging += () => _session.NoteSelfInducedChange(now)`），
        // 所以两边必须是同一个 `RemoteSession`、同一根时间轴。
        let clock = std::time::Instant::now();
        let session = Arc::new(std::sync::Mutex::new(snug_core::session::RemoteSession::new()));

        let on_change = Arc::new(on_change);
        let ui_changed = on_change.clone();
        let events = DeskSetEvents {
            state_changed: Some(Arc::new(move || ui_changed())),
            gone: None,
            topology_changing: Some(Arc::new({
                let session = session.clone();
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
            displays.clone(),
            windows,
            apps,
            paths,
            options,
        )));
        let snapshots: Arc<std::sync::Mutex<std::collections::HashMap<String, DeskState>>> =
            Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
        let pending: Arc<std::sync::Mutex<Vec<DeskAction>>> =
            Arc::new(std::sync::Mutex::new(Vec::new()));
        let startup_displays = displays.clone();
        let mut primary = crate::primary_session::PrimarySession::new(paths, displays.clone());
        let windows_primary_status = primary.status.clone();
        let retain_primary_on_exit = Arc::new(AtomicBool::new(false));
        let retain_on_exit = retain_primary_on_exit.clone();
        let driver_startup_pending = Arc::new(AtomicBool::new(driver_startup_pending));
        let driver_startup_worker = driver_startup_pending.clone();
        let running = Arc::new(AtomicBool::new(true));
        let stop = running.clone();
        let desks_worker = desks.clone();
        let latest_uu: LatestUuSample = Arc::new(std::sync::Mutex::new(None));
        let uu_panel_target = Arc::new(std::sync::Mutex::new(None));
        let target_worker = uu_panel_target.clone();
        let observed_uu_device = Arc::new(std::sync::Mutex::new(None));
        {
            let observed_device = observed_uu_device.clone();
            let capture_paths = paths.clone();
            let latest = latest_uu.clone();
            let stop = running.clone();
            // UIA 调用可能被外部进程卡住：控制线程读最新结果，退出时也不等待探测线程。
            std::thread::Builder::new()
                .name("snug-uu-sampler".to_string())
                .spawn(move || {
                    let sensor = snug_win::UuSensor::new();
                    let mut had_target = false;
                    while stop.load(Ordering::Relaxed) {
                        let began = std::time::Instant::now();
                        let sampled_at = began.duration_since(clock).as_secs_f64();
                        let signals = sensor.sample(sampled_at);
                        let elapsed = began.elapsed();
                        if !stop.load(Ordering::Relaxed) {
                            break;
                        }
                        snug_win::uu::publish_capture_target(&capture_paths, &signals, &mut had_target);
                        *observed_device.lock().unwrap_or_else(|e| e.into_inner()) =
                            signals.controllers.single_named_controller().filter(|_| signals.client_running)
                                .map(|name| (began, name.to_owned()));
                        *latest.lock().unwrap_or_else(|e| e.into_inner()) =
                            Some(UuSample { sampled_at, signals });
                        if elapsed > UU_SAMPLE_INTERVAL {
                            crate::warn!("UU：一次探测耗时 {} ms", elapsed.as_millis());
                        }
                        std::thread::sleep(UU_SAMPLE_INTERVAL.saturating_sub(elapsed));
                    }
                })
                .map_err(|error| {
                    std::io::Error::new(error.kind(), format!("无法启动 UU 探测线程：{error}"))
                })?;
        }
        let session_worker = session.clone();
        let initial_mode = config.phone_screen_mode();
        let config = Arc::new(std::sync::Mutex::new(config.clone()));
        let config_worker = config.clone();
        let screen_policy_changed = Arc::new(AtomicBool::new(true));
        let dismissals = Arc::new(std::sync::Mutex::new(PendingDismissals::default()));
        let dismissals_worker = dismissals.clone();
        let screen_policy_worker = screen_policy_changed.clone();
        let other_remote_in_episode = Arc::new(AtomicBool::new(false));
        let other_remote_worker = other_remote_in_episode.clone();
        let sunlogin = crate::sunlogin_session::start(config.lock().unwrap_or_else(|e| e.into_inner()).sunlogin_enabled, clock, running.clone());
        let sunlogin_worker = sunlogin.clone();
        let rustdesk = crate::rustdesk_session::start(
            config
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .rustdesk_enabled,
            clock,
            running.clone(),
        );
        let rustdesk_worker = rustdesk.clone();
        let reconnect = Arc::new(std::sync::Mutex::new(ReconnectControl::default()));
        let reconnect_worker = reconnect.clone();
        let crossdesk_new_screen = Arc::new(AtomicBool::new(false));
        let crossdesk_new_screen_worker = crossdesk_new_screen.clone();
        let crossdesk_restart = Arc::new(std::sync::Mutex::new(restart::Restart::default()));
        let restart_worker = crossdesk_restart.clone();
        let keep_screen_on_dismiss = Arc::new(AtomicBool::new(false));
        let keep_on_dismiss_worker = keep_screen_on_dismiss.clone();
        let asklink_new_screen = Arc::new(AtomicBool::new(false));
        let asklink_new_worker = asklink_new_screen.clone();
        let latest_crossdesk = Arc::new(std::sync::Mutex::new(None));
        {
            let latest = latest_crossdesk.clone();
            let config = config.clone();
            let stop = running.clone();
            let sampler = std::thread::Builder::new().name("snug-crossdesk-sampler".into()).spawn(move || {
                let sensor = CrossDeskSensor::new();
                while stop.load(Ordering::Relaxed) {
                    let began = std::time::Instant::now();
                    let enabled = config.lock().map(|cfg| cfg.crossdesk_enabled).unwrap_or(false);
                    let value = enabled.then(|| (began.duration_since(clock).as_secs_f64(), sensor.read()));
                    *latest.lock().unwrap_or_else(|e| e.into_inner()) = value;
                    std::thread::sleep(UU_SAMPLE_INTERVAL.saturating_sub(began.elapsed()));
                }
            });
            if let Err(error) = sampler {
                crate::warn!("无法启动 CrossDesk 探测线程：{error}");
            }
        }
        let active_screen: Arc<std::sync::Mutex<Option<String>>> =
            Arc::new(std::sync::Mutex::new(None));
        let active_screen_worker = active_screen.clone();
        let snapshots_worker = snapshots.clone();
        let pending_worker = pending.clone();
        // 钩子要在起后台线程之前建好：线程要 drain 它抛出的"关闭窗口"事件。
        let touch_events = Arc::new(TouchEventQueue::default());
        let touch = Arc::new(snug_win::TouchHook::with_parts(
            Arc::new(snug_win::touch::WinInput),
            Arc::new(HookEvents { queue: touch_events.clone() }),
        ));
        let touch_region = Arc::new(std::sync::Mutex::new(Vec::new()));
        let touch_region_worker = touch_region.clone();
        let touch_worker = touch.clone();
        let touch_events_worker = touch_events.clone();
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
                let mut previous_sources = [false; 5];
                let mut previous_interruptions = [false; 5];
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
                        let mut rustdesk = rustdesk_worker.lock().unwrap_or_else(|e| e.into_inner());
                        let rustdesk_ended = rustdesk.take_ended(now);
                        let rustdesk_replaced = rustdesk.take_replaced();
                        let rustdesk_interrupted = rustdesk.take_interrupted();
                        let (uu_in_episode, entered_grace) = {
                            let mut uu = session_worker.lock().unwrap_or_else(|e| e.into_inner());
                            let mut reconnect = reconnect_worker.lock().unwrap_or_else(|e| e.into_inner());
                            let was_waiting = reconnect.offered.is_some();
                            if reconnect.reconcile(&mut uu, &mut crossdesk_session, &mut sunlogin.episode, &mut asklink_session.episode, &mut rustdesk.episode) {
                                crate::info!("用户在等待重连时结束了本次远程");
                            }
                            (uu.in_episode(), !was_waiting && reconnect.offered.is_some())
                        };
                        let crossdesk_active = crossdesk_session.episode.is_active();
                        let sunlogin_active = sunlogin.episode.is_active();
                        let rustdesk_active = rustdesk.episode.is_active();
                        let interruptions = [
                            session_worker.lock().unwrap_or_else(|e| e.into_inner()).episode().interrupted_since().is_some(),
                            crossdesk_session.episode.interrupted_since().is_some(),
                            sunlogin.episode.interrupted_since().is_some(),
                            asklink_session.episode.interrupted_since().is_some(),
                            rustdesk.episode.interrupted_since().is_some(),
                        ];
                        let crossdesk_host = crossdesk_reading.as_ref().and_then(|r| r.host.clone());
                        let host_replaced = crossdesk_host.as_ref().is_some_and(|host| previous_crossdesk_host.as_ref().is_some_and(|old| old != host));
                        if crossdesk_host.is_some() { previous_crossdesk_host = crossdesk_host; }
                        let ended_sources = [ended, crossdesk_ended, sunlogin_ended, asklink_ended, rustdesk_ended];
                        if input_session_reset(previous_interruptions, interruptions, ended_sources)
                            || rustdesk_replaced || rustdesk_interrupted || host_replaced
                        {
                            touch_worker.reset_session();
                        }
                        previous_interruptions = interruptions;
                        drop(rustdesk);
                        drop(sunlogin);
                        if manage_system_primary && entered_grace {
                            startup_displays.return_interrupted_cursor();
                        }
                        let asklink_active = asklink_session.episode.is_active();
                        let crossdesk_exclusive = crossdesk_activity == CrossDeskActivity::Active && !uu_in_episode && !sunlogin_active && !asklink_active && !rustdesk_active;
                        let asklink_exclusive = asklink_reading == CrossDeskActivity::Active && !uu_in_episode && !sunlogin_active && !crossdesk_active && !rustdesk_active;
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
                        let show_notice = confirmed_unreachable.unwrap_or(late_screen) && !uu_in_episode && !sunlogin_active && !asklink_active && !rustdesk_active;
                        if crossdesk_new_screen_worker.swap(show_notice, Ordering::Relaxed) != show_notice {
                            on_change();
                        }
                        other_remote_worker.store(crossdesk_active || sunlogin_active || asklink_active || rustdesk_active, Ordering::Relaxed);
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
                        let sources = [uu_in_episode, crossdesk_active, sunlogin_active, asklink_active, rustdesk_active];
                        in_episode = sources.contains(&true);
                        let restart = restart_worker.lock().unwrap_or_else(|e| e.into_inner()).observe(
                            crossdesk_reading.as_ref(), manage_system_primary && !in_episode
                                && last_uu_sample > 0.0 && now - last_uu_sample <= UU_SAMPLE_MAX_AGE,
                            auto_restart, confirmed_unreachable, &ready_screens,
                        );
                        if let Some(host) = restart { restart::Restart::launch(&restart_worker, host); }
                        replaced_episode |= remote_episode_replaced(previous_sources, sources, [ended, crossdesk_ended, sunlogin_ended, asklink_ended, rustdesk_ended]);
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
                                panel_handle = snug_win::find_own_window(crate::ui::WINDOW_TITLE);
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
                    format!("无法启动手机屏控制线程：{error}"),
                ));
            }
        };


        Ok(Self {
            desks,
            snapshots,
            pending,
            config,
            screen_policy_changed,
            dismissals,
            driver_startup_pending,
            active_screen,
            displays,
            touch,
            session,
            observed_uu_device,
            uu_panel_target,
            other_remote_in_episode,
            sunlogin,
            rustdesk,
            clock,
            reconnect,
            crossdesk_new_screen,
            crossdesk_restart,
            keep_screen_on_dismiss,
            asklink_new_screen,
            windows_primary_status,
            retain_primary_on_exit,
            touch_region,
            touch_events,
            selection_actions: Arc::new(snug_win::WinSelectionActions::new()),
            paths: paths.clone(),
            running,
            worker: Some(worker),
        })
    }

    /// 主触控屏的 id（单屏界面默认操作的那块）。
    fn primary_screen_id(&self) -> Option<String> {
        let config = self.config.lock().ok()?;
        selected_screen_id(&config, None)
    }

    pub fn uu_streamed_panel(&self) -> Option<String> {
        if !self.session.lock().ok()?.is_connected() { return None; }
        let (time, id) = self.uu_panel_target.lock().ok()?.clone()?;
        (time.elapsed().as_secs_f64() <= UU_SAMPLE_MAX_AGE).then_some(id)
    }

    pub fn screen_for_current_uu_device(&self) -> Option<String> {
        if !self.session.lock().ok()?.is_connected() { return None; }
        let device = self.observed_uu_device.lock().ok()?.clone()?;
        if device.0.elapsed().as_secs_f64() > UU_SAMPLE_MAX_AGE { return None; }
        match_uu_device_screen(&self.config.lock().ok()?.effective_screens(), &device.1)
    }

    /// 所有已启用屏幕的 `(id, 名字)`，按配置顺序。
    pub fn enabled_screens(&self) -> Vec<(String, String)> {
        let Ok(config) = self.config.lock() else {
            return Vec::new();
        };
        config
            .effective_screens()
            .into_iter()
            .filter(|screen| screen.enabled)
            .map(|screen| (screen.id, screen.name))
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
        let id = screen_id.map(str::to_string).or_else(|| self.primary_screen_id());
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
        if config.use_uu_super_screen { config.windows_primary_screen = None; }
        self.displays.set_phone_safe_area(config.phone_safe_area);
        self.sunlogin
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_enabled(config.sunlogin_enabled);
        self.rustdesk
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_enabled(config.rustdesk_enabled);
        if let Ok(mut stored) = self.config.lock() {
            if stored.windows_primary_screen != config.windows_primary_screen {
                self.dismissals.lock().unwrap_or_else(|e| e.into_inner()).primary_changed(
                    stored.windows_primary_screen.as_deref(), config.windows_primary_screen.as_deref(),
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
        self.dismissals.lock().unwrap_or_else(|e| e.into_inner()).keep_online = Some(id.into());
        self.apply_screens(config);
    }

    pub(crate) fn unpinned_screen(&self) -> Option<String> {
        self.dismissals.lock().unwrap_or_else(|e| e.into_inner()).keep_online.clone()
    }

    /// 切换界面当前显示哪块屏（`None` = 主触控屏）。
    ///
    /// 默认切换建屏目标；启用多屏时只切换主面板。
    pub fn set_active_screen(&self, screen_id: Option<String>) {
        if let Some(id) = screen_id.as_deref() {
            self.dismissals.lock().unwrap_or_else(|e| e.into_inner()).cancel(id);
            self.enqueue_screen(id.to_owned(), |desks, id| desks.reenter_screen(Some(id)));
        }
        if let Ok(mut active) = self.active_screen.lock() {
            if *active == screen_id {
                return;
            }
            *active = screen_id.clone();
        }
        crate::info!(
            "切换屏幕：{}",
            screen_id.as_deref().unwrap_or("主触控屏")
        );
        self.screen_policy_changed.store(true, Ordering::Release);
    }

    /// 重新进入手机屏：撤销用户按下的"收起"（C# `ReenterAllDismissedTouch`）。
    pub fn reenter(&self) {
        self.dismissals.lock().unwrap_or_else(|e| e.into_inner()).screens.clear();
        if !self.wants_phone_display() {
            return;
        }
        crate::info!("重新进入手机屏");
        self.enqueue(|desks| desks.reset_retained_screen_session(false));
    }

    /// 当前这一段远程会话还在不在（对应 C# `_session.InEpisode`）。
    pub fn in_session(&self) -> bool {
        self.other_remote_in_episode.load(Ordering::Relaxed)
            || self.session.lock().map(|session| session.in_episode()).unwrap_or(false)
    }

    pub(crate) fn reconnect_ticket(&self) -> Option<ReconnectTicket> {
        self.reconnect.lock().ok()?.offered
    }

    pub(crate) fn asklink_new_screen(&self) -> bool {
        self.asklink_new_screen.load(Ordering::Relaxed)
    }

    pub(crate) fn restart_status(&self) -> (Option<(u32, String)>, Option<String>) {
        let state = self.crossdesk_restart.lock().unwrap_or_else(|e| e.into_inner());
        (state.offered.clone(), state.status.clone())
    }

    pub(crate) fn rustdesk_viewport(&self) -> Option<(u32, u32)> {
        self.rustdesk
            .lock()
            .ok()?
            .viewport(self.clock.elapsed().as_secs_f64())?
            .display_mode()
    }

    pub(crate) fn request_crossdesk_restart(&self, host: (u32, String)) {
        self.crossdesk_restart.lock().unwrap_or_else(|e| e.into_inner()).requested = Some(host);
    }

    pub(crate) fn restore_if_display_is_cached(&self, id: &str) -> bool {
        if !self.keep_screen_on_dismiss.load(Ordering::Acquire) { return false; }
        self.enqueue_screen(id.to_owned(), |desks, id| desks.restore_cached_screen(id));
        true
    }

    pub(crate) fn crossdesk_new_screen(&self) -> bool {
        self.crossdesk_new_screen.load(Ordering::Relaxed)
    }

    pub(crate) fn windows_primary_status(&self) -> Option<String> {
        self.windows_primary_status.lock().ok()?.clone()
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
            self.dismissals.lock().unwrap_or_else(|e| e.into_inner()).primary_changed(
                previous.as_deref(), config.windows_primary_screen.as_deref(),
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
        screen_id.map(str::to_string).or_else(|| self.primary_screen_id())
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
        self.dismissals.lock().unwrap_or_else(|e| e.into_inner()).request(&mut config, id);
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
    pub fn copy_selection_at(&self, point: snug_core::Point, expected: snug_core::windows::WindowKey) -> bool {
        self.selection_actions
            .perform_selection_action_for(point, snug_core::selection::SelectionBubbleAction::Copy, Some(expected))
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
        self.enqueue(move |_| {
            let windows = snug_win::WinWindows::new();
            if windows.look(key).is_some_and(|window| !window.minimized)
                && WinDesktop.monitor_rect_of(key.handle).is_some_and(|bounds| screen.contains(bounds.center()))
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
    pub(crate) fn sync_touch(&self, config: &AppConfig, panes: &[TouchPane], copy_bubble: Option<Rect>) {
        let mut passthrough = Vec::new();
        let mut regions = Vec::new();
        for pane in panes.iter().filter(|_| config.gestures) {
            regions.push((pane.display, pane.region));
            passthrough.push(pane.panel);
            if pane.browser {
                let frame = pane.region.frame;
                passthrough.push(Rect::new(frame.x, frame.y, frame.width,
                    snug_win::touch::BROWSER_CHROME_POINTS * pane.region.scale.max(1.0)));
            }
        }
        self.touch.set_passthrough_regions(passthrough, copy_bubble);
        regions.sort_by_key(|(id, _)| *id);
        let mut applied = self.touch_region.lock().unwrap_or_else(|e| e.into_inner());
        if *applied != regions {
            let running = self.touch.set_regions(regions.iter().map(|(_, region)| *region).collect());
            if running {
                *applied = regions;
            }
        }
        drop(applied);
        self.touch.set_options(TouchOptions {
            allow_scroll: config.gestures && config.gesture_scroll,
            allow_right_click: config.gestures && config.gesture_long_press_right_click,
            notify_selection_ended: config.copy_after_selection && panes.iter().any(|pane| pane.application),
        });
        self.touch.set_require_injected_flag(config.gestures_injected_only);
    }

    /// 撤屏并停掉后台线程；返回前会把状态机收干净。
    pub fn shutdown(&mut self) {
        self.running.store(false, Ordering::Relaxed);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        if !self.retain_primary_on_exit.load(Ordering::Acquire) && let Ok(mut desks) = self.desks.lock() {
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
    let ready: Vec<_> = snapshots.lock().map(|states| {
        states.values().filter(|state| state.screen_phase == PhoneScreenPhase::Ready)
            .filter_map(|state| state.display_id).collect()
    }).unwrap_or_default();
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
        if previous == selected { return; }
        if previous.is_some() { self.primary_release = self.primary_release.wrapping_add(1); }
        if let Some(pin) = selected { self.cancel(pin); }
    }

    fn request(&mut self, config: &mut AppConfig, id: String) {
        if self.keep_online.as_ref() == Some(&id) { self.keep_online = None; }
        if config.windows_primary_screen.as_ref() == Some(&id) {
            self.primary_changed(Some(&id), None);
            config.windows_primary_screen = None;
        }
        self.screens.insert(id);
    }

    fn cancel(&mut self, id: &str) {
        self.screens.remove(id);
    }

    fn after_reconcile(&mut self, reconciled: Option<&str>, current: Option<&str>) -> Option<std::collections::BTreeSet<String>> {
        if reconciled != current { return None; }
        if let Some(pin) = current { self.cancel(pin); }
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
        if !reconcile(None) { return false; }
        *released = requested_release;
        if selected.is_none() { return true; }
    }
    reconcile(selected)
}

fn wants_phone_display(mode: PhoneScreenMode, in_episode: bool) -> bool {
    match mode {
        PhoneScreenMode::Off => false,
        PhoneScreenMode::WhileConnected => in_episode,
        PhoneScreenMode::Always => true,
    }
}

/// Share the exact screen identity between state lookup, display wishes and settings notices.
fn match_uu_device_screen(screens: &[snug_core::ScreenConfig], name: &str) -> Option<String> {
    use snug_core::phone_models::normalize;
    use snug_core::session::{classify, ControllerKind};
    use snug_core::DeviceKind;

    let raw = name.trim();
    let suffix = raw.strip_suffix(')').and_then(|s| s.rsplit_once('('));
    let (device, kind) = if let Some((device, suffix)) = suffix
        && classify(suffix) != ControllerKind::Unknown
    {
        (device.trim(), classify(suffix))
    } else {
        (raw, classify(raw))
    };
    let wanted = match kind {
        ControllerKind::Phone => DeviceKind::Phone,
        ControllerKind::Tablet => DeviceKind::Tablet,
        _ => return None,
    };
    if device.is_empty() || classify(device) == ControllerKind::Desktop { return None; }
    let name = normalize(device);
    let mut matches = screens.iter().filter(|screen| {
        if !screen.enabled || screen.device.kind != wanted { return false; }
        normalize(&screen.name) == name || screen.device.model.as_deref().is_some_and(|model| {
            normalize(model) == name || model.split_once(' ').is_some_and(|(_, unbranded)| normalize(unbranded) == name)
        })
    });
    let screen = matches.next()?;
    matches.next().is_none().then(|| screen.id.clone())
}

pub(crate) fn selected_screen_id(config: &AppConfig, active_screen: Option<&str>) -> Option<String> {
    active_screen.map(str::to_string).or_else(|| config.windows_primary_screen.clone()).or_else(|| {
        config
            .primary_touch_screen()
            .filter(|screen| screen.enabled)
            .or_else(|| config.effective_screens().into_iter().find(|screen| screen.enabled))
            .map(|screen| screen.id)
    })
}

/// 根据显示模式、会话和多屏设置决定实际建屏目标。
fn active_wishes(
    config: &AppConfig,
    in_episode: bool,
    active_screen: Option<&str>,
) -> Vec<snug_core::screen_plan::ScreenWish> {
    let requested = wants_phone_display(config.phone_screen_mode(), in_episode);
    let pin = config.windows_primary_screen.as_deref();
    if !requested && pin.is_none() { return Vec::new(); }
    let mut wishes = snug_core::screen_plan::ScreenPlan::wishes(config, true, false);
    // 临时会话屏跟随面板选择；指定的 Windows 主屏会在会话外保持在线。
    let wanted_id = selected_screen_id(config, active_screen);
    wishes.retain(|wish| pin == Some(wish.id.as_str())
        || requested && (config.simultaneous_screens && !config.use_uu_super_screen
            || wanted_id.as_deref() == Some(wish.id.as_str())));
    wishes
}

#[cfg(test)]
mod tests {
    #[test]
    fn interruptions_clear_input_before_the_display_grace_ends() {
        assert!(super::input_session_reset(
            [false; 5],
            [false, true, false, false, false],
            [false; 5]
        ));
        assert!(!super::input_session_reset(
            [false, true, false, false, false],
            [false, true, false, false, false],
            [false; 5]
        ));
        assert!(super::input_session_reset(
            [false; 5],
            [false; 5],
            [false, false, false, false, true]
        ));
    }

    #[test]
    fn rustdesk_reconnect_ticket_cannot_end_a_newly_resumed_session() {
        use super::*;
        let mut uu = snug_core::RemoteSession::default();
        let mut cross = CrossDeskSession::default();
        let mut sun = SessionEpisode::default();
        let mut ask = SessionEpisode::default();
        let mut rust = SessionEpisode::default();
        let mut control = ReconnectControl::default();
        rust.connected(0.);
        rust.disconnected(1.);
        control.reconcile(&mut uu, &mut cross, &mut sun, &mut ask, &mut rust);
        control.requested = control.offered;
        rust.connected(2.);
        assert!(!control.reconcile(&mut uu, &mut cross, &mut sun, &mut ask, &mut rust));
        assert!(rust.is_active());
        rust.disconnected(3.);
        control.reconcile(&mut uu, &mut cross, &mut sun, &mut ask, &mut rust);
        control.requested = control.offered;
        assert!(control.reconcile(&mut uu, &mut cross, &mut sun, &mut ask, &mut rust));
        assert!(!rust.is_active());
    }
    use super::{
        CrossDeskActivity, CrossDeskSession, UuReading, active_wishes, panel_recovery_bounds,
        read_uu_sample,
    };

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
        assert!(requests.after_reconcile(Some("a"), Some("a")).unwrap().is_empty());
        requests.request(&mut config, "a".into());
        assert_eq!(requests.after_reconcile(None, None).unwrap().into_iter().collect::<Vec<_>>(), ["a"]);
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
            assert_eq!(super::reconcile_primary_selection(&mut completed, release, Some("a"), |id| {
                seen.push(id.map(str::to_owned));
                id.is_some() || allow_release
            }), expected);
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
    fn confirmed_uu_encoding_requests_a_screen_without_a_readable_controller_list() {
        use snug_core::config::{AppConfig, PhoneScreenMode};
        use snug_core::session::{ControllerTable, RemoteSession, UUSignals, UuCaptureEvidence};

        let mut config = AppConfig::default();
        config.set_phone_screen_mode(PhoneScreenMode::WhileConnected);
        let mut session = RemoteSession::new();
        let mut sample = UUSignals {
            overlay_visible: false,
            controllers: ControllerTable::unreadable(),
            capture_active: Some(true),
            capture_evidence: UuCaptureEvidence::Unknown,
        };
        session.update(&sample, 0.0);
        assert!(active_wishes(&config, session.in_episode(), None).is_empty());

        sample.capture_evidence = UuCaptureEvidence::HardwareEncoding;
        session.update(&sample, 1.0);
        assert!(session.is_connected());
        assert_eq!(active_wishes(&config, session.in_episode(), None).len(), 1);
    }

    #[test]
    fn crossdesk_unknown_sample_keeps_the_reconnect_window() {
        let mut session = CrossDeskSession::default();
        assert!(!session.update(false, CrossDeskActivity::Active, 0.0));
        assert!(!session.episode.is_active());
        assert!(!session.update(true, CrossDeskActivity::Active, 1.0));
        assert!(!session.update(true, CrossDeskActivity::Unknown, 7.0));
        assert!(session.episode.is_active());
        assert!(!session.update(true, CrossDeskActivity::Active, 8.0));
        assert!(!session.update(true, CrossDeskActivity::Inactive, 9.0));
        assert!(!session.update(true, CrossDeskActivity::Inactive, 24.0));
        assert!(session.update(true, CrossDeskActivity::Inactive, 24.1));
        assert!(!session.episode.is_active());
    }

    #[test]
    fn tray_ends_only_the_offered_reconnect_window() {
        use snug_core::session::{ControllerTable, RemoteSession, SessionTransition, UUSignals};
        let mut uu = RemoteSession::new();
        let mut other = CrossDeskSession::default();
        let mut asklink = super::SessionEpisode::default();
        let mut rustdesk = super::SessionEpisode::default();
        let mut control = super::ReconnectControl::default();
        let mut sunlogin = super::SessionEpisode::default();
        let mut signals = UUSignals {
            overlay_visible: false,
            controllers: ControllerTable::from_names(["phone"]),
            capture_active: None,
            capture_evidence: Default::default(),
        };
        uu.update(&signals, 0.0);
        signals.controllers = ControllerTable::from_names(Vec::<String>::new());
        uu.update(&signals, 2.0);
        control.reconcile(
            &mut uu,
            &mut other,
            &mut sunlogin,
            &mut asklink,
            &mut rustdesk,
        );
        let first = control.offered.expect("UU is waiting for reconnection");
        control.requested = Some(first);
        other.update(true, CrossDeskActivity::Active, 3.0);
        assert!(
            !control.reconcile(
                &mut uu,
                &mut other,
                &mut sunlogin,
                &mut asklink,
                &mut rustdesk
            ),
            "a live remote has priority"
        );
        assert!(uu.in_episode() && other.episode.is_active());
        assert!(control.offered.is_none());

        other.update(true, CrossDeskActivity::Inactive, 4.0);
        control.reconcile(
            &mut uu,
            &mut other,
            &mut sunlogin,
            &mut asklink,
            &mut rustdesk,
        );
        let both = control.offered.unwrap();
        control.requested = Some(first);
        assert!(
            !control.reconcile(
                &mut uu,
                &mut other,
                &mut sunlogin,
                &mut asklink,
                &mut rustdesk
            ),
            "the set of interrupted sessions changed"
        );
        control.requested = Some(both);
        assert!(control.reconcile(
            &mut uu,
            &mut other,
            &mut sunlogin,
            &mut asklink,
            &mut rustdesk
        ));
        assert!(
            !control.reconcile(
                &mut uu,
                &mut other,
                &mut sunlogin,
                &mut asklink,
                &mut rustdesk
            ),
            "only one cleanup transition"
        );
        assert!(!uu.in_episode() && !other.episode.is_active());
        assert!(uu.episode_began_at().is_none() && uu.episode_controllers(4.0).is_empty());

        signals.controllers = ControllerTable::from_names(["new"]);
        assert_eq!(uu.update(&signals, 5.0), vec![SessionTransition::Began(vec!["new".into()])]);
        signals.controllers = ControllerTable::from_names(Vec::<String>::new());
        uu.update(&signals, 8.0);
        control.requested = Some(first);
        assert!(
            !control.reconcile(
                &mut uu,
                &mut other,
                &mut sunlogin,
                &mut asklink,
                &mut rustdesk
            ),
            "a new UU interruption is distinct"
        );
        assert!(uu.in_episode());
        control.requested = control.offered;
        signals.controllers = ControllerTable::from_names(["new"]);
        uu.update(&signals, 9.0);
        assert!(
            !control.reconcile(
                &mut uu,
                &mut other,
                &mut sunlogin,
                &mut asklink,
                &mut rustdesk
            ),
            "a resumed session wins a race with a tray click"
        );
        assert!(uu.is_connected());
        let mut no_uu = RemoteSession::new();
        other.update(true, CrossDeskActivity::Active, 10.);
        other.update(true, CrossDeskActivity::Inactive, 11.);
        sunlogin.connected(10.);
        assert!(!control.reconcile(
            &mut no_uu,
            &mut other,
            &mut sunlogin,
            &mut asklink,
            &mut rustdesk
        ));
        assert!(control.offered.is_none(), "Sunlogin desktop remains live");
        sunlogin.disconnected(12.);
        control.reconcile(
            &mut no_uu,
            &mut other,
            &mut sunlogin,
            &mut asklink,
            &mut rustdesk,
        );
        control.requested = Some(control.offered.unwrap());
        assert!(control.reconcile(
            &mut no_uu,
            &mut other,
            &mut sunlogin,
            &mut asklink,
            &mut rustdesk
        ));
        assert!(!sunlogin.is_active());
    }

    #[test]
    fn one_continuing_source_keeps_shared_desks_alive() {
        use super::remote_episode_replaced;
        assert!(!remote_episode_replaced([true, false, true], [false, false, true], [true, false, false]));
        assert!(remote_episode_replaced([true, false, false], [false, false, true], [true, false, false]));
        assert!(remote_episode_replaced([false, false, true], [false, false, true], [false, false, true]));
    }

    #[test]
    fn asklink_reconnect_refreshes_the_remote_display_inventory() {
        let a = ("a".to_owned(), 0);
        let b = ("b".to_owned(), 1);
        let mut at_connect = None;
        assert!(!super::asklink_new_display(&mut at_connect, CrossDeskActivity::Active, std::slice::from_ref(&a)));
        assert!(super::asklink_new_display(&mut at_connect, CrossDeskActivity::Active, &[a.clone(), b.clone()]));
        assert!(!super::asklink_new_display(&mut at_connect, CrossDeskActivity::Inactive, &[]));
        assert!(!super::asklink_new_display(&mut at_connect, CrossDeskActivity::Active, &[a, b]));
    }

    #[test]
    fn crossdesk_hint_follows_screens_created_after_the_idle_host_or_during_sharing() {
        use super::CrossDeskReading;
        let mut notice = super::CrossDeskScreenNotice::default();
        let first = [("phone".to_owned(), 1)];
        let second = [("tablet".to_owned(), 1)];
        let both = [first[0].clone(), ("computer".to_owned(), 3)];
        let mut host = CrossDeskReading { host: Some((7, "first start".into())), activity: CrossDeskActivity::Inactive, slots: None };
        assert!(!notice.observe(true, Some(&host), &first, 0.));
        assert!(notice.observe(true, Some(&host), &both, 1.), "idle host predates the prebuilt screen");
        assert!(!notice.observe(true, Some(&host), &first, 2.), "late screen disappeared");
        host.activity = CrossDeskActivity::Active;
        assert!(notice.observe(true, Some(&host), &second, 3.), "different screen even with a recycled id");
        host.host = Some((7, "second start".into()));
        assert!(!notice.observe(true, Some(&host), &second, 4.), "restart with reused PID resets baseline");
        assert!(!notice.observe(true, None, &both, 5.), "no evidence for a new screen while sampler is pending");
        assert!(notice.observe(true, Some(&host), &both, 6.));
        assert!(notice.observe(true, None, &both, 7.), "brief gap preserves an already proven notice");
        assert!(!notice.observe(true, None, &both, 12.), "stale host");
        assert!(!notice.observe(true, Some(&host), &both, 13.), "fresh baseline after a long gap");
        assert!(notice.observe(true, Some(&host), &second, 14.));
        let absent = CrossDeskReading { host: None, activity: CrossDeskActivity::Inactive, slots: None };
        assert!(!notice.observe(true, Some(&absent), &second, 15.));
        assert!(!notice.observe(true, Some(&host), &second, 16.));
        assert!(notice.observe(true, Some(&host), &both, 17.));
        assert!(!notice.observe(false, Some(&host), &both, 18.));
        assert!(!notice.observe(true, Some(&host), &both, 19.));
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
        assert!(super::clear_touch_region_if_offline(&snapshots, &applied, &stop));
        assert!(applied.lock().unwrap().is_empty());
        assert!(!super::clear_touch_region_if_offline(&snapshots, &applied, &stop));
        assert_eq!(stops.get(), 1);

        snapshots.lock().unwrap().insert(
            "phone".into(), DeskState::default().with_screen_phase(PhoneScreenPhase::Ready).with_display(Some(0)),
        );
        *applied.lock().unwrap() = vec![(0, region), (1, region)];
        assert!(super::clear_touch_region_if_offline(&snapshots, &applied, &|remaining| {
            assert_eq!(remaining, vec![region]);
        }));
        assert_eq!(*applied.lock().unwrap(), vec![(0, region)]);
        assert!(!super::clear_touch_region_if_offline(&snapshots, &applied, &stop));
        snapshots.lock().unwrap().clear();
        assert!(super::clear_touch_region_if_offline(&snapshots, &applied, &stop));
        assert_eq!(stops.get(), 2);
    }

    #[test]
    fn ready_display_can_restore_an_offscreen_panel_without_a_ui_frame() {
        use snug_core::desk::{DeskState, PhoneScreenPhase};
        use snug_core::Rect;

        let screen = Rect::new(3840.0, 0.0, 1080.0, 1900.0);
        let waiting = Rect::new(-30_000.0, -30_000.0, 540.0, 800.0);
        let off = DeskState::default();
        assert_eq!(panel_recovery_bounds(&off, waiting, screen), None);
        let ready = off.with_screen_phase(PhoneScreenPhase::Ready).with_display(Some(0));
        assert_eq!(panel_recovery_bounds(&ready, waiting, screen), Some(screen));
        assert_eq!(panel_recovery_bounds(&ready, screen, screen), None);
        let bar = Rect::new(3840.0, 1738.0, 1080.0, 162.0);
        assert_eq!(panel_recovery_bounds(&ready, bar, screen), None,
            "后台恢复不能把已正常显示的底栏反复撑成整屏");
    }
    use snug_core::AppConfig;

    fn config_with_one_screen() -> AppConfig {
        let mut config = AppConfig::default();
        config.screens = Some(config.effective_screens());
        config
    }

    fn config_with_two_screens() -> AppConfig {
        use snug_core::{DeviceKind, ScreenOrientation};

        let mut config = config_with_one_screen();
        let mut screens = config.effective_screens();
        let mut tablet = screens[0].clone();
        tablet.id = "tablet-1".to_string();
        tablet.name = "iPad".to_string();
        tablet.device.kind = DeviceKind::Tablet;
        tablet.orientation = ScreenOrientation::Landscape;
        screens.push(tablet.sanitize());
        config.screens = Some(screens);
        config
    }

    #[test]
    fn uu_super_selects_only_one_panel_and_persists_its_source() {
        let mut config = config_with_two_screens();
        config.simultaneous_screens = true;
        config.use_uu_super_screen = true;
        config.windows_primary_screen = Some("tablet-1".into());
        let config = AppConfig::from_json_or_default(&config.to_json());
        assert!(config.use_uu_super_screen);
        assert!(config.windows_primary_screen.is_none());
        assert!(active_wishes(&config, false, None).is_empty());
        let wishes = active_wishes(&config, true, Some("tablet-1"));
        assert_eq!(wishes.len(), 1);
        assert_eq!(wishes[0].id, "tablet-1");
    }

    #[test]
    fn uu_sample_reader_uses_latest_fresh_result_and_expires_old_data() {
        let latest = std::sync::Mutex::new(Some(super::UuSample {
            sampled_at: 4.0,
            signals: snug_win::UuSignalSet::empty(),
        }));
        let mut last = 0.0;
        assert!(matches!(read_uu_sample(&latest, 5.0, &mut last), UuReading::Fresh(_)));
        assert_eq!(last, 4.0);
        assert!(matches!(read_uu_sample(&latest, 6.0, &mut last), UuReading::Pending));
        assert!(matches!(read_uu_sample(&latest, 10.0, &mut last), UuReading::Stale));
    }

    #[test]
    fn uu_sample_reader_does_not_accept_a_result_that_arrived_too_late() {
        let latest = std::sync::Mutex::new(Some(super::UuSample {
            sampled_at: 1.0,
            signals: snug_win::UuSignalSet::empty(),
        }));
        let mut last = 0.0;
        assert!(matches!(read_uu_sample(&latest, 7.0, &mut last), UuReading::Stale));
        assert_eq!(last, 0.0, "stale observation must not reset the expiry clock");
    }

    /// 真机 bug：退出远控后虚拟屏还挂着。根因就是少了 `remote` 这一段。
    #[test]
    fn no_screen_outside_a_session() {
        let config = config_with_one_screen();
        assert!(active_wishes(&config, false, None).is_empty());
    }

    #[test]
    fn one_screen_during_a_session() {
        let config = config_with_one_screen();
        assert_eq!(active_wishes(&config, true, None).len(), 1);
    }

    #[test]
    fn master_switch_off_wins() {
        let mut config = config_with_one_screen();
        config.set_phone_screen_mode(snug_core::PhoneScreenMode::Off);
        assert!(active_wishes(&config, true, None).is_empty());
        assert!(active_wishes(&config, false, None).is_empty());
    }

    #[test]
    fn always_mode_keeps_the_selected_screen_wish_across_a_session() {
        let mut config = config_with_two_screens();
        config.set_phone_screen_mode(snug_core::PhoneScreenMode::Always);
        let startup = active_wishes(&config, false, Some("tablet-1"));
        assert_eq!(startup.len(), 1);
        assert_eq!(startup[0].id, "tablet-1");
        assert_eq!(active_wishes(&config, true, Some("tablet-1")), startup);
        assert_eq!(active_wishes(&config, false, Some("tablet-1")), startup);
        config.set_phone_screen_mode(snug_core::PhoneScreenMode::WhileConnected);
        assert!(active_wishes(&config, false, Some("tablet-1")).is_empty());
    }

    #[test]
    fn primary_screen_stays_ready_before_the_remote_connects() {
        let mut config = config_with_two_screens();
        let phone = config.effective_screens()[0].id.clone();
        config.windows_primary_screen = Some("tablet-1".into());
        assert_eq!(super::selected_screen_id(&config, None), config.windows_primary_screen);
        let screens = |config: &snug_core::AppConfig, online| {
            active_wishes(config, online, Some(&phone)).into_iter().map(|w| w.id).collect::<Vec<_>>()
        };
        assert_eq!(screens(&config, false), ["tablet-1"]);
        assert_eq!(screens(&config, true), [phone.as_str(), "tablet-1"]);
        config.simultaneous_screens = true;
        assert_eq!(screens(&config, false), ["tablet-1"]);
        config.set_phone_screen_mode(snug_core::PhoneScreenMode::Off);
        assert!(screens(&config, true).is_empty());
    }

    #[test]
    fn simultaneous_policy_keeps_four_enabled_screens_independent_of_selection() {
        use snug_core::PhoneScreenMode;
        let mut config = config_with_two_screens();
        config.simultaneous_screens = true;
        let mut screens = config.effective_screens();
        for id in ["third", "fourth", "fifth"] {
            let mut extra = screens[1].clone();
            extra.id = id.into();
            screens.push(extra);
        }
        config.screens = Some(screens);
        let wishes = active_wishes(&config, true, Some("tablet-1"));
        assert_eq!(wishes.len(), 4);
        assert_eq!(wishes, active_wishes(&config, true, None));
        assert!(active_wishes(&config, false, None).is_empty());
        config.set_phone_screen_mode(PhoneScreenMode::Always);
        assert_eq!(active_wishes(&config, false, None), wishes);
        config.screens.as_mut().unwrap()[1].enabled = false;
        assert!(active_wishes(&config, false, None).iter().all(|wish| wish.id != "tablet-1"));
        config.set_phone_screen_mode(PhoneScreenMode::Off);
        assert!(active_wishes(&config, true, Some("third")).is_empty());
        let restored = snug_core::AppConfig::from_json_or_default(&config.to_json());
        assert!(restored.simultaneous_screens);
        assert!(!snug_core::AppConfig::from_json_or_default("{}").simultaneous_screens);
    }

    /// 关掉某块屏就不该再有这个愿望。
    #[test]
    fn disabled_screen_drops_its_wish() {
        let mut config = config_with_one_screen();
        let mut screens = config.effective_screens();
        screens[0].enabled = false;
        config.screens = Some(screens);
        config.set_phone_screen_mode(snug_core::PhoneScreenMode::Always);
        assert!(active_wishes(&config, true, None).is_empty());
    }

    #[test]
    fn disabled_primary_uses_the_same_enabled_fallback_for_state_and_wishes() {
        let mut config = config_with_two_screens();
        config.screens.as_mut().unwrap()[0].enabled = false;
        assert_eq!(
            super::selected_screen_id(&config, None).as_deref(),
            Some("tablet-1")
        );
        let wishes = active_wishes(&config, true, None);
        assert_eq!(wishes.len(), 1);
        assert_eq!(wishes[0].id, "tablet-1");
        let disabled = config.effective_screens()[0].id.clone();
        assert_eq!(
            super::selected_screen_id(&config, Some(&disabled)),
            Some(disabled.clone())
        );
        assert!(active_wishes(&config, true, Some(&disabled)).is_empty());
    }

    /// 单屏模式下即使配置了多块屏，也只为当前选择创建一块屏。
    /// 不指定时取配置里的第一块。
    #[test]
    fn only_one_screen_is_built_at_a_time() {
        use snug_core::ScreenConfig;

        let config = config_with_two_screens();
        let wishes = active_wishes(&config, true, None);
        assert_eq!(wishes.len(), 1, "同一时刻只该建一块屏");
        assert_eq!(wishes[0].id, ScreenConfig::LEGACY_PHONE_ID);
    }

    /// 切到第二块屏：愿望只剩它（旧屏会被撤掉）。
    #[test]
    fn uu_matching_requires_a_unique_enabled_screen_and_mobile_device_kind() {
        use snug_core::{PhoneChoice, ScreenConfig};
        let mut phone = ScreenConfig::legacy_phone(PhoneChoice::standard(), true);
        phone.name = "我的手机".into();
        let screens = vec![phone.clone()];
        for name in ["iPhone 17 Pro Max (Phone)", "apple iphone 17 pro max", "我的手机 (Phone)"] {
            assert_eq!(super::match_uu_device_screen(&screens, name), Some(phone.id.clone()));
        }
        for name in ["iPhone 17 Pro", "iPhone 17 Pro Max (Windows)", "iPhone 17 Pro Max (Tablet)", "未知设备", ""] {
            assert!(super::match_uu_device_screen(&screens, name).is_none());
        }
        let mut other = phone.clone();
        other.id = "another-profile".into();
        assert!(super::match_uu_device_screen(&[phone.clone(), other.clone()], "我的手机").is_none());
        other.enabled = false;
        assert_eq!(super::match_uu_device_screen(&[phone.clone(), other], "我的手机"), Some(phone.id));
    }

    #[test]
    fn selecting_a_screen_drops_the_other() {
        let config = config_with_two_screens();
        let wishes = active_wishes(&config, true, Some("tablet-1"));
        assert_eq!(wishes.len(), 1);
        assert_eq!(wishes[0].id, "tablet-1");
        assert_eq!(wishes[0].fit.kind(), snug_core::DeviceKind::Tablet);
    }

    /// 配置里第一块是电脑屏、第二块才是手机时，默认（没选屏）要建手机屏——
    /// 和 `Controller::state_of(None)` 用的 `primary_touch_screen()` 保持同一块。
    #[test]
    fn default_screen_matches_primary_touch_screen() {
        use snug_core::{DeviceKind, ScreenOrientation};

        let mut config = config_with_one_screen();
        let mut base = config.effective_screens().remove(0);

        let mut computer = base.clone();
        computer.id = "pc-1".to_string();
        computer.name = "PC".to_string();
        computer.device.kind = DeviceKind::Computer;
        computer.orientation = ScreenOrientation::Landscape;

        base.id = "phone-2".to_string();
        base.name = "Phone".to_string();

        config.screens = Some(vec![computer.sanitize(), base.sanitize()]);
        let primary = config.primary_touch_screen().expect("配置里有手机屏");

        let wishes = active_wishes(&config, true, None);
        assert_eq!(wishes.len(), 1);
        assert_eq!(wishes[0].id, primary.id, "默认建屏要和 primary_touch_screen 是同一块");
        assert_eq!(wishes[0].fit.kind(), DeviceKind::Phone);
    }
}
