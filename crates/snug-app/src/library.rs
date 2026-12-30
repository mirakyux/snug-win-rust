//! App 资源库：已安装 App 的图标网格、运行中窗口列表。
//!
//! 对应 C# 版 `PhoneHomeWindow` 的列表部分 + `AppIconCache`。
//!
//! 分工：
//! - **扫描**（`WinApps::scan_installed_apps` / `running_apps`）在后台线程跑——
//!   真机上 124 个 App 要走三轮安装源扫描 + `.lnk` 解析，几百毫秒，不能卡界面；
//! - **图标**按需取、取到就缓存：`IShellItemImageFactory` 每个都是进程外 COM 调用；
//! - **点一下要做什么**（放上屏还是启动）由 core 的 [`snug_core::apps::action_for`] 判定，
//!   这里不另写一份规则。

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use eframe::egui;
use snug_core::Rect;
use snug_core::apps::AppAction;
use snug_core::desk::{DeskWork, DeskWorkKind};
use snug_core::windows::{AppInfo, RunningApp, WindowKey};
use snug_win::WinApps;
use snug_win::display::{DisplayApi, WinDisplay};
use snug_win::window::{WinDesktop, WindowApi};

/// 多久重新扫一次（新装的 App 最多半分钟后出现）。
const RESCAN_INTERVAL: Duration = Duration::from_secs(30);

pub(crate) fn tab_labels() -> [&'static str; 2] {
    [running_label(), tr!("全部", "All", "すべて")]
}

pub(crate) fn running_label() -> &'static str {
    tr!("运行中", "Running", "起動中")
}

pub(crate) fn not_open_label() -> &'static str {
    tr!("未打开", "Not open", "未起動")
}

pub(crate) fn pinned_heading() -> &'static str {
    tr!("置顶", "Pinned", "ピン留め")
}

pub(crate) fn other_apps_heading() -> &'static str {
    tr!("其他应用", "Other apps", "その他のアプリ")
}

pub(crate) fn work_status(work: &DeskWork, desktop: bool) -> String {
    let status = match work.kind {
        DeskWorkKind::Opening => tr!("正在打开", "Opening", "起動中"),
        DeskWorkKind::Placing if desktop => tr!("正在移至此屏", "Moving here", "この画面に移動中"),
        DeskWorkKind::Placing => tr!("正在铺窗", "Fitting window", "ウィンドウを配置中"),
        DeskWorkKind::PuttingBack => tr!(
            "正在还原窗口",
            "Restoring window",
            "ウィンドウを元に戻しています"
        ),
        DeskWorkKind::Zooming => tr!("正在调整字号", "Adjusting text size", "文字サイズを調整中"),
        DeskWorkKind::Reshaping if desktop => {
            tr!("正在调整屏幕", "Resizing display", "画面サイズを変更中")
        }
        DeskWorkKind::Reshaping => tr!("正在应用分辨率", "Applying resolution", "解像度を適用中"),
        DeskWorkKind::Dismissing => tr!("正在退出屏幕", "Closing display", "画面を閉じています"),
    };
    match &work.label {
        Some(label) => format!("{status} · {label}"),
        None => status.to_owned(),
    }
}

/// 后台扫描的线程句柄与结果通道。
struct Scan {
    rx: std::sync::mpsc::Receiver<ScanResult>,
}

struct ScanResult {
    installed: Vec<AppInfo>,
    running: Vec<RunningApp>,
    locations: HashMap<WindowKey, (Rect, String)>,
}

pub struct Library {
    /// 只用来取图标（扫描在后台线程里另建一个，省得跟这里的 COM 抢）。
    icons_service: WinApps,
    installed: Vec<AppInfo>,
    running: Vec<RunningApp>,
    locations: HashMap<WindowKey, (Rect, String)>,
    /// AppId → 图标；`None` 表示取过但拿不到（例如未运行的 UWP），别反复重试。
    icons: HashMap<String, Option<egui::TextureHandle>>,
    scan: Option<Scan>,
    last_scan: Option<Instant>,
    pins: Vec<String>,
    recent: Vec<String>,
    last_activation_sample: Option<Instant>,
    /// 从来没扫成功过（界面据此显示"正在扫描…"）。
    pub scanned_once: bool,
}

impl Default for Library {
    fn default() -> Self {
        Self::new()
    }
}

impl Library {
    pub fn new() -> Self {
        Self {
            icons_service: WinApps::new(),
            installed: Vec::new(),
            running: Vec::new(),
            locations: HashMap::new(),
            icons: HashMap::new(),
            scan: None,
            last_scan: None,
            pins: Vec::new(),
            recent: Vec::new(),
            last_activation_sample: None,
            scanned_once: false,
        }
    }

    pub fn running(&self) -> &[RunningApp] {
        &self.running
    }

    pub fn set_pins(&mut self, pins: &[String]) {
        let mut seen = HashSet::new();
        self.pins = pins
            .iter()
            .map(|id| id.trim().to_owned())
            .filter(|id| !id.is_empty() && seen.insert(id.to_ascii_lowercase()))
            .collect();
    }

    pub fn is_pinned(&self, app_id: &str) -> bool {
        self.pins.iter().any(|pin| pin.eq_ignore_ascii_case(app_id))
    }

    fn pin_order(&self, app_id: &str) -> usize {
        self.pins
            .iter()
            .position(|id| id.eq_ignore_ascii_case(app_id))
            .unwrap_or(usize::MAX)
    }

    /// Available apps in the saved pin order; unavailable pin IDs remain saved until the app returns.
    pub(crate) fn pinned_apps(&self) -> Vec<AppInfo> {
        let mut available = HashMap::new();
        for app in self
            .installed
            .iter()
            .chain(self.running.iter().map(|app| &app.app))
        {
            available
                .entry(app.app_id.to_ascii_lowercase())
                .or_insert(app);
        }
        self.pins
            .iter()
            .filter_map(|pin| {
                available
                    .get(&pin.to_ascii_lowercase())
                    .map(|app| (**app).clone())
            })
            .collect()
    }

    /// The caller persists this list only after accepting an explicit pin action.
    pub fn toggle_pin(&mut self, app_id: &str) -> Vec<String> {
        let app_id = app_id.trim();
        if self.is_pinned(app_id) {
            self.pins.retain(|pin| !pin.eq_ignore_ascii_case(app_id));
        } else if !app_id.is_empty() {
            self.pins.push(app_id.to_owned());
        }
        self.pins.clone()
    }

    /// Record an observed activation, never a request to launch or move a window.
    pub fn record_activation(&mut self, app_id: &str) {
        let app_id = app_id.trim();
        if app_id.is_empty()
            || self
                .recent
                .first()
                .is_some_and(|id| id.eq_ignore_ascii_case(app_id))
        {
            return;
        }
        self.recent.retain(|id| !id.eq_ignore_ascii_case(app_id));
        self.recent.insert(0, app_id.to_owned());
        self.recent.truncate(256);
    }

    pub(crate) fn ordered_running(&self) -> Vec<RunningApp> {
        let mut running = self.running.clone();
        running.sort_by_key(|app| {
            (
                self.pin_order(&app.app.app_id),
                self.recent
                    .iter()
                    .position(|id| id.eq_ignore_ascii_case(&app.app.app_id))
                    .unwrap_or(usize::MAX),
            )
        });
        running
    }

    fn sample_activation(&mut self) {
        if self
            .last_activation_sample
            .is_some_and(|at| at.elapsed() < Duration::from_millis(250))
        {
            return;
        }
        self.last_activation_sample = Some(Instant::now());
        // Read-only foreground checks include activations made locally outside Snug.
        // A failed launch/focus request cannot enter the recent list through this path.
        let active = self
            .running
            .iter()
            .find(|app| {
                app.windows
                    .iter()
                    .any(|window| WinDesktop.is_foreground(window.key.handle))
            })
            .map(|app| app.app.app_id.clone());
        if let Some(app_id) = active {
            self.record_activation(&app_id);
        }
    }

    pub(crate) fn location(&self, window: WindowKey) -> Option<&(Rect, String)> {
        self.locations.get(&window)
    }

    /// 借窗记录消失时，原位置已不可靠，不能再把该行当作本屏的「切换」操作。
    pub(crate) fn invalidate_location(&mut self, key: WindowKey) {
        self.locations.remove(&key);
        self.last_scan = None;
    }

    /// 只给测试：塞一份现成的 App 列表进去（真机构造要走 COM，测试里不要碰）。
    #[cfg(test)]
    pub fn with_data(installed: Vec<AppInfo>, running: Vec<RunningApp>) -> Self {
        let mut library = Self::new();
        library.installed = installed;
        library.running = running;
        library.scanned_once = true;
        library
    }

    /// 该不该重扫。`force` 用于"手动刷新"按钮或手机屏刚就绪时。
    pub fn needs_scan(&self, force: bool) -> bool {
        if self.scan.is_some() {
            return false;
        }
        if force {
            return true;
        }
        self.last_scan
            .map(|at| at.elapsed() >= RESCAN_INTERVAL)
            .unwrap_or(true)
    }

    /// 起一个后台扫描（已经有任务在跑就直接返回）。
    pub fn start_scan(&mut self) {
        if self.scan.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.last_scan = Some(Instant::now());
        match std::thread::Builder::new()
            .name("snug-app-scan".to_string())
            .spawn(move || {
                let service = WinApps::new();
                let installed = service.scan_installed_apps();
                let running = service.running_apps();
                let monitors = WinDisplay::new().active_monitors();
                let locations = running
                    .iter()
                    .flat_map(|app| &app.windows)
                    .filter_map(|window| {
                        // MonitorFromWindow also resolves a minimized window's restored location.
                        let bounds = WinDesktop.monitor_rect_of(window.key.handle)?;
                        let monitor = monitors.iter().find(|m| m.bounds == bounds)?;
                        let name = if monitor.friendly_name == monitor.device_name {
                            monitor.device_name.trim_start_matches(r"\\.\").to_owned()
                        } else {
                            monitor.friendly_name.clone()
                        };
                        Some((window.key, (bounds, name)))
                    })
                    .collect();
                let _ = tx.send(ScanResult {
                    installed,
                    running,
                    locations,
                });
            }) {
            Ok(_) => self.scan = Some(Scan { rx }),
            Err(error) => crate::warn!("资源库：无法启动扫描线程，稍后重试：{error}"),
        }
    }

    /// 每帧收一次扫描结果。
    pub fn poll(&mut self) {
        use std::sync::mpsc::TryRecvError;

        self.sample_activation();
        let Some(scan) = &self.scan else { return };
        match scan.rx.try_recv() {
            // 移动前已启动的扫描可能带回旧位置。等它结束，再由下一次 needs_scan 重扫。
            Ok(_) if self.last_scan.is_none() => self.scan = None,
            Ok(ScanResult {
                installed,
                running,
                locations,
            }) => {
                crate::info!(
                    "资源库：{} 个已安装 App、{} 个运行中",
                    installed.len(),
                    running.len()
                );
                self.installed = installed;
                self.running = running;
                self.locations = locations;
                self.last_scan = Some(Instant::now());
                self.scanned_once = true;
                self.scan = None;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                crate::warn!("资源库：扫描线程异常结束");
                self.last_scan = Some(Instant::now());
                self.scan = None;
            }
        }
    }

    /// 取图标（取过就缓存，包括"确实没有"）。
    pub fn icon(&mut self, ctx: &egui::Context, app: &AppInfo) -> Option<egui::TextureHandle> {
        let key = app.app_id.to_ascii_lowercase();
        if let Some(cached) = self.icons.get(&key) {
            return cached.clone();
        }
        let pid = self
            .running
            .iter()
            .find(|item| item.app.app_id.eq_ignore_ascii_case(&app.app_id))
            .map(|item| item.pid);
        let loaded = self.icons_service.icon(app, pid).map(|image| {
            let size = [image.width.max(1) as usize, image.height.max(1) as usize];
            let pixels = image
                .rgba
                .chunks_exact(4)
                .map(|px| egui::Color32::from_rgba_premultiplied(px[0], px[1], px[2], px[3]))
                .collect();
            ctx.load_texture(
                format!("app-icon-{key}"),
                egui::ColorImage::new(size, pixels)
                    .with_source_size(egui::Vec2::new(size[0] as f32, size[1] as f32)),
                egui::TextureOptions::LINEAR,
            )
        });
        self.icons.insert(key, loaded.clone());
        loaded
    }

    /// 按 core 的规则决定"点这一下做什么"。
    pub fn action_for(&self, app: &AppInfo) -> AppAction {
        snug_core::apps::action_for(app, &self.running)
    }

    /// 某个 App 是否匹配搜索词（与「全部」页同一套拼音搜索）。
    ///
    /// 桌面资源库在保留窗口位置分组时使用此函数过滤 App 名；触摸资源库的
    /// 独立搜索页直接使用 `snug_core::apps::search`，同时搜索 App 和窗口标题。
    pub fn matches_search(&self, app: &AppInfo, query: &str) -> bool {
        if query.trim().is_empty() {
            return true;
        }
        // 运行中列表要传空：`search` 会把 `running` 里没装过的 App 也加进候选，
        // 传 `self.running` 会让所有运行中的 App 都"命中"。
        let none: [RunningApp; 0] = [];
        let hits = snug_core::apps::search(query, std::slice::from_ref(app), &none);
        !hits.apps.is_empty()
    }

    /// “全部”和搜索都包含便携应用。按 AppId 去重时优先保留快捷方式的启动参数。
    fn available_apps(&self, running: &[RunningApp]) -> Vec<AppInfo> {
        let mut candidates = self.installed.clone();
        candidates.extend(running.iter().map(|app| app.app.clone()));
        snug_core::apps::grouped_by_letter(&snug_core::apps::sorted(&candidates))
            .into_iter()
            .flat_map(|group| group.apps)
            .collect()
    }
}

/// Each open resource library owns its order. Scans replace contents without moving
/// existing click targets; reopening uses the current pins and activation history.
#[derive(Default)]
pub(crate) struct LibraryView {
    pub(crate) running: Vec<RunningApp>,
    pub(crate) installed: Vec<AppInfo>,
    pins: Vec<String>,
    visible: bool,
}

/// A passive marker for a pinned app; it adds no hit target or layout space.
pub(crate) fn paint_pin_badge(ui: &egui::Ui, icon_rect: egui::Rect) {
    let palette = crate::theme::palette(ui.visuals().dark_mode);
    let center = egui::pos2(icon_rect.right() - 3.0, icon_rect.top() + 3.0);
    ui.painter().circle_filled(center, 6.0, palette.tint);
    ui.painter().text(
        center,
        egui::Align2::CENTER_CENTER,
        crate::embedded_fonts::icons::CHECK,
        egui::FontId::proportional(8.0),
        palette.bg,
    );
}

impl LibraryView {
    pub(crate) fn hide(&mut self) {
        self.visible = false;
    }

    pub(crate) fn refresh(&mut self, library: &Library, fresh: Vec<RunningApp>) {
        let installed = library.available_apps(&fresh);
        if !self.visible || self.pins != library.pins {
            self.running = fresh;
            self.installed = installed;
        } else {
            let latest: HashMap<_, _> = fresh
                .iter()
                .map(|app| ((app.pid, app.app.app_id.to_ascii_lowercase()), app))
                .collect();
            let mut known = HashSet::new();
            self.running = self
                .running
                .iter()
                .filter_map(|old| {
                    let key = (old.pid, old.app.app_id.to_ascii_lowercase());
                    let mut app = (**latest.get(&key)?).clone();
                    known.insert(key);
                    let windows: HashMap<_, _> = app
                        .windows
                        .iter()
                        .map(|window| (window.key, window))
                        .collect();
                    let mut seen = HashSet::new();
                    let mut kept: Vec<_> = old
                        .windows
                        .iter()
                        .filter_map(|window| {
                            let fresh = windows.get(&window.key)?;
                            seen.insert(window.key);
                            Some((**fresh).clone())
                        })
                        .collect();
                    kept.extend(
                        app.windows
                            .into_iter()
                            .filter(|window| seen.insert(window.key)),
                    );
                    app.windows = kept;
                    Some(app)
                })
                .collect();
            self.running.extend(
                fresh
                    .into_iter()
                    .filter(|app| known.insert((app.pid, app.app.app_id.to_ascii_lowercase()))),
            );
            let latest: HashMap<_, _> = installed
                .iter()
                .map(|app| (app.app_id.to_ascii_lowercase(), app))
                .collect();
            let mut known = HashSet::new();
            self.installed = self
                .installed
                .iter()
                .filter_map(|app| {
                    let id = app.app_id.to_ascii_lowercase();
                    let app = latest.get(&id)?;
                    known.insert(id);
                    Some((**app).clone())
                })
                .collect();
            self.installed.extend(
                installed
                    .into_iter()
                    .filter(|app| known.insert(app.app_id.to_ascii_lowercase())),
            );
        }
        // A portable app that reappears during a scan rejoins its saved pin slot.
        self.running
            .sort_by_key(|app| library.pin_order(&app.app.app_id));
        self.installed
            .sort_by_key(|app| library.pin_order(&app.app_id));
        self.pins = library.pins.clone();
        self.visible = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restoring_a_window_invalidates_locations_even_during_an_older_scan() {
        let mut library = Library::new();
        let window = WindowKey::new(991234, 7);
        let here = Rect::new(0.0, 0.0, 320.0, 600.0);
        library.locations.insert(window, (here, "Desk".into()));
        let (tx, rx) = std::sync::mpsc::channel();
        library.scan = Some(Scan { rx });
        library.last_scan = Some(Instant::now());
        tx.send(ScanResult {
            installed: vec![],
            running: vec![],
            locations: library.locations.clone(),
        })
        .unwrap();

        let mut dock = crate::computer_library::ComputerLibrary::default();
        let ctx = egui::Context::default();
        let mut state = snug_core::desk::DeskState::default();
        state.borrowed.insert(window);
        ctx.run_ui(Default::default(), |ui| {
            dock.show(ui, &mut library, here, &state, false);
        })
        .drop_without_applying_deltas();
        assert!(library.location(window).is_some());
        state.borrowed.clear();
        ctx.run_ui(Default::default(), |ui| {
            dock.show(ui, &mut library, here, &state, false);
        })
        .drop_without_applying_deltas();
        assert!(library.location(window).is_none());
        library.poll();
        assert!(library.location(window).is_none());
        assert!(library.needs_scan(false));
    }

    #[test]
    fn interrupted_first_scan_waits_before_an_automatic_retry() {
        let mut library = Library::new();
        let (sender, rx) = std::sync::mpsc::channel();
        drop(sender);
        library.scan = Some(Scan { rx });
        library.poll();
        assert!(!library.needs_scan(false));
        assert!(library.needs_scan(true));
        library.last_scan = Some(Instant::now() - RESCAN_INTERVAL);
        assert!(library.needs_scan(false));
    }

    fn app(id: &str, name: &str) -> AppInfo {
        AppInfo {
            app_id: id.to_string(),
            name: name.to_string(),
            executable_path: None,
            launch_target: None,
            arguments: None,
            working_directory: None,
        }
    }

    fn running(app: AppInfo, pid: i32) -> RunningApp {
        RunningApp {
            app,
            pid,
            windows: Vec::new(),
        }
    }

    fn running_ids(apps: &[RunningApp]) -> Vec<&str> {
        apps.iter().map(|app| app.app.app_id.as_str()).collect()
    }

    #[test]
    fn pinned_apps_precede_recent_apps_and_keep_the_users_pin_order() {
        let apps: Vec<_> = ["a.exe", "b.exe", "c.exe", "d.exe"]
            .into_iter()
            .map(|id| app(id, id))
            .collect();
        let mut library = Library::with_data(
            apps.clone(),
            apps.into_iter()
                .enumerate()
                .map(|(pid, app)| running(app, pid as i32))
                .collect(),
        );
        library.record_activation("d.exe");
        library.record_activation("C.EXE");
        assert_eq!(
            running_ids(&library.ordered_running()),
            ["c.exe", "d.exe", "a.exe", "b.exe"]
        );
        library.set_pins(&[
            " B.EXE ".into(),
            "a.exe".into(),
            "b.exe".into(),
            "missing.exe".into(),
        ]);
        assert_eq!(
            running_ids(&library.ordered_running()),
            ["b.exe", "a.exe", "c.exe", "d.exe"]
        );
        let mut view = LibraryView::default();
        view.refresh(&library, library.ordered_running());
        assert_eq!(
            view.installed
                .iter()
                .map(|app| app.app_id.as_str())
                .collect::<Vec<_>>(),
            ["b.exe", "a.exe", "c.exe", "d.exe"]
        );
        assert_eq!(library.toggle_pin("b.exe"), ["a.exe", "missing.exe"]);
        assert_eq!(
            library.toggle_pin("B.exe"),
            ["a.exe", "missing.exe", "B.exe"]
        );
    }

    #[test]
    fn pinned_shortcuts_keep_interleaved_installed_and_running_only_order() {
        let mut installed_first = app("installed-first.exe", "Installed first");
        installed_first.launch_target = Some("installed-first.lnk".into());
        let installed_second = app("installed-second.exe", "Installed second");
        let running_first = running(app("running-first.exe", "Running first"), 1);
        let running_second = running(app("running-second.exe", "Running second"), 2);
        let mut library = Library::with_data(
            vec![installed_first.clone(), installed_second],
            vec![
                running_first,
                running(app("INSTALLED-FIRST.EXE", "Running duplicate"), 3),
                running_second,
            ],
        );
        library.set_pins(&[
            "RUNNING-SECOND.EXE".into(),
            "installed-second.exe".into(),
            "missing.exe".into(),
            "running-first.exe".into(),
            "INSTALLED-FIRST.EXE".into(),
        ]);
        let shortcuts = library.pinned_apps();
        assert_eq!(
            shortcuts
                .iter()
                .map(|app| app.app_id.as_str())
                .collect::<Vec<_>>(),
            [
                "running-second.exe",
                "installed-second.exe",
                "running-first.exe",
                "installed-first.exe"
            ],
        );
        assert_eq!(
            shortcuts[3], installed_first,
            "installed launch metadata takes precedence"
        );
        let mut view = LibraryView::default();
        view.refresh(&library, library.ordered_running());
        assert_eq!(
            view.installed, shortcuts,
            "全部 includes pinned portable apps exactly once"
        );
        library.running.remove(2);
        view.refresh(&library, library.ordered_running());
        assert_eq!(view.installed, shortcuts[1..]);
        library.running.push(running(shortcuts[0].clone(), 4));
        view.refresh(&library, library.ordered_running());
        assert_eq!(
            view.installed, shortcuts,
            "returning apps recover their saved pin order"
        );
        assert_eq!(
            running_ids(&view.running),
            [
                "running-second.exe",
                "running-first.exe",
                "INSTALLED-FIRST.EXE"
            ],
            "the running list recovers the same pin order"
        );
        assert!(
            library.is_pinned("missing.exe"),
            "unavailable pins remain saved until the app returns"
        );
        library.installed.reverse();
        library.running.reverse();
        assert_eq!(
            library.pinned_apps(),
            shortcuts,
            "scan ordering cannot reorder shortcuts"
        );
    }

    #[test]
    fn requesting_an_app_action_does_not_claim_it_was_activated() {
        let first = app("first.exe", "First");
        let second = app("second.exe", "Second");
        let library = Library::with_data(
            vec![first.clone(), second.clone()],
            vec![running(first, 1), running(second.clone(), 2)],
        );
        let _request = library.action_for(&second);
        assert!(library.recent.is_empty());
        assert_eq!(
            running_ids(&library.ordered_running()),
            ["first.exe", "second.exe"]
        );
    }

    #[test]
    fn each_open_view_keeps_its_order_until_reopened_or_explicitly_pinned() {
        let first = app("first.exe", "First");
        let second = app("second.exe", "Second");
        let mut library = Library::with_data(
            vec![first.clone(), second.clone()],
            vec![running(first, 1), running(second, 2)],
        );
        let mut phone = LibraryView::default();
        let mut tablet = LibraryView::default();
        phone.refresh(&library, library.ordered_running());
        library.record_activation("second.exe");
        tablet.refresh(&library, library.ordered_running());
        phone.refresh(&library, library.ordered_running());
        assert_eq!(running_ids(&phone.running), ["first.exe", "second.exe"]);
        assert_eq!(running_ids(&tablet.running), ["second.exe", "first.exe"]);
        phone.hide();
        phone.refresh(&library, library.ordered_running());
        assert_eq!(running_ids(&phone.running), ["second.exe", "first.exe"]);
        library.toggle_pin("first.exe");
        for view in [&mut phone, &mut tablet] {
            view.refresh(&library, library.ordered_running());
            assert_eq!(running_ids(&view.running), ["first.exe", "second.exe"]);
        }
    }

    #[test]
    fn background_scans_update_content_without_moving_existing_apps_or_windows() {
        use snug_core::windows::WindowInfo;
        let make_window = |handle| WindowInfo {
            key: WindowKey::new(1, handle),
            app_name: "First".into(),
            app_id: Some("first.exe".into()),
            title: format!("Document {handle}"),
            minimized: false,
        };
        let mut first = running(app("first.exe", "First"), 1);
        first.windows = vec![make_window(1), make_window(2)];
        let second = running(app("second.exe", "Second"), 2);
        let mut library = Library::with_data(
            vec![first.app.clone(), second.app.clone()],
            vec![first.clone(), second.clone()],
        );
        let mut view = LibraryView::default();
        view.refresh(&library, library.ordered_running());
        first.app.name = "Updated first".into();
        first.windows = vec![make_window(2), make_window(3), make_window(1)];
        first.windows[2].title = "Updated document".into();
        let third = running(app("aaa-new.exe", "AAA"), 3);
        library.running = vec![third.clone(), second.clone(), first.clone()];
        library.installed = vec![third.app.clone(), second.app.clone(), first.app.clone()];
        view.refresh(&library, library.ordered_running());
        assert_eq!(
            running_ids(&view.running),
            ["first.exe", "second.exe", "aaa-new.exe"]
        );
        assert_eq!(view.running[0].app.name, "Updated first");
        assert_eq!(
            view.running[0]
                .windows
                .iter()
                .map(|window| window.key.handle)
                .collect::<Vec<_>>(),
            [1, 2, 3]
        );
        assert_eq!(view.running[0].windows[0].title, "Updated document");
        assert_eq!(
            view.installed
                .iter()
                .map(|app| app.app_id.as_str())
                .collect::<Vec<_>>(),
            ["first.exe", "second.exe", "aaa-new.exe"]
        );
        library.running = vec![third];
        library.installed.retain(|app| app.app_id == "aaa-new.exe");
        view.refresh(&library, library.ordered_running());
        assert_eq!(running_ids(&view.running), ["aaa-new.exe"]);
        assert_eq!(view.installed.len(), 1);
    }

    /// 桌面资源库过滤 App 名时仍须保留未搜索时的窗口位置分组。
    #[test]
    fn running_tab_honours_the_search_query() {
        let qq = running(app("QQ.exe", "QQ"), 100);
        let code = running(app("Code.exe", "Visual Studio Code"), 200);
        let library = Library::with_data(
            vec![app("QQ.exe", "QQ"), app("Code.exe", "Visual Studio Code")],
            vec![qq, code],
        );

        let hits: Vec<&str> = library
            .running()
            .iter()
            .filter(|app| library.matches_search(&app.app, "qq"))
            .map(|app| app.app.name.as_str())
            .collect();
        assert_eq!(hits, vec!["QQ"], "只有 QQ 命中");

        // 空查询放行全部（没输入时列表不该被过滤掉）。
        assert_eq!(
            library
                .running()
                .iter()
                .filter(|app| library.matches_search(&app.app, "  "))
                .count(),
            2
        );
    }
}
