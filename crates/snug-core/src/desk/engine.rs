//! PhoneDesk 本体（第一段：构造、状态推送、加屏 / 撤屏 / 重试）。
//!
//! 对应 C# 类 `SnugWin.Core.PhoneScreen.PhoneDesk`。整份文件按小块移植，这里覆盖
//! 构造函数、`State` 属性与事件、串行队列接线，以及"手机屏本身"这一组逻辑：
//! `ReconcileAsync`、`AddScreenAsync`、`RemoveScreenAsync`、`RetireDisplayAsync`、
//! `CaptureSurroundingsAsync`、`SettleAsync`、`ScheduleRetry`/`CancelRetry`、
//! `SettleDisplays`、`ShutdownAsync`、`IdleAsync`。
//!
//! 线程模型（与 C# 的 `SerialLane` 对应）：
//! - 一个工作线程独占 [`DeskCore`]（C# 里的 `_state`、`_display`、`_placement` 等字段），
//!   动作按入队顺序执行；
//! - [`Desk`] 句柄可克隆，公开方法只入队，不阻塞调用方；
//! - 平台接口都是 `Send + Sync` 的 `&self` 方法，watch 线程可以并发查询；
//! - 状态通过 [`DeskEvents::state_changed`] 推给界面，`Desk::state()` 随时可读快照。

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
#[cfg(test)]
use std::time::Duration;

use crate::config::ScreenConfig;
use crate::geometry::Rect;
use crate::left_behind::{LeftBehindBook, LeftBehindEntry};
use crate::paths::Paths;
use crate::phone_models::PHONE_SCREEN_NAME;
use crate::record::PhoneRecord;
use crate::screen_fit::ScreenFit;
use crate::screen_plan::ScreenBehavior;
use crate::store::{JsonFileStore, RestoreRecordStore};
use crate::touch::CloseButton;
use crate::windows::{AppInfo, DisplayModeInfo, OtherDisplay, RunningApp, WindowInfo, WindowKey};
use crate::zoom::{self, ZoomBook, ZoomGroup, ZoomScope};

use super::lane::SerialLane;
use super::zoom_operation::{ZoomOperation, ZoomResult, ZoomSource};
use super::model::{
    DeskGone, DeskNotice, DeskState, DeskWork, DeskWorkKind, PhoneScreenPhase, PlacedWindow,
};
use super::services::{
    AppControl, CancelToken, PhoneDisplays, PhoneScreenErrorKind, SystemTimeline, Timeline,
    SavedWindowPlacement, WindowControl, WindowLook, ZoomOutcome,
};

/// C# `PhoneScreenSpec.MinimumLifetime`：手机屏建出来至少存在 2.5 秒，
/// 否则刚加就撤会让系统拓扑抖动。
pub const MINIMUM_LIFETIME: f64 = 2.5;

/// C# `TopologySettle`：改拓扑后等系统稳定。
const TOPOLOGY_SETTLE: f64 = 1.0;
/// C# `RetryDelays`。
const RETRY_DELAYS: [f64; 3] = [5.0, 15.0, 30.0];
/// 删除命令失败或系统尚未下线时，限制再次发送删除命令的频率。
const RETIRE_RETRY_DELAY: f64 = 5.0;
/// C# SettleDelay：摆好/改字号后等一下再继续。
const SETTLE_DELAY: f64 = 0.3;
/// 收尾时等"撤屏"这条动作的上限。超过就不等了：一次在飞的建屏可能 8 秒 × 4 个候选，
/// 再叠最短存活与拓扑沉降；进程不能为了撤屏卡到用户以为死机（屏由归属记录兜底）。
const SHUTDOWN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);
/// C# RecheckDelay：显示器配置变化后的重查延迟。
const RECHECK_DELAY: f64 = 1.5;
/// C# ReplaceWait：窗口被外部关掉后，等它换新窗口回来的窗口期。
const REPLACE_WAIT: f64 = 10.0;
/// C# `WindowPoll`：等新窗口出现时的轮询间隔。
const WINDOW_POLL: f64 = 0.1;
/// C# `LaunchWait`：从零启动 App 等窗口的上限。
const LAUNCH_WAIT: f64 = 30.0;
/// C# `WindowWait`：已有进程里新建窗口的等待上限。
const WINDOW_WAIT: f64 = 10.0;
/// 单实例 App 回到已有窗口前，先给真正的新窗口留出时间。
const EXISTING_WINDOW_GRACE: f64 = 2.0;
/// C# `WatchPoll`：watch 轮询间隔。
const WATCH_POLL: f64 = 0.25;
/// C# `QuitWait`：等 App 退出的上限。
const QUIT_WAIT: f64 = 10.0;
/// C# `CloseWait`：等窗口关闭的上限。
const CLOSE_WAIT: f64 = 5.0;
/// C# `AnswerGrace`：询问窗口消失后再等一会儿才判定"用户取消"。
const ANSWER_GRACE: f64 = 2.0;
/// C# `StalledFollow`：退出超时后继续跟踪的时长。
const STALLED_FOLLOW: f64 = 60.0;
/// C# `StalledPoll`：跟踪退出时的轮询间隔。
const STALLED_POLL: f64 = 1.0;

/// 桌面往外界发的事件（对应 C# 的 `StateChanged` / `Gone` / `TopologyChanging`）。
#[derive(Clone, Default)]
pub struct DeskEvents {
    pub state_changed: Option<Arc<dyn Fn(&DeskState) + Send + Sync>>,
    pub gone: Option<Arc<dyn Fn(&DeskGone) + Send + Sync>>,
    /// 即将改动显示器拓扑（界面据此收起 / 重排窗口）。
    pub topology_changing: Option<Arc<dyn Fn() + Send + Sync>>,
    /// 诊断日志，对应 C# `SnugWin.Core.Support.Log`。
    pub log: Option<Arc<dyn Fn(&str) + Send + Sync>>,
}

/// 构造选项，对应 C# 构造函数的可选参数（`timeline`、`defaultZoom`、`fit`）。
pub struct DeskOptions {
    pub timeline: Option<Arc<dyn Timeline>>,
    pub default_zoom: i32,
    pub fit: Option<ScreenFit>,
    pub events: DeskEvents,
}

impl Default for DeskOptions {
    fn default() -> Self {
        Self { timeline: None, default_zoom: 2, fit: None, events: DeskEvents::default() }
    }
}

/// 一次加屏失败后的重试任务（对应 C# `_pendingRetryCts` + `_pendingRetryTask`）。
struct RetryHandle {
    token: CancelToken,
    finished: Arc<AtomicBool>,
}

impl Clone for RetryHandle {
    fn clone(&self) -> Self {
        Self { token: self.token.clone(), finished: self.finished.clone() }
    }
}

/// watch 的键（对应 C# `WatchedKey`）：等 App 退出，或等窗口关闭。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct WatchedKey {
    is_quit: bool,
    pid: i32,
    window: WindowKey,
}

impl WatchedKey {
    fn for_quit(pid: i32) -> Self {
        Self { is_quit: true, pid, window: WindowKey::default() }
    }

    fn for_close(window: WindowKey) -> Self {
        Self { is_quit: false, pid: 0, window }
    }
}

/// 已建好的手机屏：编号 + 建屏时刻（用于 MinimumLifetime）。
#[derive(Debug, Clone, Copy)]
struct PendingDisplay {
    id: u32,
    born_at: f64,
}

/// 改拓扑前后的环境快照（对应 C# `Surroundings`）。
#[derive(Debug, Clone)]
struct Surroundings {
    windows: HashMap<WindowKey, Rect>,
    others: Vec<OtherDisplay>,
}

/// 已撤屏、但系统还没下线的善后记录（对应 C# `Retiring`）。
#[derive(Debug, Clone)]
struct Retiring {
    id: u32,
    before: Surroundings,
    permanently: bool,
    retry_after: f64,
    /// Allow one early cleanup after the desktop first reports the output offline.
    retry_on_offline: bool,
}

/// 此刻摆在手机屏上的窗口（对应 C# 私有类 `Placement`）。
#[derive(Debug, Clone)]
struct Placement {
    window: WindowInfo,
    record: PhoneRecord,
    width: i32,
    settled: Option<Rect>,
    known: HashSet<WindowKey>,
    asking: bool,
}

/// UIA 查询开始时的窗口、几何和视图代次；返回时必须仍是同一次摆放。
#[derive(Clone, Copy, PartialEq)]
struct CloseButtonQuery {
    key: WindowKey,
    window_frame: Rect,
    display_id: u32,
    generation: u64,
}

/// 手机屏上的窗口被外部关掉后，等同一进程里的新窗口回来（对应 C# `_replaced`）。
#[derive(Debug, Clone)]
#[allow(dead_code)] // 字段在 watch 分块（FollowReplacement）里读
struct Replaced {
    pid: i32,
    known: HashSet<WindowKey>,
    until: f64,
}

/// 多块屏共用的 zoom.json / left-behind.json。
///
/// C# 的 `_zoomBook` / `_leftBehind` 是所有 `PhoneDesk` 共用的**同一个对象**；
/// Rust 版把值放进 `Arc<Mutex<_>>`，这样各屏看到的是同一份记忆，不会互相覆盖文件。
pub(crate) struct SharedDeskBooks {
    zoom_operation: JsonFileStore<ZoomOperation>,
    zoom_defaults: Mutex<[i32; 2]>,
    pub(crate) zoom_book: Arc<Mutex<ZoomBook>>,
    pub(crate) zoom_file: Arc<JsonFileStore<ZoomBook>>,
    pub(crate) left_behind: Arc<Mutex<LeftBehindBook>>,
    pub(crate) left_behind_file: Arc<JsonFileStore<LeftBehindBook>>,
    left_behind_loaded: AtomicBool,
    restore_guards: Mutex<RestoreGuards>,
    /// 每个 App 上次铺满用的屏宽，键是 `"<比例>|<app_id>"`。
    ///
    /// 存盘是为了**跨进程**也省掉换档阶梯：真机上 QQ 第一次要从 540 一档档试到 850，
    /// 每档一次显示模式变更，合计 4.8 秒；记下来以后直接从 850 起步。
    /// 键里带比例，换机型/换方向后旧记录自然失效。
    pub(crate) learned_widths: Arc<Mutex<HashMap<String, i32>>>,
    pub(crate) learned_widths_file: Arc<JsonFileStore<HashMap<String, i32>>>,
}

impl SharedDeskBooks {
    fn default_zoom(&self, group: ZoomGroup) -> i32 {
        self.zoom_defaults.lock().expect("zoom defaults")[group as usize]
    }

    pub(super) fn set_default_zoom(&self, group: ZoomGroup, steps: i32) -> std::io::Result<()> {
        let mut defaults = self.zoom_defaults.lock().expect("zoom defaults");
        if defaults[group as usize] != steps {
            let mut book = self.zoom_book.lock().expect("zoom book");
            let mut next = book.clone();
            if next.forget_group(group) {
                self.zoom_file.save(&next)?;
                *book = next;
            }
            defaults[group as usize] = steps;
        }
        Ok(())
    }

    /// 从数据目录读取；共享恢复账本暂时读不到时保留重试状态。
    pub(crate) fn load(paths: &Paths, phone_zoom: i32, tablet_zoom: i32) -> Self {
        let zoom_file = Arc::new(JsonFileStore::<ZoomBook>::new(paths.zoom_book_file()));
        let zoom_book = Arc::new(Mutex::new(zoom_file.load_or_quarantine().unwrap_or_default()));
        let left_behind_file =
            Arc::new(JsonFileStore::<LeftBehindBook>::new(paths.left_behind_file()));
        let loaded_left_behind = left_behind_file.try_load_strict();
        let left_behind_loaded = AtomicBool::new(loaded_left_behind.is_ok());
        let left_behind = Arc::new(Mutex::new(loaded_left_behind.ok().flatten().unwrap_or_default()));
        let learned_widths_file =
            Arc::new(JsonFileStore::<HashMap<String, i32>>::new(paths.learned_widths_file()));
        let learned_widths =
            Arc::new(Mutex::new(learned_widths_file.load_or_quarantine().unwrap_or_default()));
        Self {
            zoom_operation: JsonFileStore::new(paths.data_dir().join("zoom-operation.json")),
            zoom_book,
            zoom_defaults: Mutex::new([phone_zoom, tablet_zoom]),
            zoom_file,
            left_behind,
            left_behind_file,
            left_behind_loaded,
            restore_guards: Mutex::new(RestoreGuards::default()),
            learned_widths,
            learned_widths_file,
        }
    }

    /// A temporary read failure must not turn existing shared debts into an empty book.
    fn ensure_left_behind_loaded(&self) -> bool {
        if self.left_behind_loaded.load(Ordering::SeqCst) {
            return true;
        }
        let mut book = self.left_behind.lock().expect("left_behind");
        match self.left_behind_file.try_load_strict() {
            Ok(loaded) => {
                *book = loaded.unwrap_or_default();
                self.left_behind_loaded.store(true, Ordering::SeqCst);
                true
            }
            Err(_) => false,
        }
    }
}

/// Snapshot collected by the shared lane before a desk can consume shared debts.
#[derive(Clone, Default)]
struct RestoreGuards {
    pending: HashMap<String, Vec<PhoneRecord>>,
    placed: HashSet<WindowKey>,
    unreadable: HashSet<String>,
    scan_failed: bool,
    zoom_pending: bool,
}

impl RestoreGuards {
    fn blocked(&self) -> bool {
        self.scan_failed || self.zoom_pending || !self.unreadable.is_empty()
    }

    fn protects(&self, record: &PhoneRecord) -> bool {
        self.pending.values().flatten().any(|pending| pending == record)
    }

    fn prune(&self, book: &mut LeftBehindBook, now: i64) {
        let (protected, mut entries): (Vec<_>, Vec<_>) = std::mem::take(&mut book.entries)
            .into_iter().partition(|entry| self.protects(&entry.record));
        entries.retain(|entry| now - entry.since_ms <= crate::left_behind::KEEP_MILLIS);
        entries.sort_by_key(|entry| entry.since_ms);
        let limit = crate::left_behind::LIMIT.saturating_sub(protected.len());
        if entries.len() > limit {
            entries.drain(0..entries.len() - limit);
        }
        entries.extend(protected);
        entries.sort_by_key(|entry| entry.since_ms);
        book.entries = entries;
    }
}

/// 跨线程共享的部分：状态快照、watch 表、重试句柄、平台接口与存储。
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct BorrowedWindow {
    window: WindowKey,
    process_start: u64,
    original: Rect,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    anchor: Option<crate::record::DisplayAnchor>,
    was_minimized: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    placement: Option<SavedWindowPlacement>,
}

fn offset_frame(frame: Rect, [dx, dy]: [i32; 2]) -> Rect {
    Rect::new(frame.x + f64::from(dx), frame.y + f64::from(dy), frame.width, frame.height)
}

struct DeskShared {
    state: Mutex<DeskState>,
    watches: Mutex<HashMap<WatchedKey, CancelToken>>,
    pending_retry: Mutex<Option<RetryHandle>>,
    close_button_busy: AtomicBool,
    /// C# 字段 `_wanted` / `_remote` 由界面线程直接读写，这里用原子量保持同样语义。
    wanted: AtomicBool,
    remote: AtomicBool,
    session_generation: AtomicU64,
    fit: Mutex<ScreenFit>,
    displays: Arc<dyn PhoneDisplays>,
    windows: Arc<dyn WindowControl>,
    /// 打开 / 退出 App、列窗口在后续分块（Open / Quit / Close）里接入。
    #[allow(dead_code)]
    apps: Arc<dyn AppControl>,
    timeline: Arc<dyn Timeline>,
    /// 每块屏一份还原记录（`phone-screen.json` / `screen-<id>.json`）。
    ledger: RestoreRecordStore<PhoneRecord>,
    borrowed: JsonFileStore<Vec<BorrowedWindow>>,
    books: Arc<SharedDeskBooks>,
    /// 屏身份（C# `PhoneDesk` 的 `_screenId` / `_screenName` / `_behavior`）。
    screen_id: String,
    screen_name: Mutex<String>,
    requested_behavior: Mutex<ScreenBehavior>,
    events: DeskEvents,
}

/// 共享串行队列的状态：所有屏的 [`DeskCore`] 都放在这里。
///
/// 对应 C# `DeskSet` 里那条所有 `PhoneDesk` 共享的 `SerialLane`：一个工作线程、
/// 按入队顺序执行，所以跨屏操作（转移窗口、退出 App）可以在同一个动作里同步做完。
#[derive(Default)]
pub(crate) struct DeskHub {
    desks: HashMap<String, DeskCore>,
    retired: Vec<DeskCore>,
    restore_scan_failed: bool,
}

impl DeskHub {
    /// 屏 id 大小写不敏感（C# 字典用 `StringComparer.OrdinalIgnoreCase`）。
    pub(crate) fn key(screen_id: &str) -> String {
        screen_id.to_lowercase()
    }

    pub(crate) fn core_mut(&mut self, id: &str) -> Option<&mut DeskCore> {
        self.refresh_restore_guards();
        self.desks.get_mut(&Self::key(id))
    }

    fn refresh_restore_guards(&mut self) {
        for core in self.desks.values_mut().chain(&mut self.retired) {
            if matches!(core.shared.books.zoom_operation.try_load_strict(),
                Ok(Some(operation)) if operation.result != ZoomResult::Pending) {
                core.zoom_operation_blocked();
            }
        }
        let mut guards = RestoreGuards {
            scan_failed: self.restore_scan_failed,
            ..RestoreGuards::default()
        };
        for core in self.desks.values().chain(&self.retired) {
            guards.zoom_pending |= !matches!(core.shared.books.zoom_operation.try_load_strict(), Ok(None));
            guards.scan_failed |= !core.shared.books.ensure_left_behind_loaded();
            let id = Self::key(core.screen_id());
            match core.shared.ledger.try_pending_strict() {
                Ok(Some(record)) => guards.pending.entry(id.clone()).or_default().push(record),
                Ok(None) => {}
                Err(_) => { guards.unreadable.insert(id.clone()); }
            }
            match core.shared.borrowed.try_load_strict() {
                Ok(Some(records)) => guards.placed.extend(records.into_iter().map(|r| r.window)),
                Ok(None) => {}
                Err(_) => { guards.unreadable.insert(id.clone()); }
            }
            if let Some(record) = &core.record_rewrite {
                guards.pending.entry(id).or_default().push(record.clone());
            }
            if let Some(placement) = &core.placement {
                guards.placed.insert(placement.window.key);
            }
        }
        for core in self.desks.values().chain(&self.retired) {
            *core.shared.books.restore_guards.lock().expect("restore guards") = guards.clone();
        }
    }

    pub(crate) fn set_restore_scan_failed(&mut self, failed: bool) {
        self.restore_scan_failed = failed;
        self.refresh_restore_guards();
    }

    pub(crate) fn insert(&mut self, mut core: DeskCore) {
        let key = Self::key(core.screen_id());
        for previous in &mut self.retired {
            if Self::key(previous.screen_id()) == key && previous.record_rewrite.is_some() {
                core.record_rewrite = previous.record_rewrite.take();
            }
        }
        self.desks.insert(key, core);
    }

    pub(crate) fn remove(&mut self, id: &str) {
        if let Some(core) = self.desks.remove(&Self::key(id)) {
            // 愿望已消失，但下线确认可能比删除命令晚。保留善后状态，不能随句柄一起丢掉。
            core.shared.remote.store(false, Ordering::SeqCst);
            if core.retiring.is_some() || core.persist_owed || core.has_pending_record() {
                self.retired.push(core);
            }
        }
    }

    pub(crate) fn settle_retired(&mut self) {
        self.refresh_restore_guards();
        let active: HashSet<_> = self.desks.keys().cloned().collect();
        self.retired.retain_mut(|core| {
            core.settle_displays();
            core.flush_record_rewrite();
            let restoring = !active.contains(&Self::key(core.screen_id()));
            if restoring {
                core.return_borrowed_windows(None);
                let _ = core.put_back_leftover();
            }
            core.retiring.is_some() || core.persist_owed || (restoring && core.has_pending_record())
        });
        self.refresh_restore_guards();
    }

    pub(crate) fn check_ready_displays(&self, observed: &[(u32, String)]) {
        for core in self.desks.values() {
            let state = core.state();
            if let Some(display) = core.display
                && core.wanted() && !state.dismissed && state.screen_phase == PhoneScreenPhase::Ready
            {
                core.shared.displays.check_ready_display(display.id, observed);
            }
        }
    }

    pub(crate) fn ids(&self) -> Vec<String> {
        self.desks.keys().cloned().collect()
    }

    pub(crate) fn settle_window_origins(&mut self, books: &SharedDeskBooks) -> bool {
        if self.restore_scan_failed || !books.ensure_left_behind_loaded() {
            return false;
        }
        self.refresh_restore_guards();
        for desk in self.desks.values_mut() {
            // Older ledgers have absolute coordinates. Settle them while that
            // coordinate system is still active. Anchored ledgers survive a crash
            // on either side of the Windows write without a multi-file migration.
            if desk.placement.as_ref().is_some_and(|p| p.record.anchor.is_none()) {
                desk.put_back_placement();
            }
            let Some(records) = desk.borrowed_records() else { return false };
            for record in records.iter().filter(|r| r.anchor.is_none()) {
                if !desk.return_borrowed_windows(Some(record.window)) { return false; }
            }
            let _ = desk.put_back_leftover();
        }
        self.settle_retired();
        // A retiring desk retains its pre-removal window rectangles. The shared zoom
        // and left-behind journals can also hold absolute coordinates without a desk.
        let desks_clear = self.desks.values().all(|desk| {
            let Ok(on_disk) = desk.shared.ledger.try_pending_strict() else { return false };
            let placed = desk.placement.as_ref().map(|placement| &placement.record);
            let anchored = |anchor: &Option<crate::record::DisplayAnchor>| {
                anchor.as_ref().is_some_and(|anchor| desk.shared.displays.anchor_offset(anchor).is_some())
            };
            desk.retiring.is_none() && desk.record_rewrite.is_none()
                && placed == on_disk.as_ref() && placed.is_none_or(|record| anchored(&record.anchor))
                && desk.borrowed_records().is_some_and(|records| records.iter().all(|r| anchored(&r.anchor)))
        }) && self.retired.iter().all(|desk| desk.retiring.is_none() && !desk.has_pending_record());
        if !desks_clear || !matches!(books.zoom_operation.try_load_strict(), Ok(None)) { return false; }
        let Ok(saved) = books.left_behind_file.try_load_strict() else { return false };
        let book = books.left_behind.lock().expect("left behind");
        book.entries == saved.unwrap_or_default().entries
            && book.entries.iter().all(|entry| entry.record.anchor.is_some())
    }

    pub(crate) fn change_desktop_origin(&mut self, books: &SharedDeskBooks,
        change: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        if !self.settle_window_origins(books) {
            return Err("仍有窗口位置需要归还，已保留当前桌面原点".into());
        }
        let mut held = Vec::new();
        for (id, desk) in &self.desks {
            let Some(display) = desk.display else { continue };
            let Some(bounds) = desk.shared.displays.bounds_of(display.id) else { continue };
            let keys = desk.state().borrowed.into_iter()
                .chain(desk.placement.as_ref().map(|p| p.window.key));
            for key in keys {
                let Some(look) = desk.shared.windows.look(key) else { continue };
                if look.minimized || look.full_screen || !bounds.contains(look.frame.center()) { continue; }
                if let Some(stamp) = desk.shared.windows.process_start_stamp(key.pid) {
                    held.push((id.clone(), display.id, key, stamp, look.frame, bounds));
                }
            }
        }
        change()?;
        let mut complete = true;
        for (id, display, key, stamp, frame, before) in held {
            let Some(desk) = self.desks.get_mut(&id) else { continue };
            if desk.shared.windows.process_start_stamp(key.pid) != Some(stamp) { continue; }
            let Some(current) = desk.shared.windows.look(key) else { continue };
            if current.minimized || current.full_screen { continue; }
            let Some(after) = desk.shared.displays.bounds_of(display) else { complete = false; continue };
            let target = Rect::new(frame.x + after.x - before.x, frame.y + after.y - before.y, frame.width, frame.height);
            if !current.frame.matches(target, 2.0)
                && !desk.shared.windows.move_window(key, target).is_some_and(|got| got.matches(target, 4.0)) {
                complete = false;
                continue;
            }
            if let Some(mut placement) = desk.placement.clone().filter(|p| p.window.key == key) {
                placement.settled = Some(target);
                desk.set_placement(Some(placement));
            }
        }
        if complete { Ok(()) } else { Err("主屏布局已应用，部分窗口尚未确认原屏位置".into()) }
    }

    pub(crate) fn clear(&mut self) {
        self.desks.clear();
        self.retired.clear();
    }

    fn confirm_manual_zoom_reset(&mut self) {
        let Some(books) = self.desks.values().next().or_else(|| self.retired.first())
            .map(|core| Arc::clone(&core.shared.books)) else { return; };
        let Ok(Some(operation)) = books.zoom_operation.try_load_strict() else { return; };
        if operation.result != ZoomResult::Pending { return; }
        let record = operation.resolved_record();
        let saved = match &operation.source {
            ZoomSource::Screen(id) => {
                let key = Self::key(id);
                let core = self.desks.get_mut(&key).or_else(|| self.retired.iter_mut()
                    .find(|core| Self::key(core.screen_id()) == key));
                core.is_some_and(|core| {
                    matches!(core.shared.ledger.try_pending_strict(), Ok(Some(current)) if operation.matches(&current))
                        && core.persist_zoom_record(&operation, &record)
                })
            }
            ZoomSource::Shared => self.desks.values_mut().next().or_else(|| self.retired.first_mut())
                .is_some_and(|core| core.persist_zoom_record(&operation, &record)),
        };
        if !saved || books.zoom_operation.try_delete().is_err() { return; }
        for core in self.desks.values_mut().chain(&mut self.retired) {
            if let Some(placement) = &mut core.placement {
                if operation.matches(&placement.record) { placement.record = record.clone(); }
            }
            core.set_state(core.state().with_notice(None));
            core.set_placement(core.placement.clone());
        }
        self.refresh_restore_guards();
    }

    pub(crate) fn previous_window(&mut self, screen_id: &str, expected: WindowKey) {
        let id = Self::key(screen_id);
        let Some(core) = self.desks.get(&id) else { return };
        let state = core.state();
        if state.list_visible || state.work.is_some() || core.placed_window_key() != Some(expected) {
            return;
        }
        let Some((candidate, stamp)) = core.recent_windows.iter().rev().find(|(w, _)| w.key != expected) else { return };
        let key = candidate.key;
        if !core.shared.windows.exists(key)
            || core.shared.windows.process_start_stamp(key.pid) != Some(*stamp)
            || self.desks.iter().any(|(other, desk)| other != &id
                && (desk.placed_window_key() == Some(key) || desk.state().borrowed.contains(&key))) {
            return;
        }
        self.pull_with_transfer(&id, candidate.clone());
    }

    /// Prepare while the source is durable, then atomically hand its ledger to the target.
    pub(crate) fn pull_with_transfer(&mut self, target: &str, window: WindowInfo) {
        self.refresh_restore_guards();
        let target = Self::key(target);
        if !self.desks.contains_key(&target) {
            return;
        }
        let source = self
            .desks
            .iter()
            .find(|(id, core)| **id != target && core.placed_window_key() == Some(window.key))
            .map(|(id, _)| id.clone());
        for (id, core) in &mut self.desks {
            if id != &target && core.state().borrowed.contains(&window.key)
                && !core.return_borrowed_windows(Some(window.key)) { return; }
        }
        self.refresh_restore_guards();
        if self.desks[&target].behavior() == ScreenBehavior::Computer
            && let Some(source) = source.as_ref()
        {
            let core = self.desks.get_mut(source).expect("source desk");
            let placement = core.placement.clone().expect("source placement");
            if core.return_to_original(&placement, true) {
                self.refresh_restore_guards();
                self.desks.get_mut(&target).expect("target desk").pull_from_library(window);
            }
            return;
        }
        let Some(source) = source else {
            self.desks.get_mut(&target).expect("target desk").pull_from_library(window);
            return;
        };
        if self.desks.get_mut(&target).expect("target desk").zoom_operation_blocked() {
            return;
        }
        let core = self.desks.get_mut(&source).expect("source desk");
        // This source is being moved, so a failed handoff's shared copy must
        // be withdrawn while its authoritative ledger still remains in place.
        if core.zoom_operation_blocked() || !core.flush_record_rewrite() || !core.reclaim_shared_source() {
            core.set_state(core.state().with_notice(Some(DeskNotice::RecordUnwritable)));
            return;
        }
        let source_shared = Arc::clone(&core.shared);
        let record = core.placement.as_ref().expect("source placement").record.clone();
        let core = self.desks.get_mut(&target).expect("target desk");
        core.begin(DeskWork::with_label(DeskWorkKind::Placing, window.label()));
        let Some(id) = core.ready_display(&format!("放 {}", window.label())) else {
            core.set_state(core.state().with_work(None).with_notice(Some(DeskNotice::ScreenNotReady)));
            return;
        };
        let Some(look) = core.prepare_placement(&window, true) else {
            core.set_state(core.state().with_work(None));
            return;
        };
        let prepared = (id, look);
        if let Err(error) = source_shared.ledger.try_transfer_to(&core.shared.ledger) {
            core.set_state(core.state().with_work(None).with_notice(Some(DeskNotice::RecordUnwritable)));
            let core = self.desks.get_mut(&source).expect("source desk");
            core.error(format!("还原记录移交失败，保留来源等待重试：{error}"));
            core.set_state(core.state().with_notice(Some(DeskNotice::RecordUnwritable)));
            return;
        }
        let core = self.desks.get_mut(&source).expect("source desk");
        core.publish_pending_record(None);
        core.detach_placement_for_transfer().expect("prepared source placement");
        self.refresh_restore_guards();
        let core = self.desks.get_mut(&target).expect("target desk");
        // The target now owns the only durable debt. Never recreate the source,
        // even if fill fails or restoring the window must be retried later.
        core.place_prepared(window, true, Some(record), Some(prepared));
        core.set_state(core.state().with_work(None));
    }
}

/// 指向共享队列里「某一块屏」的句柄：入队的动作只作用在这块屏的 [`DeskCore`] 上。
#[derive(Clone)]
pub(crate) struct DeskSlot {
    lane: SerialLane<DeskHub>,
    id: String,
}

impl DeskSlot {
    pub(crate) fn new(lane: SerialLane<DeskHub>, id: impl Into<String>) -> Self {
        Self { lane, id: id.into() }
    }

    /// 这三个方法都带 `#[track_caller]` 并把位置继续传给 lane：
    /// lane 的慢动作日志要指出"是哪一行入队的动作慢"，否则只能靠时间戳猜。
    #[track_caller]
    fn run(&self, operation: impl FnOnce(&mut DeskCore) + Send + 'static) {
        let site = std::panic::Location::caller();
        let id = self.id.clone();
        self.lane.run_at(site, move |hub: &mut DeskHub| {
            if let Some(core) = hub.core_mut(&id) {
                operation(core);
            }
        });
    }

    #[track_caller]
    fn call(&self, operation: impl FnOnce(&mut DeskCore) + Send + 'static) {
        let site = std::panic::Location::caller();
        let id = self.id.clone();
        self.lane.call_at(site, move |hub: &mut DeskHub| {
            if let Some(core) = hub.core_mut(&id) {
                operation(core);
            }
        });
    }

    /// 同 [`Self::call`]，但最多等 `timeout`（收尾用）。
    #[track_caller]
    fn call_timeout(
        &self,
        timeout: std::time::Duration,
        operation: impl FnOnce(&mut DeskCore) + Send + 'static,
    ) -> bool {
        let site = std::panic::Location::caller();
        let id = self.id.clone();
        self.lane.call_timeout_at(site, timeout, move |hub: &mut DeskHub| {
            if let Some(core) = hub.core_mut(&id) {
                operation(core);
            }
        })
    }

    /// 只给 `idle()`（测试）用：生产路径不等队列，见 `docs/desk-threading.md`。
    #[cfg(test)]
    fn drain(&self) {
        self.lane.drain();
    }
}

/// 共享队列的拥有者：最后一个 owner 消失时关掉工作线程。
///
/// 单屏 [`Desk`] 自己持有；[`super::set::DeskSet`] 持有所有屏共用的那一个。
pub(crate) struct HubOwner {
    pub(crate) lane: SerialLane<DeskHub>,
}

impl Drop for HubOwner {
    fn drop(&mut self) {
        self.lane.stop();
    }
}

struct DeskHandle {
    slot: DeskSlot,
    shared: Arc<DeskShared>,
    /// 已经排了一个 `check_returns` 在队列里（去重，防止每拍入队把队列堵死）。
    check_pending: Arc<AtomicBool>,
    /// 已经为哪个窗口排了"铺开"（去重：用户连点时只认第一次）。
    ///
    /// 一次铺开在真机上要 1–5 秒（换屏宽、挪窗口、找关闭按钮都在里面）。
    /// 用户在等待期间再点几次，原先会排成好几条同样的动作，一条比一条更晚，
    /// 表现就是"点了半天没反应，然后突然连着动几下"。
    pull_pending: Arc<Mutex<Option<WindowKey>>>,
    verify_queued: Arc<AtomicBool>,
    /// 共享队列的拥有者；字段本身不读，靠它的 `Drop` 在工作线程用完时退出。
    _owner: Option<Arc<HubOwner>>,
}

/// 手机屏桌面。可克隆，所有方法线程安全。
#[derive(Clone)]
pub struct Desk {
    inner: Arc<DeskHandle>,
}

/// 工作线程独占的私有字段（对应 C# PhoneDesk 的实例字段）。
pub(crate) struct DeskCore {
    shared: Arc<DeskShared>,
    /// 用来从 watch/重试线程把动作排回共享队列。
    slot: DeskSlot,
    display: Option<PendingDisplay>,
    retiring: Option<Retiring>,
    persist_owed: bool,
    settling: bool,
    failures: usize,
    placement: Option<Placement>,
    recent_windows: Vec<(WindowInfo, u64)>,
    keyboard_window: Option<WindowKey>,
    /// A failed zoom must restore its debt even when the compensating write is locked.
    record_rewrite: Option<PhoneRecord>,
    recheck_generation: u64,
    unshown_since: Option<f64>,
    pending_borrowed_returns: HashSet<WindowKey>,
    checking_returns: bool,
    close_button_generation: Cell<u64>,
    close_button_inflight: Option<CloseButtonQuery>,
    close_button_next: Option<CloseButtonQuery>,
    close_button_worker: Option<std::sync::mpsc::Sender<CloseButtonQuery>>,
    /// 手机屏上的窗口被外部关掉后，等同一进程的新窗口回来。
    #[allow(dead_code)] // 跟进逻辑在 watch 分块（FollowReplacement）里接入
    replaced: Option<Replaced>,
}

impl Desk {
    /// 对应 C# `PhoneDesk(displays, windows, apps, paths, timeline, defaultZoom, fit)` 的单屏形态。
    ///
    /// 自己起一条串行队列、自己读 zoom/left-behind、用 legacy 屏 id 与 `phone-screen.json`；
    /// 现有单屏测试与 app 都用它，行为与 v1.2 的单屏版本一致。
    pub fn new(
        displays: Arc<dyn PhoneDisplays>,
        windows: Arc<dyn WindowControl>,
        apps: Arc<dyn AppControl>,
        paths: &Paths,
        options: DeskOptions,
    ) -> Desk {
        let DeskOptions { timeline, default_zoom, fit, events } = options;
        let fit = fit.unwrap_or_else(ScreenFit::standard);
        let timeline =
            timeline.unwrap_or_else(|| Arc::new(SystemTimeline::new()) as Arc<dyn Timeline>);

        let lane = SerialLane::<DeskHub>::start(|_| DeskHub::default());
        let owner = Arc::new(HubOwner { lane: lane.clone() });
        let books = Arc::new(SharedDeskBooks::load(paths, default_zoom, 0));
        Desk::spawn(
            &lane,
            books,
            displays,
            windows,
            apps,
            paths,
            timeline,
            fit,
            ScreenConfig::LEGACY_PHONE_ID,
            PHONE_SCREEN_NAME,
            ScreenBehavior::TouchScreen,
            events,
            Some(owner),
        )
    }

    /// 在一条共享队列里起一块屏（C# 带 `sharedLane` / `sharedZoomBook` 等参数的构造函数）。
    ///
    /// `owner` 只有单屏 [`Desk::new`] 才传；[`super::set::DeskSet`] 自己攥着共享队列的 owner。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn spawn(
        lane: &SerialLane<DeskHub>,
        books: Arc<SharedDeskBooks>,
        displays: Arc<dyn PhoneDisplays>,
        windows: Arc<dyn WindowControl>,
        apps: Arc<dyn AppControl>,
        paths: &Paths,
        timeline: Arc<dyn Timeline>,
        fit: ScreenFit,
        screen_id: impl Into<String>,
        screen_name: impl Into<String>,
        behavior: ScreenBehavior,
        events: DeskEvents,
        owner: Option<Arc<HubOwner>>,
    ) -> Desk {
        let screen_id: String = screen_id.into();
        let screen_name: String = screen_name.into();
        let screen_name = if screen_name.trim().is_empty() {
            PHONE_SCREEN_NAME.to_string()
        } else {
            screen_name
        };

        // 还原记录按屏分文件：legacy id 用 `phone-screen.json`，其余 `screen-<id>.json`。
        let ledger = RestoreRecordStore::new(paths.record_file_for_screen(Some(&screen_id)));
        let shared = Arc::new(DeskShared {
            state: Mutex::new(DeskState { behavior, ..DeskState::default() }),
            watches: Mutex::new(HashMap::new()),
            pending_retry: Mutex::new(None),
            close_button_busy: AtomicBool::new(false),
            wanted: AtomicBool::new(false),
            remote: AtomicBool::new(false),
            session_generation: AtomicU64::new(0),
            fit: Mutex::new(fit),
            displays,
            windows,
            apps,
            timeline,
            ledger,
            borrowed: JsonFileStore::new(paths.borrowed_file_for_screen(&screen_id)),
            books,
            screen_id: screen_id.clone(),
            screen_name: Mutex::new(screen_name),
            requested_behavior: Mutex::new(behavior),
            events,
        });

        let slot = DeskSlot::new(lane.clone(), screen_id);
        let for_core = Arc::clone(&shared);
        let core_slot = slot.clone();
        lane.run(move |hub: &mut DeskHub| {
            hub.insert(DeskCore {
                shared: for_core,
                slot: core_slot,
                display: None,
                retiring: None,
                persist_owed: false,
                settling: false,
                failures: 0,
                placement: None,
                recent_windows: Vec::new(),
                keyboard_window: None,
                record_rewrite: None,
                recheck_generation: 0,
                unshown_since: None,
                pending_borrowed_returns: HashSet::new(),
                checking_returns: false,
                close_button_generation: Cell::new(0),
                close_button_inflight: None,
                close_button_next: None,
                close_button_worker: None,
                replaced: None,
            });
        });
        Desk {
            inner: Arc::new(DeskHandle {
                slot,
                shared,
                check_pending: Arc::new(AtomicBool::new(false)),
                pull_pending: Arc::new(Mutex::new(None)),
                verify_queued: Arc::new(AtomicBool::new(false)),
                _owner: owner,
            }),
        }
    }

    /// 屏 id（C# `ScreenId`）。
    pub fn screen_id(&self) -> String {
        self.inner.shared.screen_id.clone()
    }

    /// 屏名（C# `ScreenName`），可用 [`Self::update_wish`] 改。
    pub fn screen_name(&self) -> String {
        self.inner.shared.screen_name.lock().expect("screen name").clone()
    }

    /// 这块屏是触屏还是电脑副屏（C# `Behavior`）。
    pub fn behavior(&self) -> ScreenBehavior {
        self.inner.shared.state.lock().expect("desk state").behavior
    }

    /// 正铺在这块屏上的窗口（C# `PlacedWindowKey`）。
    pub fn placed_window_key(&self) -> Option<WindowKey> {
        self.state().placed.map(|placed| placed.window.key)
    }

    /// 当前状态快照。
    pub fn state(&self) -> DeskState {
        self.inner.shared.state.lock().expect("desk state").clone()
    }

    pub fn default_zoom(&self) -> i32 {
        self.inner.shared.books.default_zoom(ZoomGroup::for_device(self.fit().kind()))
    }

    pub fn fit(&self) -> ScreenFit {
        self.inner.shared.fit.lock().expect("desk fit").clone()
    }

    pub(crate) fn log(&self, message: impl AsRef<str>) {
        if let Some(log) = self.inner.shared.events.log.as_ref() {
            log(message.as_ref());
        }
    }

    /// 对应 C# `UpdateWish`：换名字、换比例、换行为。
    pub fn update_wish(&self, name: impl Into<String>, fit: ScreenFit, behavior: ScreenBehavior) {
        let name = name.into();
        if !name.trim().is_empty() {
            *self.inner.shared.screen_name.lock().expect("screen name") = name;
        }
        let previous = std::mem::replace(
            &mut *self.inner.shared.requested_behavior.lock().expect("behavior"), behavior,
        );
        if previous != behavior {
            self.inner.slot.run(DeskCore::apply_requested_behavior);
        }
        self.set_fit(fit);
    }

    /// 对应 C# `SetWanted`：用户在手机上进入 / 离开手机屏。
    pub fn set_wanted(&self, on: bool) {
        if self.inner.shared.wanted.swap(on, Ordering::SeqCst) == on {
            return;
        }
        self.inner.slot.run(move |core: &mut DeskCore| {
            if !on {
                core.cancel_retry();
                core.set_state(core.state().with_dismissed(false));
            }
            core.reconcile();
        });
    }

    /// 对应 C# `SetRemote`：UU 远程是否连着。
    pub fn set_remote(&self, on: bool) {
        if self.inner.shared.remote.swap(on, Ordering::SeqCst) == on {
            return;
        }
        if !on {
            self.settle_displays();
        }
    }

    /// 对应 C# `SettleDisplays`：撤屏后系统还没下线 / 要持久化其它屏模式时善后。
    pub fn settle_displays(&self) {
        self.inner.slot.run(|core: &mut DeskCore| {
            core.settle_displays();
            if core.retiring.is_none() {
                core.reconcile();
            }
        });
    }

    /// 对应 C# `Pull`：把某个窗口放上手机屏。
    pub fn pull(&self, window: WindowInfo) {
        let label = window.label();
        let app = window.app_name.clone();
        if self.state().quitting.contains(&window.key.pid) {
            self.log(format!("{app} 正在退出，不放 {label}"));
            return;
        }
        self.inner.slot.run(move |core: &mut DeskCore| {
            core.begin(DeskWork::with_label(DeskWorkKind::Placing, window.label()));
            core.place(window, true, None);
            core.set_state(core.state().with_work(None));
        });
    }

    /// 对应 C# `PutBack`：把手机屏上的窗口放回原位。
    pub fn put_back(&self) {
        self.inner.slot.run(|core| {
            core.return_borrowed_windows(None);
            core.put_back_placement();
        });
    }

    pub(crate) fn return_borrowed(&self, key: WindowKey) {
        self.inner.slot.run(move |core| { core.return_borrowed_windows(Some(key)); });
    }

    pub(crate) fn reset_retained_screen_session(&self, restore_windows: bool) {
        if restore_windows {
            self.finish_retained_screen_session(false);
        } else {
            self.inner.slot.run(DeskCore::reenter_dismissed_screen);
        }
    }

    pub(crate) fn finish_retained_screen_session(&self, keep_windows: bool) {
        self.queue_session_cleanup(keep_windows, false);
    }

    pub(super) fn queue_session_cleanup(&self, keep_windows: bool, only_if_disconnected: bool) {
        let generation = self.inner.shared.session_generation
            .fetch_add(1, Ordering::SeqCst)
            .wrapping_add(1);
        self.inner.slot.run(move |core| {
            // A retained display may already serve a new session when this lane job starts.
            if only_if_disconnected
                && (core.remote() || core.shared.session_generation.load(Ordering::SeqCst) != generation)
            {
                return;
            }
            core.cancel_watches();
            core.recent_windows.clear();
            core.replaced = None;
            core.set_state(core.state().with_notice(None).with_quitting_cleared().with_closing_cleared());
            if !keep_windows {
                core.put_back_placement();
                core.return_borrowed_windows(None);
            }
            // 收起动作可能仍在队列里，在这里读取它提交后的状态。
            core.reenter_dismissed_screen();
        });
    }

    /// 对应 C# `ReturnToPlaced`：从 App 资源库回到已摆好的窗口。
    pub fn return_to_placed(&self) {
        self.inner.slot.run(|core: &mut DeskCore| {
            let Some(placement) = core.placement.clone() else {
                return;
            };
            core.begin(DeskWork::with_label(DeskWorkKind::Placing, placement.window.label()));
            core.reveal();
            core.set_state(core.state().with_work(None));
        });
    }

    /// 对应 C# `Zoom`：手机屏上按 +/- 调字号。
    pub fn zoom(&self, delta: i32) {
        let Some(placed) = self.state().placed else {
            return;
        };
        if !placed.zoomable() {
            return;
        }
        let clamped = placed.zoom.saturating_add(delta).clamp(zoom::MIN_STEPS, zoom::MAX_STEPS);
        if clamped == placed.zoom {
            return;
        }
        let expected = placed.window.key;
        let group = ZoomGroup::for_device(self.fit().kind());
        self.inner.slot.run(move |core| core.adjust_placed_zoom(expected, group, delta));
    }

    pub fn set_placed_zoom(&self, expected: WindowKey, steps: i32) {
        let group = ZoomGroup::for_device(self.fit().kind());
        self.inner.slot.run(move |core| {
            if let Some(placement) = &core.placement {
                let delta = steps.clamp(zoom::MIN_STEPS, zoom::MAX_STEPS) - placement.record.zoom;
                core.adjust_placed_zoom(expected, group, delta);
            }
        });
    }

    /// 对应 C# `SetDefaultZoom`：改了默认字号后，忘掉各 App 记住的级数。
    pub fn set_default_zoom(&self, steps: i32) {
        let group = ZoomGroup::for_device(self.fit().kind());
        self.inner.slot.run(move |core: &mut DeskCore| {
            if let Err(error) = core.shared.books.set_default_zoom(group, steps) {
                core.error(format!("zoom.json 保存失败：{error}"));
            }
        });
    }

    /// 对应 C# `SetFit`：换手机屏比例（按需重建宽度）。
    pub fn set_fit(&self, fit: ScreenFit) {
        {
            let mut current = self.inner.shared.fit.lock().expect("desk fit");
            if *current == fit {
                return;
            }
            *current = fit;
        }
        self.inner.slot.run(move |core: &mut DeskCore| {
            core.apply_requested_fit();
        });
    }

    /// Explicit Apply can retry even after another action cleared the failure notice.
    pub fn retry_resolution(&self) {
        self.inner.slot.run(|core: &mut DeskCore| core.apply_requested_fit());
    }

    /// 对应 C# `DismissScreen`：用户在手机上主动退出这次手机屏。
    pub fn dismiss_screen(&self) {
        if !self.inner.shared.wanted.load(Ordering::SeqCst) || self.state().dismissed {
            return;
        }
        self.inner.slot.run(|core: &mut DeskCore| {
            let state = core
                .state()
                .with_dismissed(true)
                .with_notice(None)
                .with_work(Some(DeskWork::new(DeskWorkKind::Dismissing)));
            core.set_state(state);
            core.log("手机上退出了手机屏：放回窗口、撤屏，这次远程不再加");
            core.reconcile();
            core.set_state(core.state().with_work(None));
        });
    }

    /// 对应 C# `ReenterScreen`（`DeskSet.ReenterAllDismissedTouch` 的单屏版）：
    /// 同一次远程里用户点「重新进入手机屏」，清掉 dismissed 与 Notice 并立刻恢复建屏。
    /// 没标记 dismissed（没退出过）或这块屏本来就不该有（`wanted == false`）时什么也不做。
    pub fn reenter_screen(&self) {
        // A queued dismissal may not have published its state yet. Check it on the lane.
        if !self.inner.shared.wanted.load(Ordering::SeqCst) {
            return;
        }
        self.inner.slot.run(DeskCore::reenter_dismissed_screen);
    }

    /// `reenter_screen` 的旧名字，保留给已经接好的调用方。
    pub fn reenter(&self) {
        self.reenter_screen();
    }

    /// Retry a failed creation after the user reconnects the driver.
    pub fn retry_failed_screen(&self) {
        self.retry_creation(false);
    }

    /// Retry after automatic creation attempts have been exhausted.
    pub fn retry_exhausted_screen(&self) {
        self.retry_creation(true);
    }

    fn retry_creation(&self, require_exhausted: bool) {
        self.inner.slot.run(move |core: &mut DeskCore| {
            let state = core.state();
            if core.wanted()
                && !state.dismissed
                && state.screen_phase == PhoneScreenPhase::Failed
                && (!require_exhausted || state.screen_retry_exhausted)
                && core.display.is_none()
            {
                core.cancel_retry();
                core.reconcile();
            }
        });
    }

    /// 对应 C# `DetachPlacementForTransfer`：把正铺着的记录摘出来，给跨屏转移用。
    ///
    /// 清掉摆放状态并回到 App 资源库；返回的记录里仍是**原来那块屏上的还原坐标**。
    /// `DeskSet` 在共享队列内部直接调 [`DeskCore`] 版本，这个包装留给单屏/测试用。
    #[allow(dead_code)]
    pub(crate) fn detach_placement_for_transfer(&self) -> Option<PhoneRecord> {
        let slot = Arc::new(Mutex::new(None));
        let sink = Arc::clone(&slot);
        self.inner.slot.call(move |core: &mut DeskCore| {
            *sink.lock().expect("transfer") = core.detach_placement_for_transfer();
        });
        slot.lock().expect("transfer").take()
    }

    /// 对应 C# `ReturnWindowIfPlacedAsync`：铺着的窗口属于这个 pid 就先还回原位再对宽度。
    pub fn return_window_if_placed(&self, pid: i32) {
        self.inner.slot.run(move |core: &mut DeskCore| core.return_window_if_placed(pid));
    }

    /// 对应 C# `EvacuateComputerScreenWindowsAsync`：电脑副屏撤掉前，把落在它矩形内的
    /// 窗口搬到主屏居中（否则它们会留在已经消失的坐标上）。
    ///
    /// C# 在 `RemoveScreenAsync` 里调用；屏没就绪（`_display` 为空）时什么都不做。
    pub fn evacuate_computer_screen_windows(&self) {
        self.inner.slot.run(|core: &mut DeskCore| core.evacuate_computer_screen_windows());
    }

    /// 对应 C# `VerifyPlacement`：确认手机屏上的窗口还在。
    pub fn verify_placement(&self) {
        self.verify_input_placement(false);
    }

    pub fn verify_input_placement(&self, crossdesk: bool) {
        let queued = &self.inner.verify_queued;
        if self.inner.shared.state.lock().expect("desk state").placed.is_none()
            || queued.swap(true, Ordering::AcqRel)
        {
            return;
        }
        let queued = Arc::clone(queued);
        self.inner.slot.run(move |core: &mut DeskCore| {
            core.verify_placement();
            core.update_keyboard_area(crossdesk);
            queued.store(false, Ordering::Release);
        });
    }

    /// 对应 C# `DisplaysChanged`。
    pub fn displays_changed(&self) {
        self.inner.slot.run(|core: &mut DeskCore| core.displays_changed());
    }

    /// 对应 C# `Recover`：启动时把上次没还回去的窗口还回去。
    pub(crate) fn recover_borrowed_windows(&self) {
        self.inner.slot.run(|core| { core.return_borrowed_windows(None); });
    }

    pub fn recover(&self) {
        self.inner.slot.run(|core: &mut DeskCore| {
            core.return_borrowed_windows(None);
            let _ = core.put_back_leftover();
        });
    }

    /// 对应 C# `Open`：打开 App 并把出现的窗口放上手机屏。
    pub fn open(&self, app: AppInfo) {
        let label = app.name.clone();
        let generation = self.inner.shared.session_generation.load(Ordering::SeqCst);
        self.inner.slot.run(move |core: &mut DeskCore| {
            if core.shared.session_generation.load(Ordering::SeqCst) != generation {
                return;
            }
            core.begin(DeskWork::with_label(DeskWorkKind::Opening, label));
            core.open_window(app, None, generation);
            core.set_state(core.state().with_work(None));
        });
    }

    /// 对应 C# `NewWindow`：让已经在跑的 App 再开一个窗口。
    pub fn new_window(&self, app: RunningApp) {
        if self.state().quitting.contains(&app.pid) {
            self.log(format!("{} 正在退出，不新建窗口", app.app.name));
            return;
        }
        let label = app.app.name.clone();
        let pid = app.pid;
        let generation = self.inner.shared.session_generation.load(Ordering::SeqCst);
        self.inner.slot.run(move |core: &mut DeskCore| {
            if core.shared.session_generation.load(Ordering::SeqCst) != generation {
                return;
            }
            core.begin(DeskWork::with_label(DeskWorkKind::Opening, label));
            core.open_window(app.app, Some(pid), generation);
            core.set_state(core.state().with_work(None));
        });
    }

    /// 对应 C# `Quit`：先放回窗口，再请 App 退出。
    pub fn quit(&self, app: RunningApp) {
        if self.state().quitting.contains(&app.pid) {
            return;
        }
        self.inner.slot.run(move |core: &mut DeskCore| core.quit_app(app));
    }

    /// 对应 C# `ForceQuit`。
    pub fn force_quit(&self, pid: i32, app_name: impl Into<String>) {
        let app_name = app_name.into();
        self.inner.slot.run(move |core: &mut DeskCore| {
            core.unwatch(WatchedKey::for_quit(pid));
            core.set_state(core.state().with_notice(None).with_quitting_removed(pid));
            core.warn(format!("强制退出 {app_name}（pid {pid}）"));
            if !core.shared.apps.force_quit(pid) {
                let notice = DeskNotice::WindowUnresponsive { app: app_name.clone() };
                core.set_state(core.state().with_notice(Some(notice)));
            }
        });
    }

    /// 对应 C# `Close`。
    pub fn close(&self, window: WindowInfo) {
        self.inner.slot.run(move |core: &mut DeskCore| core.close_window(window));
    }

    /// 对应 C# `ClosePlaced`：手机上点了关闭按钮，先放回原位再关。
    pub fn close_placed(&self, window_handle: u64) {
        self.inner.slot.run(move |core: &mut DeskCore| {
            let Some(placement) = core.placement.clone() else {
                return;
            };
            if placement.window.key.handle != window_handle {
                return;
            }
            core.log(format!(
                "手机上点了 {} 的关闭按钮：先放回原位再关",
                placement.window.label()
            ));
            core.close_window(placement.window);
        });
    }

    /// 对应 C# `DismissNotice`。
    pub fn dismiss_notice(&self) {
        self.inner.slot.run(|core: &mut DeskCore| {
            if let Some(DeskNotice::QuitStalled { pid, .. }) = core.state().notice {
                core.unwatch(WatchedKey::for_quit(pid));
            }
            core.set_state(core.state().with_notice(None));
        });
    }

    /// The user has manually restored the affected application's zoom to its original level.
    pub fn confirm_manual_zoom_reset(&self) {
        self.inner.slot.lane.run(|hub: &mut DeskHub| hub.confirm_manual_zoom_reset());
    }

    /// 对应 C# `ShowList`：回到 App 资源库。
    pub fn show_list(&self) {
        self.inner.slot.run(|core: &mut DeskCore| {
            core.set_state(core.state().with_list_visible(true));
            // 资源库按短边缩放，不需要换显示模式；切回基础宽会让整个桌面重配。
        });
    }

    /// 对应 C# `CheckReturns`：看看有没有窗口带着手机屏上的样子回来了。
    pub fn check_returns(&self) {
        // **去重**：app worker 每拍（500ms）都会调这里，而 `check_returns` 在有
        // left-behind 条目时要枚举窗口、读标题，单次能到 3 秒。不去重就是生产 2 个/秒、
        // 消费 0.33 个/秒 → 队列无限积压，用户点 App 要排一分钟以上才执行（真机 2026-11-19
        // 实测：`[lane] 动作排队 52.3s 才轮到`）。队列里已经有一个就不再加。
        if self.inner.check_pending.swap(true, Ordering::SeqCst) {
            return;
        }
        let pending = Arc::clone(&self.inner.check_pending);
        self.inner.slot.run(move |core: &mut DeskCore| {
            core.check_returns();
            pending.store(false, Ordering::SeqCst);
        });
    }

    /// 连点去重：这个窗口已经在排队的路上就返回 `false`（调用方直接放弃这次点击）。
    ///
    /// 一次铺开 1–5 秒，用户在等待期间通常会再点两下。若每次都入队，第二条、第三条
    /// 就排在自己后面，看起来像"点了半天没反应，然后连着动几下"。
    pub(crate) fn claim_pull(&self, window: WindowKey) -> bool {
        let mut slot = self.inner.pull_pending.lock().unwrap_or_else(|e| e.into_inner());
        if *slot == Some(window) {
            return false;
        }
        *slot = Some(window);
        true
    }

    /// 给入队闭包用的把手：动作跑完后清掉"正在铺开"的标记。
    pub(crate) fn pull_guard(&self) -> Arc<Mutex<Option<WindowKey>>> {
        Arc::clone(&self.inner.pull_pending)
    }

    /// 对应 C# `ShutdownAsync`：退出前把手机屏撤干净（阻塞到做完）。
    /// 撤屏并等它做完；返回 `false` 表示超时没等完（调用方要留痕）。
    ///
    /// 真机上踩过两次，改动前先读：
    /// 1. **先在队列外取消重试**。重试线程每档（5/15/30 秒）都会往共享 lane 里塞一个
    ///    `reconcile`，而每次建屏最长 8 秒 × 4 个候选——退出时正好撞上重试阶梯，
    ///    收尾会排在它们后面等到天荒地老（2026-11-19 实测卡了 3 分钟以上、进程不响应）。
    /// 2. 即使取消重试，仍可能有一个**已经在跑**的建屏动作（32 秒）加最短存活 2.5 秒
    ///    加拓扑沉降 1 秒。所以这里带 20 秒上限，超时就放弃等待、由归属记录兜底。
    pub fn shutdown(&self) -> bool {
        self.inner.shared.wanted.store(false, Ordering::SeqCst);
        if let Some(handle) = self
            .inner
            .shared
            .pending_retry
            .lock()
            .expect("retry")
            .take()
        {
            handle.token.cancel();
            handle.finished.store(true, Ordering::SeqCst);
        }
        self.inner.slot.call_timeout(SHUTDOWN_TIMEOUT, |core: &mut DeskCore| {
            core.cancel_retry();
            core.reconcile();
        })
    }

    /// 只入队撤屏、不等它做完（`DeskSet` 摘掉一块屏时用，避免界面线程被长动作卡住）。
    pub(crate) fn shutdown_non_blocking(&self) {
        self.inner.shared.wanted.store(false, Ordering::SeqCst);
        self.inner.slot.run(|core: &mut DeskCore| {
            core.cancel_retry();
            core.reconcile();
        });
    }

    /// 此刻这块屏是否真的静止（没有挂着的重试、没有 watch）。
    #[cfg(test)]
    pub(crate) fn is_quiet(&self) -> bool {
        self.inner.shared.pending_retry.lock().expect("retry").is_none()
            && self.inner.shared.watches.lock().expect("watches").is_empty()
            && !self.inner.shared.close_button_busy.load(Ordering::SeqCst)
    }

    /// 对应 C# `IdleAsync`：等重试跑完、队列排空、所有 watch 结束。
    ///
    /// **只给测试用**（`#[cfg(test)]` 之外不存在）。它等的是"所有 desk 都 quiet"，
    /// watch 最长能挂 30s/10s/60s，而且是忙等吃满一个核；更要紧的是这期间别的
    /// 动作入不了队——生产路径每拍调它，会让"会话结束撤屏"被推迟到 watch 结束。
    /// 真机撞过一次"退出远控虚拟屏还挂着"，就是这类调用引起的。
    /// 生产代码要推进时间驱动的动作，靠 retry/watch 自己的线程。
    #[cfg(test)]
    pub fn idle(&self) {
        loop {
            let retry = self.inner.shared.pending_retry.lock().expect("retry").clone();
            if let Some(handle) = retry.as_ref() {
                while !handle.finished.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            self.inner.slot.drain();
            let unchanged = {
                let pending = self.inner.shared.pending_retry.lock().expect("retry");
                match (retry.as_ref(), pending.as_ref()) {
                    (Some(was), Some(now)) => was.token.same(&now.token),
                    (None, None) => true,
                    _ => false,
                }
            };
            let watches = self.inner.shared.watches.lock().expect("watches").len();
            if unchanged && watches == 0
                && !self.inner.shared.close_button_busy.load(Ordering::SeqCst) {
                return;
            }
        }
    }

    /// 测试用：此刻是否还挂着加屏重试。
    #[cfg(test)]
    pub(crate) fn pending_retry_is_none(&self) -> bool {
        self.inner.shared.pending_retry.lock().expect("retry").is_none()
    }

    /// 测试用：是否有"撤屏但系统还没下线"的善后记录。
    #[cfg(test)]
    pub(crate) fn retiring(&self) -> bool {
        let slot = Arc::new(Mutex::new(false));
        let sink = Arc::clone(&slot);
        self.inner.slot.call(move |core: &mut DeskCore| {
            *sink.lock().expect("slot") = core.retiring.is_some();
        });
        let value = *slot.lock().expect("slot");
        value
    }

    /// 测试用：left-behind 里还有几条记录。
    #[cfg(test)]
    pub(crate) fn left_behind_len(&self) -> usize {
        let slot = Arc::new(Mutex::new(0usize));
        let sink = Arc::clone(&slot);
        self.inner.slot.call(move |core: &mut DeskCore| {
            *sink.lock().expect("slot") = core.left_behind().entries.len();
        });
        let value = *slot.lock().expect("slot");
        value
    }
}

impl DeskCore {
    fn screen_id(&self) -> &str {
        &self.shared.screen_id
    }

    fn behavior(&self) -> ScreenBehavior {
        self.shared.state.lock().expect("desk state").behavior
    }

    fn apply_requested_behavior(&mut self) {
        let requested = *self.shared.requested_behavior.lock().expect("behavior");
        if self.behavior() == requested { return; }
        self.cancel_watches();
        self.replaced = None;
        self.recent_windows.clear();
        self.put_back_placement();
        let borrowed_returned = self.return_borrowed_windows(None);
        if self.placement.is_some() || !borrowed_returned || !matches!(self.put_back_leftover(), Ok(None)) {
            return;
        }
        // Windows may still be restoring a window when the user selects another behavior.
        if *self.shared.requested_behavior.lock().expect("behavior") != requested { return; }
        let mut state = self.state().with_list_visible(true).with_quitting_cleared().with_closing_cleared();
        state.behavior = requested;
        self.set_state(state);
    }

    /// 共享的 left-behind 书（所有屏同一份）。
    fn left_behind(&self) -> MutexGuard<'_, LeftBehindBook> {
        self.shared.books.left_behind.lock().expect("left_behind")
    }

    /// 共享的字号记忆（所有屏同一份）。
    fn zoom_book(&self) -> MutexGuard<'_, ZoomBook> {
        self.shared.books.zoom_book.lock().expect("zoom_book")
    }

    fn now(&self) -> f64 {
        self.shared.timeline.now()
    }

    /// 对应 C# `_timeline.SleepAsync`（不带取消）。
    fn sleep(&self, seconds: f64) {
        self.shared.timeline.sleep(seconds, &CancelToken::new());
    }

    fn wanted(&self) -> bool {
        self.shared.wanted.load(Ordering::SeqCst)
    }

    fn remote(&self) -> bool {
        self.shared.remote.load(Ordering::SeqCst)
    }

    fn fit(&self) -> ScreenFit {
        self.shared.fit.lock().expect("desk fit").clone()
    }


    fn state(&self) -> DeskState {
        self.shared.state.lock().expect("desk state").clone()
    }

    /// 对应 C# `State` 的 setter：内容没变就不触发 `StateChanged`。
    fn set_state(&self, mut next: DeskState) {
        match self.shared.books.zoom_operation.try_load_strict() {
            Ok(Some(operation)) if operation.result == ZoomResult::Pending => {
                next.notice = Some(DeskNotice::ZoomUncertain { app: operation.before.app });
            }
            Ok(Some(_)) | Err(_) => next.notice = Some(DeskNotice::RecordUnwritable),
            Ok(None) => {}
        }
        let refresh;
        {
            let mut current = self.shared.state.lock().expect("desk state");
            if *current == next {
                return;
            }
            refresh = if current.list_visible && !next.list_visible {
                next.placed.as_ref().map(|placed| placed.window.key)
            } else {
                None
            };
            if current.list_visible != next.list_visible
                || current.screen_phase != next.screen_phase
                || current.display_id != next.display_id
            {
                self.close_button_generation.set(self.close_button_generation.get().wrapping_add(1));
            }
            *current = next;
        }
        if let Some(callback) = self.shared.events.state_changed.as_ref() {
            let snapshot = self.state();
            callback(&snapshot);
        }
        if let Some(key) = refresh {
            self.slot.run(move |core| core.refresh_close_button(key));
        }
    }

    fn log(&self, message: impl AsRef<str>) {
        if let Some(log) = self.shared.events.log.as_ref() {
            log(message.as_ref());
        }
    }

    fn warn(&self, message: impl AsRef<str>) {
        self.log(format!("警告：{}", message.as_ref()));
    }

    fn error(&self, message: impl AsRef<str>) {
        self.log(format!("错误：{}", message.as_ref()));
    }

    fn topology_changing(&self) {
        if let Some(callback) = self.shared.events.topology_changing.as_ref() {
            callback();
        }
    }

    /// 对应 C# `ReconcileAsync`：要不要有手机屏。
    fn reconcile(&mut self) {
        let on = self.wanted() && !self.state().dismissed;
        if on {
            // 善后和定时器都能触发核对。等已安排的重试到期，耗尽后等用户操作。
            if self.display.is_none()
                && self.failures <= RETRY_DELAYS.len()
                && !self.state().screen_retry_exhausted
                && self.shared.pending_retry.lock().expect("retry").is_none()
            {
                self.add_screen();
            }
        } else if self.state().screen_phase != PhoneScreenPhase::Off {
            self.remove_screen();
        }
    }

    fn reenter_dismissed_screen(&mut self) {
        if self.wanted() && self.state().dismissed {
            self.cancel_retry();
            self.set_state(self.state().with_dismissed(false).with_notice(None));
            self.log("重新进入手机屏：恢复建屏");
            self.reconcile();
        }
    }

    /// 对应 C# `AddScreenAsync`。
    fn add_screen(&mut self) {
        self.settle_displays();
        if self.retiring.is_some() {
            // 同一 desk 重新进入时也必须等旧屏真正下线，避免覆盖旧屏的善后记录。
            return;
        }
        self.log("加屏：开始");
        self.set_state(self.state().with_screen_phase(PhoneScreenPhase::Preparing));
        let before = (!self.shared.displays.borrows_existing_screen()).then(|| {
            let before = self.capture_surroundings("加屏");
            self.topology_changing();
            before
        });
        let fit = self.fit();
        let name = self.shared.screen_name.lock().expect("screen name").clone();
        match self.shared.displays.create_named(fit, &name) {
            Ok(id) => {
                self.display = Some(PendingDisplay { id, born_at: self.now() });
                self.failures = 0;
                if let Some(before) = before { self.settle(before, "加屏", false); }
                let width = self
                    .shared
                    .displays
                    .width_of(id)
                    .map(|width| width.to_string())
                    .unwrap_or_else(|| "?".to_string());
                let state = self
                    .state()
                    .with_notice(None)
                    .with_screen_phase(PhoneScreenPhase::Ready)
                    .with_display(Some(id));
                self.set_state(state);
                self.log(format!("手机屏 #{id} 已就绪（{width} 宽）"));
            }
            Err(error) => {
                if let (Some(id), Some(before)) = (error.pending_display_id, before) {
                    self.retiring = Some(Retiring {
                        id,
                        before,
                        permanently: !self.remote(),
                        retry_after: self.now() + RETIRE_RETRY_DELAY,
                        retry_on_offline: true,
                    });
                    self.warn(format!("加屏失败的手机屏 #{id} 需确认撤屏并恢复布局，保留自动善后状态"));
                }
                self.error(format!("加手机屏失败：{error}"));
                self.fail_screen(Some(error.kind));
            }
        }
        self.log("加屏：结束");
    }

    /// 对应 C# `RemoveScreenAsync`。
    fn remove_screen(&mut self) {
        self.log("撤屏：开始");
        self.recent_windows.clear();
        self.return_borrowed_windows(None);
        if let Some(placement) = self.placement.clone() {
            let mut record = placement.record;
            self.put_back(&mut record, true);
        }
        self.set_placement(None);
        // 电脑副屏撤掉前，把落在它矩形里的窗口搬回主屏（C# 在 RetireDisplayAsync 之前调用）。
        self.evacuate_computer_screen_windows();
        self.retire_display();

        self.cancel_watches();

        let state = self
            .state()
            .with_screen_phase(PhoneScreenPhase::Off)
            .with_display(None)
            .with_list_visible(true)
            .with_notice(None)
            .with_quitting_cleared()
            .with_closing_cleared();
        self.set_state(state);
        self.log("撤屏：结束");
    }

    /// 对应 C# `RetireDisplayAsync`。
    fn retire_display(&mut self) {
        let Some(display) = self.display else {
            return;
        };
        if self.shared.displays.borrows_existing_screen() {
            self.shared.displays.retire(display.id);
            self.display = None;
            return;
        }

        let age = self.now() - display.born_at;
        if age < MINIMUM_LIFETIME {
            self.sleep(MINIMUM_LIFETIME - age);
        }

        let gone_bounds = self.shared.displays.bounds_of(display.id);
        let mut before = self.capture_surroundings("撤屏");
        self.topology_changing();
        let was_online = self.shared.displays.is_online(display.id);
        let offline = self.shared.displays.retire(display.id);
        self.display = None;

        if let Some(screen) = gone_bounds {
            // 已经被撤掉那块屏上的窗口不再需要归位。
            before.windows.retain(|_, frame| !screen.contains(frame.center()));
        }

        if self.remote() {
            self.persist_owed = true;
        }
        let pending = Retiring {
            id: display.id,
            before,
            permanently: !self.remote(),
            retry_after: self.now() + RETIRE_RETRY_DELAY,
            retry_on_offline: was_online,
        };
        if offline {
            self.settle(pending.before.clone(), "撤屏", pending.permanently);
            self.log(format!("已撤掉手机屏 #{}", display.id));
        } else {
            self.retiring = Some(pending);
            self.log(format!("手机屏 #{} 尚未下线，稍后自动善后", display.id));
        }
    }

    /// 对应 C# `CaptureSurroundingsAsync`。
    fn capture_surroundings(&self, before_what: &str) -> Surroundings {
        let others = self.shared.displays.other_displays();
        let names = if others.is_empty() {
            "没有".to_string()
        } else {
            others
                .iter()
                .map(|other| format!("{} {}", other.friendly_name, other.mode))
                .collect::<Vec<_>>()
                .join("、")
        };
        self.log(format!("{before_what}前别的屏：{names}"));
        Surroundings { windows: self.shared.windows.snapshot(), others }
    }

    /// 对应 C# `SettleAsync`：等系统稳定，恢复被动改掉的其他屏模式，再把窗口挪回去。
    fn settle(&self, before: Surroundings, after_what: &str, permanently: bool) {
        self.log(format!("{after_what}：等拓扑沉降 {TOPOLOGY_SETTLE}s"));
        self.sleep(TOPOLOGY_SETTLE);

        let now_modes: HashMap<u32, DisplayModeInfo> = self
            .shared
            .displays
            .other_displays()
            .into_iter()
            .map(|other| (other.display_id, other.mode))
            .collect();
        let mut drifted: Vec<OtherDisplay> = Vec::new();
        for was in &before.others {
            if let Some(current) = now_modes.get(&was.display_id)
                && !current.is_same_as(&was.mode)
            {
                drifted.push(was.clone());
            }
        }

        if !drifted.is_empty() {
            self.log(format!("{after_what}时系统改变了其它屏幕模式，恢复中"));
            self.topology_changing();
            for was in &drifted {
                self.shared.displays.set_mode(was.display_id, was.mode, permanently);
            }
            self.sleep(TOPOLOGY_SETTLE);
        }

        // 正在摆放的那个窗口不参与"挪回去"，否则会把它从手机屏上拽回来。
        let except = self.placement.as_ref().map(|placement| placement.window.key);
        self.shared.windows.restore(&before.windows, except);    }

    /// 记录失败，并在仍需要虚拟屏时按现有间隔重试。
    fn fail_screen(&mut self, failure: Option<PhoneScreenErrorKind>) {
        self.cancel_retry_keeping_failures();
        self.failures += 1;
        let delay = RETRY_DELAYS.get(self.failures - 1).copied()
            .filter(|_| failure != Some(PhoneScreenErrorKind::PhysicalDisplayLost));
        let mut state = self
            .state()
            .with_screen_phase(PhoneScreenPhase::Failed)
            .with_display(None);
        let retry_wanted = self.wanted() && !state.dismissed;
        state.screen_failure = failure;
        state.screen_retry_exhausted = retry_wanted && delay.is_none();
        self.set_state(state);
        if !retry_wanted {
            return;
        }
        let Some(delay) = delay else {
            self.error(format!(
                "加手机屏连续失败 {} 次，停止自动重试",
                self.failures
            ));
            return;
        };
        self.log(format!(
            "{} 秒后重试加手机屏（第 {} 次重试）",
            delay as i64, self.failures
        ));

        let token = CancelToken::new();
        let finished = Arc::new(AtomicBool::new(false));
        *self.shared.pending_retry.lock().expect("retry") =
            Some(RetryHandle { token: token.clone(), finished: Arc::clone(&finished) });

        let lane = self.slot.clone();
        let timeline = Arc::clone(&self.shared.timeline);
        std::thread::Builder::new()
            .name("snug-desk-retry".to_string())
            .spawn(move || {
                timeline.sleep(delay, &token);
                if !token.is_cancelled() {
                    lane.run(move |core: &mut DeskCore| {
                        if !token.is_cancelled() {
                            core.cancel_retry_keeping_failures();
                            core.reconcile();
                        }
                    });
                }
                finished.store(true, Ordering::SeqCst);
            })
            .expect("创建加屏重试线程失败");
    }

    /// 对应 C# `CancelRetry()`（默认重置失败计数）。
    fn cancel_retry(&mut self) {
        self.cancel_retry_keeping_failures();
        self.failures = 0;
        let mut state = self.state();
        if state.screen_retry_exhausted {
            state.screen_retry_exhausted = false;
            self.set_state(state);
        }
    }

    /// 对应 C# `CancelRetry(resetFailures: false)`。
    fn cancel_retry_keeping_failures(&mut self) {
        let previous = self.shared.pending_retry.lock().expect("retry").take();
        if let Some(handle) = previous {
            handle.token.cancel();
            handle.finished.store(true, Ordering::SeqCst);
        }
    }

    /// 对应 C# `SettleDisplays` 里那段排进队列的善后逻辑。
    fn settle_displays(&mut self) {
        self.flush_record_rewrite();
        if self.settling || (self.retiring.is_none() && !self.persist_owed) {
            return;
        }
        self.settling = true;
        self.settle_displays_inner();
        self.settling = false;
    }

    fn settle_displays_inner(&mut self) {
        if let Some(mut retiring) = self.retiring.clone() {
            let online = self.shared.displays.is_online(retiring.id);
            // 首次看到下线时立即让平台处理映射。离线善后仍失败时，也按间隔重试。
            if self.now() < retiring.retry_after && (online || !retiring.retry_on_offline) {
                return;
            }
            if online {
                self.topology_changing();
            }
            if !self.shared.displays.retire(retiring.id) {
                retiring.retry_after = self.now() + RETIRE_RETRY_DELAY;
                retiring.retry_on_offline = online;
                self.retiring = Some(retiring);
                return;
            }
            self.retiring = None;
            self.log(format!("撤掉的手机屏 #{} 已下线", retiring.id));
            self.settle(retiring.before, "撤屏", retiring.permanently);
        }

        if !self.persist_owed || self.remote() || self.display.is_some() {
            return;
        }
        let others = self.shared.displays.other_displays();
        if others.iter().any(|other| other.asleep) {
            return;
        }
        self.persist_owed = false;
        for other in others {
            self.shared.displays.set_mode(other.display_id, other.mode, true);
        }
    }

    // ---- 以下对应 C# PhoneDesk 的摆放相关方法 ----

    /// 对应 C# `Begin`：开始一件动作，清掉旧提示。
    fn begin(&mut self, work: DeskWork) {
        self.set_state(self.state().with_notice(None).with_work(Some(work)));
    }

    /// 对应 C# `CurrentScreenFit`：手机屏当前实际用的比例。
    fn current_screen_fit(&self) -> ScreenFit {
        match self.display {
            Some(display) => self.shared.displays.fit_of(display.id).unwrap_or_else(|| self.fit()),
            None => self.fit(),
        }
    }

    /// 手机触屏固定基础档；电脑副屏保留会话内已扩大的屏宽。
    fn wanted_width(&self) -> i32 {
        if self.behavior() == ScreenBehavior::TouchScreen {
            return self.current_screen_fit().base_width();
        }
        let wanted = match (&self.placement, self.state().list_visible) {
            (Some(placement), false) => placement.width,
            _ => self.current_screen_fit().base_width(),
        };
        self.display
            .and_then(|display| self.shared.displays.width_of(display.id))
            .unwrap_or(wanted)
            .max(wanted)
    }

    /// 对应 C# `MatchWidthAsync`。
    fn match_width(&self) {
        if let Some(display) = self.display {
            self.switch_width(display.id, self.wanted_width());
        }
    }

    /// 对应 C# `SwitchWidthAsync`。
    fn switch_width(&self, id: u32, width: i32) {
        if self.shared.displays.borrows_existing_screen() { return; }
        let width = if self.behavior() == ScreenBehavior::TouchScreen {
            self.current_screen_fit().base_width()
        } else {
            width
        };
        if self.shared.displays.width_of(id) != Some(width) {
            self.shared.displays.set_width(id, width);
        }
    }

    /// 对应 C# `FillAsync`：把窗口挪进手机屏（必要时换更宽的档位）。
    fn fill(&mut self, placement: &mut Placement, id: u32) -> Option<Rect> {
        self.fill_steps(placement, id, 0)
    }

    /// 换档最多走几轮。
    ///
    /// C# 是无限递归（换到不再需要换为止），但它没遇到过"窗口永远比可放区域高一截"
    /// 的情况。真机上 QQ 就是这样：850 宽时窗口高 2990、可放区域 2818，差 172；
    /// 加到 910 又差 178；加到 970 还差——**每加宽一档，窗口跟着长高**，屏幕只会
    /// 被无限推宽，而每次加宽都是一次显示模式变更（0.5–0.9 秒）。
    /// 所以这里封顶：走两轮还铺不满就先这样，别再为它改显示配置。
    const WIDEN_STEPS_LIMIT: usize = 2;

    fn fill_steps(&mut self, placement: &mut Placement, id: u32, steps: usize) -> Option<Rect> {
        let fixed_resolution = self.behavior() == ScreenBehavior::TouchScreen
            || self.shared.displays.borrows_existing_screen();
        if fixed_resolution {
            placement.width = self.current_screen_fit().base_width();
        }
        // 每一步都量一下：真机上"点 App 要等 5 秒"，光看日志看不出是换屏宽、
        // 挪窗口还是 UIA 找关闭按钮吃掉的。单步超过 300ms 就记一行。
        let mut started = std::time::Instant::now();

        self.switch_width(id, placement.width);
        let ms_switch = started.elapsed().as_secs_f64() * 1000.0;

        started = std::time::Instant::now();
        let mut area = self.shared.displays.window_area_of(id)?;
        if self.keyboard_window == Some(placement.window.key) {
            // The host exposes edit focus, but not the remote client’s keyboard height.
            area.height = (area.height * 0.6).round().max(1.0);
        }
        let screen_bounds = self.shared.displays.bounds_of(id)?;
        let mut got = self.shared.windows.move_window(placement.window.key, area)?;
        if !Self::window_origin_on_screen(got, screen_bounds) {
            self.warn(format!(
                "{} 首次未能落到目标屏（实际 {}），经主屏中转再放",
                placement.window.label(),
                got.short()
            ));
            let main = self.shared.displays.main_area()?;
            let relay_x = if got.width <= main.width {
                main.x + (main.width - got.width) / 2.0
            } else {
                main.x
            };
            let relay_y = if got.height <= main.height {
                main.y + (main.height - got.height) / 2.0
            } else {
                main.y
            };
            self.shared.windows.move_window(
                placement.window.key,
                Rect::new(relay_x, relay_y, got.width, got.height),
            )?;
            got = self.shared.windows.move_window(placement.window.key, area)?;
            if !Self::window_origin_on_screen(got, screen_bounds) {
                self.warn(format!(
                    "{} 重试后仍未落到目标屏（实际 {}，目标 {}），放弃摆放",
                    placement.window.label(),
                    got.short(),
                    screen_bounds.short()
                ));
                return None;
            }
        }
        let ms_move = started.elapsed().as_secs_f64() * 1000.0;

        placement.settled = Some(got);
        placement.record.filled = Some(got);
        self.write_record(&placement.record);

        self.note_window_fit(&placement.window, got, area);

        // 先算"要不要换更宽的档"：要换的话这一轮就白铺了，关闭按钮的位置也立刻作废，
        // 不必去查（真机单轮 500–1500ms）。阶梯换成最终档后才查一次。
        let placed_at_origin = (got.min_x() - area.min_x()).abs() < 2.0
            && (got.min_y() - area.min_y()).abs() < 2.0;
        // **只有高度溢出一点点时不要换档。** 窗口的最小尺寸常常跟着屏宽一起长：
        // 真机上 QQ 在 850 宽时高 2990、可放区域 2818（差 6%），加到 910 还是差 6%，
        // 加到 970 还差——每加宽一档它就再长高一点，屏幕被无限推宽，而每次加宽
        // 都是一次 0.5–0.9 秒的显示模式变更。宽度已经放得下就别再追高度了。
        let height_overflow_is_small = got.width <= area.width + 2.0 && got.height < area.height * 1.1;
        let next_width = if fixed_resolution {
            None
        } else {
            self
            .shared
            .displays
            .width_of(id)
            .filter(|_| placed_at_origin && !height_overflow_is_small)
            .map(|current| {
                self.current_screen_fit()
                    .width_to_fit(got.size(), area.size(), current)
            })
            .filter(|next| {
                self.shared.displays.width_of(id).is_some_and(|current| {
                    *next > current && *next != placement.width
                })
            })
        };

        if placement.asking {
            self.set_state(self.state().with_close_button(None));
        } else if next_width.is_none() {
            // 在最终摆放发布后启动独立查询，不让跨进程 UIA 占住桌面操作队列。
            let key = placement.window.key;
            self.slot.run(move |core: &mut DeskCore| core.refresh_close_button(key));
        }
        for (what, ms) in [("换屏宽", ms_switch), ("挪窗口", ms_move)] {
            if ms >= 300.0 {
                self.log(format!("[耗时] 铺开·{what} {ms:.0}ms"));
            }
        }

        let Some(next_width) = next_width else {
            // 这一档就是最终档：记下它，下次铺同一个 App 直接从这档起步。
            self.learn_width(&placement.window, placement.width);
            return Some(got);
        };
        if steps >= Self::WIDEN_STEPS_LIMIT {
            // 已经换过几档还铺不满：窗口自己不肯缩（比如它的最小尺寸跟着屏宽一起长）。
            // 再换下去只会无限推宽屏幕、每轮多花半秒多，先按现状铺着，并记住这一档，
            // 免得下次又从基础宽重走一遍。
            self.log(format!(
                "{} 换了 {} 档屏宽仍铺不满（可放区域 {}，实际 {}），先按 {} 宽铺着",
                placement.window.label(),
                steps,
                area.short(),
                got.short(),
                placement.width
            ));
            self.learn_width(&placement.window, placement.width);
            return Some(got);
        }
        self.log(format!(
            "{} 在 {} 宽铺不满（可放区域 {}，实际 {}），换到 {} 宽",
            placement.window.label(),
            self.shared.displays.width_of(id).unwrap_or_default(),
            area.short(),
            got.short(),
            next_width
        ));
        placement.width = next_width;
        self.fill_steps(placement, id, steps + 1)
    }

    fn window_origin_on_screen(frame: Rect, bounds: Rect) -> bool {
        frame.x >= bounds.min_x() - 2.0
            && frame.x < bounds.max_x() + 2.0
            && frame.y >= bounds.min_y() - 2.0
            && frame.y < bounds.max_y() + 2.0
    }

    fn note_window_fit(&self, window: &WindowInfo, frame: Rect, area: Rect) {
        if self.behavior() != ScreenBehavior::TouchScreen {
            return;
        }
        if frame.width > area.width + 2.0 {
            self.set_state(self.state().with_notice(Some(DeskNotice::WindowTooLarge {
                app: window.app_name.clone(),
            })));
        } else if matches!(self.state().notice, Some(DeskNotice::WindowTooLarge { .. })) {
            self.set_state(self.state().with_notice(None));
        }
    }

    fn current_close_button_query(&self) -> Option<CloseButtonQuery> {
        let state = self.state();
        if !self.wanted() || state.screen_phase != PhoneScreenPhase::Ready || state.list_visible {
            return None;
        }
        let placement = self.placement.as_ref().filter(|placement| !placement.asking)?;
        Some(CloseButtonQuery {
            key: placement.window.key,
            window_frame: placement.settled?,
            display_id: state.display_id?,
            generation: self.close_button_generation.get(),
        })
    }

    /// 每块屏最多一个 UIA 查询在飞；忙时只保留最新请求，不向操作队列塞慢查询。
    fn refresh_close_button(&mut self, key: WindowKey) {
        let Some(request) = self.current_close_button_query().filter(|request| request.key == key) else {
            return;
        };
        if let Some(inflight) = self.close_button_inflight {
            if inflight != request {
                self.close_button_next = Some(request);
            }
            return;
        }
        self.start_close_button_query(request);
    }

    fn start_close_button_query(&mut self, request: CloseButtonQuery) {
        if self.close_button_worker.is_none() {
            let (send, requests) = std::sync::mpsc::channel::<CloseButtonQuery>();
            let windows = Arc::clone(&self.shared.windows);
            let shared = Arc::downgrade(&self.shared);
            let slot = self.slot.clone();
            // 固定线程保留平台的 thread_local UIA/COM 缓存；desk 析构后发送端
            // 随之关闭，线程自然退出。关闭和撤屏不等待在飞的跨进程调用。
            let worker = std::thread::Builder::new().name("snug-close-button".into()).spawn(move || {
                for request in requests {
                    let started = std::time::Instant::now();
                    let rect = windows.close_button(request.key);
                    // 外部挪窗也使按钮坐标失效；平台读取仍留在工作线程上。
                    let rect = rect.filter(|_| windows.look(request.key)
                        .is_some_and(|look| look.frame.matches(request.window_frame, 2.0)));
                    let ms = started.elapsed().as_secs_f64() * 1000.0;
                    let shared = shared.clone();
                    slot.run(move |core| {
                        // 同 id 的 desk 可能已被移除又重建，不能写入新实例。
                        if shared.upgrade().is_some_and(|shared| Arc::ptr_eq(&shared, &core.shared)) {
                            core.finish_close_button_query(request, rect, ms);
                        }
                    });
                }
            });
            if let Err(error) = worker {
                self.warn(format!("无法启动关闭按钮查询：{error}"));
                return;
            }
            self.close_button_worker = Some(send);
        }
        self.close_button_inflight = Some(request);
        self.shared.close_button_busy.store(true, Ordering::SeqCst);
        if self.close_button_worker.as_ref().expect("query worker").send(request).is_err() {
            self.close_button_inflight = None;
            self.close_button_worker = None;
            self.shared.close_button_busy.store(false, Ordering::SeqCst);
            self.warn("关闭按钮查询线程已经退出");
        }
    }

    fn finish_close_button_query(&mut self, request: CloseButtonQuery, rect: Option<Rect>, ms: f64) {
        if self.close_button_inflight != Some(request) {
            return;
        }
        self.close_button_inflight = None;
        if ms >= 300.0 {
            self.log(format!("[耗时] 找关闭按钮 {ms:.0}ms（独立查询）"));
        }
        let current = self.current_close_button_query();
        if current == Some(request) {
            let button = rect.map(|frame| CloseButton {
                frame, window_handle: request.key.handle, window_frame: request.window_frame,
            });
            self.set_state(self.state().with_close_button(button));
        }
        // 只补忙时收到的最新目标；没有新请求就结束，失败结果也不自动重试。
        if self.close_button_next.take().is_some() && let Some(current) = current {
            self.start_close_button_query(current);
        } else {
            self.shared.close_button_busy.store(false, Ordering::SeqCst);
        }
    }

    /// 记住"这个 App 上次铺满用的是哪一档屏宽"（存在共享盘上，跨进程有效）。
    ///
    /// C# 每次都从基础宽（540）起步，靠 `FillAsync` 递归一档档试——真机上 QQ
    /// 要 540 → 720 → 820 → 850，每换一档就是一次显示模式变更（400–700ms）
    /// 加一次挪窗口加一次找关闭按钮，合计 4.9 秒，用户看到的就是"点了没反应"。
    /// 记住上一轮的档位，下次直接从它起步。
    fn learn_width(&mut self, window: &WindowInfo, width: i32) {
        if self.behavior() == ScreenBehavior::TouchScreen {
            return;
        }
        let Some(key) = self.width_key(window) else {
            return;
        };
        let books = Arc::clone(&self.shared.books);
        let changed = {
            let mut map = books.learned_widths.lock().unwrap_or_else(|e| e.into_inner());
            map.insert(key, width) != Some(width)
        };
        if changed {
            let map = books.learned_widths.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let _ = books.learned_widths_file.save(&map);
        }
    }

    /// 触屏忽略旧版学到的大分辨率；电脑副屏继续复用当前及已学档位。
    fn start_width(&self, window: &WindowInfo) -> i32 {
        let fit = self.current_screen_fit();
        if self.behavior() == ScreenBehavior::TouchScreen {
            return fit.base_width();
        }
        let base = self.display
            .and_then(|display| self.shared.displays.width_of(display.id))
            .unwrap_or(fit.base_width())
            .max(fit.base_width());
        let Some(learned) = self
            .width_key(window)
            .and_then(|key| {
                self.shared
                    .books
                    .learned_widths
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(&key)
                    .copied()
            })
        else {
            return base;
        };
        if fit.widths().contains(&learned) { learned.max(base) } else { base }
    }

    /// 学到的屏宽的键：比例 + App。比例换了（换机型/方向）旧记录自然失效。
    fn width_key(&self, window: &WindowInfo) -> Option<String> {
        Some(format!("{}|{}", self.current_screen_fit(), app_key(window)?))
    }

    /// 对应 C# `RevealAsync`：从 App 资源库回到已经摆好的窗口。
    fn reveal(&mut self) {
        let (Some(display), Some(placement)) = (self.display, self.placement.clone()) else {
            return;
        };
        self.switch_width(display.id, placement.width);
        self.refill("回到窗口");
        if self.behavior() == ScreenBehavior::TouchScreen
            && let Some(placement) = &self.placement
            && let Some(frame) = placement.settled
            && let Some(area) = self.shared.displays.window_area_of(display.id)
        {
            self.note_window_fit(&placement.window, frame, area);
        }
        self.set_state(self.state().with_list_visible(false));
        self.shared.windows.focus(placement.window.key);
    }

    /// 对应 C# `RefillAsync`：窗口被挪走 / 屏宽变了，重新铺满。
    fn refill(&mut self, reason: &str) {
        if self.zoom_operation_blocked() { return; }
        let (Some(display), Some(placement)) = (self.display, self.placement.clone()) else {
            return;
        };
        let Some(look) = self.shared.windows.look(placement.window.key) else {
            return;
        };
        let moved = match placement.settled {
            None => true,
            Some(settled) => !look.frame.matches(settled, 2.0),
        };
        if !moved && self.shared.displays.width_of(display.id) == Some(placement.width) {
            return;
        }
        self.log(format!("{reason}，{} 重新铺满", placement.window.label()));
        let mut placement = placement;
        self.fill(&mut placement, display.id);
        self.set_placement(Some(placement));
    }

    /// 对应 C# `RecheckAsync`。
    fn update_keyboard_area(&mut self, crossdesk: bool) {
        let Some(placement) = self.placement.as_ref() else { return };
        let state = self.state();
        if state.work.is_some() || state.list_visible { return; }
        let key = placement.window.key;
        let editing = crossdesk && self.behavior() == ScreenBehavior::TouchScreen
            && self.shared.windows.focused_text_input(key);
        let next = editing.then_some(key);
        if self.keyboard_window == next { return; }
        if self.zoom_operation_blocked() { return; }
        let Some(display) = self.display else { return };
        let Some(mut placement) = self.placement.clone() else { return };
        let previous = self.keyboard_window;
        self.keyboard_window = next;
        if self.fill(&mut placement, display.id).is_some() {
            self.set_placement(Some(placement));
        } else {
            self.keyboard_window = previous;
        }
    }

    fn recheck(&mut self) {
        if self.state().list_visible {
            self.match_width();
        } else {
            self.refill("屏幕配置变了");
        }
    }

    fn apply_requested_fit(&mut self) {
        let state = self.state();
        if state.screen_phase == PhoneScreenPhase::Failed
            && self.display.is_none()
            && self.wanted()
            && !state.dismissed
        {
            self.cancel_retry();
            self.reconcile();
            return;
        }
        if state.screen_phase != PhoneScreenPhase::Ready {
            return;
        }
        if let Some(display) = self.display
            && (self.shared.displays.fit_of(display.id).as_ref() != Some(&self.fit())
                || state.notice == Some(DeskNotice::ReshapeFailed))
        {
            self.begin(DeskWork::new(DeskWorkKind::Reshaping));
            self.reshape(display.id);
            self.set_state(self.state().with_work(None));
        }
    }

    /// 对应 C# `ReshapeAsync`：换屏幕比例。
    fn reshape(&mut self, id: u32) {
        if self.zoom_operation_blocked() { return; }
        let fit = self.fit();
        if !self.shared.displays.reshape(id, fit.clone()) {
            self.warn(format!("手机屏 #{id} 没能换成新比例（{fit}），下次加屏时按新的建"));
            if !self.shared.displays.is_online(id) {
                // Legacy Remove -> Add and its rollback can both fail. Retire the
                // old binding before rebuilding, retaining any pending cleanup.
                self.remove_screen();
                self.fail_screen(None);
            }
            self.set_state(self.state().with_notice(Some(DeskNotice::ReshapeFailed)));
            return;
        }
        self.set_state(self.state().with_notice(Some(DeskNotice::Reshaped)));

        let Some(mut placement) = self.placement.clone() else {
            return;
        };
        placement.width = fit.base_width();
        placement.settled = None;
        // 不用清学到的屏宽：键里带比例，换比例后自然查不到旧的。
        if !self.state().list_visible {
            self.log(format!("换了比例，{} 按新比例重新铺满", placement.window.label()));
            self.fill(&mut placement, id);
        }
        self.set_placement(Some(placement));
    }

    /// 对应 C# `OriginalFrame`：窗口原本就落在手机屏上时，给它一个回到主屏中央的位置。
    fn original_frame(&self, frame: Rect, phone_display_id: u32) -> Rect {
        if let Some(phone) = self.shared.displays.bounds_of(phone_display_id)
            && phone.contains(frame.center())
            && let Some(main) = self.shared.displays.main_area()
        {
            let width = frame.width.min(main.width);
            let height = frame.height.min(main.height);
            // C# 用 Math.Round（银行家舍入），这里用 round_ties_even 保持一致。
            return Rect::new(
                (main.mid_x() - width / 2.0).round_ties_even(),
                (main.mid_y() - height / 2.0).round_ties_even(),
                width,
                height,
            );
        }
        frame
    }

    /// 对应 C# `ReadyDisplay`：没有手机屏或读不到可放区域时给提示。
    fn ready_display(&self, for_what: &str) -> Option<u32> {
        let Some(display) = self.display else {
            self.warn(format!("{for_what}：没有手机屏（{:?}）", self.state().screen_phase));
            return None;
        };
        if self.shared.displays.window_area_of(display.id).is_none() {
            self.warn(format!("{for_what}：读不到手机屏 #{} 的可放区域", display.id));
            return None;
        }
        Some(display.id)
    }

    /// 对应 C# `ReachAsync`：读窗口状态，读不到就提示。
    fn reach(&mut self, window: &WindowInfo) -> Option<WindowLook> {
        if let Some(look) = self.shared.windows.look(window.key) {
            return Some(look);
        }
        self.warn(format!(
            "{}（{:#x}）碰不到：窗口已关或读不到状态，不铺",
            window.label(),
            window.key.handle
        ));
        let notice = self.unreachable(window);
        self.set_state(self.state().with_notice(Some(notice)));
        None
    }

    /// 对应 C# `UnreachableAsync`。
    fn unreachable(&self, window: &WindowInfo) -> DeskNotice {
        if self.shared.windows.exists(window.key) {
            DeskNotice::WindowUnresponsive { app: window.app_name.clone() }
        } else {
            DeskNotice::WindowGone { app: window.app_name.clone() }
        }
    }

    /// 对应 C# `Pull`：入队前的 Begin + PlaceAsync + 清 work。
    pub(crate) fn pull_from_library(&mut self, window: WindowInfo) -> bool {
        self.begin(DeskWork::with_label(DeskWorkKind::Placing, window.label()));
        let accepted = self.place_from_library(window);
        self.set_state(self.state().with_work(None));
        accepted
    }

    /// Prepare before transferring a ledger; every failure still leaves its source durable.
    fn prepare_placement(&mut self, window: &WindowInfo, transferring: bool) -> Option<WindowLook> {
        if self.zoom_operation_blocked() {
            return None;
        }
        let guards = self.restore_guards();
        if guards.blocked() {
            self.set_state(self.state().with_notice(Some(DeskNotice::RecordUnwritable)));
            return None;
        }
        if !transferring && guards.placed.contains(&window.key) {
            return None;
        }
        self.reach(window)?;

        if let Some(current) = self.placement.clone()
            && !self.return_to_original(&current, true)
        {
            self.warn(format!(
                "{} 放不回去，先不换成 {}",
                current.window.label(),
                window.label()
            ));
            if self.state().notice != Some(DeskNotice::RecordUnwritable) {
                let app = current.window.app_name.clone();
                self.set_state(self.state().with_notice(Some(DeskNotice::WindowUnresponsive { app })));
            }
            return None;
        }

        let leftover = match self.put_back_leftover() {
            Ok(leftover) => leftover,
            Err(()) => return None,
        };
        if let Some(stuck) = leftover {
            self.warn(format!("{} 还放不回去，先不放 {}", stuck.label, window.label()));
            if self.state().notice != Some(DeskNotice::RecordUnwritable) {
                let app = stuck.app.clone();
                self.set_state(self.state().with_notice(Some(DeskNotice::WindowUnresponsive { app })));
            }
            return None;
        }

        self.reach(window)
    }

    fn original_offset(&self, anchor: Option<&crate::record::DisplayAnchor>) -> Option<[i32; 2]> {
        match anchor {
            Some(anchor) => self.shared.displays.anchor_offset(anchor),
            None => Some([0, 0]),
        }
    }

    fn borrowed_records(&self) -> Option<Vec<BorrowedWindow>> {
        match self.shared.borrowed.try_load_strict() {
            Ok(records) => Some(records.unwrap_or_default()),
            Err(error) => {
                self.warn(format!("读不到电脑屏借窗记录：{error}"));
                self.set_state(self.state().with_notice(Some(DeskNotice::RecordUnwritable)));
                None
            }
        }
    }

    fn save_borrowed(&self, records: &Vec<BorrowedWindow>) -> bool {
        let result = if records.is_empty() {
            self.shared.borrowed.try_delete()
        } else {
            self.shared.borrowed.save(records)
        };
        if let Err(error) = result {
            self.warn(format!("无法保存电脑屏借窗记录：{error}"));
            self.set_state(self.state().with_notice(Some(DeskNotice::RecordUnwritable)));
            return false;
        }
        let mut state = self.state();
        state.borrowed = records.iter().map(|r| r.window).collect();
        self.set_state(state);
        true
    }

    fn borrow_window(&mut self, window: &WindowInfo) -> bool {
        let Some(id) = self.ready_display("移入电脑屏") else { return false };
        let Some(area) = self.shared.displays.bounds_of(id) else { return false };
        let Some(mut records) = self.borrowed_records() else { return false };
        let Some(look) = self.shared.windows.look(window.key) else { return false };
        if !look.minimized && area.contains(look.frame.center()) {
            self.shared.windows.focus(window.key);
            return true;
        }
        let guards = self.restore_guards();
        let Some(stamp) = self.shared.windows.process_start_stamp(window.key.pid) else { return false };
        if !records.iter().any(|r| r.window == window.key && r.process_start == stamp) {
            if guards.blocked() || guards.placed.contains(&window.key)
                || guards.pending.values().flatten().any(|r| r.window == window.key)
            {
                self.set_state(self.state().with_notice(Some(DeskNotice::RecordUnwritable)));
                return false;
            }
            records.push(BorrowedWindow {
                window: window.key, process_start: stamp,
                original: look.frame, was_minimized: look.minimized,
                anchor: self.shared.displays.capture_anchor(look.frame),
                placement: self.shared.windows.saved_placement(window.key),
            });
            if !self.save_borrowed(&records) { return false; }
        }
        let width = look.frame.width.min(area.width);
        let height = look.frame.height.min(area.height);
        let offset = ((records.len().saturating_sub(1) % 5) as f64) * 24.0;
        let target = Rect::new(
            area.x + ((area.width - width) / 2.0 + offset).min(area.width - width),
            area.y + ((area.height - height) / 2.0 + offset).min(area.height - height),
            width, height,
        );
        if self.shared.windows.move_window(window.key, target)
            .is_some_and(|got| area.contains(got.center()))
        {
            self.shared.windows.focus(window.key);
            return true;
        }
        self.return_borrowed_windows(Some(window.key));
        self.set_state(self.state().with_notice(Some(DeskNotice::WindowUnresponsive {
            app: window.app_name.clone(),
        })));
        false
    }

    pub(crate) fn return_borrowed_for_pid(&mut self, pid: i32) -> bool {
        let keys: Vec<_> = self.state().borrowed.into_iter().filter(|w| w.pid == pid).collect();
        keys.into_iter().all(|key| self.return_borrowed_windows(Some(key)))
    }

    /// Persist successful returns together. Any unsuccessful entry remains available
    /// after shutdown or crash. A write failure can only repeat an idempotent move.
    pub(crate) fn return_borrowed_windows(&mut self, only: Option<WindowKey>) -> bool {
        let Some(mut records) = self.borrowed_records() else { return false };
        // Publish records recovered from a previous process even when every move fails.
        let mut state = self.state();
        state.borrowed = records.iter().map(|record| record.window).collect();
        self.set_state(state);
        if records.is_empty() {
            self.pending_borrowed_returns.clear();
            return true;
        }
        let before = records.len();
        let requested: Vec<_> = records.iter().filter(|r| only.is_none_or(|key| r.window == key))
            .map(|r| r.window).collect();
        self.pending_borrowed_returns.extend(requested.iter().copied());
        records.retain(|r| {
            if only.is_some_and(|key| r.window != key) { return true; }
            if !self.shared.windows.exists(r.window) { return false; }
            let Some(stamp) = self.shared.windows.process_start_stamp(r.window.pid) else {
                return true;
            };
            if stamp != r.process_start { return false; }
            let Some(offset) = self.original_offset(r.anchor.as_ref()) else { return true };
            if let Some(placement) = r.placement {
                return !placement.offset_by(offset).is_some_and(|placement|
                    self.shared.windows.restore_placement(r.window, placement));
            }
            let original = offset_frame(r.original, offset);
            let restored = self.shared.windows.move_window(r.window, original)
                .is_some_and(|frame| frame.matches(original, 4.0));
            if restored && r.was_minimized {
                self.shared.windows.set_minimized(r.window, true);
            }
            !restored
        });
        if before != records.len() && !self.save_borrowed(&records) { return false; }
        self.pending_borrowed_returns.retain(|key| records.iter().any(|r| r.window == *key));
        requested.iter().all(|key| !self.pending_borrowed_returns.contains(key))
    }

    fn place_from_library(&mut self, window: WindowInfo) -> bool {
        match self.behavior() {
            ScreenBehavior::Computer => self.borrow_window(&window),
            ScreenBehavior::TouchScreen => self.place(window, true, None),
        }
    }

    /// 对应 C# `PlaceAsync`；跨屏转移沿用来源的原始还原坐标。
    fn place(&mut self, window: WindowInfo, zoom: bool, transfer: Option<PhoneRecord>) -> bool {
        self.place_prepared(window, zoom, transfer, None)
    }

    /// A prepared transfer already owns the on-disk debt and must not repay it as leftover.
    fn place_prepared(
        &mut self,
        window: WindowInfo,
        zoom: bool,
        transfer: Option<PhoneRecord>,
        prepared: Option<(u32, WindowLook)>,
    ) -> bool {
        let started = self.now();
        if self.zoom_operation_blocked() {
            return false;
        }
        let persisted = prepared.is_some();
        let (id, look) = if let Some(prepared) = prepared {
            prepared
        } else {
            let Some(id) = self.ready_display(&format!("放 {}", window.label())) else {
                self.set_state(self.state().with_notice(Some(DeskNotice::ScreenNotReady)));
                return false;
            };
            if self.placement.as_ref().map(|placement| placement.window.key) == Some(window.key) {
                self.log(format!("{} 已经铺在手机上，回到它", window.label()));
                self.reveal();
                return true;
            }
            let Some(look) = self.prepare_placement(&window, transfer.is_some()) else {
                return false;
            };
            (id, look)
        };

        let known: HashSet<WindowKey> = self
            .shared
            .windows
            .shown_windows(window.key.pid)
            .into_iter()
            .map(|shown| shown.key)
            .filter(|key| *key != window.key)
            .collect();

        // Returning the previous source may have settled its handoff in this action.
        let guards = self.restore_guards();
        let new_window_record = transfer.is_none();
        let (owed_index, record) = {
            let book = self.left_behind();
            // 跨屏转移时不查 left-behind：记录直接沿用来源屏的。
            let owed_index =
                if transfer.is_some() { None } else { book.match_window(&window, look.frame) };
            if owed_index.is_some_and(|index| guards.protects(&book.entries[index].record)) {
                self.set_state(self.state().with_notice(Some(DeskNotice::RecordUnwritable)));
                return false;
            }
            if owed_index.is_some_and(|index| {
                let entry = &book.entries[index];
                entry.scope() == Some(ZoomScope::App) && entry.record.zoom != 0
            }) {
                return false;
            }
            let record = match transfer {
                Some(mut record) => {
                    record.window = window.key;
                    self.log(format!("{} 直接跨屏转移，沿用原始还原坐标", window.label()));
                    record
                }
                None => match owed_index {
                    Some(index) => book.entries[index].returned_as(window.key),
                    None => {
                        let original = self.original_frame(look.frame, id);
                        PhoneRecord {
                            window: window.key,
                            app: window.app_name.clone(),
                            label: window.label(),
                            original,
                            anchor: self.shared.displays.capture_anchor(original),
                            was_full_screen: look.full_screen,
                            was_minimized: look.minimized,
                            zoom: 0,
                            app_id: window.app_id.clone(),
                            title: Some(window.title.clone()),
                            filled: None,
                        }
                    }
                },
            };
            (owed_index, record)
        };

        let mut next = Placement {
            window: window.clone(),
            record,
            width: self.start_width(&window),
            settled: None,
            known,
            asking: !zoom,
        };
        if !persisted && !self.write_record(&next.record) {
            self.set_state(self.state().with_notice(Some(DeskNotice::RecordUnwritable)));
            return false;
        }
        if let Some(index) = owed_index {
            self.log(format!("{} 带着手机屏上的样子回来了，接着放", window.label()));
            self.left_behind().remove_at(index);
            self.save_left_behind();
        }
        if look.minimized {
            self.shared.windows.set_minimized(window.key, false);
        }
        if look.full_screen {
            self.shared.windows.set_full_screen(window.key, false);
        }
        if (look.full_screen || look.minimized) && new_window_record && owed_index.is_none() {
            if let Some(windowed) = self.shared.windows.look(window.key).filter(|look| !look.minimized && !look.full_screen) {
                next.record.original = self.original_frame(windowed.frame, id);
                next.record.anchor = self.shared.displays.capture_anchor(next.record.original);
                self.write_record(&next.record);
            }
        }

        self.set_placement(Some(next.clone()));
        let Some(got) = self.fill(&mut next, id) else {
            let notice = self.unreachable(&window);
            self.warn(format!("{} 挪不上手机屏，放回去", window.label()));
            self.set_placement(None);
            let mut record = next.record.clone();
            self.put_back(&mut record, true);
            self.match_width();
            self.set_state(self.state().with_notice(Some(notice)));
            return true;
        };

        self.set_placement(Some(next.clone()));
        if !next.asking && let Some(stamp) = self.shared.windows.process_start_stamp(window.key.pid) {
            self.recent_windows.retain(|(entry, _)| entry.key != window.key);
            if self.recent_windows.len() == 2 {
                self.recent_windows.remove(0);
            }
            self.recent_windows.push((window.clone(), stamp));
        }
        self.shared.windows.focus(window.key);
        self.set_state(self.state().with_list_visible(false));
        self.log(format!(
            "{} 放上手机屏（{:.1}s）：原位 {}，当前 {}",
            window.label(),
            self.now() - started,
            next.record.original.short(),
            got.short()
        ));

        let group = ZoomGroup::for_device(self.fit().kind());
        let fallback = self.shared.books.default_zoom(group);
        let steps = self.zoom_book().steps_in(group, window.app_id.as_deref(), fallback) - next.record.zoom;
        if !zoom || steps == 0 {
            return true;
        }
        self.set_state(self.state().with_work(Some(DeskWork::new(DeskWorkKind::Zooming))));
        self.sleep(SETTLE_DELAY);
        self.change_zoom(steps);
        true
    }

    fn put_back_placement(&mut self) {
        let Some(placement) = self.placement.clone() else {
            return;
        };
        self.begin(DeskWork::new(DeskWorkKind::PuttingBack));
        if !self.return_to_original(&placement, true)
            && self.state().notice != Some(DeskNotice::RecordUnwritable)
        {
            let app = placement.window.app_name;
            self.set_state(self.state().with_notice(Some(DeskNotice::WindowUnresponsive { app })));
        }
        self.match_width();
        self.set_state(self.state().with_work(None));
    }

    /// 对应 C# `ReturnToOriginalAsync`：把窗口放回原位并清掉摆放状态。
    fn return_to_original(&mut self, placement: &Placement, restoring_state: bool) -> bool {
        let mut placement = placement.clone();
        let mut record = placement.record.clone();
        if let Some(left) = self.put_back(&mut record, restoring_state) {
            placement.record = left;
            self.set_placement(Some(placement));
            return false;
        }
        self.set_placement(None);
        self.set_state(self.state().with_list_visible(true));
        true
    }

    /// 对应 C# `PutBackAsync`：撤字号、挪回原位、恢复最大化 / 最小化。
    /// 返回 `Some(record)` 表示还原或记录结算未完成，保留重试。
    fn put_back(&mut self, record: &mut PhoneRecord, restoring_state: bool) -> Option<PhoneRecord> {
        if self.zoom_operation_blocked() { return Some(record.clone()); }
        if !self.flush_record_rewrite() || !self.reclaim_shared_source() {
            self.set_state(self.state().with_notice(Some(DeskNotice::RecordUnwritable)));
            return Some(record.clone());
        }
        if self.shared.windows.is_withdrawn(record.window) {
            return self.handoff_to_book(record, true);
        }
        if self.shared.windows.look(record.window).is_some_and(|look| look.full_screen) {
            self.shared.windows.set_full_screen(record.window, false);
        }
        let zoom = record.zoom;
        if zoom != 0 {
            // Reserve the repayment before changing the window, just as change_zoom
            // records its intended delta first. A locked source must not repay twice.
            let mut after = record.clone();
            after.zoom = 0;
            if !self.execute_zoom(ZoomSource::Screen(self.screen_id().into()), record, &after,
                record.window, -zoom) { return Some(record.clone()); }
            *record = after;
        }
        let Some(offset) = self.original_offset(record.anchor.as_ref()) else { return Some(record.clone()) };
        if self.shared.windows.move_window(record.window, offset_frame(record.original, offset)).is_none() {
            return self.stuck_or_gone(record, "挪不动");
        }

        if restoring_state && record.was_full_screen {
            self.sleep(SETTLE_DELAY);
            self.shared.windows.set_full_screen(record.window, true);
        } else if restoring_state && record.was_minimized {
            self.shared.windows.set_minimized(record.window, true);
        }
        if !self.settle_record() {
            return Some(record.clone());
        }
        self.log(format!("{} 已放回原位", record.label));
        None
    }

    /// 对应 C# `PutBackLeftoverAsync`：上次崩溃 / 退出留下的还原记录。
    fn put_back_leftover(&mut self) -> Result<Option<PhoneRecord>, ()> {
        if self.zoom_operation_blocked() { return Err(()); }
        if !self.flush_record_rewrite() {
            return Err(());
        }
        if self.placement.is_some() {
            return Ok(None);
        }
        let record = match self.shared.ledger.try_pending_strict() {
            Ok(Some(record)) => record,
            Ok(None) => return Ok(None),
            Err(error) => {
                self.error(format!("还原记录读取失败，保留原文件并暂不放置窗口：{error}"));
                self.set_state(self.state().with_notice(Some(DeskNotice::RecordUnwritable)));
                return Err(());
            }
        };
        if !self.shared.windows.exists(record.window) {
            self.log(format!("还原记录里的 {} 已经不在了，等它回来再还", record.label));
            let leftover = self.leave_behind(&record);
            return if self.zoom_operation_blocked() { Err(()) } else { Ok(leftover) };
        }
        self.log(format!(
            "{} 上次没放回去，现在放回 {}",
            record.label,
            record.original.short()
        ));
        let mut record = record;
        Ok(self.put_back(&mut record, true))
    }

    /// 对应 C# `StuckOrGoneAsync`。
    fn stuck_or_gone(&mut self, record: &PhoneRecord, what: &str) -> Option<PhoneRecord> {
        if self.shared.windows.is_withdrawn(record.window) {
            return self.handoff_to_book(record, true);
        }
        if self.shared.windows.exists(record.window) {
            self.warn(format!(
                "{} 还在，但{what}，还原记录留着，稍后再放回",
                record.label
            ));
            return Some(record.clone());
        }
        self.log(format!("{} 已经关了，等它回来再还", record.label));
        self.leave_behind(record)
    }

    /// 对应 C# `LeaveBehindAsync`：窗口已经不在了，把"回来的样子"记下来。
    fn leave_behind(&mut self, record: &PhoneRecord) -> Option<PhoneRecord> {
        self.handoff_to_book(record, false)
    }

    fn handoff_to_book(&mut self, record: &PhoneRecord, withdrawn: bool) -> Option<PhoneRecord> {
        if self.zoom_operation_blocked() { return Some(record.clone()); }
        if !self.flush_record_rewrite() {
            return Some(record.clone());
        }
        let guards = self.restore_guards();
        if guards.blocked() {
            self.set_state(self.state().with_notice(Some(DeskNotice::RecordUnwritable)));
            return Some(record.clone());
        }
        let now = now_ms();
        let saved = {
            let mut book = self.left_behind();
            let mut next = book.clone();
            guards.prune(&mut next, now);
            if !next.entries.iter().any(|entry| entry.record == *record) {
                // Reserve a slot for the handoff even if old entries have future
                // timestamps, so pruning cannot discard the sole destination.
                if record.filled.is_some() && next.entries.len() == crate::left_behind::LIMIT {
                    let Some(index) = next.entries.iter().position(|entry| !guards.protects(&entry.record)) else {
                        self.set_state(self.state().with_notice(Some(DeskNotice::RecordUnwritable)));
                        return Some(record.clone());
                    };
                    next.entries.remove(index);
                }
                let mut entry = LeftBehindEntry::new(record.clone(), now);
                entry.withdrawn = withdrawn;
                next.add(entry);
            }
            match self.shared.books.left_behind_file.save(&next) {
                Ok(()) => {
                    *book = next;
                    true
                }
                Err(error) => {
                    self.error(format!("left-behind.json 保存失败，保留还原记录：{error}"));
                    false
                }
            }
        };
        if !saved {
            self.set_state(self.state().with_notice(Some(DeskNotice::RecordUnwritable)));
            return Some(record.clone());
        }
        if !self.settle_record() {
            return Some(record.clone());
        }
        // A failed handoff must not repay app-wide zoom and then retry from the
        // unchanged source record. Transfer the debt before changing the app.
        if record.zoom != 0 {
            match zoom::scope_of(record.app_id.as_deref()) {
                Some(ZoomScope::App) => {
                    if !self.shared.apps.is_running(record.window.pid)
                        || self.repay_app_zoom(record)
                    {
                        let mut book = self.left_behind();
                        if let Some(entry) = book.entries.iter_mut().find(|entry| entry.record == *record) {
                            entry.record.zoom = 0;
                        }
                        drop(book);
                        self.save_left_behind();
                    }
                }
                Some(ZoomScope::Workspace) => {
                    let notice = DeskNotice::ZoomLeftBehind {
                        app: record.app.clone(),
                        steps: record.zoom,
                    };
                    self.set_state(self.state().with_notice(Some(notice)));
                }
                _ => {}
            }
        }
        None
    }

    /// 对应 C# `RepayAppZoomAsync`：把字号还给同一进程里的另一个窗口。
    fn repay_app_zoom(&mut self, record: &PhoneRecord) -> bool {
        let Some(other) = self
            .shared
            .windows
            .shown_windows(record.window.pid)
            .into_iter()
            .find(|window| window.key != record.window)
        else {
            return false;
        };
        let mut after = record.clone();
        after.zoom = 0;
        self.execute_zoom(ZoomSource::Shared, record, &after, other.key, -record.zoom)
    }

    /// 对应 C# `ChangeZoomAsync`。
    fn change_zoom(&mut self, delta: i32) -> bool {
        if self.zoom_operation_blocked() { return false; }
        let Some(placement) = self.placement.clone() else {
            return false;
        };
        let mut placement = placement;
        let before = placement.record.zoom;
        let target = (before + delta).clamp(zoom::MIN_STEPS, zoom::MAX_STEPS);
        if target == before {
            return false;
        }

        let original = placement.record.clone();
        placement.record.zoom = target;
        if !self.execute_zoom(ZoomSource::Screen(self.screen_id().into()), &original,
            &placement.record, placement.window.key, target - before) {
            let notice = self.unreachable(&placement.window);
            self.set_state(self.state().with_notice(Some(notice)));
            return false;
        }
        self.set_placement(Some(placement.clone()));
        let sign = if target > 0 { "+" } else { "" };
        self.log(format!("{} 字号 {sign}{target} 级", placement.window.label()));
        self.sleep(SETTLE_DELAY);
        if !self.state().list_visible {
            self.refill("字号改了");
        }
        true
    }

    /// 对应 C# `SetPlacement`。
    fn set_placement(&mut self, placement: Option<Placement>) {
        let signature = |placement: &Placement| (placement.window.key, placement.settled, placement.asking);
        let changed = self.placement.as_ref().map(signature) != placement.as_ref().map(signature);
        if self.placement.as_ref().map(|p| p.window.key) != placement.as_ref().map(|p| p.window.key) {
            self.unshown_since = None;
            self.keyboard_window = None;
        }
        if changed {
            self.close_button_generation.set(self.close_button_generation.get().wrapping_add(1));
        }
        self.placement = placement;
        let placed = self.placement.as_ref().map(|current| PlacedWindow {
            window: current.window.clone(),
            zoom: current.record.zoom,
        });
        let close_button = if changed {
            None
        } else {
            self.state().close_button
        };
        self.set_state(self.state().with_placed(placed).with_close_button(close_button));
    }

    fn persist_zoom_record(&mut self, operation: &ZoomOperation, record: &PhoneRecord) -> bool {
        match &operation.source {
            ZoomSource::Screen(id) if id.eq_ignore_ascii_case(self.screen_id()) => {
                if !matches!(self.shared.ledger.try_pending_strict(), Ok(Some(current)) if operation.matches(&current)) {
                    return false;
                }
                if self.shared.ledger.record(record).is_err() { return false; }
                self.publish_pending_record(Some(record));
                true
            }
            ZoomSource::Screen(_) => false,
            ZoomSource::Shared => {
                if !self.shared.books.ensure_left_behind_loaded() { return false; }
                let mut book = self.left_behind();
                let Some(index) = book.entries.iter().position(|entry| operation.matches(&entry.record)) else {
                    return false;
                };
                let mut next = book.clone();
                next.entries[index].record = record.clone();
                if self.shared.books.left_behind_file.save(&next).is_err() { return false; }
                *book = next;
                true
            }
        }
    }

    /// Known zero/full input can finish persistence; unknown relative input must never replay.
    fn adjust_placed_zoom(&mut self, expected: WindowKey, group: ZoomGroup, delta: i32) {
        if delta == 0 || self.placed_window_key() != Some(expected)
            || ZoomGroup::for_device(self.fit().kind()) != group {
            return;
        }
        self.begin(DeskWork::new(DeskWorkKind::Zooming));
        if self.change_zoom(delta)
            && let Some(placement) = self.placement.clone()
            && let Some(app_id) = placement.window.app_id.clone()
        {
            self.zoom_book().remember_in(group, placement.record.zoom, &app_id);
            self.save_zoom_book();
        }
        self.set_state(self.state().with_work(None));
    }

    fn zoom_operation_blocked(&mut self) -> bool {
        let loaded = self.shared.books.zoom_operation.try_load_strict();
        match loaded {
            Ok(None) => false,
            Ok(Some(operation)) if operation.result != ZoomResult::Pending => {
                let record = if operation.result == ZoomResult::Applied {
                    &operation.after
                } else { &operation.before };
                if self.persist_zoom_record(&operation, record)
                    && self.shared.books.zoom_operation.try_delete().is_ok()
                {
                    self.record_rewrite = None;
                    if let Some(placement) = &mut self.placement {
                        if operation.matches(&placement.record) { placement.record = record.clone(); }
                    }
                    self.shared.books.restore_guards.lock().expect("restore guards").zoom_pending = false;
                    if matches!(self.state().notice, Some(DeskNotice::ZoomUncertain { .. } | DeskNotice::RecordUnwritable)) {
                        self.set_state(self.state().with_notice(None));
                    }
                    self.set_placement(self.placement.clone());
                    return false;
                }
                self.set_state(self.state().with_notice(Some(DeskNotice::RecordUnwritable)));
                true
            }
            Ok(Some(operation)) => {
                self.set_state(self.state().with_notice(Some(DeskNotice::ZoomUncertain {
                    app: operation.before.app,
                })));
                true
            }
            Err(error) => {
                self.error(format!("字号操作记录读取失败，暂停自动操作：{error}"));
                self.set_state(self.state().with_notice(Some(DeskNotice::RecordUnwritable)));
                true
            }
        }
    }

    fn execute_zoom(&mut self, source: ZoomSource, before: &PhoneRecord, after: &PhoneRecord,
        target: WindowKey, steps: i32) -> bool
    {
        if self.zoom_operation_blocked() { return false; }
        // Reclaim shared duplicates before recording an intent against the sole source.
        if matches!(source, ZoomSource::Screen(_))
            && (!self.flush_record_rewrite() || !self.reclaim_shared_source()) { return false; }
        let mut operation = ZoomOperation { source, before: before.clone(), after: after.clone(),
            target, result: ZoomResult::Pending };
        if self.shared.books.zoom_operation.save(&operation).is_err() {
            self.set_state(self.state().with_notice(Some(DeskNotice::RecordUnwritable)));
            return false;
        }
        self.shared.books.restore_guards.lock().expect("restore guards").zoom_pending = true;
        if !self.persist_zoom_record(&operation, after) {
            // Nothing was sent. Persist this fact before allowing any recovery retry.
            operation.result = ZoomResult::NotApplied;
            let _ = self.shared.books.zoom_operation.save(&operation);
            self.zoom_operation_blocked();
            self.set_state(self.state().with_notice(Some(DeskNotice::RecordUnwritable)));
            return false;
        }
        operation.result = match self.shared.windows.zoom_outcome(target, steps) {
            ZoomOutcome::Applied => ZoomResult::Applied,
            ZoomOutcome::NotApplied => ZoomResult::NotApplied,
            ZoomOutcome::Uncertain => {
                self.zoom_operation_blocked();
                return false;
            }
        };
        if self.shared.books.zoom_operation.save(&operation).is_err() {
            self.zoom_operation_blocked();
            return false;
        }
        let applied = operation.result == ZoomResult::Applied;
        !self.zoom_operation_blocked() && applied
    }

    /// 对应 C# `WriteRecord`。
    fn write_record(&mut self, record: &PhoneRecord) -> bool {
        if !self.flush_record_rewrite() || !self.reclaim_shared_source() {
            return false;
        }
        match self.shared.ledger.record(record) {
            Ok(()) => {
                self.publish_pending_record(Some(record));
                true
            }
            Err(error) => {
                self.error(format!("还原记录写不进去：{error}"));
                false
            }
        }
    }

    fn flush_record_rewrite(&mut self) -> bool {
        let Some(record) = self.record_rewrite.as_ref() else {
            return true;
        };
        if !self.reclaim_shared_source() {
            self.set_state(self.state().with_notice(Some(DeskNotice::RecordUnwritable)));
            return false;
        }
        if let Err(error) = self.shared.ledger.record(record) {
            self.error(format!("还原记录回滚尚未写回，保留原字号等待重试：{error}"));
            self.set_state(self.state().with_notice(Some(DeskNotice::RecordUnwritable)));
            return false;
        }
        self.publish_pending_record(Some(record));
        self.record_rewrite = None;
        true
    }

    /// Reclaim a failed handoff before mutating the authoritative source debt.
    /// The source remains intact if removing its shared duplicate cannot persist.
    fn reclaim_shared_source(&self) -> bool {
        if !self.shared.books.ensure_left_behind_loaded() {
            self.error("共享还原记录读取失败，保留来源等待重试");
            return false;
        }
        let record = match self.shared.ledger.try_pending_strict() {
            Ok(Some(record)) => record,
            Ok(None) => return true,
            Err(error) => {
                self.error(format!("还原记录读取失败，暂不更新来源：{error}"));
                return false;
            }
        };
        let mut book = self.left_behind();
        if !book.entries.iter().any(|entry| entry.record == record) {
            return true;
        }
        let mut next = book.clone();
        next.entries.retain(|entry| entry.record != record);
        match self.shared.books.left_behind_file.save(&next) {
            Ok(()) => { *book = next; true }
            Err(error) => {
                self.error(format!("共享还原记录无法撤回，保留来源等待重试：{error}"));
                false
            }
        }
    }

    fn has_pending_record(&self) -> bool {
        self.record_rewrite.is_some()
            || self.shared.borrowed.try_load_strict().map(|r| r.is_some_and(|v| !v.is_empty())).unwrap_or(true)
            || self.shared.ledger.try_pending_strict().map(|record| record.is_some()).unwrap_or(true)
    }

    fn restore_guards(&self) -> RestoreGuards {
        self.shared.books.restore_guards.lock().expect("restore guards").clone()
    }

    fn publish_pending_record(&self, record: Option<&PhoneRecord>) {
        let mut guards = self.shared.books.restore_guards.lock().expect("restore guards");
        let id = DeskHub::key(self.screen_id());
        guards.unreadable.remove(&id);
        if let Some(record) = record {
            guards.pending.insert(id, vec![record.clone()]);
        } else {
            guards.pending.remove(&id);
        }
    }

    /// 对应 C# `SettleRecord`。
    fn settle_record(&mut self) -> bool {
        if !self.flush_record_rewrite() {
            return false;
        }
        match self.shared.ledger.try_settle() {
            Ok(()) => {
                self.publish_pending_record(None);
                true
            }
            Err(error) => {
                self.error(format!("还原记录无法结算，保留记录等待重试：{error}"));
                self.set_state(self.state().with_notice(Some(DeskNotice::RecordUnwritable)));
                false
            }
        }
    }

    /// 对应 C# `SaveLeftBehind`。
    fn save_left_behind(&self) {
        let book = self.left_behind();
        if let Err(error) = self.shared.books.left_behind_file.save(&book) {
            self.error(format!("left-behind.json 保存失败：{error}"));
        }
    }

    /// 对应 C# `SaveZoomBook`。
    fn save_zoom_book(&self) {
        let book = self.zoom_book();
        if let Err(error) = self.shared.books.zoom_file.save(&book) {
            self.error(format!("zoom.json 保存失败：{error}"));
        }
    }

    /// 对应 C# `VerifyPlacement`。
    fn verify_placement(&mut self) {
        let Some(placement) = self.placement.clone() else { return };
        if self.state().work.is_some() {
            return;
        }
        let key = placement.window.key;
        let exists = self.shared.windows.exists(key);
        if exists && self.shared.windows.is_shown(key) {
            self.unshown_since = None;
            return;
        }
        if exists {
            let now = self.now();
            let since = self.unshown_since.get_or_insert(now);
            if now - *since < 1.0 {
                return;
            }
            if !self.shared.windows.is_withdrawn(key) {
                if !self.state().list_visible {
                    self.set_state(self.state().with_list_visible(true));
                    self.match_width();
                }
                return;
            }
        }

        if let Some(record) = self.handoff_to_book(&placement.record, exists) {
            let mut pending = placement;
            pending.record = record;
            self.set_placement(Some(pending));
            self.set_state(self.state().with_list_visible(true));
            return;
        }
        self.log(format!("{} 已关闭或收进托盘，保留归还记录", placement.window.label()));
        self.set_placement(None);
        self.set_state(self.state().with_list_visible(true));
        if !exists {
            let mut known = placement.known;
            known.insert(key);
            self.replaced = Some(Replaced { pid: key.pid, known, until: self.now() + REPLACE_WAIT });
        }
        self.match_width();
    }

    /// 对应 C# `DisplaysChanged`：显示器配置变了，等一下再重查。
    fn displays_changed(&mut self) {
        self.settle_displays();
        if self.display.is_none() {
            return;
        }
        self.recheck_generation += 1;
        let generation = self.recheck_generation;
        let lane = self.slot.clone();
        let timeline = Arc::clone(&self.shared.timeline);
        std::thread::Builder::new()
            .name("snug-desk-recheck".to_string())
            .spawn(move || {
                timeline.sleep(RECHECK_DELAY, &CancelToken::new());
                lane.run(move |core: &mut DeskCore| {
                    if generation == core.recheck_generation {
                        core.recheck();
                    }
                });
            })
            .expect("创建屏幕配置重查线程失败");
    }

    // ---- 以下对应 C# 的打开 / 退出 / 关闭与 watch ----

    /// 对应 C# `OpenWindowAsync`：打开 App 并把新窗口或唤醒的已有窗口放上手机屏。
    fn open_window(&mut self, app: AppInfo, new_window_in: Option<i32>, session_generation: u64) {
        let started = self.now();
        if self.ready_display(&format!("打开 {}", app.name)).is_none() {
            self.set_state(self.state().with_notice(Some(DeskNotice::ScreenNotReady)));
            return;
        }

        let known_pid = new_window_in.or_else(|| self.shared.apps.pid_of(&app));
        if let Some(pid) = known_pid
            && self.state().quitting.contains(&pid)
        {
            self.log(format!("{} 正在退出，不打开", app.name));
            return;
        }

        let mut before: HashSet<WindowKey> = HashSet::new();
        if let Some(pid) = known_pid {
            for window in self.shared.windows.shown_windows(pid) {
                before.insert(window.key);
            }
        }
        let mut existing_app_windows = HashSet::new();
        if new_window_in.is_none() {
            for window in self.shared.apps.app_windows(&app, None) {
                if self.shared.apps.can_reuse_window(&app, &window) {
                    existing_app_windows.insert(window.key);
                }
                before.insert(window.key);
            }
        }

        let pid = match new_window_in {
            Some(running_pid) => {
                if !self.shared.apps.new_window(running_pid) {
                    self.warn(format!("{} 无法新建窗口", app.name));
                    let name = app.name.clone();
                    self.set_state(self.state().with_notice(Some(DeskNotice::NoNewWindow { app: name })));
                    return;
                }
                running_pid
            }
            None => match self.shared.apps.open(&app) {
                Some(opened_pid) => opened_pid,
                None => {
                    self.warn(format!("打不开 {}", app.name));
                    let name = app.name.clone();
                    self.set_state(self.state().with_notice(Some(DeskNotice::OpenFailed { app: name })));
                    return;
                }
            },
        };

        let wait = if known_pid.is_none() { LAUNCH_WAIT } else { WINDOW_WAIT };
        let deadline = self.now() + wait;
        let exit_grace_deadline = self.now() + 3.0;
        // 在已有同一应用的窗口时，ShellExecute 返回的进程可能只是负责唤醒它。
        let launch_pid = existing_app_windows.is_empty().then_some(pid);
        while self.wanted()
            && self.shared.session_generation.load(Ordering::SeqCst) == session_generation
        {
            let pid_windows = launch_pid.map_or_else(Vec::new, |pid| self.shared.windows.shown_windows(pid));
            let app_windows = if new_window_in.is_none() {
                self.shared.apps.app_windows(&app, launch_pid)
            } else {
                Vec::new()
            };
            let appeared = pid_windows
                .iter()
                .chain(&app_windows)
                .find(|window| !before.contains(&window.key));
            let now = self.now();
            let launcher_exited = now >= exit_grace_deadline && !self.shared.apps.is_running(pid);
            let reuse_existing = appeared.is_none()
                && !existing_app_windows.is_empty()
                && (launcher_exited || known_pid.is_some() && now >= started + EXISTING_WINDOW_GRACE);
            let target = if reuse_existing {
                app_windows.iter().find(|window| existing_app_windows.contains(&window.key))
            } else {
                appeared
            };
            if let Some(target) = target {
                if self.shared.session_generation.load(Ordering::SeqCst) != session_generation {
                    return;
                }
                let action = if reuse_existing { "沿用已有窗口" } else { "出现" };
                self.log(format!(
                    "{}（{:.1}s）{action} {}，放上手机屏",
                    app.name,
                    now - started,
                    target.label()
                ));
                self.set_state(
                    self.state()
                        .with_work(Some(DeskWork::with_label(DeskWorkKind::Placing, target.label()))),
                );
                self.place_from_library(target.clone());
                return;
            }
            if launcher_exited && app_windows.is_empty() {
                self.warn(format!("{} 打开后已退出", app.name));
                let name = app.name.clone();
                self.set_state(self.state().with_notice(Some(DeskNotice::OpenFailed { app: name })));
                return;
            }
            if now >= deadline {
                self.warn(format!("{} 打开超时无窗口", app.name));
                let name = app.name.clone();
                self.set_state(self.state().with_notice(Some(DeskNotice::NoWindow { app: name })));
                return;
            }
            self.sleep(WINDOW_POLL);
        }
    }

    /// 对应 C# `Quit` 里排进队列的那段。
    pub(crate) fn quit_app(&mut self, app: RunningApp) {
        let pid = app.pid;
        if !self.return_borrowed_for_pid(pid) { return; }
        self.set_state(self.state().with_notice(None).with_quitting_added(pid));

        if let Some(placement) = self.placement.clone()
            && placement.window.key.pid == pid
        {
            if !self.return_to_original(&placement, true) {
                self.warn(format!(
                    "{} 放不回去，先不退出 {}",
                    placement.window.label(),
                    app.app.name
                ));
                self.remove_quitting(pid);
                let name = placement.window.app_name.clone();
                self.set_state(self.state().with_notice(Some(DeskNotice::WindowUnresponsive { app: name })));
                return;
            }
            self.match_width();
        }

        self.log(format!("请 {} 退出", app.app.name));
        if !self.shared.apps.quit(pid) {
            self.remove_quitting(pid);
            let name = app.app.name.clone();
            self.set_state(self.state().with_notice(Some(DeskNotice::WindowUnresponsive { app: name })));
            return;
        }
        self.watch_quit(app);
    }

    /// 对应 C# `Close` 里排进队列的那段。
    fn close_window(&mut self, window: WindowInfo) {
        let key = window.key;
        if self.state().borrowed.contains(&key) && !self.return_borrowed_windows(Some(key)) { return; }
        let watch_key = WatchedKey::for_close(key);
        if self.shared.watches.lock().expect("watches").contains_key(&watch_key) {
            return;
        }
        self.set_state(self.state().with_notice(None).with_closing_added(key));

        if self.placement.as_ref().map(|placement| placement.window.key) == Some(key)
            && let Some(placement) = self.placement.clone()
        {
            if !self.return_to_original(&placement, false) {
                self.warn(format!("{} 放不回去，先不关", placement.window.label()));
                self.remove_closing(key);
                let name = placement.window.app_name.clone();
                self.set_state(self.state().with_notice(Some(DeskNotice::WindowUnresponsive { app: name })));
                return;
            }
            self.match_width();
        }

        if let Some(look) = self.shared.windows.look(key)
            && look.full_screen
        {
            self.shared.windows.set_full_screen(key, false);
        }

        let was_shown = self.shared.windows.is_shown(key);
        if !self.shared.windows.close(key) {
            let notice = self.unreachable(&window);
            self.warn(format!("关不了 {}", window.label()));
            self.remove_closing(key);
            self.set_state(self.state().with_notice(Some(notice)));
            return;
        }
        self.log(format!("关闭 {}", window.label()));
        self.watch_close(window, was_shown);
    }

    /// 对应 C# `Watch`：起一个线程跑监视体，登记取消令牌。
    fn watch(&self, key: WatchedKey, body: impl FnOnce(WatchContext) + Send + 'static) {
        let token = CancelToken::new();
        {
            let mut watches = self.shared.watches.lock().expect("watches");
            if let Some(previous) = watches.insert(key, token.clone()) {
                previous.cancel();
            }
        }
        let shared = Arc::clone(&self.shared);
        let context = WatchContext {
            shared: Arc::clone(&shared),
            lane: self.slot.clone(),
            token: token.clone(),
        };
        std::thread::Builder::new()
            .name("snug-desk-watch".to_string())
            .spawn(move || {
                body(context);
                let mut watches = shared.watches.lock().expect("watches");
                if !token.is_cancelled() {
                    watches.remove(&key);
                }
            })
            .expect("创建 PhoneDesk 监视线程失败");
    }

    fn cancel_watches(&self) {
        let mut watches = self.shared.watches.lock().expect("watches");
        for (_, token) in watches.drain() {
            token.cancel();
        }
    }

    /// 对应 C# `Unwatch`。
    fn unwatch(&self, key: WatchedKey) {
        let removed = self.shared.watches.lock().expect("watches").remove(&key);
        if let Some(token) = removed {
            token.cancel();
        }
    }

    /// 对应 C# `WatchQuit`。
    fn watch_quit(&self, app: RunningApp) {
        let pid = app.pid;
        self.watch(WatchedKey::for_quit(pid), move |context| {
            watch_quit_body(context, app);
        });
    }

    /// 对应 C# `WatchClose`。
    fn watch_close(&self, window: WindowInfo, hides: bool) {
        self.watch(WatchedKey::for_close(window.key), move |context| {
            watch_close_body(context, window, hides);
        });
    }

    /// 对应 C# `RemoveQuitting`。
    fn remove_quitting(&mut self, pid: i32) {
        let state = self.state().with_quitting_removed(pid);
        self.set_state(state);
    }

    /// 对应 C# `RemoveClosing`。
    fn remove_closing(&mut self, key: WindowKey) {
        let state = self.state().with_closing_removed(key);
        self.set_state(state);
    }

    /// 对应 C# `CheckReturns`。
    pub(crate) fn check_returns(&mut self) {
        self.apply_requested_behavior();
        for key in self.pending_borrowed_returns.clone() {
            self.return_borrowed_windows(Some(key));
        }
        if (self.replaced.is_none() && self.left_behind().entries.is_empty())
            || self.state().work.is_some()
            || self.checking_returns
        {
            return;
        }
        self.checking_returns = true;
        self.follow_replacement();
        self.take_back_returned();
        self.checking_returns = false;
    }

    /// 对应 C# `FollowReplacementAsync`。
    fn follow_replacement(&mut self) {
        let Some(replaced) = self.replaced.clone() else {
            return;
        };
        if self.placement.is_some() || self.now() >= replaced.until {
            self.replaced = None;
            return;
        }
        if self.display.is_none() {
            return;
        }
        let next = self
            .shared
            .windows
            .shown_windows(replaced.pid)
            .into_iter()
            .find(|window| !replaced.known.contains(&window.key));
        let Some(next) = next else {
            return;
        };
        self.log(format!(
            "{} 换了个窗口，接着放上手机屏：{}",
            next.app_name,
            next.label()
        ));
        if self.place_on_its_own(next) {
            self.replaced = None;
        }
    }

    /// 对应 C# `PlaceOnItsOwnAsync`。
    fn place_on_its_own(&mut self, window: WindowInfo) -> bool {
        if self.state().work.is_some() {
            return false;
        }
        self.set_state(
            self.state()
                .with_notice(None)
                .with_work(Some(DeskWork::with_label(DeskWorkKind::Placing, window.label()))),
        );
        self.place(window, true, None);
        if matches!(
            self.state().work.as_ref().map(|work| work.kind),
            Some(DeskWorkKind::Placing) | Some(DeskWorkKind::Zooming)
        ) {
            self.set_state(self.state().with_work(None));
        }
        true
    }

    /// 对应 C# `TakeBackReturnedAsync`。
    fn take_back_returned(&mut self) {
        if self.zoom_operation_blocked() { return; }
        if !self.flush_record_rewrite() {
            return;
        }
        let pending = match self.shared.ledger.try_pending_strict() {
            Ok(pending) => pending,
            Err(error) => {
                self.error(format!("还原记录读取失败，暂不处理自动归还：{error}"));
                self.set_state(self.state().with_notice(Some(DeskNotice::RecordUnwritable)));
                return;
            }
        };
        let guards = self.restore_guards();
        if guards.blocked() {
            self.set_state(self.state().with_notice(Some(DeskNotice::RecordUnwritable)));
            return;
        }
        let pruned = {
            let mut book = self.left_behind();
            let count = book.entries.len();
            guards.prune(&mut book, now_ms());
            book.entries.len() != count
        };
        // 原先只清内存，重启后过期项又会从磁盘加载；有效记录不重写。
        if pruned {
            self.save_left_behind();
        }
        self.repay_app_wide_zoom();
        if self.zoom_operation_blocked() { return; }

        let mut skip = guards.placed.clone();
        skip.extend(guards.pending.values().flatten().map(|record| record.window));
        if let Some(placement) = &self.placement {
            skip.insert(placement.window.key);
        }
        if let Some(pending) = pending {
            skip.insert(pending.window);
        }

        // C# 用 `Distinct()`：保留首次出现的顺序。
        let mut app_ids: Vec<String> = Vec::new();
        {
            let book = self.left_behind();
            for entry in &book.entries {
                if let Some(app_id) = entry.record.app_id.clone()
                    && !app_ids.contains(&app_id)
                {
                    app_ids.push(app_id);
                }
            }
        }

        for app_id in app_ids {
            for pid in self.shared.apps.pids(&app_id) {
                let candidates: HashMap<WindowKey, Rect> = self
                    .shared
                    .windows
                    .frames(pid)
                    .into_iter()
                    .filter(|(key, frame)| {
                        !skip.contains(key) && self.left_behind().awaits_window(&app_id, *key, frame.size())
                    })
                    .collect();
                if candidates.is_empty() {
                    continue;
                }
                for window in self.shared.windows.shown_windows(pid) {
                    let Some(frame) = candidates.get(&window.key).copied() else {
                        continue;
                    };
                    let Some(index) = self.left_behind().match_window(&window, frame) else {
                        continue;
                    };
                    if guards.protects(&self.left_behind().entries[index].record) {
                        continue;
                    }
                    self.take_back(index, window, frame);
                    return;
                }
            }
        }
    }

    /// 对应 C# `TakeBackAsync`。
    fn take_back(&mut self, index: usize, window: WindowInfo, frame: Rect) {
        if self.zoom_operation_blocked() { return; }
        let entry = self.left_behind().entries[index].clone();
        // App-wide debt must be repaid before returned_as drops its zoom value.
        if entry.scope() == Some(ZoomScope::App) && entry.record.zoom != 0 { return; }
        if !entry.withdrawn && self.wanted() && self.placement.is_none() {
            if let Some(display) = self.display
                && self
                    .shared
                    .displays
                    .bounds_of(display.id)
                    .map(|bounds| bounds.contains(frame.center()))
                    == Some(true)
            {
                self.place_on_its_own(window);
                return;
            }
        }

        let owed = entry.returned_as(window.key);
        if owed.zoom != 0 {
            let before = entry.record;
            let mut after = before.clone();
            after.zoom = 0;
            if !self.execute_zoom(ZoomSource::Shared, &before, &after, window.key, -owed.zoom) { return; }
        }
        if self.shared.windows.look(window.key).is_some_and(|look| look.full_screen) {
            self.shared.windows.set_full_screen(window.key, false);
        }
        let Some(offset) = self.original_offset(owed.anchor.as_ref()) else { return };
        if self.shared.windows.move_window(window.key, offset_frame(owed.original, offset)).is_none() {
            return;
        }
        self.left_behind().remove_at(index);
        self.save_left_behind();
        self.log(format!(
            "{} 带着手机屏上的样子回来了，放回原位 {}",
            window.label(),
            owed.original.short()
        ));
    }

    /// 对应 C# `RepayAppWideZoomAsync`。
    fn repay_app_wide_zoom(&mut self) {
        let guards = self.restore_guards();
        let mut changed = false;
        let count = self.left_behind().entries.len();
        for index in 0..count {
            if self.zoom_operation_blocked() { break; }
            let entry = self.left_behind().entries[index].clone();
            if entry.scope() != Some(ZoomScope::App) || entry.record.zoom == 0
                || guards.protects(&entry.record)
            {
                continue;
            }
            if self.shared.apps.is_running(entry.record.window.pid) {
                let shown = self.shared.windows.shown_windows(entry.record.window.pid);
                if entry.withdrawn {
                    // A tray application can live with no visible sibling. Its global
                    // zoom remains owed until a window from this application is visible.
                    let Some(target) = shown.iter().find(|w| {
                        w.app_id.as_deref().zip(entry.record.app_id.as_deref())
                            .is_some_and(|(actual, saved)| actual.eq_ignore_ascii_case(saved))
                    }) else { continue };
                    let mut after = entry.record.clone();
                    after.zoom = 0;
                    if !self.execute_zoom(ZoomSource::Shared, &entry.record, &after,
                        target.key, -entry.record.zoom) { continue; }
                } else if !shown.is_empty() && !self.repay_app_zoom(&entry.record) {
                    continue;
                }
            }
            self.left_behind().entries[index].record.zoom = 0;
            changed = true;
        }
        if changed {
            self.save_left_behind();
        }
    }

    /// 对应 C# `DetachPlacementForTransfer`：摘出还原记录、清摆放状态、回到资源库。
    pub(crate) fn detach_placement_for_transfer(&mut self) -> Option<PhoneRecord> {
        if !self.flush_record_rewrite() {
            return None;
        }
        let placement = self.placement.as_ref()?;
        let transferred = placement.record.clone();
        self.set_placement(None);
        self.set_state(self.state().with_list_visible(true));
        Some(transferred)
    }

    /// 对应 C# `ReturnWindowIfPlacedAsync`：铺着的窗口属于这个 pid 就先还回原位再对宽度。
    pub(crate) fn return_window_if_placed(&mut self, pid: i32) {
        let Some(placement) = self.placement.clone() else {
            return;
        };
        if placement.window.key.pid != pid {
            return;
        }
        self.return_to_original(&placement, true);
        self.match_width();
    }

    /// 对应 C# `EvacuateComputerScreenWindowsAsync`：电脑副屏撤掉前把落在它矩形内的窗口
    /// 搬到主屏居中（`w`/`h` 取 `min(窗口, 主屏)`，坐标再居中夹到 ≥0）。
    pub(crate) fn evacuate_computer_screen_windows(&mut self) {
        if self.behavior() != ScreenBehavior::Computer || self.shared.displays.borrows_existing_screen() {
            return;
        }
        let Some(display) = self.display else {
            return;
        };
        let Some(bounds) = self.shared.displays.bounds_of(display.id) else {
            return;
        };
        let Some(main) = self.shared.displays.main_area() else {
            return;
        };
        for (key, frame) in self.shared.windows.snapshot() {
            if !bounds.contains(frame.center()) {
                continue;
            }
            let w = frame.width.min(main.width);
            let h = frame.height.min(main.height);
            let x = main.x + (main.width - w).max(0.0) / 2.0;
            let y = main.y + (main.height - h).max(0.0) / 2.0;
            self.shared.windows.move_window(key, Rect::new(x, y, w, h));
        }
    }

    /// 对应 C# `Quit` 里"先在别的屏上把这个 App 的窗口还回去"的前置判断。
    pub(crate) fn placed_pid(&self) -> Option<i32> {
        self.placement.as_ref().map(|placement| placement.window.key.pid)
    }

    /// 对应 C# `PlacedWindowKey`。
    pub(crate) fn placed_window_key(&self) -> Option<WindowKey> {
        self.placement.as_ref().map(|placement| placement.window.key)
    }
}

/// watch 线程手里的上下文：平台接口、把动作排回桌面的队列、取消令牌。
struct WatchContext {
    shared: Arc<DeskShared>,
    lane: DeskSlot,
    token: CancelToken,
}

impl WatchContext {
    fn now(&self) -> f64 {
        self.shared.timeline.now()
    }

    fn sleep(&self, seconds: f64) {
        self.shared.timeline.sleep(seconds, &self.token);
    }

    fn is_cancelled(&self) -> bool {
        self.token.is_cancelled()
    }

    fn log(&self, message: impl AsRef<str>) {
        if let Some(log) = self.shared.events.log.as_ref() {
            log(message.as_ref());
        }
    }

    fn warn(&self, message: impl AsRef<str>) {
        self.log(format!("警告：{}", message.as_ref()));
    }

    /// 把一次状态改动排回桌面队列（C# watch 线程直接改 State，这里串行化）。
    fn set_state(&self, change: impl FnOnce(DeskState) -> DeskState + Send + 'static) {
        self.apply_if_active(move |core| {
            let next = change(core.state());
            core.set_state(next);
        });
    }

    fn emit_gone(&self, gone: DeskGone) {
        if let Some(callback) = self.shared.events.gone.as_ref() {
            callback(&gone);
        }
    }

    /// 对应 C# `PlaceAskingAsync`：把正在询问的窗口放上手机屏（不调字号）。
    fn place_asking(&self, window: WindowInfo) {
        let label = window.label();
        self.apply_if_active(move |core| {
            let state = core
                .state()
                .with_notice(None)
                .with_work(Some(DeskWork::with_label(DeskWorkKind::Placing, label)));
            core.set_state(state);
            core.place(window, false, None);
            core.set_state(core.state().with_work(None));
        });
    }

    fn remove_quitting(&self, pid: i32) {
        self.apply_if_active(move |core| core.remove_quitting(pid));
    }

    fn remove_closing(&self, key: WindowKey) {
        self.apply_if_active(move |core| core.remove_closing(key));
    }

    fn apply_if_active(&self, operation: impl FnOnce(&mut DeskCore) + Send + 'static) {
        let token = self.token.clone();
        self.lane.call(move |core| {
            if !token.is_cancelled() {
                operation(core);
            }
        });
    }
}

/// 等待结果的三种结局（对应 C# `AnswerKind`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnswerKind {
    Done,
    Canceled,
    Stalled,
}

/// 对应 C# `AwaitAnswerAsync`：等 App 退出 / 窗口关闭，期间如果它在弹询问就把询问窗口放上屏。
fn await_answer(
    context: &WatchContext,
    pid: i32,
    seconds: f64,
    done: &mut dyn FnMut() -> bool,
) -> AnswerKind {
    let deadline = context.now() + seconds;
    let mut asked: Option<WindowKey> = None;
    let mut answered_at: Option<f64> = None;
    while !context.is_cancelled() {
        if done() {
            return AnswerKind::Done;
        }
        if let Some(asking) = context.shared.windows.asking_window(pid) {
            answered_at = None;
            if asked != Some(asking.key) {
                asked = Some(asking.key);
                context.log(format!(
                    "{} 在询问，把 {} 放上手机屏",
                    asking.app_name,
                    asking.label()
                ));
                context.place_asking(asking);
            }
        } else if asked.is_some() {
            let at = *answered_at.get_or_insert_with(|| context.now());
            if context.now() - at >= ANSWER_GRACE {
                return AnswerKind::Canceled;
            }
        } else if context.now() >= deadline {
            return AnswerKind::Stalled;
        }
        context.sleep(WATCH_POLL);
    }
    AnswerKind::Canceled
}

/// 对应 C# `WatchQuit` 的监视体。
fn watch_quit_body(context: WatchContext, app: RunningApp) {
    let pid = app.pid;
    let mut done = || !context.shared.apps.is_running(pid);
    let answer = await_answer(&context, pid, QUIT_WAIT, &mut done);
    if !context.is_cancelled() {
        match answer {
            AnswerKind::Done => {
                context.log(format!("{} 已退出", app.app.name));
                context.emit_gone(DeskGone::App { pid });
            }
            AnswerKind::Canceled => {
                context.log(format!("{} 没退出（用户取消）", app.app.name));
            }
            AnswerKind::Stalled => {
                context.warn(format!("{} 退出超时", app.app.name));
                let stalled = DeskNotice::QuitStalled { app: app.app.name.clone(), pid };
                let notice = stalled.clone();
                context.set_state(move |state| state.with_notice(Some(notice)));
                context.remove_quitting(pid);

                let until = context.now() + STALLED_FOLLOW;
                while !context.is_cancelled()
                    && context.now() < until
                    && context.shared.apps.is_running(pid)
                {
                    context.sleep(STALLED_POLL);
                }
                if !context.is_cancelled() && !context.shared.apps.is_running(pid) {
                    context.log(format!("{} 后来自己退出了", app.app.name));
                    context.emit_gone(DeskGone::App { pid });
                    let stalled = stalled.clone();
                    context.apply_if_active(move |core| {
                        if core.state().notice.as_ref() == Some(&stalled) {
                            core.set_state(core.state().with_notice(None));
                        }
                    });
                }
            }
        }
    }
    // C# 的 finally：不管怎样都清掉"正在退出"标记。
    context.remove_quitting(pid);
}

/// 对应 C# `WatchClose` 的监视体。
fn watch_close_body(context: WatchContext, window: WindowInfo, hides: bool) {
    let key = window.key;
    let mut done = || {
        if !context.shared.windows.exists(key) {
            return true;
        }
        hides && !context.shared.windows.is_shown(key)
    };
    let answer = await_answer(&context, key.pid, CLOSE_WAIT, &mut done);
    if !context.is_cancelled() {
        match answer {
            AnswerKind::Done => {
                context.log(format!("{} 已关闭", window.label()));
                context.emit_gone(DeskGone::Window { key });
            }
            AnswerKind::Canceled => {
                context.log(format!("{} 没关（用户取消）", window.label()));
            }
            AnswerKind::Stalled => {
                context.warn(format!("{} 关闭超时", window.label()));
                let app = window.app_name.clone();
                context.set_state(move |state| {
                    state.with_notice(Some(DeskNotice::WindowUnresponsive { app }))
                });
            }
        }
    }
    context.remove_closing(key);
}

/// `DateTimeOffset.Now` 的毫秒值，left-behind 记录用。
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

/// 记"这个窗口属于哪个 App"用的键：优先可执行文件名，读不到就退回显示名。
///
/// 只用于"上次这 App 要多大屏宽"的记忆，所以不要求全局唯一，只要同一 App 稳定。
fn app_key(window: &WindowInfo) -> Option<String> {
    window
        .app_id
        .as_deref()
        .map(|id| id.to_lowercase())
        .or_else(|| (!window.app_name.is_empty()).then(|| window.app_name.to_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::test_support::Harness;

    #[test]
    fn set_wanted_adds_screen_and_reports_ready() {
        let harness = Harness::new();
        assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Off);

        harness.desk.set_wanted(true);
        harness.desk.idle();

        let state = harness.desk.state();
        assert_eq!(state.screen_phase, PhoneScreenPhase::Ready);
        assert_eq!(state.display_id, Some(1001));
        assert!(state.list_visible);
        assert!(harness.displays.is_online(1001));
        assert_eq!(harness.displays.create_calls(), 1);
        assert_eq!(harness.displays.create_names(), vec![harness.desk.screen_name()]);
        assert_eq!(
            harness.displays.width_of(1001),
            Some(harness.desk.fit().base_width()),
            "建屏用当前 fit 的基础宽度"
        );
    }

    #[test]
    fn set_wanted_uses_the_current_configured_screen_name() {
        let harness = Harness::new();
        harness.desk.update_wish("书房平板", ScreenFit::standard(), harness.desk.behavior());
        ready_screen(&harness);

        harness.desk.set_wanted(false);
        harness.desk.idle();
        harness.desk.update_wish("客厅平板", ScreenFit::standard(), harness.desk.behavior());
        ready_screen(&harness);

        assert_eq!(harness.displays.create_names(), vec!["书房平板", "客厅平板"]);
    }

    #[test]
    fn set_wanted_false_retires_screen_and_resets_lists() {
        let harness = Harness::new();
        harness.desk.set_wanted(true);
        harness.desk.idle();

        harness.desk.set_wanted(false);
        harness.desk.idle();

        let state = harness.desk.state();
        assert_eq!(state.screen_phase, PhoneScreenPhase::Off);
        assert_eq!(state.display_id, None);
        assert!(state.list_visible);
        assert!(state.quitting.is_empty());
        assert!(state.closing.is_empty());
        assert_eq!(harness.displays.retire_calls(), 1);
        assert!(!harness.displays.is_online(1001));
    }

    #[test]
    fn create_failure_is_retried_three_times_then_given_up() {
        let harness = Harness::new();
        harness.displays.fail_creates(100);

        harness.desk.set_wanted(true);
        harness.desk.idle();

        let state = harness.desk.state();
        assert_eq!(state.screen_phase, PhoneScreenPhase::Failed);
        assert_eq!(state.screen_failure, Some(PhoneScreenErrorKind::CreateFailed));
        assert!(state.screen_retry_exhausted);
        assert_eq!(harness.displays.create_calls(), 4, "首次 + 三次重试");
        // 放弃后不再挂着重试任务。
        assert!(harness.desk.pending_retry_is_none());

        harness.desk.set_wanted(false);
        harness.desk.idle();
        let state = harness.desk.state();
        assert_eq!(state.screen_phase, PhoneScreenPhase::Off);
        assert_eq!(state.screen_failure, None);
        assert!(!state.screen_retry_exhausted);
    }

    #[test]
    fn late_cleanup_does_not_restart_exhausted_creation_retries() {
        for failure in [PhoneScreenErrorKind::NeverOnline, PhoneScreenErrorKind::SharedSource] {
            let harness = Harness::new();
            harness.displays.fail_creates(3);
            harness.displays.fail_after_online_with(failure);

            harness.desk.set_wanted(true);
            harness.desk.idle();
            assert_eq!(harness.displays.create_calls(), 4);
            assert!(harness.desk.retiring());

            harness.displays.bring_offline();
            harness.desk.settle_displays();
            harness.desk.displays_changed();
            harness.desk.settle_displays();
            harness.desk.idle();

            assert!(!harness.desk.retiring());
            assert_eq!(harness.displays.retire_calls(), 1);
            assert_eq!(harness.displays.create_calls(), 4);
            let state = harness.desk.state();
            assert_eq!(state.screen_phase, PhoneScreenPhase::Failed);
            assert_eq!(state.screen_failure, Some(failure));
            assert!(state.screen_retry_exhausted);
            assert!(harness.desk.pending_retry_is_none());

            harness.desk.retry_exhausted_screen();
            harness.desk.idle();
            assert_eq!(harness.displays.create_calls(), 5);
            let state = harness.desk.state();
            assert_eq!(state.screen_phase, PhoneScreenPhase::Ready);
            assert_eq!(state.screen_failure, None);
            assert!(!state.screen_retry_exhausted);
            assert!(harness.states().iter().all(|state| {
                state.screen_phase != PhoneScreenPhase::Preparing
                    || (state.screen_failure.is_none() && !state.screen_retry_exhausted)
            }));
        }
    }

    #[test]
    fn persistent_physical_loss_waits_for_explicit_retry() {
        let harness = Harness::new();
        harness.displays.physical_loss_on_create.store(true, Ordering::SeqCst);
        harness.desk.set_wanted(true);
        harness.desk.idle();
        assert!(harness.desk.state().screen_retry_exhausted);
        harness.desk.inner.slot.call(|core| core.reconcile());
        assert_eq!(harness.displays.create_calls(), 1);
        harness.desk.retry_exhausted_screen();
        harness.desk.idle();
        assert_eq!(harness.displays.create_calls(), 2);
        assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Ready);
    }

    #[test]
    fn queued_manual_retries_restart_the_exhausted_budget_once() {
        let harness = Harness::new();
        harness.displays.fail_creates(8);
        harness.desk.set_wanted(true);
        harness.desk.idle();
        assert_eq!(harness.displays.create_calls(), 4);

        let desk = harness.desk.clone();
        harness.desk.inner.slot.call(move |_| {
            desk.retry_exhausted_screen();
            desk.retry_exhausted_screen();
        });
        harness.desk.idle();

        assert_eq!(harness.displays.create_calls(), 8);
        assert!(harness.desk.state().screen_retry_exhausted);
    }

    #[test]
    fn create_failure_retries_and_then_recovers() {
        let harness = Harness::new();
        harness.displays.fail_creates(1);

        harness.desk.set_wanted(true);
        harness.desk.idle();

        assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Ready);
        assert_eq!(harness.displays.create_calls(), 2);
    }

    #[test]
    fn explicit_driver_recovery_retries_after_creation_backoff_is_exhausted() {
        let harness = Harness::new();
        harness.displays.fail_creates(4);
        harness.desk.set_wanted(true);
        harness.desk.idle();
        assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Failed);
        assert_eq!(harness.displays.create_calls(), 4);

        harness.desk.retry_failed_screen();
        harness.desk.idle();
        assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Ready);
        assert_eq!(harness.displays.create_calls(), 5);
    }

    #[test]
    fn screen_lives_at_least_minimum_lifetime() {
        let harness = Harness::new();
        harness.desk.set_wanted(true);
        harness.desk.idle();

        harness.desk.set_wanted(false);
        harness.desk.idle();

        assert!(
            harness.timeline.now() >= MINIMUM_LIFETIME,
            "撤屏时间 {:?} 早于最短存活 {:?}",
            harness.timeline.now(),
            MINIMUM_LIFETIME
        );
    }

    #[test]
    fn shutdown_turns_the_screen_off_synchronously() {
        let harness = Harness::new();
        harness.desk.set_wanted(true);
        harness.desk.idle();

        harness.desk.shutdown();

        assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Off);
        assert_eq!(harness.desk.state().display_id, None);
    }

    #[test]
    fn state_changes_are_pushed_to_the_callback() {
        let harness = Harness::new();
        harness.desk.set_wanted(true);
        harness.desk.idle();

        let phases: Vec<PhoneScreenPhase> =
            harness.states().iter().map(|state| state.screen_phase).collect();
        assert_eq!(
            phases,
            vec![PhoneScreenPhase::Preparing, PhoneScreenPhase::Ready],
            "C# 里 State setter 只在内容变化时触发"
        );
    }

    #[test]
    fn other_display_modes_are_restored_after_topology_change() {
        let harness = Harness::new();
        let original = harness.displays.push_other_display(3003, "主屏");
        // 系统在建票时"顺手"改了别的屏模式，加屏后应恢复。
        harness.displays.drift_others_on_create(3003, 1280, 720, 60.0);

        harness.desk.set_wanted(true);
        harness.desk.idle();

        let sets = harness.displays.mode_sets();
        assert!(
            sets.iter().any(|(id, mode, permanently)| *id == 3003 && *mode == original && !permanently),
            "应把被动改掉的模式恢复回原样，实际 {:?}",
            sets
        );
    }

    #[test]
    fn offline_retire_is_settled_later_when_system_reports_online() {
        let harness = Harness::new();
        harness.displays.keep_online_after_retire();

        harness.desk.set_wanted(true);
        harness.desk.idle();
        harness.desk.set_wanted(false);
        harness.desk.idle();

        // 撤屏时系统还没下线：先记着，等它下线再善后。
        assert!(harness.desk.retiring(), "系统还说它在线上，应留下善后记录");
        harness.desk.settle_displays();
        harness.desk.idle();
        assert!(harness.desk.retiring(), "还在线上时不做善后");

        harness.displays.bring_offline();
        harness.desk.settle_displays();
        harness.desk.idle();
        assert!(!harness.desk.retiring(), "下线后善后完成");
    }

    #[test]
    fn failed_create_keeps_pending_retirement_until_confirmed_offline() {
        let harness = Harness::new();
        harness.displays.fail_after_online();
        harness.desk.set_wanted(true);
        harness.desk.idle();
        assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Failed);
        assert!(!harness.desk.state().screen_retry_exhausted);
        assert!(harness.desk.retiring());
        assert_eq!(harness.displays.create_calls(), 1);

        harness.desk.settle_displays();
        harness.desk.idle();
        assert_eq!(
            harness.displays.create_calls(),
            1,
            "must not create another screen while the failed one is online"
        );

        harness.displays.bring_offline();
        harness.desk.displays_changed();
        harness.desk.settle_displays();
        harness.desk.idle();
        assert!(!harness.desk.retiring());
        assert_eq!(harness.displays.create_calls(), 2);
        assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Ready);
    }

    #[test]
    fn failed_offline_cleanup_is_throttled_after_the_first_attempt() {
        let harness = Harness::new();
        harness.displays.fail_creates(3);
        harness.displays.fail_after_online();
        harness.desk.set_wanted(true);
        harness.desk.idle();

        harness.displays.bring_offline();
        harness.displays.fail_offline_retire(true);
        harness.desk.settle_displays();
        harness.desk.idle();
        assert_eq!(harness.displays.retire_calls(), 1, "the first cleanup is immediate");
        assert!(harness.desk.retiring());

        harness.timeline.advance(RETIRE_RETRY_DELAY - 1.0);
        harness.desk.displays_changed();
        harness.desk.settle_displays();
        harness.desk.idle();
        assert_eq!(harness.displays.retire_calls(), 1);
        assert!(harness.desk.retiring());

        harness.timeline.advance(1.0);
        harness.displays.fail_offline_retire(false);
        harness.desk.settle_displays();
        harness.desk.idle();
        assert_eq!(harness.displays.retire_calls(), 2);
        assert!(!harness.desk.retiring());
        assert_eq!(harness.displays.create_calls(), 4);
    }

    #[test]
    fn reenter_waits_for_pending_retirement_before_creating_another_screen() {
        let harness = Harness::new();
        harness.desk.set_wanted(true);
        harness.desk.idle();
        harness.displays.keep_online_after_retire();
        harness.desk.dismiss_screen();
        harness.desk.idle();
        assert!(harness.desk.retiring());

        harness.desk.reenter_screen();
        harness.desk.idle();
        assert_eq!(harness.displays.create_calls(), 1, "旧屏仍在线时不能覆盖善后记录");
        assert!(harness.desk.retiring());

        harness.displays.bring_offline();
        harness.desk.settle_displays();
        harness.desk.idle();
        assert_eq!(harness.displays.create_calls(), 2);
        assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Ready);
        assert!(!harness.desk.retiring());
    }

    // ---- 摆放分块 ----

    fn window(key: WindowKey, app_id: Option<&str>, title: &str) -> WindowInfo {
        WindowInfo {
            key,
            app_name: "VS Code".into(),
            app_id: app_id.map(str::to_string),
            title: title.into(),
            minimized: false,
        }
    }

    fn ready_screen(harness: &Harness) {
        harness.desk.set_wanted(true);
        harness.desk.idle();
        assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Ready);
    }

    fn block_close_buttons(
        harness: &Harness,
    ) -> (std::sync::mpsc::Receiver<WindowKey>, std::sync::mpsc::Sender<Option<Rect>>) {
        let (started, starts) = std::sync::mpsc::channel();
        let (release, releases) = std::sync::mpsc::channel();
        let releases = Mutex::new(releases);
        harness.windows.on_close_button(move |key| {
            let _ = started.send(key);
            releases.lock().expect("release query")
                .recv_timeout(Duration::from_secs(3)).unwrap_or(None)
        });
        (starts, release)
    }

    #[test]
    fn blocked_close_button_query_does_not_hold_show_list_or_shutdown() {
        let harness = Harness::new();
        ready_screen(&harness);
        let (starts, release) = block_close_buttons(&harness);
        let key = WindowKey::new(101, 0x101);
        harness.windows.insert(key, Rect::new(100.0, 100.0, 900.0, 700.0));
        harness.desk.pull(window(key, Some("notepad.exe"), "notes"));
        assert_eq!(starts.recv_timeout(Duration::from_secs(1)).expect("query started"), key);

        harness.desk.show_list();
        assert!(harness.desk.inner.slot.call_timeout(Duration::from_millis(250), |_| {}),
            "returning to the library must not wait for UIA");
        assert!(harness.desk.state().list_visible);
        let desk = harness.desk.clone();
        let (done, finished) = std::sync::mpsc::channel();
        std::thread::spawn(move || { let _ = done.send(desk.shutdown()); });
        assert!(finished.recv_timeout(Duration::from_secs(1)).expect("shutdown advanced"));
        assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Off);
        release.send(Some(Rect::new(1.0, 2.0, 30.0, 30.0))).expect("release old result");
        harness.desk.idle();
        assert!(harness.desk.state().close_button.is_none());
    }

    #[test]
    fn blocked_close_button_query_coalesces_latest_window_and_discards_old_result() {
        let harness = Harness::new();
        ready_screen(&harness);
        let (starts, release) = block_close_buttons(&harness);
        let first = WindowKey::new(101, 0x101);
        let skipped = WindowKey::new(102, 0x102);
        let latest = WindowKey::new(103, 0x103);
        for key in [first, skipped, latest] {
            harness.windows.insert(key, Rect::new(100.0, 100.0, 900.0, 700.0));
        }
        harness.desk.pull(window(first, Some("notepad.exe"), "first"));
        assert_eq!(starts.recv_timeout(Duration::from_secs(1)).expect("first query"), first);
        harness.desk.pull(window(skipped, Some("notepad.exe"), "skipped"));
        harness.desk.pull(window(latest, Some("notepad.exe"), "latest"));
        assert!(harness.desk.inner.slot.call_timeout(Duration::from_millis(250), |_| {}),
            "new placements must not wait for the old query");
        // Start jobs queued by fill follow the barrier above; drain them separately.
        assert!(harness.desk.inner.slot.call_timeout(Duration::from_millis(250), |_| {}));
        assert_eq!(harness.desk.placed_window_key(), Some(latest));
        assert!(starts.try_recv().is_err(), "one query per desk may be in flight");

        release.send(Some(Rect::new(1.0, 2.0, 30.0, 30.0))).expect("old result");
        assert_eq!(starts.recv_timeout(Duration::from_secs(1)).expect("latest query"), latest);
        assert!(harness.desk.state().close_button.is_none(), "old result must not be published");
        let current = Rect::new(30.0, 40.0, 30.0, 30.0);
        release.send(Some(current)).expect("latest result");
        harness.desk.idle();
        let button = harness.desk.state().close_button.expect("latest close button");
        assert_eq!(button.window_handle, latest.handle);
        assert_eq!(button.frame, current);
        assert!(starts.try_recv().is_err(), "superseded requests must not create extra workers");
    }

    #[test]
    fn blocked_close_button_query_checks_view_generation_and_live_window_frame() {
        let harness = Harness::new();
        ready_screen(&harness);
        let (starts, release) = block_close_buttons(&harness);
        let key = WindowKey::new(101, 0x101);
        harness.windows.insert(key, Rect::new(100.0, 100.0, 900.0, 700.0));
        harness.desk.pull(window(key, Some("notepad.exe"), "notes"));
        assert_eq!(starts.recv_timeout(Duration::from_secs(1)).expect("first query"), key);

        // 回到同一个窗口、相同矩形，也不能接纳离开资源库前的旧结果。
        harness.desk.show_list();
        harness.desk.return_to_placed();
        assert!(harness.desk.inner.slot.call_timeout(Duration::from_millis(250), |_| {}));
        assert!(harness.desk.inner.slot.call_timeout(Duration::from_millis(250), |_| {}));
        release.send(Some(Rect::new(1.0, 2.0, 30.0, 30.0))).expect("first result");
        assert_eq!(starts.recv_timeout(Duration::from_secs(1)).expect("new view query"), key);
        assert!(harness.desk.state().close_button.is_none());

        // 同时防止核心状态尚未察觉的外部挪窗留下旧坐标。
        let frame = harness.windows.frame_of(key).expect("placed frame");
        harness.windows.insert(key, Rect::new(frame.x + 100.0, frame.y, frame.width, frame.height));
        release.send(Some(Rect::new(30.0, 40.0, 30.0, 30.0))).expect("moved result");
        harness.desk.idle();
        assert!(harness.desk.state().close_button.is_none());
        assert!(starts.try_recv().is_err(), "a stale result must not trigger endless retries");
    }

    /// 触屏固定分辨率，窗口最小宽度超限时提示；保留原有字号及归位行为。
    #[test]
    fn touch_screen_keeps_base_resolution_when_clamped_and_restores_on_put_back() {
        let harness = Harness::new();
        let key = WindowKey::new(42, 0x100);
        let original = Rect::new(100.0, 100.0, 1500.0, 700.0);
        harness.windows.insert(key, original);
        // 应用最小宽度超过屏幕，不能通过扩屏让手机端的字越来越小。
        harness.windows.set_min_logical_width(700.0);
        ready_screen(&harness);

        harness.desk.pull(window(key, Some("Code.exe"), "README.md"));
        harness.desk.idle();

        let base = harness.desk.fit().base_width();
        assert_eq!(harness.displays.width_of(1001), Some(base));
        assert!(harness.displays.width_sets().is_empty(), "应用最小宽度不能触发换档");
        assert_eq!(harness.desk.state().notice,
            Some(DeskNotice::WindowTooLarge { app: "VS Code".into() }));
        assert_eq!(harness.windows.zoom_delta_total(), 2, "按默认字号放大 2 级");
        assert!(!harness.desk.state().list_visible);
        assert!(harness.desk.state().placed.is_some());

        harness.desk.put_back();
        harness.desk.idle();

        let state = harness.desk.state();
        assert!(state.placed.is_none());
        assert!(state.list_visible);
        assert_eq!(harness.displays.width_of(1001), Some(base));
        assert_eq!(harness.windows.zoom_delta_total(), 0, "字号应缩回");
        assert_eq!(harness.windows.frame_of(key), Some(original), "窗口应回原位");
        assert!(!harness.paths.phone_record_file().exists(), "还原记录应被清掉");
    }

    #[test]
    fn pull_relays_through_main_screen_after_window_manager_misplaces_target_move() {
        let harness = Harness::new();
        let key = WindowKey::new(42, 0x100);
        harness.windows.insert(key, Rect::new(100.0, 100.0, 800.0, 600.0));
        harness.windows.misplace_moves(1);
        ready_screen(&harness);

        harness.desk.pull(window(key, Some("Code.exe"), "README.md"));
        harness.desk.idle();

        let phone = harness.displays.bounds_of(1001).expect("virtual phone bounds");
        let frame = harness.windows.frame_of(key).expect("placed window");
        assert!(
            frame.x >= phone.min_x() - 2.0
                && frame.x < phone.max_x() + 2.0
                && frame.y >= phone.min_y() - 2.0
                && frame.y < phone.max_y() + 2.0,
            "retry should place the window on the requested virtual display: {frame:?} vs {phone:?}"
        );
        assert!(harness.desk.state().placed.is_some());
        let moves = harness.windows.move_calls();
        assert_eq!(moves.len(), 3, "一次目标移动、一次主屏中转、一次目标重试");
        let main = harness.displays.main_area().expect("main area");
        assert!(DeskCore::window_origin_on_screen(moves[1].1, main));
        assert_eq!(moves[0].1, moves[2].1, "中转后重试相同的目标区域");
    }

    #[test]
    fn pull_restores_original_when_relay_retry_still_misses_phone_screen() {
        let harness = Harness::new();
        let key = WindowKey::new(42, 0x100);
        let original = Rect::new(100.0, 100.0, 800.0, 600.0);
        harness.windows.insert(key, original);
        // 目标移动、中转和重试都留在主屏；之后允许正常恢复原始位置。
        harness.windows.misplace_moves(3);
        ready_screen(&harness);

        harness.desk.pull(window(key, Some("Code.exe"), "README.md"));
        harness.desk.idle();

        assert!(harness.desk.state().placed.is_none());
        assert!(harness.desk.state().notice.is_some());
        assert_eq!(harness.windows.frame_of(key), Some(original));
        let moves = harness.windows.move_calls();
        assert_eq!(moves.len(), 4, "三次尝试后只应再恢复原始位置");
        assert_eq!(moves[3].1, original);
        assert!(!harness.paths.phone_record_file().exists(), "恢复后清除还原记录");
    }

    #[test]
    fn app_list_and_window_navigation_reuse_the_current_display_mode() {
        let harness = Harness::new();
        let key = WindowKey::new(42, 0x100);
        harness.windows.insert(key, Rect::new(100.0, 100.0, 1500.0, 700.0));
        harness.windows.set_min_logical_width(700.0);
        ready_screen(&harness);
        harness.desk.pull(window(key, Some("Code.exe"), "README.md"));
        harness.desk.idle();
        let modes_after_placement = harness.displays.width_sets();
        assert!(modes_after_placement.is_empty(), "触屏铺窗不换分辨率");
        let moves_after_placement = harness.windows.move_calls().len();

        for _ in 0..3 {
            harness.desk.show_list();
            harness.desk.idle();
            assert!(harness.desk.state().list_visible);
            harness.desk.return_to_placed();
            harness.desk.idle();
            assert!(!harness.desk.state().list_visible);
            assert!(matches!(harness.desk.state().notice, Some(DeskNotice::WindowTooLarge { .. })),
                "回到未挪动的大窗口仍应保留超宽提示");
        }
        assert_eq!(harness.displays.width_sets(), modes_after_placement,
            "列表与当前窗口往返不得触发显示模式切换");
        assert_eq!(harness.windows.move_calls().len(), moves_after_placement,
            "位置未变的当前窗口不应再次搬动");
    }

    #[test]
    fn switching_apps_keeps_the_touch_screen_at_base_resolution() {
        let harness = Harness::new();
        let wide = WindowKey::new(42, 0x100);
        let narrow = WindowKey::new(43, 0x101);
        harness.windows.insert(wide, Rect::new(100.0, 100.0, 1500.0, 700.0));
        harness.windows.insert(narrow, Rect::new(200.0, 150.0, 800.0, 600.0));
        harness.windows.set_min_logical_width(700.0);
        ready_screen(&harness);
        harness.desk.pull(window(wide, Some("Wide.exe"), "wide"));
        harness.desk.idle();
        let modes_after_wide = harness.displays.width_sets();

        harness.windows.set_min_logical_width(0.0);
        harness.desk.show_list();
        harness.desk.pull(window(narrow, Some("Narrow.exe"), "narrow"));
        harness.desk.idle();
        assert_eq!(harness.displays.width_of(1001), Some(harness.desk.fit().base_width()));
        assert!(modes_after_wide.is_empty(), "大窗口也不能自动扩屏");
        assert_eq!(harness.displays.width_sets(), modes_after_wide,
            "切换到较小应用不应先缩屏再扩屏");
        assert_eq!(harness.desk.state().placed.unwrap().window.key, narrow);
    }

    /// 第二次铺同一个 App 不该重走换档阶梯（真机上一次铺垫 4.9 秒，几乎全是换档）。
    #[test]
    fn computer_placing_the_same_app_again_starts_at_the_learned_width() {
        let harness = Harness::new();
        harness.desk.update_wish("电脑副屏", ScreenFit::standard(), ScreenBehavior::Computer);
        let key = WindowKey::new(42, 0x100);
        harness.windows.insert(key, Rect::new(100.0, 100.0, 1500.0, 700.0));
        harness.windows.set_min_logical_width(700.0);
        ready_screen(&harness);

        harness.desk.pull(window(key, Some("Code.exe"), "README.md"));
        harness.desk.idle();
        assert_eq!(harness.displays.width_of(1001), Some(700), "先走一遍阶梯");

        // 回列表保留当前屏宽；新会话仍能使用已经学到的档位。
        harness.desk.put_back();
        harness.desk.idle();
        assert_eq!(harness.displays.width_of(1001), Some(700));

        harness.desk.pull(window(key, Some("Code.exe"), "README.md"));
        harness.desk.idle();
        assert_eq!(harness.displays.width_of(1001), Some(700), "第二次直接到 700");
    }

    /// 连点同一个 App：排队期间再点不该排第二条（真机上会变成"点三下等十五秒"）。
    #[test]
    fn repeated_pulls_while_one_is_queued_are_dropped() {
        let harness = Harness::new();
        let key = WindowKey::new(42, 0x100);
        ready_screen(&harness);

        assert!(harness.desk.claim_pull(key), "第一次要接");
        assert!(!harness.desk.claim_pull(key), "还没跑完时的第二次点击要丢掉");
        // 换个窗口不受影响（去重是按窗口的）。
        assert!(harness.desk.claim_pull(WindowKey::new(43, 0x101)));
    }

    /// 换了比例以后，旧比例学到的屏宽不该被套用（键里带比例）。
    #[test]
    fn learned_widths_are_per_screen_ratio() {
        let harness = Harness::new();
        harness.desk.update_wish("电脑副屏", ScreenFit::standard(), ScreenBehavior::Computer);
        let key = WindowKey::new(42, 0x100);
        harness.windows.insert(key, Rect::new(100.0, 100.0, 1500.0, 700.0));
        harness.windows.set_min_logical_width(700.0);
        ready_screen(&harness);

        harness.desk.pull(window(key, Some("Code.exe"), "README.md"));
        harness.desk.idle();
        assert_eq!(harness.displays.width_of(1001), Some(700));

        harness.desk.put_back();
        harness.desk.idle();
        // 换个比例：档位表跟着变，学到的 700 必须作废。
        harness.desk.set_fit(ScreenFit::new(0.75));
        harness.desk.idle();

        harness.desk.pull(window(key, Some("Code.exe"), "README.md"));
        harness.desk.idle();
        let width = harness.displays.width_of(1001).expect("屏还在");
        assert!(
            harness.desk.fit().widths().contains(&width),
            "换比例后铺出的宽度必须是新档位表里的档（{width}）"
        );
    }

    #[test]
    fn touch_screen_ignores_learned_widths_and_an_expanded_current_mode() {
        let harness = Harness::new();
        ready_screen(&harness);
        let key = WindowKey::new(42, 0x100);
        let app = window(key, Some("notepad.exe"), "notes");
        harness.windows.insert(key, Rect::new(100.0, 100.0, 1500.0, 700.0));
        harness.windows.set_min_logical_width(700.0);
        let for_seed = app.clone();
        harness.desk.inner.slot.call(move |core| {
            let cache_key = core.width_key(&for_seed).expect("app cache key");
            let wide = *core.current_screen_fit().widths().last().expect("wide mode");
            core.shared.books.learned_widths.lock().expect("learned widths").insert(cache_key, wide);
            core.shared.displays.set_width(core.display.expect("display").id, wide);
            assert_eq!(core.wanted_width(), core.current_screen_fit().base_width(),
                "重查显示器时也不能把旧的大档位作为目标");
        });
        let before = harness.displays.width_sets().len();
        harness.desk.pull(app);
        harness.desk.idle();
        let base = harness.desk.fit().base_width();
        assert_eq!(harness.displays.width_of(1001), Some(base));
        assert_eq!(&harness.displays.width_sets()[before..], &[base],
            "旧版遗留的大分辨率只应归到基础档一次");
        let modes = harness.displays.width_sets();
        harness.desk.show_list();
        harness.desk.return_to_placed();
        harness.desk.put_back();
        harness.desk.idle();
        assert_eq!(harness.displays.width_sets(), modes);
    }

    /// 转写自 C# `PhoneDeskTests.Recover_RestoresLeftoverRecordAfterSimulatedCrash`。
    #[test]
    fn recover_restores_leftover_record_after_simulated_crash() {
        let harness = Harness::new();
        let key = WindowKey::new(88, 0x200);
        let original = Rect::new(50.0, 60.0, 800.0, 600.0);
        // 上次崩溃时窗口还铺在手机屏上。
        harness.windows.insert(key, Rect::new(2560.0, 0.0, 1080.0, 1800.0));

        let ledger = RestoreRecordStore::<PhoneRecord>::new(harness.paths.phone_record_file());
        ledger
            .record(&PhoneRecord {
                window: key,
                app: "Windows Terminal".into(),
                label: "Terminal".into(),
                original,
                zoom: 2,
                app_id: Some("WindowsTerminal.exe".into()),
                ..PhoneRecord::default()
            })
            .expect("record");

        harness.desk.recover();
        harness.desk.idle();

        assert_eq!(harness.windows.frame_of(key), Some(original));
        assert_eq!(harness.windows.zoom_delta_total(), -2, "字号要缩回");
        assert!(ledger.pending().is_none(), "还原后记录应删除");
    }

    #[cfg(windows)]
    #[test]
    fn unreadable_restore_record_blocks_placement_and_can_retry() {
        use std::os::windows::fs::OpenOptionsExt;

        let harness = Harness::new();
        ready_screen(&harness);
        let key = WindowKey::new(88, 0x200);
        let original = Rect::new(50.0, 60.0, 800.0, 600.0);
        let filled = Rect::new(2560.0, 0.0, 1080.0, 1800.0);
        harness.windows.insert(key, filled);
        let path = harness.paths.phone_record_file();
        let ledger = RestoreRecordStore::<PhoneRecord>::new(&path);
        let record = PhoneRecord {
            window: key,
            app: "Notepad".into(),
            label: "old".into(),
            original,
            ..PhoneRecord::default()
        };
        ledger.record(&record).expect("source record");
        let saved = std::fs::read(&path).expect("original bytes");
        // Deny new readers while allowing an atomic writer to replace the file.
        let guard = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0x2 | 0x4)
            .open(&path)
            .expect("lock reads");
        assert_eq!(std::fs::read(&path).unwrap_err().raw_os_error(), Some(32));

        harness.desk.recover();
        harness.desk.idle();
        assert_eq!(harness.windows.frame_of(key), Some(filled));

        let next = WindowKey::new(123, 0x456);
        let next_frame = Rect::new(1.0, 2.0, 600.0, 500.0);
        harness.windows.insert(next, next_frame);
        harness.desk.pull(window(next, Some("notepad.exe"), "next"));
        harness.desk.idle();

        drop(guard);
        assert_eq!(std::fs::read(&path).expect("source after unlock"), saved,
            "暂时无法读取不能被当作没有记录，新窗口不能覆盖源文件");
        assert!(harness.desk.state().placed.is_none());
        assert_eq!(harness.desk.state().notice, Some(DeskNotice::RecordUnwritable));
        assert_eq!(harness.windows.frame_of(next), Some(next_frame));

        harness.desk.recover();
        harness.desk.idle();
        assert_eq!(harness.windows.frame_of(key), Some(original));
        assert!(ledger.pending().is_none());

        harness.desk.pull(window(next, Some("notepad.exe"), "next"));
        harness.desk.idle();
        assert_eq!(harness.desk.state().placed.as_ref().map(|placed| placed.window.key), Some(next));
        assert_eq!(ledger.pending().expect("new record").window, next);
    }

    #[test]
    fn failed_left_behind_handoff_preserves_the_source_record_and_can_retry() {
        let harness = Harness::new();
        let record = left_behind_entry(now_ms()).record;
        let ledger = RestoreRecordStore::<PhoneRecord>::new(harness.paths.phone_record_file());
        ledger.record(&record).expect("source record");
        let destination = harness.paths.left_behind_file();
        std::fs::create_dir(&destination).expect("block destination");

        harness.desk.recover();
        harness.desk.idle();

        assert_eq!(ledger.pending(), Some(record.clone()), "迁移失败不能删除唯一的磁盘记录");
        assert_eq!(harness.desk.left_behind_len(), 0, "未保存的迁移不能进入内存账本");

        std::fs::remove_dir(&destination).expect("unblock destination");
        harness.desk.recover();
        harness.desk.idle();

        assert!(ledger.pending().is_none(), "目标写入成功后才结算源记录");
        let saved = harness.desk.inner.shared.books.left_behind_file.load_or_quarantine().expect("saved");
        assert_eq!(saved.entries.len(), 1, "重试不产生重复记录");
        assert_eq!(saved.entries[0].record, record);
    }

    #[test]
    fn handoff_replaces_an_expired_identical_target_and_survives_the_book_limit() {
        for at_capacity in [false, true] {
            let harness = Harness::new();
            let now = now_ms();
            let mut record = left_behind_entry(now).record;
            record.window = WindowKey::new(456, 0x1);
            let mut entries = vec![LeftBehindEntry::new(
                record.clone(), now - crate::left_behind::KEEP_MILLIS - 60_000,
            )];
            if at_capacity {
                for index in 0..crate::left_behind::LIMIT {
                    let mut other = record.clone();
                    other.window = WindowKey::new(index as i32 + 1, 0x2);
                    // Future timestamps must not evict the record whose source is
                    // about to be settled; the current handoff needs a durable slot.
                    entries.push(LeftBehindEntry::new(other, now + 60_000));
                }
            }
            seed_left_behind(&harness, entries);
            let ledger = RestoreRecordStore::<PhoneRecord>::new(harness.paths.phone_record_file());
            ledger.record(&record).expect("source record");

            harness.desk.recover();
            harness.desk.idle();

            assert!(ledger.pending().is_none());
            let saved = harness.desk.inner.shared.books.left_behind_file.load_or_quarantine().expect("saved");
            assert_eq!(saved.entries.iter().filter(|entry| entry.record == record).count(), 1);
            assert_eq!(saved.entries.len(), if at_capacity { crate::left_behind::LIMIT } else { 1 });
        }
    }

    #[test]
    fn failed_left_behind_handoff_prevents_overwriting_the_pending_record() {
        let harness = Harness::new();
        ready_screen(&harness);
        let record = left_behind_entry(now_ms()).record;
        let ledger = RestoreRecordStore::<PhoneRecord>::new(harness.paths.phone_record_file());
        ledger.record(&record).expect("source record");
        std::fs::create_dir(harness.paths.left_behind_file()).expect("block destination");
        let key = WindowKey::new(123, 0x456);
        harness.windows.insert(key, Rect::new(1.0, 2.0, 600.0, 500.0));

        harness.desk.pull(window(key, Some("notepad.exe"), "next"));
        harness.desk.idle();

        assert_eq!(ledger.pending(), Some(record), "新窗口不能覆盖未迁移的还原记录");
        assert!(harness.desk.state().placed.is_none());
    }

    #[test]
    fn failed_left_behind_handoff_does_not_repay_app_zoom_before_retry() {
        let harness = Harness::new();
        let mut record = left_behind_entry(now_ms()).record;
        record.window = WindowKey::new(456, 0x1);
        record.app_id = Some("zed.exe".into());
        record.zoom = 2;
        let other = WindowKey::new(456, 0x2);
        harness.windows.insert_window(window(other, Some("zed.exe"), "other"), Rect::new(1.0, 2.0, 600.0, 500.0));
        let ledger = RestoreRecordStore::<PhoneRecord>::new(harness.paths.phone_record_file());
        ledger.record(&record).expect("source record");
        let destination = harness.paths.left_behind_file();
        std::fs::create_dir(&destination).expect("block destination");

        harness.desk.recover();
        harness.desk.recover();
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), 0, "迁移失败不能重复偿还字号");
        assert_eq!(ledger.pending(), Some(record));

        std::fs::remove_dir(&destination).expect("unblock destination");
        harness.desk.recover();
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), -2);
        let saved = harness.desk.inner.shared.books.left_behind_file.load_or_quarantine().expect("saved");
        assert_eq!(saved.entries.len(), 1);
        assert_eq!(saved.entries[0].record.zoom, 0);
        assert!(ledger.pending().is_none());
    }

    #[test]
    fn partial_leftover_zoom_blocks_placement_before_shared_source_is_consumed() {
        let harness = Harness::new();
        ready_screen(&harness);
        let mut record = left_behind_entry(now_ms()).record;
        record.window = WindowKey::new(456, 0x1);
        record.app_id = Some("zed.exe".into());
        record.zoom = 2;
        let returned = WindowKey::new(456, 0x2);
        let frame = record.filled.unwrap();
        harness.windows.insert_window(window(returned, Some("zed.exe"), "returned"), frame);
        let ledger = RestoreRecordStore::<PhoneRecord>::new(harness.paths.phone_record_file());
        ledger.record(&record).unwrap();
        harness.windows.set_zoom_uncertain(true);

        harness.desk.pull(window(returned, Some("zed.exe"), "returned"));
        harness.desk.idle();

        let books = &harness.desk.inner.shared.books;
        let operation = books.zoom_operation.try_load_strict().unwrap().unwrap();
        let saved = books.left_behind_file.try_load_strict().unwrap().unwrap();
        assert_eq!(saved.entries.len(), 1, "the same placement call cannot consume a newly pending source");
        assert!(operation.matches(&saved.entries[0].record));
        assert!(ledger.pending().is_none(), "new placement cannot begin while leftover input is uncertain");
        assert_eq!(harness.windows.frame_of(returned), Some(frame));
        harness.desk.confirm_manual_zoom_reset();
        harness.desk.idle();
        assert!(books.zoom_operation.try_load_strict().unwrap().is_none());
        assert_eq!(harness.windows.zoom_delta_total(), -1);
    }

    #[test]
    fn explicit_placement_keeps_unrepaid_app_zoom_source() {
        let harness = Harness::new();
        ready_screen(&harness);
        let mut record = left_behind_entry(now_ms()).record;
        record.window = WindowKey::new(456, 0x1);
        record.app_id = Some("zed.exe".into());
        record.zoom = 2;
        let returned = WindowKey::new(456, 0x2);
        let frame = record.filled.unwrap();
        harness.windows.insert_window(window(returned, Some("zed.exe"), "returned"), frame);
        seed_left_behind(&harness, vec![LeftBehindEntry::new(record.clone(), now_ms())]);
        harness.apps.set_pids("zed.exe", vec![returned.pid]);
        harness.windows.set_zoom_ok(false);
        harness.desk.check_returns();
        harness.desk.idle();

        harness.desk.pull(window(returned, Some("zed.exe"), "returned"));
        harness.desk.idle();

        let saved = harness.desk.inner.shared.books.left_behind_file.try_load_strict().unwrap().unwrap();
        assert_eq!(saved.entries.len(), 1, "explicit placement must retain the shared debt source");
        assert_eq!(saved.entries[0].record, record, "returned_as cannot drop unrepaid app-wide debt");
        assert!(harness.desk.state().placed.is_none());
        assert_eq!(harness.windows.frame_of(returned), Some(frame));
        harness.windows.set_zoom_ok(true);
        harness.desk.check_returns();
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), -2, "normal return scanning retries the debt once");
        harness.desk.pull(window(returned, Some("zed.exe"), "returned"));
        harness.desk.idle();
        assert_eq!(harness.desk.placed_window_key(), Some(returned), "placement can resume after app-wide repayment");
    }

    #[test]
    fn failed_left_behind_handoff_keeps_vanished_placement_for_retry() {
        let harness = Harness::new();
        let key = WindowKey::new(70, 0x700);
        harness.windows.insert(key, Rect::new(100.0, 100.0, 800.0, 600.0));
        ready_screen(&harness);
        harness.desk.pull(window(key, Some("notepad.exe"), "notes"));
        harness.desk.idle();
        harness.windows.remove(key);
        let destination = harness.paths.left_behind_file();
        std::fs::create_dir(&destination).expect("block destination");

        harness.desk.verify_placement();
        harness.desk.idle();
        assert!(harness.paths.phone_record_file().is_file());
        assert!(harness.desk.state().placed.is_some());
        assert_eq!(harness.desk.state().notice, Some(DeskNotice::RecordUnwritable));

        std::fs::remove_dir(&destination).expect("unblock destination");
        harness.desk.verify_placement();
        harness.desk.idle();
        assert!(harness.desk.state().placed.is_none());
        assert!(!harness.paths.phone_record_file().exists());
        assert_eq!(harness.desk.left_behind_len(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn deny_delete_does_not_duplicate_handoff_or_zoom() {
        use std::os::windows::fs::OpenOptionsExt;

        let harness = Harness::new();
        let mut record = left_behind_entry(now_ms()).record;
        record.window = WindowKey::new(456, 0x1);
        record.app_id = Some("zed.exe".into());
        record.zoom = 2;
        let other = WindowKey::new(456, 0x2);
        harness.windows.insert_window(
            window(other, Some("zed.exe"), "other"),
            Rect::new(1.0, 2.0, 600.0, 500.0),
        );
        let path = harness.paths.phone_record_file();
        let ledger = RestoreRecordStore::<PhoneRecord>::new(&path);
        ledger.record(&record).expect("source record");
        let guard = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0x1 | 0x2)
            .open(&path)
            .expect("deny delete");
        assert_eq!(std::fs::remove_file(&path).unwrap_err().raw_os_error(), Some(32));

        harness.desk.recover();
        harness.desk.check_returns();
        harness.desk.recover();
        harness.desk.idle();

        assert_eq!(harness.windows.zoom_delta_total(), 0, "源记录未结算时不能偿还字号");
        assert_eq!(ledger.pending(), Some(record.clone()));
        let saved = harness.desk.inner.shared.books.left_behind_file.load_or_quarantine().expect("saved");
        assert_eq!(saved.entries.len(), 1, "重试交接不能追加相同记录");
        assert_eq!(saved.entries[0].record, record);
        assert_eq!(harness.desk.state().notice, Some(DeskNotice::RecordUnwritable));

        drop(guard);
        harness.desk.recover();
        harness.desk.check_returns();
        harness.desk.idle();
        harness.desk.recover();
        harness.desk.check_returns();
        harness.desk.idle();

        assert_eq!(harness.windows.zoom_delta_total(), -2, "解锁后只偿还一次");
        assert!(ledger.pending().is_none());
        let saved = harness.desk.inner.shared.books.left_behind_file.load_or_quarantine().expect("saved");
        assert_eq!(saved.entries.len(), 1);
        assert_eq!(saved.entries[0].record.zoom, 0);
    }

    #[test]
    fn reloaded_unsettled_handoff_blocks_automatic_consumption_until_recovered() {
        let harness = Harness::new();
        let mut record = left_behind_entry(now_ms()).record;
        record.window = WindowKey::new(456, 0x1);
        record.app_id = Some("zed.exe".into());
        record.zoom = 2;
        let other = WindowKey::new(456, 0x2);
        harness.windows.insert_window(
            window(other, Some("zed.exe"), "other"),
            Rect::new(1.0, 2.0, 600.0, 500.0),
        );
        let ledger = RestoreRecordStore::<PhoneRecord>::new(harness.paths.phone_record_file());
        ledger.record(&record).expect("source record");
        seed_left_behind(&harness, vec![LeftBehindEntry::new(record.clone(), now_ms())]);
        let reloaded = Desk::new(
            harness.displays.clone(),
            harness.windows.clone(),
            harness.apps.clone(),
            &harness.paths,
            DeskOptions::default(),
        );

        reloaded.check_returns();
        reloaded.idle();
        assert_eq!(harness.windows.zoom_delta_total(), 0, "重载后也必须先完成源交接");
        assert_eq!(reloaded.left_behind_len(), 1);
        assert_eq!(ledger.pending(), Some(record));

        reloaded.recover();
        reloaded.check_returns();
        reloaded.idle();
        assert_eq!(harness.windows.zoom_delta_total(), -2);
        assert!(ledger.pending().is_none());
        let saved = reloaded.inner.shared.books.left_behind_file.load_or_quarantine().expect("saved");
        assert_eq!(saved.entries.len(), 1);
        assert_eq!(saved.entries[0].record.zoom, 0);
    }

    #[cfg(windows)]
    #[test]
    fn unreadable_source_blocks_automatic_zoom_repayment() {
        use std::os::windows::fs::OpenOptionsExt;

        let harness = Harness::new();
        let mut record = left_behind_entry(now_ms()).record;
        record.window = WindowKey::new(456, 0x1);
        record.app_id = Some("zed.exe".into());
        record.zoom = 2;
        let other = WindowKey::new(456, 0x2);
        harness.windows.insert_window(
            window(other, Some("zed.exe"), "other"),
            Rect::new(1.0, 2.0, 600.0, 500.0),
        );
        seed_left_behind(&harness, vec![LeftBehindEntry::new(record, now_ms())]);
        let path = harness.paths.phone_record_file();
        let ledger = RestoreRecordStore::<PhoneRecord>::new(&path);
        ledger.record(&PhoneRecord::default()).expect("unrelated source record");
        let guard = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0x2 | 0x4)
            .open(&path)
            .expect("deny read");
        assert_eq!(std::fs::read(&path).unwrap_err().raw_os_error(), Some(32));

        harness.desk.check_returns();
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), 0);
        assert_eq!(harness.desk.state().notice, Some(DeskNotice::RecordUnwritable));

        drop(guard);
        harness.desk.check_returns();
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), -2);
        assert!(ledger.pending().is_some(), "无关正常记录不能阻止自动偿还");
    }

    #[test]
    fn unrelated_pending_record_does_not_block_returned_window() {
        let harness = Harness::new();
        let mut record = left_behind_entry(now_ms()).record;
        record.window = WindowKey::new(456, 0x1);
        record.original = Rect::new(100.0, 200.0, 800.0, 600.0);
        let returned = WindowKey::new(789, 0x2);
        harness.windows.insert_window(
            window(returned, Some("Code.exe"), "returned"),
            record.filled.expect("filled"),
        );
        harness.apps.set_pids("Code.exe", vec![returned.pid]);
        seed_left_behind(&harness, vec![LeftBehindEntry::new(record.clone(), now_ms())]);
        let pending = PhoneRecord { window: WindowKey::new(11, 0x3), ..PhoneRecord::default() };
        let ledger = RestoreRecordStore::<PhoneRecord>::new(harness.paths.phone_record_file());
        ledger.record(&pending).expect("unrelated source record");

        harness.desk.check_returns();
        harness.desk.idle();

        assert_eq!(harness.desk.left_behind_len(), 0);
        assert_eq!(harness.windows.frame_of(returned), Some(record.original));
        assert_eq!(ledger.pending(), Some(pending));
    }

    #[test]
    fn unsettled_handoff_blocks_returned_window_until_recovered() {
        let harness = Harness::new();
        let mut record = left_behind_entry(now_ms()).record;
        record.window = WindowKey::new(456, 0x1);
        record.original = Rect::new(100.0, 200.0, 800.0, 600.0);
        let filled = record.filled.expect("filled");
        let returned = WindowKey::new(789, 0x2);
        harness.windows.insert_window(window(returned, Some("Code.exe"), "returned"), filled);
        harness.apps.set_pids("Code.exe", vec![returned.pid]);
        seed_left_behind(&harness, vec![LeftBehindEntry::new(record.clone(), now_ms())]);
        let ledger = RestoreRecordStore::<PhoneRecord>::new(harness.paths.phone_record_file());
        ledger.record(&record).expect("unsettled source record");

        harness.desk.check_returns();
        harness.desk.idle();
        assert_eq!(harness.desk.left_behind_len(), 1);
        assert_eq!(harness.windows.frame_of(returned), Some(filled));
        assert_eq!(ledger.pending(), Some(record.clone()));

        harness.desk.recover();
        harness.desk.check_returns();
        harness.desk.idle();
        assert_eq!(harness.desk.left_behind_len(), 0);
        assert_eq!(harness.windows.frame_of(returned), Some(record.original));
        assert!(ledger.pending().is_none());
    }

    #[cfg(windows)]
    #[test]
    fn deny_delete_keeps_a_restored_live_placement_pending() {
        use std::os::windows::fs::OpenOptionsExt;

        let harness = Harness::new();
        ready_screen(&harness);
        let key = WindowKey::new(456, 0x1);
        let original = Rect::new(100.0, 200.0, 800.0, 600.0);
        harness.windows.insert(key, original);
        harness.desk.pull(window(key, Some("notepad.exe"), "notes"));
        harness.desk.idle();
        let path = harness.paths.phone_record_file();
        let ledger = RestoreRecordStore::<PhoneRecord>::new(&path);
        assert_eq!(ledger.pending().expect("pending record").zoom, 0);
        let guard = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0x1 | 0x2)
            .open(&path)
            .expect("deny delete");

        harness.desk.put_back();
        harness.desk.idle();
        assert!(harness.desk.state().placed.is_some(), "删源失败不能清掉重试状态");
        assert_eq!(harness.desk.state().notice, Some(DeskNotice::RecordUnwritable));
        assert!(ledger.pending().is_some());
        assert_eq!(harness.windows.frame_of(key), Some(original));

        drop(guard);
        harness.desk.put_back();
        harness.desk.idle();
        assert!(harness.desk.state().placed.is_none());
        assert!(ledger.pending().is_none());
        assert_eq!(harness.windows.zoom_delta_total(), 0);
    }

    #[cfg(windows)]
    #[test]
    fn deny_delete_does_not_repeat_live_window_zoom_repayment() {
        use std::os::windows::fs::OpenOptionsExt;

        let harness = Harness::new();
        let record = PhoneRecord {
            window: WindowKey::new(456, 0x1),
            original: Rect::new(100.0, 200.0, 800.0, 600.0),
            zoom: 2,
            ..PhoneRecord::default()
        };
        harness.windows.insert(record.window, Rect::new(1.0, 2.0, 540.0, 950.0));
        let path = harness.paths.phone_record_file();
        let ledger = RestoreRecordStore::<PhoneRecord>::new(&path);
        ledger.record(&record).expect("source record");
        let guard = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0x1 | 0x2)
            .open(&path)
            .expect("deny delete and replacement");

        harness.desk.recover();
        harness.desk.recover();
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), 0, "记录不可更新时不得先偿还字号");
        assert_eq!(ledger.pending(), Some(record.clone()));
        assert_eq!(harness.desk.state().notice, Some(DeskNotice::RecordUnwritable));

        drop(guard);
        harness.desk.recover();
        harness.desk.recover();
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), -2);
        assert_eq!(harness.windows.frame_of(record.window), Some(record.original));
        assert!(ledger.pending().is_none());
    }

    #[test]
    fn failed_zoom_repayment_preserves_the_debt_for_retry() {
        let harness = Harness::new();
        let record = PhoneRecord {
            window: WindowKey::new(456, 0x1),
            original: Rect::new(100.0, 200.0, 800.0, 600.0),
            zoom: 2,
            ..PhoneRecord::default()
        };
        harness.windows.insert(record.window, Rect::new(1.0, 2.0, 540.0, 950.0));
        let ledger = RestoreRecordStore::<PhoneRecord>::new(harness.paths.phone_record_file());
        ledger.record(&record).expect("source record");
        harness.windows.set_zoom_ok(false);

        harness.desk.recover();
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), 0);
        assert_eq!(ledger.pending(), Some(record.clone()));

        harness.windows.set_zoom_ok(true);
        harness.desk.recover();
        harness.desk.recover();
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), -2);
        assert!(ledger.pending().is_none());
    }

    #[test]
    fn zoom_intent_is_durable_before_native_input() {
        let harness = Harness::new();
        let record = PhoneRecord { window: WindowKey::new(456, 1), zoom: 2,
            original: Rect::new(100.0, 200.0, 800.0, 600.0), ..PhoneRecord::default() };
        harness.windows.insert(record.window, record.original);
        RestoreRecordStore::new(harness.paths.phone_record_file()).record(&record).unwrap();
        let path = harness.paths.data_dir().join("zoom-operation.json");
        let observed = Arc::new(AtomicBool::new(false));
        let observed_input = observed.clone();
        harness.windows.on_zoom(move |_, _| {
            observed_input.store(std::fs::read(&path).is_ok(), Ordering::SeqCst);
        });
        harness.desk.recover();
        harness.desk.idle();
        assert!(observed.load(Ordering::SeqCst), "native input needs a durable recovery intent");
    }

    #[test]
    fn malformed_zoom_intent_blocks_recovery_without_quarantining() {
        let harness = Harness::new();
        let record = PhoneRecord { window: WindowKey::new(456, 1), zoom: 2,
            original: Rect::new(100.0, 200.0, 800.0, 600.0), ..PhoneRecord::default() };
        harness.windows.insert(record.window, record.original);
        let ledger = RestoreRecordStore::new(harness.paths.phone_record_file());
        ledger.record(&record).unwrap();
        let path = harness.paths.data_dir().join("zoom-operation.json");
        std::fs::write(&path, b"{interrupted").unwrap();
        harness.desk.recover();
        harness.desk.check_returns();
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), 0);
        assert_eq!(ledger.pending(), Some(record));
        assert_eq!(std::fs::read(&path).unwrap(), b"{interrupted");
    }

    #[test]
    fn partial_zoom_requires_explicit_manual_resolution_and_is_never_replayed() {
        let harness = Harness::new();
        let record = PhoneRecord { window: WindowKey::new(456, 1), app: "Editor".into(), zoom: 2,
            original: Rect::new(100.0, 200.0, 800.0, 600.0), ..PhoneRecord::default() };
        harness.windows.insert(record.window, record.original);
        let ledger = RestoreRecordStore::new(harness.paths.phone_record_file());
        ledger.record(&record).unwrap();
        harness.windows.set_zoom_uncertain(true);
        harness.desk.recover();
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), -1);
        let journal = &harness.desk.inner.shared.books.zoom_operation;
        assert_eq!(journal.try_load_strict().unwrap().unwrap().result, ZoomResult::Pending);
        harness.windows.set_zoom_uncertain(false);
        harness.desk.dismiss_notice();
        harness.desk.recover();
        harness.desk.check_returns();
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), -1);
        assert_eq!(harness.desk.state().notice, Some(DeskNotice::ZoomUncertain { app: "Editor".into() }));
        harness.desk.confirm_manual_zoom_reset();
        harness.desk.idle();
        assert!(journal.try_load_strict().unwrap().is_none());
        assert_eq!(ledger.pending().unwrap().zoom, 0);
        harness.desk.recover();
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), -1, "confirmation sends no keys");
        assert!(ledger.pending().is_none());
    }

    #[test]
    fn uncertain_zoom_keeps_source_intact_during_refill() {
        let harness = Harness::new();
        let key = WindowKey::new(458, 0x458);
        harness.windows.insert(key, Rect::new(100.0, 100.0, 800.0, 600.0));
        ready_screen(&harness);
        harness.desk.pull(window(key, Some("Code.exe"), "refill.rs"));
        harness.desk.idle();
        harness.windows.set_zoom_uncertain(true);
        harness.desk.zoom(1);
        harness.desk.idle();
        let ledger = RestoreRecordStore::new(harness.paths.phone_record_file());
        let pending: PhoneRecord = ledger.pending().unwrap();
        let journal = &harness.desk.inner.shared.books.zoom_operation;
        assert_eq!(journal.try_load_strict().unwrap().unwrap().result, ZoomResult::Pending);

        let moved = Rect::new(100.0, 100.0, 900.0, 700.0);
        harness.windows.insert(key, moved);
        harness.windows.set_min_logical_width(700.0);
        let moves = harness.windows.move_calls().len();
        harness.desk.inner.slot.run(|core: &mut DeskCore| core.refill("主动恢复布局"));
        harness.desk.idle();

        assert_eq!(ledger.pending(), Some(pending), "refill cannot overwrite a pending zoom source");
        assert_eq!(harness.windows.move_calls().len(), moves);
        assert_eq!(harness.windows.frame_of(key), Some(moved));
        harness.desk.confirm_manual_zoom_reset();
        harness.desk.idle();
        assert!(journal.try_load_strict().unwrap().is_none(), "the preserved source must still be confirmable");
        assert_eq!(ledger.pending().unwrap().zoom, 0);
        assert_eq!(harness.windows.zoom_delta_total(), 3, "confirmation cannot send more keys");
    }

    #[test]
    fn uncertain_zoom_keeps_source_intact_during_reshape() {
        let harness = Harness::new();
        let key = WindowKey::new(459, 0x459);
        harness.windows.insert(key, Rect::new(100.0, 100.0, 800.0, 600.0));
        ready_screen(&harness);
        harness.desk.pull(window(key, Some("Code.exe"), "reshape.rs"));
        harness.desk.idle();
        harness.windows.set_zoom_uncertain(true);
        harness.desk.zoom(1);
        harness.desk.idle();
        let ledger = RestoreRecordStore::new(harness.paths.phone_record_file());
        let pending: PhoneRecord = ledger.pending().unwrap();
        let journal = &harness.desk.inner.shared.books.zoom_operation;
        let frame = harness.windows.frame_of(key);
        let reshapes = harness.displays.reshape_calls();

        let fit = ScreenFit::new(1.2);
        harness.desk.set_fit(fit.clone());
        harness.desk.idle();

        assert_eq!(ledger.pending(), Some(pending), "layout changes cannot replace a pending zoom source");
        assert_eq!(harness.displays.reshape_calls(), reshapes);
        assert_eq!(harness.windows.frame_of(key), frame);
        harness.windows.set_zoom_uncertain(false);
        harness.desk.confirm_manual_zoom_reset();
        harness.desk.retry_resolution();
        harness.desk.idle();
        assert!(journal.try_load_strict().unwrap().is_none());
        assert_eq!(harness.displays.fit_of(1001), Some(fit), "explicit Apply can resume after confirmation");
        assert_eq!(harness.windows.zoom_delta_total(), 3, "confirmation and layout retry send no keys");
    }

    #[test]
    fn crash_left_zoom_intent_preserves_source_and_refuses_mismatched_confirmation() {
        let harness = Harness::new();
        let before = PhoneRecord { window: WindowKey::new(456, 1), app: "Editor".into(), zoom: 2,
            ..PhoneRecord::default() };
        let mut after = before.clone();
        after.zoom = 0;
        let operation = ZoomOperation { source: ZoomSource::Screen(harness.desk.inner.shared.screen_id.clone()),
            before: before.clone(), after, target: before.window, result: ZoomResult::Pending };
        let ledger = RestoreRecordStore::new(harness.paths.phone_record_file());
        let unrelated = PhoneRecord { zoom: 4, ..before.clone() };
        ledger.record(&unrelated).unwrap();
        let journal = &harness.desk.inner.shared.books.zoom_operation;
        journal.save(&operation).unwrap();
        harness.desk.confirm_manual_zoom_reset();
        harness.desk.recover();
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), 0);
        assert_eq!(ledger.pending(), Some(unrelated));
        assert!(journal.try_load_strict().unwrap().is_some());
    }

    #[test]
    fn shared_zoom_crash_confirmation_keeps_restore_geometry_and_other_debts() {
        let harness = Harness::new();
        let before = PhoneRecord { window: WindowKey::new(456, 1), app: "Editor".into(), zoom: 2,
            original: Rect::new(10.0, 20.0, 800.0, 600.0), filled: Some(Rect::new(0.0, 0.0, 540.0, 950.0)),
            ..PhoneRecord::default() };
        let other = PhoneRecord { window: WindowKey::new(457, 2), zoom: 4, ..before.clone() };
        seed_left_behind(&harness, vec![LeftBehindEntry::new(before.clone(), now_ms()), LeftBehindEntry::new(other.clone(), now_ms())]);
        let mut after = before.clone(); after.zoom = 0;
        let operation = ZoomOperation { source: ZoomSource::Shared, before: before.clone(), after: after.clone(),
            target: WindowKey::new(456, 3), result: ZoomResult::Pending };
        let books = &harness.desk.inner.shared.books;
        books.zoom_operation.save(&operation).unwrap();
        harness.desk.confirm_manual_zoom_reset();
        harness.desk.idle();
        let saved = books.left_behind_file.try_load_strict().unwrap().unwrap();
        assert_eq!(saved.entries[0].record, after);
        assert_eq!(saved.entries[1].record, other);
        assert!(books.zoom_operation.try_load_strict().unwrap().is_none());
        assert_eq!(harness.windows.zoom_delta_total(), 0);
    }

    #[cfg(windows)]
    #[test]
    fn manual_zoom_confirmation_retries_after_locked_journal_delete_without_more_input() {
        use std::os::windows::fs::OpenOptionsExt;
        let harness = Harness::new();
        let before = PhoneRecord { window: WindowKey::new(456, 1), zoom: 2, ..PhoneRecord::default() };
        let mut after = before.clone(); after.zoom = 0;
        let operation = ZoomOperation { source: ZoomSource::Screen(harness.desk.inner.shared.screen_id.clone()),
            before: before.clone(), after: after.clone(), target: before.window, result: ZoomResult::Pending };
        let ledger = RestoreRecordStore::new(harness.paths.phone_record_file());
        ledger.record(&before).unwrap();
        let journal = &harness.desk.inner.shared.books.zoom_operation;
        journal.save(&operation).unwrap();
        let guard = std::fs::OpenOptions::new().read(true).share_mode(0x1 | 0x2).open(journal.path()).unwrap();
        harness.desk.confirm_manual_zoom_reset();
        harness.desk.recover();
        harness.desk.idle();
        assert_eq!(ledger.pending(), Some(after.clone()));
        assert!(journal.try_load_strict().unwrap().is_some());
        assert_eq!(harness.windows.zoom_delta_total(), 0);
        drop(guard);
        harness.desk.confirm_manual_zoom_reset();
        harness.desk.idle();
        assert!(journal.try_load_strict().unwrap().is_none());
        assert_eq!(ledger.pending(), Some(after));
        assert_eq!(harness.windows.zoom_delta_total(), 0);
    }

    #[test]
    fn zoom_intent_write_failure_prevents_native_input_and_preserves_debt() {
        let harness = Harness::new();
        let before = PhoneRecord { window: WindowKey::new(456, 1), zoom: 2, ..PhoneRecord::default() };
        harness.windows.insert(before.window, Rect::new(1.0, 2.0, 800.0, 600.0));
        let ledger = RestoreRecordStore::new(harness.paths.phone_record_file());
        ledger.record(&before).unwrap();
        std::fs::create_dir(harness.desk.inner.shared.books.zoom_operation.path()).unwrap();
        harness.desk.recover();
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), 0);
        assert_eq!(ledger.pending(), Some(before));
    }

    #[cfg(windows)]
    #[test]
    fn failed_zoom_and_locked_rollback_keep_recovery_debt() {
        use std::os::windows::fs::OpenOptionsExt;

        let harness = Harness::new();
        let record = PhoneRecord {
            window: WindowKey::new(456, 0x1),
            original: Rect::new(100.0, 200.0, 800.0, 600.0),
            zoom: 2,
            ..PhoneRecord::default()
        };
        harness.windows.insert(record.window, Rect::new(1.0, 2.0, 540.0, 950.0));
        let path = harness.paths.phone_record_file();
        let ledger = RestoreRecordStore::<PhoneRecord>::new(&path);
        ledger.record(&record).expect("source record");
        let guard = Arc::new(Mutex::new(None));
        let lock = Arc::clone(&guard);
        harness.windows.on_zoom(move |_, _| {
            let mut held = lock.lock().expect("lock slot");
            if held.is_none() {
                *held = Some(std::fs::OpenOptions::new().read(true).share_mode(0x1 | 0x2)
                    .open(&path).expect("lock after reservation"));
            }
        });
        harness.windows.set_zoom_ok(false);

        harness.desk.recover();
        harness.desk.recover();
        harness.desk.check_returns();
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), 0);
        assert_eq!(ledger.pending().expect("reserved source").zoom, 0);
        assert_eq!(harness.desk.state().notice, Some(DeskNotice::RecordUnwritable));

        guard.lock().expect("lock slot").take();
        harness.windows.on_zoom(|_, _| {});
        harness.windows.set_zoom_ok(true);
        harness.desk.recover();
        harness.desk.recover();
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), -2, "回滚落盘失败不能丢掉待偿还字号");
        assert!(ledger.pending().is_none());
    }

    #[cfg(windows)]
    #[test]
    fn new_placement_flushes_failed_zoom_rollback_before_replacing_source() {
        use std::os::windows::fs::OpenOptionsExt;

        let harness = Harness::new();
        ready_screen(&harness);
        let record = PhoneRecord {
            window: WindowKey::new(456, 0x1),
            original: Rect::new(100.0, 200.0, 800.0, 600.0),
            zoom: 2,
            ..PhoneRecord::default()
        };
        harness.windows.insert(record.window, Rect::new(1.0, 2.0, 540.0, 950.0));
        let next = WindowKey::new(457, 0x2);
        harness.windows.insert(next, Rect::new(30.0, 40.0, 800.0, 600.0));
        let path = harness.paths.phone_record_file();
        let ledger = RestoreRecordStore::<PhoneRecord>::new(&path);
        ledger.record(&record).expect("source record");
        let guard = Arc::new(Mutex::new(None));
        let lock = Arc::clone(&guard);
        harness.windows.on_zoom(move |_, _| {
            let mut held = lock.lock().expect("lock slot");
            if held.is_none() {
                *held = Some(std::fs::OpenOptions::new().read(true).share_mode(0x1 | 0x2)
                    .open(&path).expect("lock after reservation"));
            }
        });
        harness.windows.set_zoom_ok(false);
        harness.desk.recover();
        harness.desk.pull(window(next, Some("Code.exe"), "next"));
        harness.desk.idle();
        assert!(harness.desk.state().placed.is_none(), "回滚记录未写回时不能换新窗口");
        assert_eq!(ledger.pending().expect("reserved source").window, record.window);

        guard.lock().expect("lock slot").take();
        harness.windows.on_zoom(|_, _| {});
        harness.windows.set_zoom_ok(true);
        harness.desk.check_returns();
        harness.desk.pull(window(next, Some("Code.exe"), "next"));
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), 0, "先偿还旧债 2 级，再放大新窗口 2 级");
        assert_eq!(ledger.pending().expect("new source").window, next);
        harness.desk.put_back();
        harness.desk.recover();
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), -2, "旧影子不能带进新窗口");
        assert!(ledger.pending().is_none());
    }

    #[cfg(windows)]
    #[test]
    fn live_zoom_rollback_cannot_overwrite_newer_debt_after_unlock() {
        use std::os::windows::fs::OpenOptionsExt;

        for repayment in [false, true] {
            let harness = Harness::new();
            ready_screen(&harness);
            let key = WindowKey::new(456, 0x1);
            harness.windows.insert(key, Rect::new(100.0, 200.0, 800.0, 600.0));
            harness.desk.pull(window(key, Some("Code.exe"), "live debt"));
            harness.desk.idle();
            assert_eq!(harness.windows.zoom_delta_total(), 2);
            let path = harness.paths.phone_record_file();
            let ledger = RestoreRecordStore::<PhoneRecord>::new(&path);
            let guard = Arc::new(Mutex::new(None));
            let lock = Arc::clone(&guard);
            harness.windows.on_zoom(move |_, _| {
                let mut held = lock.lock().expect("lock slot");
                if held.is_none() {
                    *held = Some(std::fs::OpenOptions::new().read(true).share_mode(0x1 | 0x2)
                        .open(&path).expect("lock after reservation"));
                }
            });
            harness.windows.set_zoom_ok(false);
            if repayment {
                harness.desk.put_back();
            } else {
                harness.desk.zoom(1);
            }
            harness.desk.idle();
            assert_eq!(ledger.pending().expect("reserved debt").zoom, if repayment { 0 } else { 3 });
            harness.desk.zoom(1);
            harness.desk.check_returns();
            harness.desk.put_back();
            harness.desk.idle();
            assert_eq!(harness.windows.zoom_delta_total(), 2, "锁内不得继续改变字号");
            assert_eq!(harness.desk.state().placed.expect("retain live placement").zoom, 2);

            guard.lock().expect("lock slot").take();
            harness.windows.on_zoom(|_, _| {});
            harness.windows.set_zoom_ok(true);
            harness.desk.zoom(1);
            harness.desk.idle();
            assert_eq!(ledger.pending().expect("newer debt").zoom, 3);
            harness.desk.put_back();
            harness.desk.recover();
            harness.desk.idle();
            assert_eq!(harness.windows.zoom_delta_total(), 0);
            assert!(ledger.pending().is_none(), "成功结算后不能复活旧回滚记录");
        }
    }

    #[test]
    fn pulling_the_placed_window_again_just_reveals_it() {
        let harness = Harness::new();
        let key = WindowKey::new(42, 0x100);
        harness.windows.insert(key, Rect::new(100.0, 100.0, 1500.0, 700.0));
        ready_screen(&harness);

        harness.desk.pull(window(key, Some("Code.exe"), "README.md"));
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), 2);

        // 从资源库回到窗口时再"放"一次：只回到窗口，不重复调字号。
        harness.desk.pull(window(key, Some("Code.exe"), "README.md"));
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), 2);
        assert!(harness.desk.state().placed.is_some());
        assert!(!harness.desk.state().list_visible);
    }

    #[test]
    fn zoom_button_clamps_to_book_limits_and_ignores_unzoomable_apps() {
        let harness = Harness::new();
        let key = WindowKey::new(42, 0x100);
        harness.windows.insert(key, Rect::new(100.0, 100.0, 540.0, 700.0));
        ready_screen(&harness);
        harness.desk.pull(window(key, Some("Code.exe"), "README.md"));
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), 2);

        // 一次按到底：2 级 → -4 级（下限），delta = -6。
        harness.desk.zoom(-10);
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), 2 - 6);
        assert_eq!(harness.desk.state().placed.as_ref().map(|p| p.zoom), Some(zoom::MIN_STEPS));

        // 已经在下限，再按不产生新的字号变化。
        harness.desk.zoom(-10);
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), 2 - 6);
    }

    #[test]
    fn zoom_button_does_nothing_for_apps_without_zoom_support() {
        let harness = Harness::new();
        let key = WindowKey::new(43, 0x101);
        harness.windows.insert(key, Rect::new(100.0, 100.0, 540.0, 700.0));
        ready_screen(&harness);
        harness.desk.pull(window(key, Some("notepad.exe"), "notes.txt"));
        harness.desk.idle();

        harness.desk.zoom(1);
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), 0);
    }

    #[test]
    fn put_back_restores_full_screen_state() {
        let harness = Harness::new();
        let key = WindowKey::new(44, 0x102);
        harness.windows.insert(key, Rect::new(100.0, 100.0, 1500.0, 900.0));
        harness.windows.mark_full_screen(key);
        ready_screen(&harness);

        harness.desk.pull(window(key, Some("Code.exe"), "README.md"));
        harness.desk.idle();
        // 上屏前要退出最大化。
        assert!(
            harness.windows.full_screen_calls().contains(&(key, false)),
            "上屏前应退出最大化，实际 {:?}",
            harness.windows.full_screen_calls()
        );

        harness.desk.put_back();
        harness.desk.idle();
        assert!(
            harness.windows.full_screen_calls().contains(&(key, true)),
            "放回时应恢复最大化，实际 {:?}",
            harness.windows.full_screen_calls()
        );
    }

    #[test]
    fn failed_reshape_can_reapply_the_same_requested_fit() {
        let harness = Harness::new();
        ready_screen(&harness);
        let old_fit = harness.displays.fit_of(1001);
        let requested = ScreenFit::new(1.2);
        harness.displays.fail_reshapes(1);
        harness.desk.set_fit(requested.clone());
        harness.desk.idle();
        assert_eq!(harness.desk.state().notice, Some(DeskNotice::ReshapeFailed));
        assert_eq!(harness.displays.fit_of(1001), old_fit);
        assert_eq!(harness.displays.reshape_calls(), 1);

        harness.desk.dismiss_notice();
        harness.desk.retry_resolution();
        harness.desk.idle();
        assert_eq!(harness.displays.reshape_calls(), 2);
        assert_eq!(harness.desk.state().notice, Some(DeskNotice::Reshaped));
        assert_eq!(harness.displays.fit_of(1001), Some(requested));
    }

    #[test]
    fn offline_reshape_failure_restores_window_and_rebuilds_screen() {
        let harness = Harness::new();
        ready_screen(&harness);
        let key = WindowKey::new(991, 0xa991);
        let original = Rect::new(100.0, 100.0, 800.0, 600.0);
        harness.windows.insert(key, original);
        harness.desk.pull(window(key, Some("Code.exe"), "offline reshape"));
        harness.desk.idle();

        harness.displays.bring_offline();
        let requested = ScreenFit::new(1.2);
        harness.desk.set_fit(requested.clone());
        harness.desk.idle();

        assert_eq!(harness.displays.retire_calls(), 1);
        assert_eq!(harness.displays.create_calls(), 2);
        assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Ready);
        assert_eq!(harness.displays.fit_of(1001), Some(requested));
        assert!(harness.desk.state().placed.is_none());
        assert_eq!(harness.windows.frame_of(key), Some(original));
    }

    #[test]
    fn offline_reshape_failure_can_apply_again_after_backoff_exhaustion() {
        let harness = Harness::new();
        ready_screen(&harness);
        harness.displays.bring_offline();
        harness.displays.fail_creates(3);
        let requested = ScreenFit::new(1.2);
        harness.desk.set_fit(requested.clone());
        harness.desk.idle();
        assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Failed);
        assert!(harness.desk.state().display_id.is_none());
        assert!(harness.desk.state().screen_retry_exhausted);
        assert_eq!(harness.displays.create_calls(), 4);

        harness.desk.update_wish(
            harness.desk.screen_name(),
            requested.clone(),
            harness.desk.behavior(),
        );
        harness.desk.idle();
        assert_eq!(
            harness.displays.create_calls(),
            4,
            "reapplying the wish must not retry"
        );

        harness.desk.retry_resolution();
        harness.desk.idle();
        assert_eq!(harness.displays.create_calls(), 5);
        assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Ready);
        assert_eq!(harness.displays.fit_of(1001), Some(requested));
    }

    #[test]
    fn set_fit_reshapes_the_existing_screen() {
        let harness = Harness::new();
        ready_screen(&harness);

        let narrow = ScreenFit::new(1.2);
        harness.desk.set_fit(narrow.clone());
        harness.desk.idle();

        assert_eq!(harness.displays.fit_of(1001), Some(narrow), "屏幕比例应改成新的");
        assert_eq!(harness.desk.state().notice, Some(DeskNotice::Reshaped));
        assert_eq!(harness.desk.fit(), ScreenFit::new(1.2));
        assert!(harness.desk.state().work.is_none(), "改完比例要清掉进行中的动作");
    }

    #[test]
    fn dismiss_puts_the_window_back_and_turns_the_screen_off() {
        let harness = Harness::new();
        let key = WindowKey::new(45, 0x103);
        let original = Rect::new(10.0, 20.0, 900.0, 600.0);
        harness.windows.insert(key, original);
        ready_screen(&harness);
        harness.desk.pull(window(key, Some("Code.exe"), "README.md"));
        harness.desk.idle();

        harness.desk.dismiss_screen();
        harness.desk.idle();

        let state = harness.desk.state();
        assert_eq!(state.screen_phase, PhoneScreenPhase::Off);
        assert!(state.dismissed, "这次远程不再加手机屏");
        assert!(state.placed.is_none());
        assert_eq!(harness.windows.frame_of(key), Some(original));
        assert!(!harness.paths.phone_record_file().exists());
    }

    #[test]
    fn reenter_after_dismiss_rebuilds_the_screen_in_the_same_episode() {
        let harness = Harness::new();
        ready_screen(&harness);
        assert!(harness.desk.state().display_id.is_some());

        harness.desk.dismiss_screen();
        harness.desk.idle();
        assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Off);
        assert!(harness.desk.state().dismissed);

        // 同一次远程里点「重新进入手机屏」：清 dismissed 并立刻重新建屏。
        harness.desk.reenter();
        harness.desk.idle();

        let state = harness.desk.state();
        assert!(!state.dismissed, "重新进入后要清掉标记");
        assert_eq!(state.screen_phase, PhoneScreenPhase::Ready);
        assert!(state.display_id.is_some(), "应该重新建了一块屏");
    }

    #[test]
    fn reentry_and_retained_session_reset_observe_a_queued_dismissal() {
        for reenter in [true, false] {
            let harness = Harness::new();
            ready_screen(&harness);
            let (release, wait) = std::sync::mpsc::channel();
            harness.desk.inner.slot.run(move |_| {
                wait.recv_timeout(Duration::from_secs(3)).expect("release the desk lane");
            });

            harness.desk.dismiss_screen();
            if reenter {
                harness.desk.reenter_screen();
            } else {
                harness.desk.reset_retained_screen_session(true);
            }
            assert!(!harness.desk.state().dismissed, "dismiss is still queued");
            release.send(()).unwrap();
            harness.desk.idle();

            assert!(!harness.desk.state().dismissed);
            assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Ready);
            assert_eq!(harness.displays.create_calls(), 2);
        }
    }

    #[test]
    fn retained_screen_session_reset_ignores_a_stale_watch_placement() {
        let harness = Harness::new();
        ready_screen(&harness);
        let display = harness.desk.state().display_id;
        let key = WindowKey::new(45, 0x103);
        let original = Rect::new(10.0, 20.0, 900.0, 600.0);
        harness.windows.insert(key, original);

        let shared = Arc::clone(&harness.desk.inner.shared);
        let token = CancelToken::new();
        let watch = WatchContext {
            shared: Arc::clone(&shared),
            lane: harness.desk.inner.slot.clone(),
            token: token.clone(),
        };
        shared.watches.lock().unwrap().insert(WatchedKey::for_close(key), token.clone());
        harness.desk.reset_retained_screen_session(true);
        watch.place_asking(window(key, Some("Code.exe"), "Save changes?"));
        harness.desk.idle();

        assert!(token.is_cancelled());
        assert_eq!(harness.desk.state().display_id, display);
        assert!(harness.desk.state().placed.is_none());
        assert_eq!(harness.windows.frame_of(key), Some(original));
    }

    #[test]
    fn retained_screen_session_reset_cancels_waiting_for_an_open_window() {
        let harness = Harness::new();
        ready_screen(&harness);
        let display = harness.desk.state().display_id;
        let key = WindowKey::new(44, 0x104);
        let original = Rect::new(10.0, 20.0, 900.0, 600.0);
        let (entered, began) = std::sync::mpsc::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let wait = Mutex::new(wait);
        let windows = Arc::clone(&harness.windows);
        harness.apps.set_new_window_result(true);
        harness.apps.set_on_new_window(move || {
            entered.send(()).unwrap();
            wait.lock().unwrap().recv_timeout(Duration::from_secs(3)).unwrap();
            windows.insert(key, original);
        });

        harness.desk.new_window(running(key.pid, "VS Code", "Code.exe", Vec::new()));
        began.recv_timeout(Duration::from_secs(3)).unwrap();
        harness.desk.reset_retained_screen_session(true);
        release.send(()).unwrap();
        harness.desk.idle();

        assert_eq!(harness.desk.state().display_id, display);
        assert!(harness.desk.state().placed.is_none());
        assert_eq!(harness.windows.frame_of(key), Some(original));
        assert_eq!(harness.windows.zoom_delta_total(), 0);
    }

    #[test]
    fn reenter_without_a_dismissed_screen_is_a_no_op() {
        let harness = Harness::new();
        ready_screen(&harness);
        let id = harness.desk.state().display_id;

        harness.desk.reenter();
        harness.desk.idle();

        assert_eq!(harness.desk.state().display_id, id, "没有 dismissed 就不该动屏");
        assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Ready);
    }

    // ---- 打开 / 退出 / 关闭与 watch 分块 ----

    fn app(name: &str, app_id: &str) -> AppInfo {
        AppInfo {
            app_id: app_id.into(),
            name: name.into(),
            executable_path: None,
            launch_target: None,
            arguments: None,
            working_directory: None,
        }
    }

    fn running(pid: i32, name: &str, app_id: &str, windows: Vec<WindowInfo>) -> RunningApp {
        RunningApp { app: app(name, app_id), pid, windows }
    }

    #[test]
    fn quit_puts_the_window_back_then_reports_the_app_gone() {
        let harness = Harness::new();
        let key = WindowKey::new(60, 0x200);
        let original = Rect::new(20.0, 30.0, 800.0, 600.0);
        harness.windows.insert(key, original);
        ready_screen(&harness);
        harness.desk.pull(window(key, Some("Code.exe"), "a.rs"));
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), 2);

        let info = window(key, Some("Code.exe"), "a.rs");
        harness.desk.quit(running(60, "VS Code", "Code.exe", vec![info]));
        harness.desk.idle();

        assert_eq!(harness.windows.frame_of(key), Some(original), "先放回原位");
        assert_eq!(harness.windows.zoom_delta_total(), 0, "字号也要缩回");
        assert!(harness.desk.state().quitting.is_empty(), "退出后清掉标记");
        assert_eq!(harness.gones(), vec![DeskGone::App { pid: 60 }]);
    }

    #[test]
    fn quit_failure_reports_unresponsive_and_keeps_the_window() {
        let harness = Harness::new();
        let key = WindowKey::new(61, 0x201);
        harness.windows.insert(key, Rect::new(20.0, 30.0, 800.0, 600.0));
        harness.apps.set_quit_result(false);
        ready_screen(&harness);

        harness.desk.quit(running(61, "VS Code", "Code.exe", vec![]));
        harness.desk.idle();

        assert_eq!(
            harness.desk.state().notice,
            Some(DeskNotice::WindowUnresponsive { app: "VS Code".into() })
        );
        assert!(harness.desk.state().quitting.is_empty());
        assert!(harness.gones().is_empty());
        assert!(harness.windows.frame_of(key).is_some());
    }

    #[test]
    fn quit_timeout_shows_a_stalled_notice_that_can_be_dismissed() {
        let harness = Harness::new();
        ready_screen(&harness);
        // 请求退出成功，但进程一直不退。
        harness.apps.set_quit_keeps_running(true);

        harness.desk.quit(running(62, "VS Code", "Code.exe", vec![]));
        harness.desk.idle();

        assert_eq!(
            harness.desk.state().notice,
            Some(DeskNotice::QuitStalled { app: "VS Code".into(), pid: 62 })
        );
        assert!(harness.desk.state().quitting.is_empty());
        assert!(harness.gones().is_empty(), "没退就不该报 Gone");

        harness.desk.dismiss_notice();
        harness.desk.idle();
        assert_eq!(harness.desk.state().notice, None);
    }

    #[test]
    fn close_removes_the_window_and_reports_it_gone() {
        let harness = Harness::new();
        let key = WindowKey::new(63, 0x300);
        let info = window(key, Some("Code.exe"), "a.rs");
        harness.windows.insert_window(info.clone(), Rect::new(5.0, 6.0, 700.0, 500.0));
        ready_screen(&harness);

        harness.desk.close(info);
        harness.desk.idle();

        assert!(harness.windows.frame_of(key).is_none());
        assert_eq!(harness.gones(), vec![DeskGone::Window { key }]);
        assert!(harness.desk.state().closing.is_empty());
    }

    #[test]
    fn close_placed_puts_the_window_back_before_closing() {
        let harness = Harness::new();
        let key = WindowKey::new(64, 0x400);
        let original = Rect::new(7.0, 8.0, 900.0, 600.0);
        harness.windows.insert(key, original);
        ready_screen(&harness);
        harness.desk.pull(window(key, Some("Code.exe"), "a.rs"));
        harness.desk.idle();

        harness.desk.close_placed(key.handle);
        harness.desk.idle();

        assert!(harness.windows.frame_of(key).is_none(), "先归位再关闭");
        assert_eq!(harness.windows.zoom_delta_total(), 0, "字号也缩回");
        assert!(harness.desk.state().list_visible);
        assert_eq!(harness.gones(), vec![DeskGone::Window { key }]);
        assert!(!harness.paths.phone_record_file().exists());
    }

    #[test]
    fn open_waits_for_the_window_then_places_it() {
        let harness = Harness::new();
        let pid = 777;
        let key = WindowKey::new(pid, 0x500);
        harness
            .windows
            .insert_window(window(key, Some("notepad.exe"), "notes.txt"), Rect::new(10.0, 10.0, 800.0, 600.0));
        harness.apps.set_open_result(Some(pid));
        ready_screen(&harness);

        harness.desk.open(app("记事本", "notepad.exe"));
        harness.desk.idle();

        let state = harness.desk.state();
        assert_eq!(state.placed.as_ref().map(|placed| placed.window.key), Some(key));
        assert!(!state.list_visible);
        assert!(state.work.is_none());
    }

    #[test]
    fn open_reuses_an_app_window_after_single_instance_handoff() {
        for launcher_alive in [false, true] {
            let harness = Harness::new();
            let existing = WindowKey::new(66, 0x510);
            let unrelated = WindowKey::new(75, 0x511);
            let frame = Rect::new(50.0, 50.0, 1200.0, 800.0);
            let existing_window = window(existing, Some("Code.exe"), "Workspace");
            harness.windows.insert_window(existing_window.clone(), frame);
            harness.windows.insert_window(
                window(unrelated, Some("notepad.exe"), "Notes"),
                frame,
            );
            harness.apps.set_app_windows("Code.exe", vec![existing_window]);
            harness.apps.set_open_result(Some(unrelated.pid));
            harness.apps.set_running(unrelated.pid, launcher_alive);
            // A known app reaches the fallback after two seconds. With only a
            // matching window, wait for the launcher to exit and settle first.
            let elapsed_before_fallback = if launcher_alive {
                harness.apps.set_pids("Code.exe", vec![existing.pid]);
                super::EXISTING_WINDOW_GRACE
            } else {
                3.0
            };
            ready_screen(&harness);
            let started = harness.timeline.now();

            harness.desk.open(app("VS Code", "Code.exe"));
            harness.desk.idle();

            let state = harness.desk.state();
            assert_eq!(state.placed.as_ref().map(|placed| placed.window.key), Some(existing));
            assert!(state.notice.is_none());
            assert_eq!(harness.windows.frame_of(unrelated), Some(frame));
            let elapsed = harness.timeline.now() - started;
            assert!(elapsed >= elapsed_before_fallback && elapsed < super::WINDOW_WAIT);
        }
    }

    #[test]
    fn new_window_places_the_newly_created_window() {
        let harness = Harness::new();
        let pid = 888;
        let existing = WindowKey::new(pid, 0x600);
        harness.windows.insert_window(
            window(existing, Some("Code.exe"), "old"),
            Rect::new(1.0, 2.0, 600.0, 500.0),
        );
        let fresh_key = WindowKey::new(pid, 0x601);
        let fresh = window(fresh_key, Some("Code.exe"), "new");
        let windows = Arc::clone(&harness.windows);
        harness.apps.set_new_window_result(true);
        harness.apps.set_on_new_window(move || {
            windows.insert_window(fresh.clone(), Rect::new(3.0, 4.0, 700.0, 500.0));
        });
        ready_screen(&harness);

        harness.desk.new_window(running(pid, "VS Code", "Code.exe", vec![]));
        harness.desk.idle();

        assert_eq!(
            harness.desk.state().placed.as_ref().map(|placed| placed.window.key),
            Some(fresh_key),
            "新窗口应该被放上手机屏"
        );
    }

    #[test]
    fn transient_hiding_keeps_the_window_and_confirmed_tray_returns_it_on_reopen() {
        let harness = Harness::new();
        let key = WindowKey::new(71, 0x702);
        let info = window(key, Some("zed.exe"), "document");
        let original = Rect::new(80.0, 85.0, 800.0, 600.0);
        harness.windows.insert_window(info.clone(), original);
        harness.apps.set_pids("zed.exe", vec![key.pid]);
        ready_screen(&harness);
        harness.desk.pull(info);
        harness.desk.idle();

        harness.windows.withdrawn.lock().unwrap().insert(key);
        harness.desk.verify_placement();
        harness.desk.idle();
        assert!(!harness.desk.state().list_visible);
        harness.timeline.advance(0.5);
        harness.windows.withdrawn.lock().unwrap().remove(&key);
        harness.desk.verify_placement();
        harness.desk.idle();
        assert!(!harness.desk.state().list_visible);

        harness.windows.withdrawn.lock().unwrap().insert(key);
        harness.desk.verify_placement();
        harness.desk.idle();
        harness.timeline.advance(1.1);
        harness.desk.verify_placement();
        harness.desk.idle();
        assert!(harness.desk.state().placed.is_none());
        assert!(harness.desk.state().list_visible);
        assert_eq!(harness.desk.left_behind_len(), 1);
        harness.desk.check_returns();
        harness.desk.idle();
        assert!(harness.windows.zoom_delta_total() > 0, "隐藏窗口的字号债务还需保留");

        harness.windows.withdrawn.lock().unwrap().remove(&key);
        harness.windows.insert(key, Rect::new(700.0, 700.0, 700.0, 700.0));
        harness.desk.check_returns();
        harness.desk.idle();
        assert_eq!(harness.windows.frame_of(key), Some(original));
        assert_eq!(harness.windows.zoom_delta_total(), 0);
        assert_eq!(harness.desk.left_behind_len(), 0);
    }

    #[test]
    fn verify_placement_returns_to_the_list_when_the_window_vanished() {
        let harness = Harness::new();
        let key = WindowKey::new(70, 0x700);
        harness.windows.insert(key, Rect::new(100.0, 100.0, 800.0, 600.0));
        ready_screen(&harness);
        harness.desk.pull(window(key, Some("Code.exe"), "a.rs"));
        harness.desk.idle();

        harness.windows.remove(key);
        harness.desk.verify_placement();
        harness.desk.idle();

        let state = harness.desk.state();
        assert!(state.placed.is_none());
        assert!(state.list_visible, "回到 App 资源库");
        assert_eq!(harness.desk.left_behind_len(), 1, "记下回来的样子");
        assert!(!harness.paths.phone_record_file().exists(), "当前记录已结算");
    }

    #[test]
    fn check_returns_persists_expired_record_cleanup() {
        let harness = Harness::new();
        let entry = left_behind_entry(now_ms() - crate::left_behind::KEEP_MILLIS - 60_000);
        seed_left_behind(&harness, vec![entry]);

        harness.desk.check_returns();
        harness.desk.idle();

        assert_eq!(harness.desk.left_behind_len(), 0);
        let books = &harness.desk.inner.shared.books;
        assert!(books.left_behind_file.load_or_quarantine().expect("saved book").entries.is_empty());
    }

    #[test]
    fn check_returns_preserves_unexpired_records_without_rewriting_them() {
        let harness = Harness::new();
        let entry = left_behind_entry(now_ms() - crate::left_behind::KEEP_MILLIS + 60_000);
        seed_left_behind(&harness, vec![entry.clone()]);
        let path = harness.paths.left_behind_file();
        let original = std::fs::read(&path).expect("original book");

        harness.desk.check_returns();
        harness.desk.idle();

        let books = &harness.desk.inner.shared.books;
        assert_eq!(books.left_behind.lock().expect("book").entries, vec![entry]);
        assert_eq!(std::fs::read(path).expect("unchanged book"), original);
    }

    #[test]
    fn check_returns_persists_cleanup_without_losing_live_records() {
        let harness = Harness::new();
        let expired = left_behind_entry(now_ms() - crate::left_behind::KEEP_MILLIS - 60_000);
        let live = left_behind_entry(now_ms());
        seed_left_behind(&harness, vec![expired, live.clone()]);

        harness.desk.check_returns();
        harness.desk.idle();

        let books = &harness.desk.inner.shared.books;
        assert_eq!(books.left_behind.lock().expect("book").entries, vec![live.clone()]);
        assert_eq!(books.left_behind_file.load_or_quarantine().expect("saved book").entries, vec![live]);
    }

    fn left_behind_entry(since: i64) -> LeftBehindEntry {
        LeftBehindEntry::new(
            PhoneRecord {
                app_id: Some("Code.exe".into()),
                filled: Some(Rect::new(0.0, 0.0, 540.0, 950.0)),
                ..PhoneRecord::default()
            },
            since,
        )
    }

    fn seed_left_behind(harness: &Harness, entries: Vec<LeftBehindEntry>) {
        let books = &harness.desk.inner.shared.books;
        let book = LeftBehindBook { entries };
        // 用紧凑 JSON 检查没有过期项时不会被无谓重写成 pretty JSON。
        std::fs::create_dir_all(&harness.dir).expect("data directory");
        std::fs::write(harness.paths.left_behind_file(), serde_json::to_string(&book).expect("json"))
            .expect("seed book");
        *books.left_behind.lock().expect("book") = book;
    }

    #[test]
    fn check_returns_consumes_a_left_behind_record_when_the_window_comes_back() {
        let harness = Harness::new();
        let key = WindowKey::new(71, 0x701);
        harness.windows.insert(key, Rect::new(100.0, 100.0, 800.0, 600.0));
        ready_screen(&harness);
        harness.desk.pull(window(key, Some("Code.exe"), "a.rs"));
        harness.desk.idle();
        let filled = harness.windows.frame_of(key).expect("filled");

        harness.windows.remove(key);
        harness.desk.verify_placement();
        harness.desk.idle();
        assert_eq!(harness.desk.left_behind_len(), 1);

        // App 带着手机屏上的尺寸回来：桌面会把它重新放上手机屏。
        harness
            .windows
            .insert_window(window(key, Some("Code.exe"), "a.rs"), filled);
        harness.apps.set_pids("Code.exe", vec![key.pid]);
        harness.desk.check_returns();
        harness.desk.idle();

        assert_eq!(harness.desk.left_behind_len(), 0, "记录应被消费");
        assert_eq!(
            harness.desk.state().placed.as_ref().map(|placed| placed.window.key),
            Some(key),
            "带着手机屏尺寸回来的窗口直接放回去"
        );
    }

    #[test]
    fn force_quit_clears_the_watch_and_reports_failure() {
        let harness = Harness::new();
        ready_screen(&harness);
        harness.apps.set_quit_keeps_running(true);
        harness.desk.quit(running(72, "VS Code", "Code.exe", vec![]));
        harness.desk.idle();
        assert!(matches!(harness.desk.state().notice, Some(DeskNotice::QuitStalled { .. })));

        harness.apps.set_force_quit_result(false);
        harness.desk.force_quit(72, "VS Code");
        harness.desk.idle();

        assert_eq!(
            harness.desk.state().notice,
            Some(DeskNotice::WindowUnresponsive { app: "VS Code".into() })
        );
    }
}
