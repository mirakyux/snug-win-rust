use super::*;
use crate::controller::TouchPane;
use snug_core::{Rect, ScreenConfig, WindowKey};

enum PaneAction {
    Library(ComputerAction),
    Bar(ReturnBarAction, WindowKey),
    Select(String),
}

pub(super) struct SecondaryPane {
    mobile: MobileLibraryUi,
    pub(super) settings: SettingsWindow,
    computer: ComputerLibrary,
    shots: crate::shots::Shots,
    native_window: Option<u64>,
    pub(super) touch_size: Option<(f32, f32)>,
    placed: Option<(Rect, Rect)>,
    picker_open: bool,
    pending: Option<PaneAction>,
}

impl Default for SecondaryPane {
    fn default() -> Self {
        Self {
            mobile: MobileLibraryUi::default(),
            settings: SettingsWindow::default(),
            computer: ComputerLibrary::default(),
            shots: crate::shots::Shots::new(Arc::new(|| {})),
            native_window: None,
            touch_size: None,
            placed: None,
            picker_open: false,
            pending: None,
        }
    }
}

pub(super) fn viewport_id(screen_id: &str) -> egui::ViewportId {
    egui::ViewportId::from_hash_of(("snug-secondary", screen_id))
}

fn viewport_for(screen_id: &str) -> (egui::ViewportId, String, egui::ViewportBuilder) {
    let viewport = viewport_id(screen_id);
    let title = trf!("Snug 屏幕 {:016x}", "Snug Display {:016x}", "Snug 画面 {:016x}", viewport.0.value());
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

    // Drain before computing the root layout so a switch moves both windows in one pass.
    pub(super) fn apply_secondary_actions(&mut self, ctx: &egui::Context) {
        let pending: Vec<_> = self.secondary.iter().filter_map(|(id, pane)| {
            pane.lock().expect("secondary pane").pending.take().map(|action| (id.clone(), action))
        }).collect();
        for (id, action) in pending {
            if !selected_screen_config(&self.config, Some(&id)).is_some_and(|s| s.enabled) {
                continue;
            }
            let target = Some(id.as_str());
            match action {
                PaneAction::Select(selected) => {
                    if selected_screen_config(&self.config, Some(&selected)).is_some_and(|s| s.enabled) {
                        self.close_preview(ctx);
                        self.mobile_sheet = None;
                        self.select_screen(ctx, selected);
                    }
                }
                PaneAction::Bar(action, key) => match action {
                    ReturnBarAction::Library => self.controller.show_list_of(target),
                    ReturnBarAction::Previous => self.controller.previous_window(target, key),
                    ReturnBarAction::Zoom(steps) => self.controller.set_placed_zoom(target, key, steps),
                    ReturnBarAction::Capture => {
                        if let Some(placed) = self.controller.state_of(target).placed.filter(|p| p.window.key == key) {
                            self.secondary[&id].lock().expect("secondary pane").shots.take(&placed.window);
                        }
                    }
                },
                PaneAction::Library(ComputerAction::Focus(window)) => {
                    if let Some((full, _)) = self.controller.state_of(target).display_id
                        .and_then(|display| self.display_layout.phone_bounds(display))
                    {
                        self.controller.focus_window(window.key, full);
                    }
                }
                PaneAction::Library(ComputerAction::Return(key)) => {
                    self.controller.return_borrowed(target, key);
                }
                PaneAction::Library(ComputerAction::Library(action)) => {
                    self.apply_library_action_for(action, ctx, target);
                }
            }
        }
    }

    pub(super) fn show_secondary_screens(
        &mut self,
        ctx: &egui::Context,
        screens: &[(ScreenConfig, DeskState)],
    ) -> Vec<TouchPane> {
        let mut touch = Vec::new();
        self.secondary.retain(|id, _| screens.iter().any(|(screen, _)| &screen.id == id));
        for (screen, state) in screens {
            let Some((full, bar)) = state.display_id.and_then(|id| self.display_layout.phone_bounds(id)) else {
                self.secondary.remove(&screen.id);
                continue;
            };
            let (viewport, title, builder) = viewport_for(&screen.id);
            let pane = self.secondary.entry(screen.id.clone()).or_default().clone();
            let computer = state.behavior == snug_core::ScreenBehavior::Computer;
            let picker = {
                let mut pane = pane.lock().expect("secondary pane");
                pane.touch_size = (!computer).then_some((full.width as f32, full.height as f32));
                if let Some((display, bounds)) = pane.placed
                    && display == full && !pane.settings.is_open() && !pane.picker_open
                    && let Some(region) = TouchPane::for_display(state, full, bounds)
                {
                    touch.push(region);
                }
                if pane.settings.is_open() {
                    pane.settings.sync_runtime_from(&self.settings);
                }
                pane.picker_open.then(|| (
                    self.controller.enabled_screens(), self.controller.screen_for_current_uu_device(),
                ))
            };
            let screen = screen.clone();
            let state = state.clone();
            let screenshot = self.config.screenshot;
            let settings = self.desktop_settings.clone();
            let palette = self.palette;
            let library = Arc::clone(&self.library);
            let label = crate::controller::screen_label(&screen);

            // eframe calls raw_input_hook for deferred viewports, but skips it for immediate ones.
            ctx.show_viewport_deferred(viewport, builder, move |ui, class| {
                let child = ui.ctx().clone();
                if class == egui::ViewportClass::Immediate {
                    return;
                }
                let mut pane = pane.lock().expect("secondary pane");
                if pane.pending.is_some() {
                    return;
                }
                if child.input(|input| input.viewport().close_requested()) {
                    pane.pending = Some(PaneAction::Library(ComputerAction::Library(LibraryAction::Dismiss)));
                    child.request_repaint_of(egui::ViewportId::ROOT);
                    return;
                }
                pane.shots.poll();
                let showing_bar = state.placed.is_some() && !state.list_visible && !pane.shots.is_open();
                let modal = pane.settings.is_open() || pane.picker_open;
                let bounds = if modal {
                    full
                } else if computer {
                    pane.computer.bounds(full, child.pixels_per_point() as f64)
                } else if showing_bar {
                    bar
                } else {
                    full
                };
                let mut request = snug_win::PlacementRequest::new(bounds);
                request.no_activate = !modal && if computer { !pane.computer.expanded } else { showing_bar };
                request.focus_if_activated = !modal && computer && pane.computer.expanded && pane.computer.request_focus();
                let placed = pane.place(&title, &request).then_some((full, bounds));
                if placed != pane.placed {
                    pane.placed = placed;
                    child.request_repaint_of(egui::ViewportId::ROOT);
                }
                if placed.is_none() { return; }

                if pane.picker_open {
                    if let Some((screens, matched)) = &picker
                        && let Some(choice) = screen_picker(ui, screens.clone(), Some(&screen.id), matched.as_deref())
                    {
                        pane.choose_screen(choice, &screen);
                        child.request_repaint_of(egui::ViewportId::ROOT);
                    }
                    return;
                }
                if pane.settings.is_open() {
                    settings.show_secondary_settings(ui, &mut pane.settings);
                    return;
                }

                let action = if computer {
                    pane.mobile.hide();
                    pane.computer.screen_name.clone_from(&label);
                    pane.computer.show(ui, &mut library.lock().expect("library"), full, &state, false)
                } else if pane.shots.is_open() {
                    pane.mobile.hide();
                    pane.shots.show(&child);
                    None
                } else if showing_bar {
                    pane.mobile.hide();
                    let constrained = matches!(state.notice, Some(snug_core::desk::DeskNotice::WindowTooLarge { .. }));
                    let mut action = None;
                    egui::CentralPanel::default().frame(crate::theme::home_bar_frame(palette))
                        .show(ui, |ui| {
                            ui.add_enabled_ui(state.work.is_none(), |ui| {
                                action = return_bar(ui, screenshot, constrained, state.placed.as_ref(), palette);
                            });
                        });
                    if let (Some(action), Some(placed)) = (action, state.placed.as_ref()) {
                        pane.pending = Some(PaneAction::Bar(action, placed.window.key));
                        child.request_repaint_of(egui::ViewportId::ROOT);
                    }
                    None
                } else {
                    pane.computer.hide();
                    pane.mobile.show(ui, &mut library.lock().expect("library"), &state, palette, false, &label)
                        .map(ComputerAction::Library)
                };
                if let Some(action) = action {
                    pane.handle_action(action, &screen);
                    child.request_repaint_of(egui::ViewportId::ROOT);
                }
            });
            ctx.request_repaint_of(viewport);
        }
        touch
    }
}

impl SecondaryPane {
    fn place(&mut self, title: &str, request: &snug_win::PlacementRequest) -> bool {
        let Some(window) = self.native_window
            .filter(|&handle| snug_win::window::own_window_has_title(handle, title))
            .or_else(|| snug_win::find_own_window(title))
        else { return false };
        let placed = snug_win::placement_matches(window, request, 2.0)
            || (snug_win::placement::apply_background(window, request)
                && snug_win::placement_matches(window, request, 2.0));
        self.native_window = placed.then_some(window);
        placed
    }

    fn handle_action(&mut self, action: ComputerAction, screen: &ScreenConfig) {
        match action {
            ComputerAction::Library(LibraryAction::Screens | LibraryAction::Settings) => {
                self.mobile.hide();
                self.computer.hide();
                if matches!(action, ComputerAction::Library(LibraryAction::Screens)) {
                    self.picker_open = true;
                } else {
                    self.settings.open_screen_detail(screen, true);
                }
            }
            action => self.pending = Some(PaneAction::Library(action)),
        }
    }

    fn choose_screen(&mut self, choice: ScreenChoice, screen: &ScreenConfig) {
        self.picker_open = false;
        match choice {
            ScreenChoice::Cancel => {}
            ScreenChoice::Settings => self.settings.open_screen_detail(screen, true),
            ScreenChoice::Select(id) => self.pending = Some(PaneAction::Select(id)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secondary_picker_only_queues_a_switch_after_a_row_click() {
        let ctx = egui::Context::default();
        ctx.set_embed_viewports(false);
        crate::embedded_fonts::install(&ctx).unwrap();
        crate::theme::apply(&ctx, false);
        let screen = ScreenConfig::default();
        let viewport = viewport_id(&screen.id);
        let mut pane = SecondaryPane::default();
        let open = |pane: &mut SecondaryPane| {
            pane.handle_action(ComputerAction::Library(LibraryAction::Screens), &screen);
            assert!(pane.picker_open && pane.pending.is_none());
        };
        let render = |pane: &mut SecondaryPane, events: Vec<egui::Event>| {
            let mut raw = egui::RawInput {
                viewport_id: viewport,
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(720.0, 400.0))),
                events,
                ..Default::default()
            };
            raw.viewports.entry(viewport).or_default().parent = Some(egui::ViewportId::ROOT);
            let mut output = ctx.run_ui(raw, |ui| {
                if pane.picker_open && let Some(choice) = screen_picker(
                    ui, (1..=4).map(|n| (n.to_string(), format!("屏幕 {n}"))).collect(),
                    Some("2"), Some("4"),
                ) {
                    pane.choose_screen(choice, &screen);
                }
            });
            output.textures_delta.clear();
            output
        };
        let click = |pane: &mut SecondaryPane, label: &str| {
            open(pane);
            render(pane, vec![]);
            render(pane, vec![]);
            let output = render(pane, vec![]);
            let pos = output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    let rect = text.galley.rect.translate(text.pos.to_vec2());
                    assert!(shape.clip_rect.expand(1.0).contains_rect(rect));
                    Some(rect.center())
                }
                _ => None,
            }).unwrap_or_else(|| panic!("missing {label}"));
            for pressed in [true, false] {
                render(pane, vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton { pos, pressed, button: egui::PointerButton::Primary,
                        modifiers: egui::Modifiers::NONE },
                ]);
            }
            assert!(!pane.picker_open);
        };
        click(&mut pane, "取消");
        assert!(pane.pending.is_none());
        open(&mut pane);
        render(&mut pane, vec![]);
        render(&mut pane, vec![egui::Event::Key {
            key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert!(!pane.picker_open && pane.pending.is_none());
        click(&mut pane, "屏幕 1");
        assert!(matches!(pane.pending.take(), Some(PaneAction::Select(id)) if id == "1"));
        open(&mut pane);
        pane.choose_screen(ScreenChoice::Settings, &screen);
        assert_eq!(pane.settings.live_screen(), Some(screen.id.as_str()));
        assert!(pane.pending.is_none());
    }
}
