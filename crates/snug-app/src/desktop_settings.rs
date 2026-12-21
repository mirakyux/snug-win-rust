use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, ViewportBuilder, ViewportClass, ViewportCommand, ViewportId};
use snug_core::{AppConfig, Rect};
use snug_win::display::{PhysicalMonitors, WinPhoneDisplays};

use crate::projection::Projection;
use crate::settings::{SettingsAction, SettingsOutcome, SettingsTab, SettingsWindow};

fn title() -> &'static str {
    tr!("Snug 桌面设置", "Snug Desktop Settings", "Snug デスクトップ設定")
}
const STATUS_REPAINT: Duration = Duration::from_millis(150);
const STALLED_REPAINT: Duration = Duration::from_secs(1);

#[derive(Clone)]
pub(crate) struct DesktopSettings {
    state: Arc<Mutex<DesktopState>>,
    displays: Arc<WinPhoneDisplays>,
}

#[derive(PartialEq, Eq)]
enum Rebuild {
    Idle,
    Retiring,
    Replacing,
}

struct DesktopState {
    settings: SettingsWindow,
    config: AppConfig,
    dirty: bool,
    actions: Vec<SettingsAction>,
    repaint: bool,
    projection: Option<Projection>,
    window: Option<u64>,
    rebuild: Rebuild,
    visible: bool,
    next_paint_wake: Option<Instant>,
    preview_only: bool,
    client_probe_at: Option<Instant>,
    focus: bool,
    display_id: Option<u32>,
}

impl DesktopSettings {
    pub(crate) fn new(config: &AppConfig, displays: Arc<WinPhoneDisplays>, read_only: bool) -> Self {
        let mut settings = SettingsWindow::new();
        settings.set_read_only(read_only);
        Self {
            state: Arc::new(Mutex::new(DesktopState {
                settings,
                config: config.clone(),
                dirty: false,
                actions: Vec::new(),
                repaint: false,
                projection: None,
                window: None,
                rebuild: Rebuild::Idle,
                visible: false,
                next_paint_wake: None,
                preview_only: read_only,
                client_probe_at: None,
                focus: false,
                display_id: None,
            })),
            displays,
        }
    }

    pub(crate) fn open(&self, tab: SettingsTab) {
        let mut state = self.state.lock().expect("desktop settings");
        state.settings.select_tab(tab);
        if !state.settings.is_open() {
            state.settings.open();
        }
        state.projection = None;
        state.focus = true;
        state.repaint = true;
    }

    pub(crate) fn open_projection(&self) {
        self.open(SettingsTab::Screens);
        let mut state = self.state.lock().expect("desktop settings");
        state.projection = Some(Projection::new(Arc::clone(&self.displays)));
    }

    pub(crate) fn close(&self) {
        self.state.lock().expect("desktop settings").close();
    }

    pub(crate) fn rebuild(&self, ctx: &egui::Context) {
        let mut state = self.state.lock().expect("desktop settings");
        if !state.settings.is_open() || state.rebuild != Rebuild::Idle {
            return;
        }
        if let Some(projection) = &mut state.projection {
            projection.suspend(ctx);
        }
        state.reset_window();
        state.rebuild = Rebuild::Retiring;
        state.focus = true;
        state.repaint = true;
        crate::info!("桌面设置：从托盘请求重建窗口");
        ctx.request_repaint_of(ViewportId::ROOT);
    }

    pub(crate) fn is_open(&self) -> bool {
        self.state
            .lock()
            .expect("desktop settings")
            .settings
            .is_open()
    }

    pub(crate) fn needs_logs(&self) -> bool {
        let state = self.state.lock().expect("desktop settings");
        state.projection.is_none() && state.settings.needs_logs()
    }

    pub(crate) fn sync_runtime_from(&self, source: &SettingsWindow) {
        let mut state = self.state.lock().expect("desktop settings");
        if state.settings.is_open() {
            state.settings.sync_runtime_from(source);
        }
    }

    pub(crate) fn sync_config(&self, config: &AppConfig) {
        let mut state = self.state.lock().expect("desktop settings");
        let DesktopState {
            settings,
            config: local,
            dirty,
            repaint,
            ..
        } = &mut *state;
        if !*dirty && local != config {
            settings.sync_committed_screens(local, config);
            local.clone_from(config);
            *repaint = true;
        }
    }

    /// Deferred windows share pending edits until the root saves them. Navigation and
    /// unapplied drafts stay in the SettingsWindow belonging to each display.
    pub(crate) fn show_secondary_settings(&self, ui: &mut egui::Ui, pane: &mut SettingsWindow) {
        let ctx = ui.ctx().clone();
        let mut state = self.state.lock().expect("desktop settings");
        let outcome = pane.show(ui, &mut state.config);
        if let SettingsOutcome::Changed(before) = &outcome {
            let DesktopState { settings, config, .. } = &mut *state;
            settings.sync_committed_screens(before, config);
            state.dirty = true;
            state.repaint = true;
        }
        state.actions.extend(pane.take_actions());
        if outcome != SettingsOutcome::Idle || !state.actions.is_empty() {
            ctx.request_repaint_of(ViewportId::ROOT);
        }
    }

    pub(crate) fn take_changes(&self) -> (Option<AppConfig>, Vec<SettingsAction>) {
        let mut state = self.state.lock().expect("desktop settings");
        let config = std::mem::take(&mut state.dirty).then(|| state.config.clone());
        (config, std::mem::take(&mut state.actions))
    }

    pub(crate) fn show(
        &self,
        ctx: &egui::Context,
        physical: Option<Arc<PhysicalMonitors>>,
        display_id: Option<u32>,
    ) {
        let viewport = ViewportId::from_hash_of("snug-desktop-settings");
        let repaint = {
            let mut state = self.state.lock().expect("desktop settings");
            if !state.settings.is_open() {
                return;
            }
            if state.rebuild == Rebuild::Retiring {
                // Omit the child until eframe has released its HWND and GL surface.
                // The editor and its drafts live in DesktopState across this gap.
                if ctx.input(|input| input.raw.viewports.contains_key(&viewport)) {
                    ctx.request_repaint();
                    return;
                }
                state.rebuild = Rebuild::Replacing;
            }
            if state.display_id != display_id {
                if let Some(projection) = &mut state.projection {
                    projection.suspend(ctx);
                }
                state.display_id = display_id;
                state.repaint = true;
            }
            std::mem::take(&mut state.repaint)
        };
        let builder = ViewportBuilder::default()
            .with_title(title())
            .with_visible(false)
            .with_inner_size([720.0, 620.0])
            .with_min_inner_size([380.0, 300.0]);
        let state = Arc::clone(&self.state);
        let displays = Arc::clone(&self.displays);
        let have_monitors = physical.is_some();
        ctx.show_viewport_deferred(viewport, builder, move |ui, class| {
            let child = ui.ctx().clone();
            let Ok(mut state) = state.try_lock() else {
                child.request_repaint();
                return;
            };
            if !state.settings.is_open() || state.rebuild == Rebuild::Retiring {
                return;
            }
            if class == ViewportClass::Immediate || child.input(|i| i.viewport().close_requested()) {
                state.close();
                child.request_repaint_of(ViewportId::ROOT);
                return;
            }
            let placed = physical
                .as_deref()
                .is_some_and(|monitors| state.ensure_physical_position(monitors));
            state.draw(ui, placed, &displays);
        });
        let probe = {
            let mut state = self.state.lock().expect("desktop settings");
            let now = Instant::now();
            if have_monitors
                && state.paint_wake_due(ctx, viewport, now)
                && let Some(window) = state.own_window()
            {
                state.schedule_paint_wake(ctx, viewport, now);
                snug_win::request_own_window_redraw(window);
            }
            state.focus_if_requested(ctx, viewport);
            if state.client_probe_at.is_some_and(|at| now >= at) {
                state.client_probe_at = None;
                state.window
            } else {
                None
            }
        };
        if let Some(window) = probe {
            match snug_win::screenshot::own_client_uniformity(window, title()) {
                Some((width, height, uniform)) => log_readback("Windows 客户区", width, height, uniform),
                None => crate::warn!("桌面设置预览：Windows 客户区无法读取"),
            }
        }
        if repaint {
            ctx.request_repaint_of(viewport);
        } else {
            ctx.request_repaint_after_for(STATUS_REPAINT, viewport);
        }
    }
}

fn log_readback(source: &str, width: i32, height: i32, uniform: bool) {
    let result = if uniform { "纯色" } else { "非纯色" };
    crate::info!("桌面设置预览：{source} {width}×{height}，{result}");
}

impl DesktopState {
    fn close(&mut self) {
        self.settings.close();
        self.projection = None;
        self.reset_window();
        self.rebuild = Rebuild::Idle;
        self.focus = false;
    }

    fn reset_window(&mut self) {
        self.window = None;
        self.visible = false;
        self.next_paint_wake = None;
        self.client_probe_at = None;
    }

    // On Windows a busy root can starve a visible child of WM_PAINT (egui#8466).
    // egui merges new requests until a paint consumes the outstanding one.
    fn paint_wake_due(&self, ctx: &egui::Context, viewport: ViewportId, now: Instant) -> bool {
        if self.next_paint_wake.is_some_and(|next| now < next) {
            return false;
        }
        !self.visible || ctx.input(|input| {
            input.raw.viewports.get(&viewport).and_then(egui::ViewportInfo::visible) != Some(false)
        })
    }

    fn schedule_paint_wake(&mut self, ctx: &egui::Context, viewport: ViewportId, now: Instant) {
        if self.visible {
            self.next_paint_wake = Some(now + STALLED_REPAINT);
            return;
        }
        if self.next_paint_wake.is_none() {
            ctx.send_viewport_cmd_to(viewport, ViewportCommand::RequestPaintWhileHidden);
            crate::debug!("桌面设置：等待首帧绘制");
        }
        self.next_paint_wake = Some(now + STATUS_REPAINT);
    }

    fn set_visibility(&mut self, ctx: &egui::Context, viewport: ViewportId, visible: bool) {
        self.next_paint_wake = visible.then(|| Instant::now() + STALLED_REPAINT);
        if self.visible != visible {
            ctx.send_viewport_cmd_to(viewport, ViewportCommand::Visible(visible));
            self.visible = visible;
            if visible {
                self.rebuild = Rebuild::Idle;
                crate::info!("桌面设置：首帧布局完成，已请求在实体屏显示");
                if self.preview_only && self.projection.is_none() {
                    // glow reads the next frame before swap. Check the window separately
                    // on a later root pass, outside the state lock and after presentation.
                    ctx.request_screenshot(|image| {
                        let [width, height] = image.resolution();
                        let pixels = image.pixels();
                        let Some(first) = pixels.first() else {
                            crate::warn!("桌面设置预览：OpenGL 帧缓冲为空");
                            return;
                        };
                        let uniform = pixels.iter().all(|p| p.to_array()[..3] == first.to_array()[..3]);
                        log_readback("OpenGL 帧缓冲", width as i32, height as i32, uniform);
                    });
                    self.client_probe_at = Some(Instant::now() + Duration::from_millis(500));
                }
            } else {
                self.client_probe_at = None;
            }
        }
    }

    fn focus_if_requested(&mut self, ctx: &egui::Context, viewport: ViewportId) {
        if self.visible && std::mem::take(&mut self.focus) {
            ctx.send_viewport_cmd_to(viewport, ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd_to(viewport, ViewportCommand::Focus);
        }
    }

    fn draw(&mut self, ui: &mut egui::Ui, placed: bool, displays: &Arc<WinPhoneDisplays>) {
        let ctx = ui.ctx().clone();
        if !placed {
            self.set_visibility(&ctx, ctx.viewport_id(), false);
            if let Some(projection) = &mut self.projection {
                projection.suspend(&ctx);
            }
            return;
        }
        self.draw_content(ui, displays);
        // eframe/glow processes the child's commands after swapping its buffers.
        // Revealing it from the root can expose an empty native client area.
        if self.settings.is_open() {
            self.set_visibility(&ctx, ctx.viewport_id(), true);
            self.focus_if_requested(&ctx, ctx.viewport_id());
        }
    }

    fn draw_content(&mut self, ui: &mut egui::Ui, displays: &Arc<WinPhoneDisplays>) {
        let ctx = ui.ctx().clone();
        if let Some(projection) = &mut self.projection {
            if projection.show(ui, self.display_id) {
                self.projection = None;
                ctx.request_repaint();
            }
            return;
        }

        let outcome = self.settings.show_desktop(ui, &mut self.config);
        self.dirty |= matches!(outcome, SettingsOutcome::Changed(_));
        for action in self.settings.take_actions() {
            if action == SettingsAction::OpenProjection {
                self.projection = Some(Projection::new(Arc::clone(displays)));
                ctx.request_repaint();
            } else {
                self.actions.push(action);
            }
        }
        if outcome == SettingsOutcome::CloseRequested {
            self.close();
        }
        if outcome != SettingsOutcome::Idle || !self.actions.is_empty() {
            ctx.request_repaint_of(ViewportId::ROOT);
        }
    }

    fn own_window(&mut self) -> Option<u64> {
        self.window = self
            .window
            .filter(|&window| snug_win::window::own_window_has_title(window, title()))
            .or_else(|| snug_win::find_own_window(title()));
        self.window
    }

    fn ensure_physical_position(&mut self, physical: &PhysicalMonitors) -> bool {
        if !physical.geometry_is_current() {
            return false;
        }
        let Some(window) = self.own_window() else {
            return false;
        };
        let Some(bounds) = snug_win::window::own_window_rect(window) else {
            self.window = None;
            return false;
        };
        if self.visible && physical.contains_physical_point(bounds.center()) {
            return true;
        }
        // The Windows primary display starts at (0, 0). The verified list
        // selects another physical display if the primary one is virtual.
        let preferred = if self.rebuild == Rebuild::Replacing {
            snug_core::Point::new(0.0, 0.0)
        } else {
            bounds.center()
        };
        let Some(work_area) = physical.preferred_work_area(preferred) else {
            return false;
        };
        let target = clamp_to_work_area(bounds, work_area);
        bounds.matches(target, 1.0) || snug_win::window::position_own_window(window, target)
    }
}

fn clamp_to_work_area(window: Rect, work: Rect) -> Rect {
    let width = window.width.min(work.width);
    let height = window.height.min(work.height);
    let (x, y) = if work.contains(window.center()) {
        (window.x, window.y)
    } else {
        (
            work.x + (work.width - width) / 2.0,
            work.y + (work.height - height) / 2.0,
        )
    };
    Rect::new(
        x.clamp(work.min_x(), work.max_x() - width),
        y.clamp(work.min_y(), work.max_y() - height),
        width,
        height,
    )
}

#[cfg(test)]
#[test]
fn desktop_settings_moves_from_virtual_coordinates_into_the_physical_work_area() {
    let physical = Rect::new(-1920.0, 0.0, 1920.0, 1040.0);
    let virtual_window = Rect::new(2600.0, 100.0, 780.0, 640.0);
    let moved = clamp_to_work_area(virtual_window, physical);
    assert_eq!(moved, Rect::new(-1350.0, 200.0, 780.0, 640.0));
    assert_eq!(clamp_to_work_area(moved, physical), moved);
}

#[cfg(test)]
#[test]
fn desktop_settings_draws_as_a_deferred_viewport() {
    let ctx = egui::Context::default();
    ctx.set_embed_viewports(false);
    let desktop = DesktopSettings::new(&AppConfig::default(), Arc::new(WinPhoneDisplays::new()), true);
    desktop.open(SettingsTab::Screens);
    let render_root = || {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            desktop.show(ui, None, None)
        });
        output.textures_delta.clear();
        output
    };
    let viewport = ViewportId::from_hash_of("snug-desktop-settings");

    let output = render_root();
    let child = &output.viewport_output[&viewport];
    assert!(child.class == ViewportClass::Deferred);
    assert_eq!(child.builder.visible, Some(false));
    assert!(child.viewport_ui_cb.is_some());
    assert!(desktop.is_open());

    desktop.close();
    assert!(!render_root().viewport_output.contains_key(&viewport));
}

#[cfg(test)]
#[test]
fn rebuilding_retires_the_old_viewport_and_retains_the_editor_and_pending_changes() {
    let ctx = egui::Context::default();
    ctx.set_embed_viewports(false);
    let desktop = DesktopSettings::new(&AppConfig::default(), Arc::new(WinPhoneDisplays::new()), false);
    let viewport = ViewportId::from_hash_of("snug-desktop-settings");
    let render_root = |old_window_present| {
        let mut raw = egui::RawInput::default();
        if old_window_present {
            raw.viewports.entry(viewport).or_default().parent = Some(ViewportId::ROOT);
        }
        let mut output = ctx.run_ui(raw, |ui| desktop.show(ui.ctx(), None, None));
        output.textures_delta.clear();
        output
    };
    desktop.open(SettingsTab::Gestures);
    assert!(render_root(false).viewport_output.contains_key(&viewport));
    {
        let mut state = desktop.state.lock().unwrap();
        state.visible = true;
        state.focus = false;
        state.config.set_phone_screen_mode(snug_core::PhoneScreenMode::Always);
        state.dirty = true;
        state.actions.push(SettingsAction::OpenPreview);
    }
    desktop.rebuild(&ctx);
    assert!(!render_root(true).viewport_output.contains_key(&viewport));
    let replacement = render_root(false);
    assert_eq!(replacement.viewport_output[&viewport].builder.visible, Some(false));
    {
        let state = desktop.state.lock().unwrap();
        assert!(state.settings.is_open() && state.focus && !state.visible);
        assert_eq!(state.settings.tab(), SettingsTab::Gestures);
    }
    let (config, actions) = desktop.take_changes();
    assert_eq!(config.unwrap().phone_screen_mode(), snug_core::PhoneScreenMode::Always);
    assert_eq!(actions, [SettingsAction::OpenPreview]);
    assert_eq!(desktop.take_changes(), (None, Vec::new()));
    desktop.close();
    desktop.rebuild(&ctx);
    assert!(!desktop.is_open());
}

#[cfg(test)]
#[test]
fn desktop_settings_retries_a_missed_paint_without_revealing_an_empty_window() {
    let ctx = egui::Context::default();
    ctx.set_embed_viewports(false);
    crate::theme::apply(&ctx, false);
    let desktop = DesktopSettings::new(&AppConfig::default(), Arc::new(WinPhoneDisplays::new()), true);
    desktop.open(SettingsTab::Home);
    let viewport = ViewportId::from_hash_of("snug-desktop-settings");
    let now = Instant::now();
    let mut root = ctx.run_ui(egui::RawInput::default(), |ui| {
        desktop.show(ui.ctx(), None, None);
        let mut state = desktop.state.lock().unwrap();
        assert!(state.paint_wake_due(&ctx, viewport, now));
        state.schedule_paint_wake(&ctx, viewport, now);
        assert!(!state.paint_wake_due(&ctx, viewport, now));
        assert!(state.paint_wake_due(&ctx, viewport, now + STATUS_REPAINT));
        state.schedule_paint_wake(&ctx, viewport, now + STATUS_REPAINT);
    });
    root.textures_delta.clear();
    assert!(matches!(
        root.viewport_output[&viewport].commands.as_slice(),
        [ViewportCommand::RequestPaintWhileHidden]
    ));

    let render = |placed| {
        let mut raw = egui::RawInput { viewport_id: viewport, ..Default::default() };
        raw.viewports.entry(viewport).or_default().parent = Some(ViewportId::ROOT);
        let mut output = ctx.run_ui(raw, |ui| {
            desktop.state.lock().unwrap().draw(ui, placed, &desktop.displays);
        });
        output.textures_delta.clear();
        output
    };
    let unplaced = render(false);
    assert!(unplaced.viewport_output[&viewport]
        .commands
        .iter()
        .all(|command| matches!(command, ViewportCommand::SetTheme(_))));
    let painted = render(true);
    assert!(painted.shapes.iter().any(|shape| matches!(shape.shape, egui::Shape::Text(_))));
    assert!(matches!(
        painted.viewport_output[&viewport].commands.as_slice(),
        [
            ViewportCommand::Visible(true),
            ViewportCommand::Screenshot(_),
            ViewportCommand::Minimized(false),
            ViewportCommand::Focus
        ]
    ));
    assert!(render(true).viewport_output[&viewport].commands.is_empty());
    assert!(matches!(
        render(false).viewport_output[&viewport].commands.as_slice(),
        [ViewportCommand::Visible(false)]
    ));
    desktop.close();
    desktop.open(SettingsTab::Screens);
    let state = desktop.state.lock().unwrap();
    assert!(!state.visible && state.focus && state.next_paint_wake.is_none());
    assert!(state.client_probe_at.is_none());
}

#[cfg(test)]
#[test]
fn visible_settings_wake_only_after_a_stall_and_skip_minimized_windows() {
    let ctx = egui::Context::default();
    ctx.set_embed_viewports(false);
    let desktop = DesktopSettings::new(&AppConfig::default(), Arc::new(WinPhoneDisplays::new()), false);
    desktop.open(SettingsTab::Home);
    let viewport = ViewportId::from_hash_of("snug-desktop-settings");
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        desktop.show(ui.ctx(), None, None);
        let mut state = desktop.state.lock().unwrap();
        state.set_visibility(&ctx, viewport, true);
        let due = state.next_paint_wake.unwrap();
        assert!(!state.paint_wake_due(&ctx, viewport, due - STATUS_REPAINT));
        assert!(state.paint_wake_due(&ctx, viewport, due));
        state.schedule_paint_wake(&ctx, viewport, due);
        assert!(!state.paint_wake_due(&ctx, viewport, due + STATUS_REPAINT));
        assert!(state.client_probe_at.is_none());
    });
    output.textures_delta.clear();
    assert!(matches!(output.viewport_output[&viewport].commands.as_slice(), [ViewportCommand::Visible(true)]));
    let mut input = egui::RawInput::default();
    input.viewports.entry(viewport).or_default().minimized = Some(true);
    ctx.run_ui(input, |ui| {
        let state = desktop.state.lock().unwrap();
        assert!(!state.paint_wake_due(ui.ctx(), viewport, state.next_paint_wake.unwrap()));
    }).drop_without_applying_deltas();
}

#[cfg(test)]
#[test]
fn desktop_settings_retains_uncommitted_changes_until_root_consumes_them() {
    let config = AppConfig::default();
    let desktop = DesktopSettings::new(&config, Arc::new(WinPhoneDisplays::new()), false);
    desktop.open(SettingsTab::Screens);
    {
        let mut state = desktop.state.lock().unwrap();
        state
            .config
            .set_phone_screen_mode(snug_core::PhoneScreenMode::Always);
        state.dirty = true;
        state.actions.push(SettingsAction::OpenPreview);
    }

    desktop.sync_config(&config);
    desktop.close();
    let (pending, actions) = desktop.take_changes();
    assert_eq!(
        pending.unwrap().phone_screen_mode(),
        snug_core::PhoneScreenMode::Always
    );
    assert_eq!(actions, [SettingsAction::OpenPreview]);

    desktop.sync_config(&config);
    assert_eq!(desktop.state.lock().unwrap().config, config);
    assert_eq!(desktop.take_changes(), (None, Vec::new()));
}

#[cfg(test)]
#[test]
fn desktop_and_secondary_edits_survive_the_same_root_frame() {
    let config = AppConfig::default().sanitize();
    let desktop = DesktopSettings::new(&config, Arc::new(WinPhoneDisplays::new()), false);
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx, false);
    let mut pane = SettingsWindow::new();
    pane.open();
    pane.select_tab(SettingsTab::Gestures);
    let draw = |pane: &mut SettingsWindow, events| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 800.0))),
            events, ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| desktop.show_secondary_settings(ui, pane));
        output.textures_delta.clear();
        output
    };
    draw(&mut pane, vec![]);
    let output = draw(&mut pane, vec![]);
    let pos = output.shapes.iter().find_map(|shape| match &shape.shape {
        egui::Shape::Text(text) if text.galley.text() == "显示截图按钮" =>
            Some(text.galley.rect.translate(text.pos.to_vec2()).center()),
        _ => None,
    }).unwrap();
    {
        let mut state = desktop.state.lock().unwrap();
        state.config.set_phone_screen_mode(snug_core::PhoneScreenMode::Always);
        state.dirty = true;
    }
    for pressed in [true, false] {
        draw(&mut pane, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
            pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
        }]);
    }
    let (pending, _) = desktop.take_changes();
    let pending = pending.unwrap();
    assert_ne!(pending.screenshot, config.screenshot);
    assert_eq!(pending.phone_screen_mode(), snug_core::PhoneScreenMode::Always);
}
