use eframe::egui;
use snug_core::Rect;
use snug_core::apps::AppAction;
use snug_core::windows::{AppInfo, WindowInfo, WindowKey};
use std::collections::HashSet;

use crate::library::{Library, LibraryView};
use crate::mobile_library::LibraryAction;

#[derive(Default)]
pub(crate) struct ComputerLibrary {
    pub(crate) expanded: bool,
    pub(crate) screen_name: String,
    query: String,
    focus_search: bool,
    view: LibraryView,
}

fn pin_context_menu(
    response: &egui::Response,
    library: &Library,
    app: &AppInfo,
    enabled: bool,
    action: &mut Option<ComputerAction>,
) {
    response
        .clone()
        .on_hover_text(if library.is_pinned(&app.app_id) {
            "已置顶，可右键取消置顶"
        } else {
            "未置顶，可右键置顶"
        });
    response.context_menu(|ui| {
        let label = if library.is_pinned(&app.app_id) {
            "取消置顶"
        } else {
            "置顶"
        };
        if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
            *action = Some(ComputerAction::Library(LibraryAction::TogglePin(
                app.app_id.clone(),
            )));
            ui.close();
        }
    });
}

pub(crate) enum ComputerAction {
    Focus(WindowInfo),
    Return(WindowKey),
    Library(LibraryAction),
}

#[cfg(test)]
#[test]
fn desktop_header_switches_the_displayed_screen_only_outside_preview() {
    for preview in [false, true] {
        let ctx = egui::Context::default();
        let mut dock = ComputerLibrary { expanded: true, screen_name: "书桌平板".into(), ..Default::default() };
        let mut library = Library::default();
        let mut request = None;
        let mut frame = |events| ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 600.0))),
            events, ..Default::default()
        }, |ctx| {
            request = dock.show(ctx, &mut library, Rect::new(0.0, 0.0, 320.0, 600.0), false, &HashSet::new(), preview);
        });
        let output = frame(Vec::new());
        let center = |label: &str| output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text() == label => Some(text.galley.rect.translate(text.pos.to_vec2()).center()),
            _ => None,
        }).unwrap();
        assert!(center("书桌平板 · 桌面模式").x < 320.0);
        let pos = center("切换到触摸模式");
        for pressed in [true, false] {
            frame(vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
            }]);
        }
        assert_eq!(matches!(request, Some(ComputerAction::Library(LibraryAction::SwitchToTouch))), !preview);
    }
}

#[cfg(test)]
mod pin_context_menu_tests {
    use super::*;
    use snug_core::windows::RunningApp;

    fn fixture() -> (egui::Context, ComputerLibrary, Library) {
        (
            egui::Context::default(),
            ComputerLibrary {
                expanded: true,
                ..Default::default()
            },
            Library::with_data(
                vec![AppInfo {
                    app_id: "fixture.exe".into(),
                    name: "Fixture".into(),
                    executable_path: None,
                    launch_target: None,
                    arguments: None,
                    working_directory: None,
                }],
                Vec::new(),
            ),
        )
    }

    fn fixture_with_window() -> (egui::Context, ComputerLibrary, Library) {
        let (ctx, dock, _) = fixture();
        let app = AppInfo {
            app_id: "fixture.exe".into(),
            name: "Fixture".into(),
            executable_path: None,
            launch_target: None,
            arguments: None,
            working_directory: None,
        };
        let window = WindowInfo {
            key: WindowKey::new(991234, 7),
            app_name: app.name.clone(),
            app_id: Some(app.app_id.clone()),
            title: "Fixture document".into(),
            minimized: false,
        };
        let library = Library::with_data(
            vec![app.clone()],
            vec![RunningApp {
                app,
                pid: window.key.pid,
                windows: vec![window],
            }],
        );
        (ctx, dock, library)
    }

    fn frame_output(
        ctx: &egui::Context,
        dock: &mut ComputerLibrary,
        library: &mut Library,
        preview: bool,
        events: Vec<egui::Event>,
    ) -> (Option<ComputerAction>, egui::FullOutput) {
        frame_output_with_busy(ctx, dock, library, false, preview, events)
    }

    fn frame_output_with_busy(
        ctx: &egui::Context,
        dock: &mut ComputerLibrary,
        library: &mut Library,
        busy: bool,
        preview: bool,
        events: Vec<egui::Event>,
    ) -> (Option<ComputerAction>, egui::FullOutput) {
        let mut request = None;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(320.0, 600.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                request = dock.show(
                    ctx,
                    library,
                    Rect::new(0.0, 0.0, 320.0, 600.0),
                    busy,
                    &HashSet::new(),
                    preview,
                );
            },
        );
        (request, output)
    }

    fn pointer_click(
        ctx: &egui::Context,
        dock: &mut ComputerLibrary,
        library: &mut Library,
        preview: bool,
        pos: egui::Pos2,
        button: egui::PointerButton,
    ) -> (Option<ComputerAction>, egui::FullOutput) {
        pointer_click_with_busy(ctx, dock, library, false, preview, pos, button)
    }

    fn pointer_click_with_busy(
        ctx: &egui::Context,
        dock: &mut ComputerLibrary,
        library: &mut Library,
        busy: bool,
        preview: bool,
        pos: egui::Pos2,
        button: egui::PointerButton,
    ) -> (Option<ComputerAction>, egui::FullOutput) {
        let mut request = None;
        let mut output = egui::FullOutput::default();
        for pressed in [true, false] {
            let (current, next_output) = frame_output_with_busy(
                ctx,
                dock,
                library,
                busy,
                preview,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            request = current.or(request);
            output = next_output;
        }
        (request, output)
    }

    fn text_rect(output: &egui::FullOutput, expected: &str) -> Option<egui::Rect> {
        output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text() == expected => {
                Some(text.galley.rect.translate(text.pos.to_vec2()))
            }
            _ => None,
        })
    }

    fn open_pin_menu(
        ctx: &egui::Context,
        dock: &mut ComputerLibrary,
        library: &mut Library,
        preview: bool,
        output: &egui::FullOutput,
        app_label: &str,
    ) -> egui::FullOutput {
        let pos = text_rect(output, app_label)
            .expect("application row or shortcut is visible")
            .center();
        pointer_click(
            ctx,
            dock,
            library,
            preview,
            pos,
            egui::PointerButton::Secondary,
        );
        frame_output(ctx, dock, library, preview, Vec::new()).1
    }

    #[test]
    fn desktop_app_row_is_the_primary_open_action() {
        let (ctx, mut dock, mut library) = fixture();
        let (_, output) = frame_output(&ctx, &mut dock, &mut library, false, Vec::new());
        let app = text_rect(&output, "Fixture").expect("the application row displays the app name");
        let (request, _) = pointer_click(
            &ctx,
            &mut dock,
            &mut library,
            false,
            app.center(),
            egui::PointerButton::Primary,
        );
        assert!(matches!(
            request,
            Some(ComputerAction::Library(LibraryAction::App(AppAction::Open(app))))
                if app.app_id == "fixture.exe"
        ));
    }

    #[test]
    fn desktop_app_row_uses_context_menu_to_pin_without_launching() {
        let (ctx, mut dock, mut library) = fixture();
        let (_, output) = frame_output(&ctx, &mut dock, &mut library, false, Vec::new());
        let output = open_pin_menu(&ctx, &mut dock, &mut library, false, &output, "Fixture");
        let pin = text_rect(&output, "置顶").expect("context menu offers pin action");
        let (request, _) = pointer_click(
            &ctx,
            &mut dock,
            &mut library,
            false,
            pin.center(),
            egui::PointerButton::Primary,
        );
        assert!(matches!(
            request,
            Some(ComputerAction::Library(LibraryAction::TogglePin(ref id))) if id == "fixture.exe"
        ));
        assert!(
            !library.is_pinned("fixture.exe"),
            "the owner persists the pin action"
        );
    }

    #[test]
    fn pinned_shortcut_context_menu_can_unpin() {
        let (ctx, mut dock, mut library) = fixture();
        library.set_pins(&["fixture.exe".into()]);
        let (_, output) = frame_output(&ctx, &mut dock, &mut library, false, Vec::new());
        let output = open_pin_menu(&ctx, &mut dock, &mut library, false, &output, "Fixture");
        let unpin = text_rect(&output, "取消置顶").expect("context menu offers unpin action");
        let (request, _) = pointer_click(
            &ctx,
            &mut dock,
            &mut library,
            false,
            unpin.center(),
            egui::PointerButton::Primary,
        );
        assert!(matches!(
            request,
            Some(ComputerAction::Library(LibraryAction::TogglePin(ref id))) if id == "fixture.exe"
        ));
        assert!(
            library.is_pinned("fixture.exe"),
            "the owner persists the unpin action"
        );
    }

    #[test]
    fn preview_context_menu_shows_but_cannot_change_pins() {
        let (ctx, mut dock, mut library) = fixture();
        let (_, output) = frame_output(&ctx, &mut dock, &mut library, true, Vec::new());
        let output = open_pin_menu(&ctx, &mut dock, &mut library, true, &output, "Fixture");
        let pin = text_rect(&output, "置顶").expect("read-only preview shows current affordance");
        let (request, _) = pointer_click(
            &ctx,
            &mut dock,
            &mut library,
            true,
            pin.center(),
            egui::PointerButton::Primary,
        );
        assert!(request.is_none());
        assert!(!library.is_pinned("fixture.exe"));
    }

    #[test]
    fn window_row_context_menu_pins_its_app_without_pulling_the_window() {
        let (ctx, mut dock, mut library) = fixture_with_window();
        let (_, output) = frame_output(&ctx, &mut dock, &mut library, false, Vec::new());
        let move_action = text_rect(&output, "移至此屏").expect("window row has a move action");
        let (secondary_action, _) = pointer_click(
            &ctx,
            &mut dock,
            &mut library,
            false,
            move_action.center(),
            egui::PointerButton::Secondary,
        );
        assert!(secondary_action.is_none(), "right-click must not move the window");

        let menu = frame_output(&ctx, &mut dock, &mut library, false, Vec::new()).1;
        let pin = text_rect(&menu, "置顶").expect("window context menu pins its owning app");
        let (request, _) = pointer_click(
            &ctx,
            &mut dock,
            &mut library,
            false,
            pin.center(),
            egui::PointerButton::Primary,
        );
        assert!(matches!(
            request,
            Some(ComputerAction::Library(LibraryAction::TogglePin(ref id))) if id == "fixture.exe"
        ));
        assert!(!library.is_pinned("fixture.exe"), "the owner persists the pin action");
    }

    #[test]
    fn window_row_pin_menu_respects_preview_and_busy_guards() {
        let (ctx, mut dock, mut library) = fixture_with_window();
        let (_, output) = frame_output(&ctx, &mut dock, &mut library, true, Vec::new());
        let move_action = text_rect(&output, "移至此屏").expect("window row is visible in preview");
        pointer_click(
            &ctx,
            &mut dock,
            &mut library,
            true,
            move_action.center(),
            egui::PointerButton::Secondary,
        );
        let menu = frame_output(&ctx, &mut dock, &mut library, true, Vec::new()).1;
        let pin = text_rect(&menu, "置顶").expect("preview keeps the menu inspectable");
        let (request, _) = pointer_click(
            &ctx,
            &mut dock,
            &mut library,
            true,
            pin.center(),
            egui::PointerButton::Primary,
        );
        assert!(request.is_none());
        assert!(!library.is_pinned("fixture.exe"));

        let (ctx, mut dock, mut library) = fixture_with_window();
        let (_, output) =
            frame_output_with_busy(&ctx, &mut dock, &mut library, true, false, Vec::new());
        let move_action = text_rect(&output, "移至此屏").expect("busy window row remains visible");
        let (request, output) = pointer_click_with_busy(
            &ctx,
            &mut dock,
            &mut library,
            true,
            false,
            move_action.center(),
            egui::PointerButton::Secondary,
        );
        assert!(request.is_none());
        assert!(text_rect(&output, "置顶").is_none(), "busy state blocks the context action");
        let (request, _) = pointer_click_with_busy(
            &ctx,
            &mut dock,
            &mut library,
            true,
            false,
            move_action.center(),
            egui::PointerButton::Primary,
        );
        assert!(request.is_none(), "busy state blocks the window move too");
        assert!(!library.is_pinned("fixture.exe"));
    }

    fn contains_text(output: &egui::FullOutput, expected: &str) -> bool {
        text_rect(output, expected).is_some()
    }

    #[test]
    fn desktop_hiding_keeps_normal_search_filter() {
        let (ctx, mut dock, mut library) = fixture();
        dock.query = "missing application".into();
        assert!(
            frame_output(&ctx, &mut dock, &mut library, false, Vec::new())
                .0
                .is_none()
        );
        dock.hide();
        let (request, output) = frame_output(&ctx, &mut dock, &mut library, false, Vec::new());
        assert!(request.is_none());
        assert_eq!(dock.query, "missing application");
        assert!(contains_text(&output, "没有匹配的应用或窗口"));
        assert!(!contains_text(&output, "Fixture"));
    }
}
impl ComputerLibrary {
    pub(crate) fn hide(&mut self) {
        self.view.hide();
    }

    pub(crate) fn request_focus(&self) -> bool {
        self.focus_search
    }

    pub(crate) fn bounds(&self, screen: Rect, scale: f64) -> Rect {
        let (width, height) = if self.expanded {
            (460.0, 660.0)
        } else {
            (46.0, 116.0)
        };
        let width = screen.width.min(width * scale);
        let height = screen.height.min(height * scale);
        Rect::new(
            screen.x,
            screen.y + (screen.height - height) / 2.0,
            width,
            height,
        )
    }

    pub(crate) fn show(
        &mut self,
        ctx: &egui::Context,
        library: &mut Library,
        screen: Rect,
        busy: bool,
        borrowed: &HashSet<WindowKey>,
        preview: bool,
    ) -> Option<ComputerAction> {
        let mut action = None;
        egui::CentralPanel::default().show(ctx, |ui| {
            crate::theme::compact_controls(ui);
            if !self.expanded {
                self.hide();
                if ui
                    .add_sized(ui.available_size(), egui::Button::new("应用\n资源库"))
                    .on_hover_text("打开电脑屏 App 资源库")
                    .clicked()
                {
                    self.expanded = true;
                    self.focus_search = true;
                    if library.needs_scan(true) {
                        library.start_scan();
                    }
                    ctx.request_repaint();
                }
                return;
            }
            let escape = ctx.input(|input| input.key_pressed(egui::Key::Escape));
            let mut close = escape;
            ui.strong(format!("{} · 桌面模式", self.screen_name));
            if ui.add_enabled(!busy && !preview, egui::Button::new("切换到触摸模式"))
                .on_hover_text("先归还此屏上的窗口，再切换到触摸模式。").clicked() {
                action = Some(ComputerAction::Library(LibraryAction::SwitchToTouch));
            }
            ui.horizontal_wrapped(|ui| {
                ui.heading("App 资源库");
                close |= ui
                    .button(if preview { "关闭预览" } else { "关闭" })
                    .clicked();
                if ui.button("切换屏幕").clicked() {
                    action = Some(ComputerAction::Library(LibraryAction::Screens));
                }
                if !borrowed.is_empty()
                    && ui
                        .add_enabled(!busy, egui::Button::new("全部还原"))
                        .clicked()
                {
                    action = Some(ComputerAction::Library(LibraryAction::RestorePlaced));
                }
            });
            if close {
                self.expanded = false;
                self.hide();
                ctx.request_repaint();
                if preview {
                    action = Some(ComputerAction::Library(LibraryAction::ClosePreview));
                }
                return;
            }
            let search = ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text("搜索应用或窗口")
                    .desired_width(f32::INFINITY),
            );
            if std::mem::take(&mut self.focus_search) {
                search.request_focus();
            }
            if !library.scanned_once {
                ui.spinner();
                return;
            }
            self.view.refresh(library, library.ordered_running());
            let rows = rows(library, &self.view, screen, &self.query);
            if rows.iter().all(Vec::is_empty) {
                ui.label("没有匹配的应用或窗口");
            }
            let submit = !busy
                && (search.has_focus() || search.lost_focus())
                && ui.input(|input| input.key_pressed(egui::Key::Enter))
                && !self.query.trim().is_empty();
            ui.add_enabled_ui(!busy, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if self.query.trim().is_empty() {
                            let pinned = library.pinned_apps();
                            if !pinned.is_empty() {
                                ui.strong("置顶");
                                ui.horizontal_wrapped(|ui| {
                                    for app in &pinned {
                                        let response = ui
                                            .add_sized(
                                                [100.0, 44.0],
                                                egui::Button::new(&app.name).truncate(),
                                            )
                                            .on_hover_text(&app.name);
                                        pin_context_menu(
                                            &response,
                                            library,
                                            app,
                                            !preview,
                                            &mut action,
                                        );
                                        if response.clicked() {
                                            action = Some(match library.action_for(app) {
                                                AppAction::Pull(window)
                                                    if !window.minimized
                                                        && library.location(window.key).is_some_and(
                                                            |(bounds, _)| screen.contains(bounds.center()),
                                                        ) => ComputerAction::Focus(window),
                                                request => ComputerAction::Library(LibraryAction::App(request)),
                                            });
                                        }
                                    }
                                });
                            }
                        }
                        for (heading, group) in
                            ["此屏幕", "其他位置", "无窗口"].into_iter().zip(rows)
                        {
                            if group.is_empty() {
                                continue;
                            }
                            ui.add_space(8.0);
                            ui.strong(heading);
                            for (index, row) in group.into_iter().enumerate() {
                                let (label, verb) = row.text(library);
                                let clicked = ui
                                    .push_id((heading, index), |ui| {
                                        ui.horizontal(|ui| {
                                            let restore = matches!(
                                                &row,
                                                Row::Window(window, _) if borrowed.contains(&window.key)
                                            );
                                            let width = (ui.available_width()
                                                - if restore { 76.0 } else { 0.0 })
                                                .max(0.0);
                                            let (rect, _) =
                                                ui.allocate_exact_size(egui::vec2(width, 44.0), egui::Sense::hover());
                                            let response = ui.interact(
                                                rect,
                                                ui.make_persistent_id("primary-row-action"),
                                                egui::Sense::click(),
                                            );
                                            response.widget_info(|| {
                                                egui::WidgetInfo::labeled(
                                                    egui::WidgetType::Button,
                                                    ui.is_enabled(),
                                                    format!("{verb} · {label}"),
                                                )
                                            });
                                            let palette = crate::theme::palette(ui.visuals().dark_mode);
                                            if response.hovered() || response.has_focus() {
                                                ui.painter().rect_filled(rect, 6.0, palette.card_hover);
                                            }
                                            let verb_width = 64.0_f32.min(rect.width());
                                            let label_rect = egui::Rect::from_min_max(
                                                rect.min + egui::vec2(12.0, 0.0),
                                                egui::pos2(rect.right() - verb_width - 8.0, rect.bottom()),
                                            );
                                            ui.painter()
                                                .with_clip_rect(label_rect)
                                                .text(
                                                    label_rect.left_center(),
                                                    egui::Align2::LEFT_CENTER,
                                                    &label,
                                                    egui::FontId::proportional(14.0),
                                                    palette.text,
                                                );
                                            ui.painter().text(
                                                rect.right_center() - egui::vec2(12.0, 0.0),
                                                egui::Align2::RIGHT_CENTER,
                                                verb,
                                                egui::FontId::proportional(13.0),
                                                palette.accent,
                                            );
                                            if let Some(app) = row.pinnable_app(library) {
                                                pin_context_menu(
                                                    &response,
                                                    library,
                                                    app,
                                                    !preview,
                                                    &mut action,
                                                );
                                            }
                                            let clicked = response.clicked();
                                            response.on_hover_text(&label);
                                            if let Row::Window(window, _) = &row
                                                && restore
                                                && ui
                                                    .add_sized([72.0, 44.0], egui::Button::new("还原"))
                                                    .clicked()
                                            {
                                                action = Some(ComputerAction::Return(window.key));
                                            }
                                            clicked
                                        })
                                        .inner
                                    })
                                    .inner;
                                if clicked || (submit && action.is_none()) {
                                    action = Some(row.into_action());
                                }
                            }
                        }
                    });
            });
            if !preview
                && matches!(
                    action,
                    Some(ComputerAction::Focus(_) | ComputerAction::Library(LibraryAction::App(_)))
                )
            {
                self.expanded = false;
                self.hide();
                ctx.request_repaint();
            }
        });
        action
    }
}

enum Row {
    Window(WindowInfo, bool),
    App(AppInfo),
}

impl Row {
    fn pinnable_app<'a>(&'a self, library: &'a Library) -> Option<&'a AppInfo> {
        match self {
            Self::App(app) => Some(app),
            Self::Window(window, _) => library
                .running()
                .iter()
                .find(|running| running.pid == window.key.pid)
                .map(|running| &running.app),
        }
    }

    fn text(&self, library: &Library) -> (String, &'static str) {
        match self {
            Self::Window(window, true) => (window.label(), "切换"),
            Self::Window(window, false) => {
                let location = library.location(window.key).map(|(_, name)| name.as_str())
                    .unwrap_or("屏幕未知");
                let state = if window.minimized { " · 已最小化" } else { "" };
                (format!("{location}{state} · {}", window.label()), "移至此屏")
            }
            Self::App(app) => (app.name.clone(), "打开"),
        }
    }

    fn into_action(self) -> ComputerAction {
        match self {
            Self::Window(window, true) => ComputerAction::Focus(window),
            Self::Window(window, false) => {
                ComputerAction::Library(LibraryAction::App(AppAction::Pull(window)))
            }
            Self::App(app) => ComputerAction::Library(LibraryAction::App(AppAction::Open(app))),
        }
    }
}

fn rows(library: &Library, view: &LibraryView, screen: Rect, query: &str) -> [Vec<Row>; 3] {
    let mut groups = [Vec::new(), Vec::new(), Vec::new()];
    for app in &view.running {
        let app_matches = library.matches_search(&app.app, query);
        if app_matches && app.windows.is_empty() {
            groups[2].push(Row::App(app.app.clone()));
        }
        for window in &app.windows {
            if !app_matches && !snug_core::pinyin::matches(&window.title, query.trim()) {
                continue;
            }
            let here = !window.minimized
                && library
                    .location(window.key)
                    .is_some_and(|(bounds, _)| screen.contains(bounds.center()));
            groups[usize::from(!here)].push(Row::Window(window.clone(), here));
        }
    }
    groups[2].extend(
        view.installed
            .iter()
            .filter(|app| library.matches_search(app, query))
            .filter(|app| {
                !view
                    .running
                    .iter()
                    .any(|running| running.app.app_id.eq_ignore_ascii_case(&app.app_id))
            })
            .cloned()
            .map(Row::App),
    );
    groups
}
