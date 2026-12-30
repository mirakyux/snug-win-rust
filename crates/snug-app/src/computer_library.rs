use eframe::egui;
use snug_core::Rect;
use snug_core::apps::AppAction;
use snug_core::desk::{DeskNotice, DeskState};
use snug_core::windows::{AppInfo, WindowInfo, WindowKey};
use std::collections::HashSet;

use crate::library::{
    Library, LibraryView, not_open_label, other_apps_heading, pinned_heading, tab_labels,
    work_status,
};
use crate::mobile_library::{Glyph, LibraryAction, library_icon_control, notice_row};
use crate::theme::{self, Palette, tokens};

const PIN_BUTTON_WIDTH: f32 = tokens::DESKTOP_TARGET;
const PRIMARY_ROW_MIN_WIDTH: f32 = 190.0;

fn pin_control_id(app_id: &str) -> egui::Id {
    egui::Id::unique(("computer-library", "pin", app_id))
}

fn restore_control_id(window: WindowKey) -> egui::Id {
    egui::Id::unique(("computer-library", "restore", window))
}

#[derive(Default)]
pub(crate) struct ComputerLibrary {
    pub(crate) expanded: bool,
    pub(crate) screen_name: String,
    show_all: bool,
    query: String,
    focus_search: bool,
    search_target: Option<egui::Id>,
    view: LibraryView,
    previous_borrowed: HashSet<WindowKey>,
    previous_notice: Option<DeskNotice>,
}

fn pin_context_menu(
    response: &egui::Response,
    library: &Library,
    app: &AppInfo,
    enabled: bool,
    action: &mut Option<ComputerAction>,
) {
    response.context_menu(|ui| {
        let label = pin_label(library, app);
        if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
            *action = Some(ComputerAction::Library(LibraryAction::TogglePin(
                app.app_id.clone(),
            )));
            ui.close();
        }
    });
}

fn pin_label(library: &Library, app: &AppInfo) -> &'static str {
    if library.is_pinned(&app.app_id) {
        tr!("取消置顶", "Unpin", "ピン留めを外す")
    } else {
        tr!("置顶", "Pin", "ピン留め")
    }
}

fn pin_button(
    ui: &mut egui::Ui,
    library: &Library,
    app: &AppInfo,
    action: &mut Option<ComputerAction>,
) {
    let response = library_icon_control(
        ui,
        pin_control_id(&app.app_id),
        &format!("{} {}", pin_label(library, app), app.name),
        Glyph::Pin,
        theme::palette(ui.visuals().dark_mode),
        egui::vec2(PIN_BUTTON_WIDTH, tokens::DESKTOP_TARGET),
        library.is_pinned(&app.app_id),
        false,
    );
    if response.clicked() {
        *action = Some(ComputerAction::Library(LibraryAction::TogglePin(
            app.app_id.clone(),
        )));
    }
}

fn app_icon(
    ui: &egui::Ui,
    library: &mut Library,
    app: &AppInfo,
    rect: egui::Rect,
    palette: Palette,
) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    if let Some(icon) = library.icon(ui.ctx(), app) {
        ui.painter().image(
            icon.id(),
            rect,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    } else {
        ui.painter()
            .rect_filled(rect, tokens::DESKTOP_CONTROL_RADIUS, palette.field);
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            app.name.chars().next().unwrap_or('?'),
            egui::FontId::proportional(rect.height() * 0.5),
            palette.accent,
        );
    }
}

fn item_surface(ui: &egui::Ui, response: &egui::Response, selected: bool, palette: Palette) {
    if selected || response.hovered() || response.has_focus() {
        ui.painter().rect_filled(
            response.rect,
            tokens::DESKTOP_CONTROL_RADIUS,
            if selected {
                palette.selected_fill
            } else {
                palette.card_hover
            },
        );
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect,
            tokens::DESKTOP_CONTROL_RADIUS,
            theme::focus_stroke(palette),
            egui::StrokeKind::Inside,
        );
    }
}

fn line(
    ui: &egui::Ui,
    text: &str,
    width: f32,
    font: f32,
    color: egui::Color32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(
        text.to_owned(),
        egui::FontId::proportional(font),
        color,
        width.max(1.0),
    );
    job.wrap.max_rows = 1;
    ui.painter().layout_job(job)
}

#[derive(Clone, Copy)]
struct Row<'a> {
    app: &'a AppInfo,
    window: Option<&'a WindowInfo>,
    here: bool,
}

impl<'a> Row<'a> {
    fn id(self) -> egui::Id {
        egui::Id::unique((
            "computer-row",
            &self.app.app_id,
            self.window.map(|w| w.key),
            self.here,
        ))
    }

    fn action(self) -> ComputerAction {
        match self.window {
            Some(window) if self.here => ComputerAction::Focus(window.clone()),
            Some(window) => {
                ComputerAction::Library(LibraryAction::App(AppAction::Pull(window.clone())))
            }
            None => ComputerAction::Library(LibraryAction::App(AppAction::Open(self.app.clone()))),
        }
    }

    fn text(self, library: &Library) -> (&'a str, String, &'static str) {
        let mut detail = Vec::new();
        let (label, verb) = if let Some(window) = self.window {
            let label = if window.title.trim().is_empty() {
                self.app.name.as_str()
            } else {
                detail.push(self.app.name.as_str());
                &window.title
            };
            if !self.here {
                detail.push(library.location(window.key).map_or(
                    tr!("屏幕未知", "Unknown display", "画面不明"),
                    |(_, name)| snug_core::i18n::screen_name(name),
                ));
            }
            if window.minimized {
                detail.push(tr!("已最小化", "Minimized", "最小化"));
            }
            let verb = if self.here {
                tr!("切换", "Switch", "切り替え")
            } else {
                tr!("移至此屏", "Move here", "ここに移動")
            };
            (label, verb)
        } else {
            (self.app.name.as_str(), tr!("打开", "Open", "開く"))
        };
        if library.is_pinned(&self.app.app_id) {
            detail.push(tr!("已置顶", "Pinned", "ピン留め中"));
        }
        (label, detail.join(" · "), verb)
    }
}

fn on_screen(library: &Library, screen: Rect, window: &WindowInfo) -> bool {
    !window.minimized
        && library
            .location(window.key)
            .is_some_and(|(bounds, _)| screen.contains(bounds.center()))
}

fn rows<'a>(
    library: &Library,
    view: &'a LibraryView,
    screen: Rect,
    query: &str,
) -> [Vec<Row<'a>>; 4] {
    let mut groups = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for running in &view.running {
        let app = &running.app;
        let app_matches = library.matches_search(app, query);
        if app_matches && running.windows.is_empty() {
            groups[2].push(Row {
                app,
                window: None,
                here: false,
            });
        }
        for window in &running.windows {
            if !app_matches && !snug_core::pinyin::matches(&window.title, query.trim()) {
                continue;
            }
            let here = on_screen(library, screen, window);
            groups[usize::from(!here)].push(Row {
                app,
                window: Some(window),
                here,
            });
        }
    }
    if !query.trim().is_empty() {
        let running: HashSet<_> = view
            .running
            .iter()
            .map(|item| item.app.app_id.to_ascii_lowercase())
            .collect();
        groups[3].extend(
            view.installed
                .iter()
                .filter(|app| !running.contains(&app.app_id.to_ascii_lowercase()))
                .filter(|app| library.matches_search(app, query))
                .map(|app| Row {
                    app,
                    window: None,
                    here: false,
                }),
        );
    }
    groups
}

#[derive(Default)]
struct SearchSelection {
    target: Option<egui::Id>,
    reveal: bool,
    submit: bool,
}

impl SearchSelection {
    fn update(
        search: &egui::Response,
        groups: &[Vec<Row<'_>>; 4],
        previous: Option<egui::Id>,
    ) -> Self {
        let enter = search.lost_focus() && search.ctx.input(|i| i.key_pressed(egui::Key::Enter));
        if !(search.has_focus() || enter) || egui::Popup::is_any_open(&search.ctx) {
            return Self::default();
        }
        if enter {
            search.request_focus();
        }
        let mut rows = groups.iter().flatten();
        let count = rows.clone().count();
        if count == 0 {
            return Self::default();
        }
        // Keep the highlighted window, not its ordinal, across background scans.
        let current = if search.changed() {
            0
        } else {
            rows.clone()
                .position(|row| Some(row.id()) == previous)
                .unwrap_or(0)
        };
        let next = search.ctx.input(|i| {
            if i.key_pressed(egui::Key::ArrowDown) {
                (current + 1).min(count - 1)
            } else if i.key_pressed(egui::Key::ArrowUp) {
                current.saturating_sub(1)
            } else {
                current
            }
        });
        let target = rows.nth(next).map(|row| row.id());
        let changed = search.changed() || target != previous;
        Self {
            target,
            reveal: changed || enter,
            submit: enter && !changed,
        }
    }
}

struct DesktopContent<'a> {
    library: &'a mut Library,
    screen: Rect,
    palette: Palette,
    preview: bool,
    action: &'a mut Option<ComputerAction>,
}

impl DesktopContent<'_> {
    fn row(
        &mut self,
        ui: &mut egui::Ui,
        row: Row<'_>,
        show_pin: bool,
        restore: Option<WindowKey>,
        selection: &SearchSelection,
    ) {
        let count = u8::from(show_pin) + u8::from(restore.is_some());
        let gap = ui.spacing().item_spacing.x;
        let reserved = f32::from(count) * (tokens::DESKTOP_TARGET + gap);
        let inline = ui.available_width() - reserved >= PRIMARY_ROW_MIN_WIDTH;
        let width = ui.available_width() - if inline { reserved } else { 0.0 };
        ui.horizontal(|ui| {
            let (_, rect) = ui.allocate_space(egui::vec2(width, tokens::DESKTOP_TARGET));
            let response = ui.interact(rect, row.id(), egui::Sense::click());
            let selected = selection.target == Some(response.id);
            let (title, detail, verb) = row.text(self.library);
            let label = if detail.is_empty() {
                format!("{verb} · {title}")
            } else {
                format!("{verb} · {title} · {detail}")
            };
            // AccessKit builds widget_info under egui's context lock.
            let highlighted = selected || response.has_focus();
            response.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::Role::Button,
                    ui.is_enabled() && !self.preview,
                    highlighted,
                    &label,
                )
            });
            let palette = self.palette;
            item_surface(ui, &response, selected, palette);
            if selected && selection.reveal {
                response.scroll_to_me(None);
            }
            let icon = egui::Rect::from_center_size(
                rect.left_center() + egui::vec2(tokens::SPACE_L + tokens::SPACE_S, 0.0),
                egui::Vec2::splat(tokens::DESKTOP_ROW_ICON),
            );
            app_icon(ui, self.library, row.app, icon, palette);
            let verb = ui.painter().layout_no_wrap(
                verb.into(),
                egui::FontId::proportional(tokens::FONT_CAPTION),
                if self.preview {
                    palette.text_weak
                } else {
                    palette.accent
                },
            );
            let left = icon.right() + tokens::SPACE_S;
            let right = rect.right() - tokens::SPACE_S - verb.size().x;
            ui.painter().galley(
                egui::pos2(right, rect.center().y - verb.size().y * 0.5),
                verb,
                palette.text_weak,
            );
            let max_width = right - left - tokens::SPACE_S;
            let title = line(ui, title, max_width, tokens::FONT_DESKTOP, palette.text);
            let subtitle = (!detail.is_empty()).then(|| {
                line(
                    ui,
                    &detail,
                    max_width,
                    tokens::FONT_CAPTION,
                    palette.text_weak,
                )
            });
            let height = title.size().y + subtitle.as_ref().map_or(0.0, |text| text.size().y);
            let pos = egui::pos2(left, rect.center().y - height * 0.5);
            if let Some(subtitle) = subtitle {
                ui.painter().galley(
                    pos + egui::vec2(0.0, title.size().y),
                    subtitle,
                    palette.text_weak,
                );
            }
            ui.painter().galley(pos, title, palette.text);

            pin_context_menu(
                &response,
                self.library,
                row.app,
                !self.preview && ui.is_enabled(),
                self.action,
            );
            let submit = selected && selection.submit && ui.clip_rect().contains(rect.center());
            if !self.preview && (response.clicked() || submit) {
                *self.action = Some(row.action());
            }
            response.on_hover_text(label);
            if inline && count > 0 {
                self.row_actions(ui, row.app, show_pin, restore);
            }
        });
        if !inline && count > 0 {
            ui.horizontal(|ui| {
                ui.add_space((ui.available_width() - reserved).max(0.0));
                self.row_actions(ui, row.app, show_pin, restore);
            });
        }
    }

    fn row_actions(
        &mut self,
        ui: &mut egui::Ui,
        app: &AppInfo,
        show_pin: bool,
        restore: Option<WindowKey>,
    ) {
        ui.add_enabled_ui(!self.preview, |ui| {
            if let Some(key) = restore
                && library_icon_control(
                    ui,
                    restore_control_id(key),
                    tr!("还原窗口", "Restore window", "元の位置に戻す"),
                    Glyph::Restore,
                    self.palette,
                    egui::Vec2::splat(tokens::DESKTOP_TARGET),
                    false,
                    false,
                )
                .clicked()
            {
                *self.action = Some(ComputerAction::Return(key));
            }
            if show_pin {
                pin_button(ui, self.library, app, self.action);
            }
        });
    }

    fn grid(&mut self, ui: &mut egui::Ui, apps: &[AppInfo]) {
        let gap = ui.spacing().item_spacing.x;
        let columns =
            (((ui.available_width() + gap) / (tokens::DESKTOP_GRID_TILE + gap)) as usize).max(1);
        let width = (ui.available_width() + gap) / columns as f32 - gap;
        let palette = self.palette;
        for chunk in apps.chunks(columns) {
            ui.horizontal(|ui| {
                for app in chunk {
                    let (_, rect) = ui.allocate_space(egui::vec2(width, tokens::DESKTOP_GRID_TILE));
                    let id = egui::Id::unique(("desktop-app", &app.app_id));
                    let response = ui.interact(rect, id, egui::Sense::click());
                    let running = self
                        .library
                        .running()
                        .iter()
                        .any(|r| r.app.app_id.eq_ignore_ascii_case(&app.app_id));
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            ui.is_enabled() && !self.preview,
                            format!(
                                "{}{}",
                                app.name,
                                if running {
                                    tr!("，运行中", ", running", "、起動中")
                                } else {
                                    ""
                                }
                            ),
                        )
                    });
                    item_surface(ui, &response, false, palette);
                    let pin = egui::Rect::from_min_size(
                        rect.right_top() - egui::vec2(PIN_BUTTON_WIDTH, 0.0),
                        egui::Vec2::splat(PIN_BUTTON_WIDTH),
                    );
                    let icon_x = rect
                        .center()
                        .x
                        .min(pin.left() - tokens::SPACE_XS - tokens::DESKTOP_GRID_ICON / 2.0);
                    let icon = egui::Rect::from_center_size(
                        egui::pos2(icon_x, rect.top() + 32.0),
                        egui::Vec2::splat(tokens::DESKTOP_GRID_ICON),
                    );
                    app_icon(ui, self.library, app, icon, palette);
                    let text = line(
                        ui,
                        &app.name,
                        width - tokens::SPACE_S,
                        tokens::FONT_DESKTOP,
                        palette.text,
                    );
                    let pos = egui::pos2(
                        rect.center().x - text.size().x * 0.5,
                        icon.bottom() + tokens::SPACE_XS,
                    );
                    ui.painter().galley(pos, text, palette.text);
                    if running {
                        ui.painter().circle_filled(
                            egui::pos2(rect.center().x, rect.bottom() - tokens::SPACE_S),
                            tokens::STATUS_DOT_RADIUS,
                            palette.accent,
                        );
                    }
                    pin_context_menu(
                        &response,
                        self.library,
                        app,
                        !self.preview && ui.is_enabled(),
                        self.action,
                    );
                    if !self.preview && response.clicked() {
                        *self.action = Some(match self.library.action_for(app) {
                            AppAction::Pull(window)
                                if on_screen(self.library, self.screen, &window) =>
                            {
                                ComputerAction::Focus(window)
                            }
                            request => ComputerAction::Library(LibraryAction::App(request)),
                        });
                    }
                    response.on_hover_text(&app.name);
                    let mut controls =
                        ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(pin));
                    controls.add_enabled_ui(!self.preview, |ui| {
                        pin_button(ui, self.library, app, self.action);
                    });
                }
            });
        }
    }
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
        let mut dock = ComputerLibrary {
            expanded: true,
            screen_name: "书桌平板".into(),
            ..Default::default()
        };
        let mut library = Library::default();
        let mut frame = |events| {
            let mut request = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(320.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    request = dock.show(
                        ui,
                        &mut library,
                        Rect::new(0.0, 0.0, 320.0, 600.0),
                        &DeskState::default(),
                        preview,
                    );
                },
            );
            output.textures_delta.clear();
            (request, output)
        };
        let (_, output) = frame(Vec::new());
        let center = |label: &str| {
            output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.galley.rect.translate(text.pos.to_vec2()).center())
                    }
                    _ => None,
                })
                .unwrap()
        };
        assert!(center("书桌平板 · 桌面模式").x < 320.0);
        let pos = center("切换到触摸模式");
        for pressed in [true, false] {
            let (request, _) = frame(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            if !pressed {
                assert_eq!(
                    matches!(
                        request,
                        Some(ComputerAction::Library(LibraryAction::SwitchToTouch))
                    ),
                    !preview
                );
            }
        }
        if preview {
            let header = center("书桌平板 · 桌面模式");
            let _ = frame(vec![
                egui::Event::PointerMoved(header),
                egui::Event::PointerButton {
                    pos: header,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            let (request, _) = frame(vec![egui::Event::PointerMoved(
                header + egui::vec2(24.0, 0.0),
            )]);
            assert!(matches!(
                request,
                Some(ComputerAction::Library(LibraryAction::MovePreview))
            ));
        }
    }
}

#[cfg(test)]
mod pin_context_menu_tests {
    use super::*;
    use snug_core::desk::{DeskWork, DeskWorkKind};
    use snug_core::windows::RunningApp;

    fn fixture() -> (egui::Context, ComputerLibrary, Library) {
        (
            egui::Context::default(),
            ComputerLibrary {
                expanded: true,
                show_all: true,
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
        let (ctx, mut dock, _) = fixture();
        dock.show_all = false;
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
        let work = busy.then(|| DeskWork::with_label(DeskWorkKind::Placing, "Fixture document"));
        frame_output_with_work(ctx, dock, library, work.as_ref(), preview, events)
    }

    fn frame_output_with_work(
        ctx: &egui::Context,
        dock: &mut ComputerLibrary,
        library: &mut Library,
        work: Option<&DeskWork>,
        preview: bool,
        events: Vec<egui::Event>,
    ) -> (Option<ComputerAction>, egui::FullOutput) {
        frame_output_with_work_at(
            ctx,
            dock,
            library,
            work,
            preview,
            egui::vec2(320.0, 600.0),
            events,
        )
    }

    fn frame_output_with_work_at(
        ctx: &egui::Context,
        dock: &mut ComputerLibrary,
        library: &mut Library,
        work: Option<&DeskWork>,
        preview: bool,
        size: egui::Vec2,
        events: Vec<egui::Event>,
    ) -> (Option<ComputerAction>, egui::FullOutput) {
        frame_with_state(
            ctx,
            dock,
            library,
            &DeskState::default().with_work(work.cloned()),
            preview,
            size,
            events,
        )
    }

    fn frame_with_state(
        ctx: &egui::Context,
        dock: &mut ComputerLibrary,
        library: &mut Library,
        state: &DeskState,
        preview: bool,
        size: egui::Vec2,
        events: Vec<egui::Event>,
    ) -> (Option<ComputerAction>, egui::FullOutput) {
        let mut request = None;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                ..Default::default()
            },
            |ui| {
                request = dock.show(
                    ui,
                    library,
                    Rect::new(0.0, 0.0, f64::from(size.x), f64::from(size.y)),
                    state,
                    preview,
                );
            },
        );
        output.textures_delta.clear();
        (request, output)
    }

    fn pointer_click_with_borrowed(
        ctx: &egui::Context,
        dock: &mut ComputerLibrary,
        library: &mut Library,
        borrowed: &HashSet<WindowKey>,
        size: egui::Vec2,
        pos: egui::Pos2,
    ) -> (Option<ComputerAction>, egui::FullOutput) {
        let mut request = None;
        let mut output = egui::FullOutput::default();
        for pressed in [true, false] {
            let (current, next_output) = frame_with_state(
                ctx,
                dock,
                library,
                &DeskState {
                    borrowed: borrowed.clone(),
                    ..Default::default()
                },
                false,
                size,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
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

    fn control_rect(ctx: &egui::Context, id: egui::Id) -> egui::Rect {
        ctx.read_response(id)
            .expect("icon control keeps its accessible hit target")
            .rect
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
    fn localized_desktop_rows_move_the_original_window() {
        use snug_core::i18n::{Language, with_language};

        let (ctx, mut dock, mut library) = fixture_with_window();
        for (language, verb) in [
            (Language::English, "Move here"),
            (Language::Japanese, "ここに移動"),
        ] {
            with_language(language, || {
                dock.expanded = true;
                let (_, output) = frame_output(&ctx, &mut dock, &mut library, false, Vec::new());
                let pos = text_rect(&output, verb)
                    .expect("localized move action")
                    .center();
                let (request, _) = pointer_click(
                    &ctx,
                    &mut dock,
                    &mut library,
                    false,
                    pos,
                    egui::PointerButton::Primary,
                );
                assert!(matches!(
                    request,
                    Some(ComputerAction::Library(LibraryAction::App(AppAction::Pull(window))))
                        if window == library.running()[0].windows[0]
                ));
            });
        }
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
    fn desktop_app_row_exposes_a_visible_pin_action_without_opening_the_app() {
        let (ctx, mut dock, mut library) = fixture();
        let _ = frame_output(&ctx, &mut dock, &mut library, false, Vec::new());
        let pin = control_rect(&ctx, pin_control_id("fixture.exe"));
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
    fn preview_keeps_the_visible_pin_action_read_only() {
        let (ctx, mut dock, mut library) = fixture();
        let _ = frame_output(&ctx, &mut dock, &mut library, true, Vec::new());
        let pin = control_rect(&ctx, pin_control_id("fixture.exe"));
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
    fn visible_pin_action_fits_narrow_desktop_library_width() {
        for width in [220.0, 260.0, 320.0, 460.0] {
            let (ctx, mut dock, mut library) = fixture();
            let (_, output) = frame_output_with_work_at(
                &ctx,
                &mut dock,
                &mut library,
                None,
                false,
                egui::vec2(width, 600.0),
                Vec::new(),
            );
            let pin = control_rect(&ctx, pin_control_id("fixture.exe"));
            assert_eq!(
                pin.size(),
                egui::vec2(PIN_BUTTON_WIDTH, crate::theme::tokens::DESKTOP_TARGET)
            );
            assert!(pin.right() <= width);
            let icon = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Rect(rect)
                        if rect.fill == Palette::DARK.field
                            && rect.rect.width() == rect.rect.height() =>
                    {
                        Some(rect.rect)
                    }
                    _ => None,
                })
                .expect("fallback app icon");
            assert!(
                icon.right() < pin.left(),
                "at {width} pt, pin {pin:?} collides with icon {icon:?}"
            );
        }
    }

    #[test]
    fn borrowed_window_row_keeps_primary_restore_and_pin_actions_separate_when_narrow() {
        for width in [220.0, 260.0] {
            let (ctx, mut dock, mut library) = fixture_with_window();
            let borrowed = HashSet::from([WindowKey::new(991234, 7)]);
            let (_, output) = frame_with_state(
                &ctx,
                &mut dock,
                &mut library,
                &DeskState {
                    borrowed: borrowed.clone(),
                    ..Default::default()
                },
                false,
                egui::vec2(width, 600.0),
                Vec::new(),
            );
            let primary =
                text_rect(&output, "移至此屏").expect("primary window action stays visible");
            let restore = control_rect(&ctx, restore_control_id(WindowKey::new(991234, 7)));
            let pin = control_rect(&ctx, pin_control_id("fixture.exe"));
            assert_eq!(restore.size(), pin.size());
            assert_eq!(
                pin.size(),
                egui::vec2(PIN_BUTTON_WIDTH, crate::theme::tokens::DESKTOP_TARGET)
            );
            for (label, rect) in [("restore", restore), ("pin", pin)] {
                assert!(
                    rect.left() >= 0.0,
                    "{label} extends left of a {width}px library: {rect:?}"
                );
                assert!(
                    rect.right() <= width,
                    "{label} extends right of a {width}px library: {rect:?}"
                );
            }
            assert_eq!(restore.center().y, pin.center().y);
            assert_eq!(
                restore.top() - primary.center().y,
                crate::theme::tokens::DESKTOP_TARGET / 2.0 + crate::theme::tokens::SPACE_S,
                "narrow actions form the next row, not a distant overlay"
            );

            let (primary_ctx, mut primary_dock, mut primary_library) = fixture_with_window();
            let borrowed = HashSet::from([WindowKey::new(991234, 7)]);
            let (_, primary_output) = frame_with_state(
                &primary_ctx,
                &mut primary_dock,
                &mut primary_library,
                &DeskState {
                    borrowed: borrowed.clone(),
                    ..Default::default()
                },
                false,
                egui::vec2(width, 600.0),
                Vec::new(),
            );
            let primary =
                text_rect(&primary_output, "移至此屏").expect("primary action is visible");
            let (request, _) = pointer_click_with_borrowed(
                &primary_ctx,
                &mut primary_dock,
                &mut primary_library,
                &borrowed,
                egui::vec2(width, 600.0),
                primary.center(),
            );
            assert!(
                matches!(
                    request,
                    Some(ComputerAction::Library(LibraryAction::App(AppAction::Pull(window))))
                        if window.key == WindowKey::new(991234, 7)
                ),
                "the primary action text must remain inside its hit target at {width}px"
            );

            let (restore_ctx, mut restore_dock, mut restore_library) = fixture_with_window();
            let borrowed = HashSet::from([WindowKey::new(991234, 7)]);
            let _ = frame_with_state(
                &restore_ctx,
                &mut restore_dock,
                &mut restore_library,
                &DeskState {
                    borrowed: borrowed.clone(),
                    ..Default::default()
                },
                false,
                egui::vec2(width, 600.0),
                Vec::new(),
            );
            let restore = control_rect(&restore_ctx, restore_control_id(WindowKey::new(991234, 7)));
            let (request, _) = pointer_click_with_borrowed(
                &restore_ctx,
                &mut restore_dock,
                &mut restore_library,
                &borrowed,
                egui::vec2(width, 600.0),
                restore.center(),
            );
            let restore_action = match request {
                Some(ComputerAction::Return(key)) if key == WindowKey::new(991234, 7) => "return",
                Some(ComputerAction::Library(LibraryAction::App(AppAction::Pull(_)))) => "pull",
                Some(ComputerAction::Library(LibraryAction::TogglePin(_))) => "pin",
                Some(ComputerAction::Focus(_)) => "focus",
                _ => "none",
            };
            assert_eq!(
                restore_action, "return",
                "restore click missed at {width}px: {restore:?}"
            );

            let (pin_ctx, mut pin_dock, mut pin_library) = fixture_with_window();
            let borrowed = HashSet::from([WindowKey::new(991234, 7)]);
            let _ = frame_with_state(
                &pin_ctx,
                &mut pin_dock,
                &mut pin_library,
                &DeskState {
                    borrowed: borrowed.clone(),
                    ..Default::default()
                },
                false,
                egui::vec2(width, 600.0),
                Vec::new(),
            );
            let pin = control_rect(&pin_ctx, pin_control_id("fixture.exe"));
            let (request, _) = pointer_click_with_borrowed(
                &pin_ctx,
                &mut pin_dock,
                &mut pin_library,
                &borrowed,
                egui::vec2(width, 600.0),
                pin.center(),
            );
            assert!(matches!(
                request,
                Some(ComputerAction::Library(LibraryAction::TogglePin(ref id))) if id == "fixture.exe"
            ));
        }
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
        assert!(
            secondary_action.is_none(),
            "right-click must not move the window"
        );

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
        assert!(
            !library.is_pinned("fixture.exe"),
            "the owner persists the pin action"
        );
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
        assert!(
            text_rect(&output, "正在移至此屏 · Fixture document").is_some(),
            "busy state explains why the library is disabled"
        );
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

    #[test]
    fn desktop_failure_reopens_once_and_can_be_dismissed() {
        let (ctx, mut dock, mut library) = fixture_with_window();
        dock.expanded = false;
        let state = DeskState::default().with_notice(Some(DeskNotice::WindowUnresponsive {
            app: "Fixture".into(),
        }));
        let mut draw = |events| {
            frame_with_state(
                &ctx,
                &mut dock,
                &mut library,
                &state,
                false,
                egui::vec2(320.0, 600.0),
                events,
            )
        };
        let _ = draw(vec![]);
        let (_, output) = draw(vec![]);
        assert!(contains_text(&output, "Fixture 暂无响应，请稍后再试"));
        let pos = text_rect(&output, "稍后").unwrap().center();
        for pressed in [true, false] {
            let (request, _) = draw(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            if !pressed {
                assert!(matches!(
                    request,
                    Some(ComputerAction::Library(LibraryAction::DismissNotice))
                ));
            }
        }
        dock.expanded = false;
        let (_, output) = frame_with_state(
            &ctx,
            &mut dock,
            &mut library,
            &state,
            false,
            egui::vec2(320.0, 600.0),
            vec![],
        );
        assert!(!dock.expanded);
        assert!(!contains_text(&output, "Fixture 暂无响应，请稍后再试"));
    }

    #[test]
    fn busy_state_names_the_operation_and_target() {
        let (ctx, mut dock, mut library) = fixture_with_window();
        let work = DeskWork::with_label(DeskWorkKind::Placing, "Fixture document");
        let (request, output) = frame_output_with_work(
            &ctx,
            &mut dock,
            &mut library,
            Some(&work),
            false,
            Vec::new(),
        );
        assert!(request.is_none());
        assert!(contains_text(&output, "正在移至此屏 · Fixture document"));
        let pin = control_rect(&ctx, pin_control_id("fixture.exe"));
        let (request, _) = pointer_click_with_busy(
            &ctx,
            &mut dock,
            &mut library,
            true,
            false,
            pin.center(),
            egui::PointerButton::Primary,
        );
        assert!(request.is_none(), "busy work prevents changing pins");
        assert!(!library.is_pinned("fixture.exe"));
    }

    #[test]
    fn desktop_pin_button_reports_its_selected_state() {
        let (ctx, mut dock, mut library) = fixture();
        library.set_pins(&["fixture.exe".into()]);
        let _ = frame_output(&ctx, &mut dock, &mut library, false, Vec::new());
        let target = control_rect(&ctx, pin_control_id("fixture.exe"));
        let (_, output) = pointer_click(
            &ctx,
            &mut dock,
            &mut library,
            false,
            target.center(),
            egui::PointerButton::Primary,
        );
        let info = output
            .platform_output
            .events
            .iter()
            .find_map(|event| match event {
                egui::output::OutputEvent::Clicked(info)
                    if info.label.as_deref() == Some("取消置顶 Fixture") =>
                {
                    Some(info)
                }
                _ => None,
            })
            .expect("unpin click announces a semantic button state");
        assert_eq!(info.selected, Some(true));
    }

    #[test]
    fn current_screen_location_does_not_mark_every_window_selected() {
        let (ctx, _, mut library) = fixture_with_window();
        let running = library.running()[0].clone();
        let window = &running.windows[0];
        let row = Row {
            app: &running.app,
            window: Some(window),
            here: true,
        };
        let mut action = None;
        let draw = |ctx: &egui::Context,
                    library: &mut Library,
                    action: &mut Option<ComputerAction>,
                    events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        DesktopContent {
                            library,
                            screen: Rect::new(0.0, 0.0, 320.0, 600.0),
                            preview: false,
                            palette: Palette::LIGHT,
                            action,
                        }
                        .row(
                            ui,
                            row,
                            false,
                            None,
                            &SearchSelection::default(),
                        );
                    });
                },
            );
            output.textures_delta.clear();
            output
        };
        let output = draw(&ctx, &mut library, &mut action, vec![]);
        assert!(contains_text(&output, "切换"));
        assert!(!output.shapes.iter().any(|shape| matches!(
            &shape.shape, egui::Shape::Rect(rect) if rect.fill == Palette::LIGHT.selected_fill)));
        let pos = control_rect(&ctx, row.id()).center();
        for pressed in [true, false] {
            let _ = draw(
                &ctx,
                &mut library,
                &mut action,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert!(matches!(action, Some(ComputerAction::Focus(selected)) if selected == *window));
    }

    fn contains_text(output: &egui::FullOutput, expected: &str) -> bool {
        text_rect(output, expected).is_some()
    }

    fn key(key: egui::Key) -> Vec<egui::Event> {
        vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]
    }

    #[test]
    fn desktop_tabs_separate_running_from_the_app_grid_and_search_spans_both() {
        let (ctx, mut dock, library) = fixture_with_window();
        let mut background = library.running()[0].clone();
        background.app.name = "Fixture background".into();
        background.app.app_id = "background.exe".into();
        background.windows.clear();
        let mut offline = background.app.clone();
        offline.name = "Fixture offline".into();
        offline.app_id = "offline.exe".into();
        let mut library = Library::with_data(
            vec![
                offline,
                background.app.clone(),
                library.running()[0].app.clone(),
            ],
            vec![library.running()[0].clone(), background],
        );
        let (_, output) = frame_output(&ctx, &mut dock, &mut library, false, vec![]);
        assert!(contains_text(&output, "运行中"));
        assert!(contains_text(&output, "无窗口"));
        assert!(!contains_text(&output, "Fixture offline"));
        let all = text_rect(&output, "全部").unwrap();
        pointer_click(
            &ctx,
            &mut dock,
            &mut library,
            false,
            all.center(),
            egui::PointerButton::Primary,
        );
        let (_, output) = frame_output(&ctx, &mut dock, &mut library, false, vec![]);
        let a = text_rect(&output, "Fixture").unwrap();
        let b = text_rect(&output, "Fixture background").unwrap();
        assert_eq!(a.center().y, b.center().y, "apps share a grid row");
        assert!(contains_text(&output, "Fixture offline"));
        assert!(!contains_text(&output, "移至此屏"));
        dock.query = "fixture".into();
        dock.focus_search = true;
        let (_, output) = frame_output(&ctx, &mut dock, &mut library, false, vec![]);
        for section in ["其他位置", "无窗口", "未打开"] {
            assert!(contains_text(&output, section), "{section}");
        }
        let (_, output) = frame_output(
            &ctx,
            &mut dock,
            &mut library,
            false,
            key(egui::Key::ArrowDown),
        );
        let selected = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect)
                    if rect.fill == crate::theme::Palette::DARK.selected_fill =>
                {
                    Some(rect.rect)
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(selected.len(), 1);
        assert!(selected[0].contains(text_rect(&output, "Fixture background").unwrap().center()));
        let (action, _) = frame_output(&ctx, &mut dock, &mut library, false, key(egui::Key::Enter));
        assert!(matches!(action,
            Some(ComputerAction::Library(LibraryAction::App(AppAction::Open(app))))
                if app.app_id == "background.exe"));
    }

    #[test]
    fn accesskit_reports_unfocused_desktop_items_in_preview_and_normal_mode() {
        let (ctx, mut dock, mut library) = fixture_with_window();
        ctx.enable_accesskit();
        for preview in [true, false] {
            for (all, label) in [(false, "Fixture document"), (true, "Fixture，运行中")] {
                dock.show_all = all;
                let (_, output) = frame_output(&ctx, &mut dock, &mut library, preview, Vec::new());
                let tree = output.platform_output.accesskit_update.unwrap();
                assert!(
                    tree.nodes
                        .iter()
                        .any(|(_, node)| { node.label().is_some_and(|text| text.contains(label)) }),
                    "missing accessible label for {label} in preview={preview}"
                );
            }
        }
    }

    #[test]
    fn desktop_preview_cannot_submit_open_move_or_restore() {
        let (ctx, mut dock, mut library) = fixture_with_window();
        dock.set_preview_page(false, Some("fixture".into()), false);
        let borrowed = HashSet::from([WindowKey::new(991234, 7)]);
        let mut draw = |events| {
            frame_with_state(
                &ctx,
                &mut dock,
                &mut library,
                &DeskState {
                    borrowed: borrowed.clone(),
                    ..Default::default()
                },
                true,
                egui::vec2(320.0, 600.0),
                events,
            )
        };
        let (_, output) = draw(Vec::new());
        assert!(contains_text(&output, "只读预览"));
        assert!(draw(key(egui::Key::Enter)).0.is_none());
        for pos in [
            text_rect(&output, "移至此屏").unwrap().center(),
            text_rect(&output, "全部还原").unwrap().center(),
            control_rect(&ctx, restore_control_id(WindowKey::new(991234, 7))).center(),
        ] {
            for pressed in [true, false] {
                assert!(
                    draw(vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ])
                    .0
                    .is_none()
                );
            }
        }
        dock.set_preview_page(true, None, false);
        let (_, output) = frame_output(&ctx, &mut dock, &mut library, true, vec![]);
        let app = text_rect(&output, "Fixture").unwrap();
        assert!(
            pointer_click(
                &ctx,
                &mut dock,
                &mut library,
                true,
                app.center(),
                egui::PointerButton::Primary
            )
            .0
            .is_none()
        );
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
    pub(crate) fn set_preview_page(&mut self, all: bool, search: Option<String>, pins: bool) {
        self.search_target = None;
        self.show_all = all || pins;
        self.focus_search = search.is_some();
        self.query = search.unwrap_or_default();
    }

    pub(crate) fn hide(&mut self) {
        self.view.hide();
        self.search_target = None;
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
        ui: &mut egui::Ui,
        library: &mut Library,
        screen: Rect,
        state: &DeskState,
        preview: bool,
    ) -> Option<ComputerAction> {
        let ctx = ui.ctx().clone();
        let borrowed = &state.borrowed;
        let work = state.work.as_ref();
        if !preview {
            if self.previous_borrowed != *borrowed {
                for &key in self.previous_borrowed.difference(borrowed) {
                    library.invalidate_location(key);
                }
                self.previous_borrowed.clone_from(borrowed);
            }
            if self.previous_notice != state.notice {
                self.previous_notice.clone_from(&state.notice);
                // Opening or moving an app collapses the dock before the desktop operation finishes.
                if !self.expanded && !matches!(state.notice, None | Some(DeskNotice::Reshaped)) {
                    self.expanded = true;
                    ctx.request_repaint();
                    return None;
                }
            }
        }
        let mut action = None;
        let busy = work.is_some();
        let mut panel = egui::CentralPanel::default();
        if !self.expanded {
            panel = panel.frame(egui::Frame::central_panel(ui.style()).inner_margin(0.0));
        }
        panel.show(ui, |ui| {
            crate::theme::compact_controls(ui);
            let palette = crate::theme::palette(ui.visuals().dark_mode);
            if !self.expanded {
                self.hide();
                ui.spacing_mut().button_padding.x = 0.0;
                if ui
                    .add_sized(
                        ui.available_size(),
                        egui::Button::new(tr!("应用\n资源库", "Apps", "ア\nプ\nリ")),
                    )
                    .on_hover_text(tr!(
                        "打开电脑屏应用资源库",
                        "Open app library",
                        "アプリライブラリを開く"
                    ))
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
            let escape = !egui::Popup::is_any_open(&ctx)
                && ctx.input(|input| input.key_pressed(egui::Key::Escape));
            let mut close = escape && self.query.is_empty();
            if escape && !close {
                self.query.clear();
                self.focus_search = true;
            }
            let enabled = !busy && !preview;
            let switch = |ui: &mut egui::Ui| {
                ui.add_enabled(
                    enabled,
                    egui::Button::new(tr!("切换到触摸模式", "Touch mode", "タッチモードへ")),
                )
                .on_hover_text(tr!(
                    "先归还此屏上的窗口，再切换到触摸模式。",
                    "Restore windows on this display, then switch to touch mode.",
                    "この画面のウィンドウを元の位置に戻してから、タッチモードに切り替えます。",
                ))
                .clicked()
            };
            let wide = ui.available_width() >= 360.0;
            ui.horizontal(|ui| {
                let available = ui.available_width() - if wide { 130.0 } else { 0.0 };
                let heading = ui.allocate_ui(
                    egui::vec2(available.max(0.0), tokens::DESKTOP_HEADER_HEIGHT),
                    |ui| {
                        if preview {
                            let (grip_rect, _) = ui.allocate_exact_size(
                                egui::vec2(20.0, tokens::DESKTOP_HEADER_HEIGHT),
                                egui::Sense::hover(),
                            );
                            theme::preview_grip(ui.painter(), grip_rect.center(), palette);
                        }
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(trf!(
                                    "{} · 桌面模式",
                                    "{} · Desktop",
                                    "{} · デスクトップ",
                                    self.screen_name
                                ))
                                .strong(),
                            )
                            .truncate(),
                        );
                    },
                );
                if preview {
                    let response = ui.interact(
                        heading.response.rect,
                        ui.scope_id().with("desktop-preview-header"),
                        egui::Sense::click_and_drag(),
                    );
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            ui.is_enabled(),
                            trf!(
                                "{} · 拖动移动桌面预览",
                                "{} · Drag to move the desktop preview",
                                "{} · ドラッグしてデスクトップのプレビューを移動",
                                self.screen_name
                            ),
                        )
                    });
                    if response.drag_started() {
                        action = Some(ComputerAction::Library(LibraryAction::MovePreview));
                    }
                    response
                        .on_hover_text(tr!(
                            "拖动此处移动预览",
                            "Drag to move the preview",
                            "ドラッグしてプレビューを移動"
                        ))
                        .on_hover_cursor(egui::CursorIcon::Grab);
                }
                if wide && switch(ui) {
                    action = Some(ComputerAction::Library(LibraryAction::SwitchToTouch));
                }
            });
            ui.horizontal_wrapped(|ui| {
                if preview {
                    ui.colored_label(
                        palette.warn,
                        tr!("只读预览", "Read-only preview", "プレビュー（閲覧のみ）"),
                    );
                }
                if !wide && switch(ui) {
                    action = Some(ComputerAction::Library(LibraryAction::SwitchToTouch));
                }
                if ui
                    .button(tr!("切换屏幕", "Switch display", "画面切り替え"))
                    .clicked()
                {
                    action = Some(ComputerAction::Library(LibraryAction::Screens));
                }
                if !borrowed.is_empty()
                    && ui
                        .add_enabled(
                            enabled,
                            egui::Button::new(tr!("全部还原", "Restore all", "すべて戻す")),
                        )
                        .clicked()
                {
                    action = Some(ComputerAction::Library(LibraryAction::RestorePlaced));
                }
                close |= ui
                    .button(if preview {
                        tr!("关闭预览", "Close preview", "プレビューを閉じる")
                    } else {
                        tr!("关闭", "Close", "閉じる")
                    })
                    .clicked();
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
            if !preview && let Some(notice) = &state.notice {
                let mut choice = None;
                notice_row(ui, notice, &mut choice);
                if let Some(choice) = choice {
                    action = Some(ComputerAction::Library(choice));
                }
            }
            if let Some(work) = work {
                crate::theme::card_frame(palette, crate::theme::tokens::CARD_PADDING).show(
                    ui,
                    |ui| {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.add(egui::Label::new(work_status(work, true)).wrap());
                        });
                    },
                );
                ui.add_space(crate::theme::tokens::SPACE_S);
            }
            let search = theme::card_frame(palette, tokens::SPACE_S)
                .fill(palette.field)
                .corner_radius(tokens::DESKTOP_CONTROL_RADIUS)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let width =
                            ui.available_width() - if self.query.is_empty() { 0.0 } else { 72.0 };
                        let response = ui.add(
                            egui::TextEdit::singleline(&mut self.query)
                                .id_salt("desktop-library-query")
                                .hint_text(if width < 180.0 {
                                    tr!("搜索", "Search", "検索")
                                } else {
                                    tr!(
                                        "搜索应用或窗口",
                                        "Search apps or windows",
                                        "アプリやウィンドウを検索"
                                    )
                                })
                                .desired_width(width)
                                .align(egui::Align2::LEFT_CENTER)
                                .frame(egui::Frame::NONE),
                        );
                        if !self.query.is_empty()
                            && ui.button(tr!("清除", "Clear", "クリア")).clicked()
                        {
                            self.query.clear();
                            self.focus_search = true;
                        }
                        response
                    })
                    .inner
                })
                .inner;
            if std::mem::take(&mut self.focus_search) {
                search.request_focus();
            }
            // TextEdit installs its arrow-key focus lock on the pass after gaining focus.
            if search.gained_focus() {
                ctx.request_discard("lock desktop search arrow keys");
            }
            let searching = !self.query.trim().is_empty();
            if searching {
                ui.label(
                    egui::RichText::new(tr!("搜索结果", "Search results", "検索結果"))
                        .color(palette.text_weak)
                        .strong(),
                );
            } else {
                let (_, page) = theme::segmented_control(
                    ui,
                    egui::Id::unique("desktop-library-tabs"),
                    &tab_labels(),
                    usize::from(self.show_all),
                    None,
                    palette,
                );
                if let Some(page) = page {
                    self.show_all = page == 1;
                }
            }
            if !library.scanned_once {
                ui.spinner();
                return;
            }
            self.view.refresh(library, library.ordered_running());
            let previous = self.search_target.take();
            let mut scroll = egui::ScrollArea::vertical()
                .id_salt(("computer-items", searching, self.show_all))
                .auto_shrink([false, false]);
            if search.changed() {
                scroll = scroll.vertical_scroll_offset(0.0);
            }
            scroll.show(ui, |ui| {
                if busy {
                    ui.disable();
                }
                let mut content = DesktopContent {
                    library,
                    screen,
                    palette,
                    preview,
                    action: &mut action,
                };
                if !searching && self.show_all {
                    let pinned = content.library.pinned_apps();
                    if !pinned.is_empty() {
                        ui.strong(pinned_heading());
                        content.grid(ui, &pinned);
                    }
                    let others: Vec<_> = self
                        .view
                        .installed
                        .iter()
                        .filter(|app| !content.library.is_pinned(&app.app_id))
                        .cloned()
                        .collect();
                    if !others.is_empty() {
                        if !pinned.is_empty() {
                            ui.strong(other_apps_heading());
                        }
                        content.grid(ui, &others);
                    } else if pinned.is_empty() {
                        ui.label(tr!(
                            "没有可用的应用",
                            "No apps available",
                            "表示できるアプリはありません"
                        ));
                    }
                    return;
                }
                let groups = rows(content.library, &self.view, screen, &self.query);
                if groups.iter().all(Vec::is_empty) {
                    ui.label(if searching {
                        tr!(
                            "没有匹配的应用或窗口",
                            "No matching apps or windows",
                            "一致するアプリやウィンドウはありません"
                        )
                    } else {
                        tr!(
                            "没有正在运行的应用",
                            "No apps running",
                            "起動中のアプリはありません"
                        )
                    });
                    return;
                }
                let selection = if searching && enabled {
                    SearchSelection::update(&search, &groups, previous)
                } else {
                    SearchSelection::default()
                };
                self.search_target = selection.target;
                let mut pin_actions = HashSet::new();
                for (heading, group) in [
                    tr!("此屏幕", "On this display", "この画面"),
                    tr!("其他位置", "Elsewhere", "別の画面"),
                    tr!("无窗口", "No windows", "ウィンドウなし"),
                    not_open_label(),
                ]
                .into_iter()
                .zip(groups)
                {
                    if group.is_empty() {
                        continue;
                    }
                    ui.strong(heading);
                    theme::card_frame(palette, tokens::SPACE_XS).show(ui, |ui| {
                        for row in group {
                            let show_pin = pin_actions.insert(row.app.app_id.to_ascii_lowercase());
                            let restore = row
                                .window
                                .map(|w| w.key)
                                .filter(|key| borrowed.contains(key));
                            content.row(ui, row, show_pin, restore, &selection);
                        }
                    });
                }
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
