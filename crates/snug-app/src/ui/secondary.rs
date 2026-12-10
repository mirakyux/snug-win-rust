use super::*;
use crate::controller::TouchPane;
use snug_core::ScreenConfig;

pub(super) struct SecondaryPane {
    mobile: MobileLibraryUi,
    pub(super) settings: SettingsWindow,
    computer: ComputerLibrary,
    shots: crate::shots::Shots,
    native_window: Option<u64>,
}

impl Default for SecondaryPane {
    fn default() -> Self {
        Self {
            mobile: MobileLibraryUi::default(),
            settings: SettingsWindow::default(),
            computer: ComputerLibrary::default(),
            shots: crate::shots::Shots::new(Arc::new(|| {})),
            native_window: None,
        }
    }
}

fn viewport_for(screen_id: &str) -> (egui::ViewportId, String, egui::ViewportBuilder) {
    let viewport = egui::ViewportId::from_hash_of(("snug-secondary", screen_id));
    let title = format!("Snug 屏幕 {:016x}", viewport.0.value());
    let builder = egui::ViewportBuilder::default()
        .with_title(&title)
        .with_taskbar(false)
        .with_active(false)
        .with_decorations(false)
        .with_resizable(false)
        .with_position([-30_000.0, -30_000.0])
        .with_inner_size([80.0, 80.0]);
    (viewport, title, builder)
}

impl PhoneHomeApp {
    pub(super) fn secondary_screens(&self) -> Vec<(ScreenConfig, DeskState)> {
        let unpinned = self.controller.unpinned_screen();
        if (!self.config.simultaneous_screens && self.config.windows_primary_screen.is_none() && unpinned.is_none())
            || self.finished || self.request_exit {
            return Vec::new();
        }
        let selected =
            crate::controller::selected_screen_id(&self.config, self.active_screen.as_deref());
        self.config
            .effective_screens()
            .into_iter()
            .filter(|screen| screen.enabled)
            .filter(|screen| self.config.simultaneous_screens
                || self.config.windows_primary_screen.as_ref() == Some(&screen.id)
                || unpinned.as_ref() == Some(&screen.id))
            .take(ScreenConfig::LIMIT)
            .filter(|screen| selected.as_ref() != Some(&screen.id))
            .filter_map(|screen| {
                let state = self.controller.state_of(Some(&screen.id));
                (state.screen_phase == PhoneScreenPhase::Ready && state.display_id.is_some())
                    .then_some((screen, state))
            })
            .collect()
    }

    pub(super) fn show_secondary_screens(
        &mut self,
        ctx: &egui::Context,
        screens: &[(ScreenConfig, DeskState)],
    ) -> Vec<TouchPane> {
        let mut touch = Vec::new();
        self.secondary
            .retain(|id, _| screens.iter().any(|(screen, _)| &screen.id == id));
        for (screen, state) in screens {
            let Some((full, bar)) = state
                .display_id
                .and_then(|id| self.display_layout.phone_bounds(id))
            else {
                if let Some(pane) = self.secondary.get_mut(&screen.id) {
                    pane.mobile.hide();
                    pane.computer.hide();
                }
                continue;
            };
            let (viewport, title, builder) = viewport_for(&screen.id);
            let pane = self.secondary.entry(screen.id.clone()).or_default();
            pane.computer.screen_name.clone_from(&screen.name);
            let mut action = None;
            let mut bar_action = None;
            let settings_before = pane.settings.is_open().then(|| self.config.clone());
            let mut settings_outcome = SettingsOutcome::Idle;
            let computer = state.behavior == snug_core::ScreenBehavior::Computer;
            ctx.show_viewport_immediate(viewport, builder, |child, class| {
                if class == egui::ViewportClass::Embedded {
                    return;
                }
                if child.input(|input| input.viewport().close_requested()) {
                    action = Some(ComputerAction::Library(LibraryAction::Dismiss));
                    return;
                }
                pane.shots.poll();
                let showing_bar =
                    state.placed.is_some() && !state.list_visible && !pane.shots.is_open();
                let bounds = if pane.settings.is_open() {
                    full
                } else if computer {
                    pane.computer.bounds(full, child.pixels_per_point() as f64)
                } else if showing_bar {
                    bar
                } else {
                    full
                };
                let mut request = snug_win::PlacementRequest::new(bounds);
                request.no_activate = if pane.settings.is_open() {
                    false
                } else if computer {
                    !pane.computer.expanded
                } else {
                    showing_bar
                };
                request.focus_if_activated =
                    computer && pane.computer.expanded && pane.computer.request_focus();
                let window = pane
                    .native_window
                    .filter(|&handle| snug_win::window::own_window_has_title(handle, &title))
                    .or_else(|| {
                        let window = snug_win::find_own_window(&title);
                        pane.native_window = window;
                        window
                    });
                let Some(window) = window else {
                    return;
                };
                if !snug_win::placement_matches(window, &request, 2.0)
                    && (!snug_win::placement::apply_background(window, &request)
                        || !snug_win::placement_matches(window, &request, 2.0))
                {
                    pane.native_window = None;
                    return;
                }
                if pane.settings.is_open() {
                    pane.mobile.hide();
                    pane.computer.hide();
                    pane.settings.sync_runtime_from(&self.settings);
                    settings_outcome = pane.settings.show(child, &mut self.config);
                    return;
                }
                if computer {
                    pane.mobile.hide();
                    action = pane.computer.show(
                        child,
                        &mut self.library,
                        full,
                        state.work.is_some(),
                        &state.borrowed,
                        false,
                    );
                    return;
                }
                pane.computer.hide();
                if let Some(region) = TouchPane::for_display(state, full, bounds) {
                    touch.push(region);
                }
                if pane.shots.is_open() {
                    pane.mobile.hide();
                    pane.shots.show(child);
                } else if showing_bar {
                    pane.mobile.hide();
                    let constrained = matches!(
                        state.notice,
                        Some(snug_core::desk::DeskNotice::WindowTooLarge { .. })
                    );
                    egui::CentralPanel::default()
                        .frame(
                            egui::Frame::default()
                                .fill(self.palette.home_bar)
                                .inner_margin(egui::Margin::symmetric(8, 6)),
                        )
                        .show(child, |ui| {
                            ui.add_enabled_ui(state.work.is_none(), |ui| {
                                bar_action = return_bar(
                                    ui,
                                    self.config.screenshot,
                                    constrained,
                                    state.placed.as_ref(),
                                    self.palette,
                                );
                            });
                        });
                } else {
                    action = pane
                        .mobile
                        .show(
                            child,
                            &mut self.library,
                            state,
                            self.palette,
                            false,
                            &screen.name,
                        )
                        .map(ComputerAction::Library);
                }
            });
            if let (Some(bar_action), Some(placed)) = (bar_action, state.placed.as_ref()) {
                match bar_action {
                    ReturnBarAction::Library => self.controller.show_list_of(Some(&screen.id)),
                    ReturnBarAction::Capture => { pane.shots.take(&placed.window); },
                    ReturnBarAction::Previous => self.controller.previous_window(Some(&screen.id), placed.window.key),
                    ReturnBarAction::Zoom(steps) => self.controller.set_placed_zoom(Some(&screen.id), placed.window.key, steps),
                }
            }
            if matches!(
                action,
                Some(ComputerAction::Library(LibraryAction::Settings))
            ) {
                pane.mobile.hide();
                pane.computer.hide();
                pane.settings.open_screen_detail(screen, true);
                ctx.request_repaint();
                continue;
            }
            let settings_actions = pane.settings.take_actions();
            if let Some(before) = settings_before {
                self.apply_settings_change(ctx, &before, settings_outcome);
            }
            for queued in settings_actions { self.apply_setting(queued, ctx); }
            match action {
                Some(ComputerAction::Focus(window)) => {
                    self.controller.focus_window(window.key, full)
                }
                Some(ComputerAction::Return(key)) => {
                    self.controller.return_borrowed(Some(&screen.id), key)
                }
                Some(ComputerAction::Library(action)) => {
                    if matches!(action, LibraryAction::Screens) {
                        self.active_screen = Some(screen.id.clone());
                        self.controller
                            .set_active_screen(self.active_screen.clone());
                        self.preview = None;
                        self.last_phone_rect = None;
                    }
                    self.apply_library_action_for(action, ctx, Some(&screen.id));
                }
                None => {}
            }
        }
        touch
    }
}
