use eframe::egui;
use snug_core::Rect;
use snug_core::apps::AppAction;
use snug_core::windows::{AppInfo, WindowInfo, WindowKey};
use std::collections::HashSet;

use crate::library::{Library, LibraryView, pin_button_at, pin_button_id};
use crate::mobile_library::LibraryAction;

#[derive(Default)]
pub(crate) struct ComputerLibrary {
    pub(crate) expanded: bool,
    pub(crate) screen_name: String,
    query: String,
    focus_search: bool,
    managing_pins: bool,
    view: LibraryView,
}

fn manage_pins_id() -> egui::Id {
    egui::Id::new(("computer-library", "manage-pins"))
}

fn pin_selection_id(app_id: &str) -> egui::Id {
    pin_button_id(app_id).with("computer-library-management")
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
mod pin_management_tests {
    use super::*;

    fn fixture() -> (egui::Context, ComputerLibrary, Library) {
        (
            egui::Context::default(),
            ComputerLibrary { expanded: true, ..Default::default() },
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

    fn frame(
        ctx: &egui::Context,
        dock: &mut ComputerLibrary,
        library: &mut Library,
        preview: bool,
        events: Vec<egui::Event>,
    ) -> Option<ComputerAction> {
        frame_output(ctx, dock, library, preview, events).0
    }

    fn frame_output(
        ctx: &egui::Context,
        dock: &mut ComputerLibrary,
        library: &mut Library,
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
                    false,
                    &HashSet::new(),
                    preview,
                );
            },
        );
        (request, output)
    }

    fn click(
        ctx: &egui::Context,
        dock: &mut ComputerLibrary,
        library: &mut Library,
        preview: bool,
        pos: egui::Pos2,
    ) -> Option<ComputerAction> {
        let mut request = None;
        for pressed in [true, false] {
            request = frame(ctx, dock, library, preview, vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]).or(request);
        }
        request
    }

    fn enter_management(
        ctx: &egui::Context,
        dock: &mut ComputerLibrary,
        library: &mut Library,
        preview: bool,
    ) {
        for _ in 0..2 {
            assert!(frame(ctx, dock, library, preview, Vec::new()).is_none());
        }
        assert!(ctx.read_response(pin_selection_id("fixture.exe")).is_none());
        let entry = ctx.read_response(manage_pins_id()).expect("management entry");
        assert!(entry.enabled());
        assert_eq!(entry.rect.height(), 44.0);
        assert!(click(ctx, dock, library, preview, entry.rect.center()).is_none());
        assert!(dock.managing_pins);
        assert!(frame(ctx, dock, library, preview, Vec::new()).is_none());
    }

    #[test]
    fn desktop_pins_require_management_and_done_keeps_library_open() {
        let (ctx, mut dock, mut library) = fixture();
        dock.query = "Fixture".into();
        enter_management(&ctx, &mut dock, &mut library, false);
        assert!(dock.query.is_empty());
        assert!(ctx.read_response(pin_selection_id("fixture.exe")).is_some());
        let done = ctx.read_response(manage_pins_id()).unwrap();
        assert!(click(&ctx, &mut dock, &mut library, false, done.rect.center()).is_none());
        assert!(!dock.managing_pins);
        assert!(dock.expanded);
        assert!(frame(&ctx, &mut dock, &mut library, false, Vec::new()).is_none());
        assert!(ctx.read_response(pin_selection_id("fixture.exe")).is_none());
    }

    #[test]
    fn desktop_management_row_can_unpin_without_opening_the_app() {
        let (ctx, mut dock, mut library) = fixture();
        library.set_pins(&["fixture.exe".into()]);
        enter_management(&ctx, &mut dock, &mut library, false);
        let row = ctx.read_response(pin_selection_id("fixture.exe")).unwrap();
        assert!(row.enabled());
        assert_eq!(row.rect.height(), 44.0);
        assert!(row.rect.width() > 200.0);
        let pos = egui::pos2(row.rect.right() - 12.0, row.rect.center().y);
        let request = click(&ctx, &mut dock, &mut library, false, pos);
        assert!(matches!(
            request,
            Some(ComputerAction::Library(LibraryAction::TogglePin(ref id))) if id == "fixture.exe"
        ));
        assert!(library.is_pinned("fixture.exe"), "only the controller accepts the change");
        assert!(library.toggle_pin("fixture.exe").is_empty());
        assert!(frame(&ctx, &mut dock, &mut library, false, Vec::new()).is_none());
        assert_eq!(ctx.read_response(pin_selection_id("fixture.exe")).unwrap().rect, row.rect);
        assert!(!library.is_pinned("fixture.exe"));
        assert!(dock.managing_pins && dock.expanded);
    }

    #[test]
    fn desktop_preview_allows_inspection_but_disables_pin_changes() {
        for pinned in [false, true] {
            let (ctx, mut dock, mut library) = fixture();
            if pinned {
                library.set_pins(&["fixture.exe".into()]);
            }
            enter_management(&ctx, &mut dock, &mut library, true);
            let row = ctx.read_response(pin_selection_id("fixture.exe")).unwrap();
            assert!(!row.enabled());
            assert!(click(&ctx, &mut dock, &mut library, true, row.rect.center()).is_none());
            assert_eq!(library.is_pinned("fixture.exe"), pinned);
            assert!(dock.managing_pins && dock.expanded);
        }
    }

    #[test]
    fn desktop_management_enter_never_launches_a_search_result() {
        let (ctx, mut dock, mut library) = fixture();
        dock.managing_pins = true;
        dock.focus_search = true;
        dock.query = "Fixture".into();
        assert!(frame(&ctx, &mut dock, &mut library, false, Vec::new()).is_none());
        assert!(frame(&ctx, &mut dock, &mut library, false, vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]).is_none());
        assert!(!library.is_pinned("fixture.exe"));
        assert!(dock.managing_pins && dock.expanded);
    }

    fn contains_text(output: &egui::FullOutput, expected: &str) -> bool {
        output.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == expected)
        })
    }

    #[test]
    fn desktop_management_search_does_not_filter_normal_page_after_escape_or_hide() {
        for hide in [false, true] {
            let (ctx, mut dock, mut library) = fixture();
            enter_management(&ctx, &mut dock, &mut library, false);
            dock.query = "missing application".into();
            let (request, output) = frame_output(&ctx, &mut dock, &mut library, false, Vec::new());
            assert!(request.is_none());
            assert!(contains_text(&output, "没有匹配的应用"));
            assert!(!contains_text(&output, "Fixture"));

            let events = if hide {
                dock.hide();
                Vec::new()
            } else {
                vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }]
            };
            let (request, output) = frame_output(&ctx, &mut dock, &mut library, false, events);
            assert!(request.is_none());
            assert!(!dock.managing_pins && dock.expanded);
            assert!(contains_text(&output, "无窗口 · 打开应用"));
            assert!(contains_text(&output, "Fixture"));
            assert!(dock.query.is_empty());
        }
    }

    #[test]
    fn desktop_hiding_keeps_normal_search_filter() {
        let (ctx, mut dock, mut library) = fixture();
        dock.query = "missing application".into();
        assert!(frame(&ctx, &mut dock, &mut library, false, Vec::new()).is_none());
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
        if self.managing_pins {
            self.query.clear();
        }
        self.managing_pins = false;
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
            let mut close = escape && !self.managing_pins;
            if escape && self.managing_pins {
                self.managing_pins = false;
                self.query.clear();
            }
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
            ui.horizontal(|ui| {
                ui.strong(if self.managing_pins { "选择置顶应用" } else { "置顶" });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let response = ui.add_enabled_ui(!busy, |ui| {
                        let (_, rect) = ui.allocate_space(egui::vec2(88.0, 44.0));
                        let response = ui.interact(rect, manage_pins_id(), egui::Sense::click());
                        let label = if self.managing_pins { "完成" } else { "管理置顶" };
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
                        });
                        let palette = crate::theme::palette(ui.visuals().dark_mode);
                        if response.hovered() || response.has_focus() {
                            ui.painter().rect_filled(rect.shrink(2.0), 6.0, palette.card_hover);
                        }
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            label,
                            egui::FontId::proportional(14.0),
                            palette.accent,
                        );
                        response
                    }).inner;
                    if response.clicked() {
                        self.managing_pins = !self.managing_pins;
                        self.query.clear();
                    }
                });
            });
            let search = ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text(if self.managing_pins { "搜索应用" } else { "搜索应用或窗口" })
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
            if self.managing_pins {
                let apps = library.pin_candidates(&self.query);
                ui.add_enabled_ui(!busy && !preview, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("computer-pin-management")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if apps.is_empty() {
                                ui.label("没有匹配的应用");
                            }
                            for app in apps {
                                let (_, rect) = ui.allocate_space(egui::vec2(ui.available_width(), 44.0));
                                if pin_button_at(ui, library, &app, rect, pin_selection_id(&app.app_id)).clicked() {
                                    action = Some(ComputerAction::Library(
                                        LibraryAction::TogglePin(app.app_id.clone()),
                                    ));
                                }
                            }
                        });
                });
                return;
            }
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
                            if pinned.is_empty() {
                                ui.weak("暂无置顶");
                            } else {
                                ui.horizontal_wrapped(|ui| {
                                    for app in &pinned {
                                        if ui.add_sized([100.0, 44.0], egui::Button::new(&app.name).truncate())
                                            .on_hover_text(&app.name).clicked()
                                        {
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
                            ["此屏幕 · 切换窗口", "其他位置 · 移至此屏", "无窗口 · 打开应用"].into_iter().zip(rows)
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
                                            let clicked = ui
                                                .add_sized([44.0, 44.0], egui::Button::new(verb))
                                                .clicked();
                                            if let Row::Window(window, _) = &row
                                                && borrowed.contains(&window.key)
                                                && ui
                                                    .add_sized(
                                                        [44.0, 44.0],
                                                        egui::Button::new("还原"),
                                                    )
                                                    .clicked()
                                            {
                                                action = Some(ComputerAction::Return(window.key));
                                            }
                                            ui.add(egui::Label::new(&label).truncate())
                                                .on_hover_text(label);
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
