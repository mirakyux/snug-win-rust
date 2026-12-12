use eframe::egui;
use snug_core::desk::{DeskWork, DeskWorkKind};
use snug_core::Rect;
use snug_core::apps::AppAction;
use snug_core::windows::{AppInfo, WindowInfo, WindowKey};
use std::collections::HashSet;

use crate::library::{Library, LibraryView};
use crate::mobile_library::LibraryAction;

const PIN_BUTTON_WIDTH: f32 = crate::theme::tokens::DESKTOP_TARGET;
const RESTORE_BUTTON_WIDTH: f32 = crate::theme::tokens::DESKTOP_TARGET;
const PRIMARY_ROW_MIN_WIDTH: f32 = 160.0;

fn pin_control_id(app_id: &str) -> egui::Id {
    egui::Id::new(("computer-library", "pin", app_id))
}

fn restore_control_id(window: WindowKey) -> egui::Id {
    egui::Id::new(("computer-library", "restore", window))
}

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

fn pin_label(library: &Library, app: &AppInfo) -> &'static str {
    if library.is_pinned(&app.app_id) {
        "取消置顶"
    } else {
        "置顶"
    }
}

fn pin_button(
    ui: &mut egui::Ui,
    library: &Library,
    app: &AppInfo,
    enabled: bool,
    action: &mut Option<ComputerAction>,
) {
    let label = pin_label(library, app);
    let selected = library.is_pinned(&app.app_id);
    let response = ui.add_enabled_ui(enabled, |ui| {
        crate::mobile_library::library_icon_control(
            ui,
            pin_control_id(&app.app_id),
            &format!("{label} {}", app.name),
            crate::mobile_library::Glyph::Pin,
            crate::theme::palette(ui.visuals().dark_mode),
            egui::vec2(PIN_BUTTON_WIDTH, crate::theme::tokens::DESKTOP_TARGET),
            selected,
            false,
        )
    }).inner;
    if response.clicked() {
        *action = Some(ComputerAction::Library(LibraryAction::TogglePin(
            app.app_id.clone(),
        )));
    }
}

fn row_actions_fit_inline(
    available_width: f32,
    has_restore: bool,
    has_pin: bool,
    item_spacing: f32,
) -> bool {
    let action_count = u8::from(has_restore) + u8::from(has_pin);
    if action_count == 0 {
        return true;
    }
    let restore_width = if has_restore { RESTORE_BUTTON_WIDTH } else { 0.0 };
    let pin_width = if has_pin { PIN_BUTTON_WIDTH } else { 0.0 };
    available_width - restore_width - pin_width - f32::from(action_count) * item_spacing
        >= PRIMARY_ROW_MIN_WIDTH
}
struct PrimaryRowContext<'a> {
    library: &'a Library,
    preview: bool,
    palette: crate::theme::Palette,
    action: &'a mut Option<ComputerAction>,
}

fn primary_row_action(
    ui: &mut egui::Ui,
    width: f32,
    row: &Row,
    label: &str,
    verb: &str,
    context: PrimaryRowContext<'_>,
) -> bool {
    let PrimaryRowContext {
        library,
        preview,
        palette,
        action,
    } = context;
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(width.max(0.0), crate::theme::tokens::DESKTOP_TARGET),
        egui::Sense::hover(),
    );
    let response = ui.interact(
        rect,
        ui.make_persistent_id("primary-row-action"),
        egui::Sense::click(),
    );
    let selected = matches!(row, Row::Window(_, true));
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            ui.is_enabled(),
            selected,
            format!("{verb} · {label}"),
        )
    });
    if selected {
        ui.painter().rect_filled(
            rect,
            crate::theme::tokens::DESKTOP_CONTROL_RADIUS,
            palette.selected_fill,
        );
    } else if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(
            rect,
            crate::theme::tokens::DESKTOP_CONTROL_RADIUS,
            palette.card_hover,
        );
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            crate::theme::tokens::DESKTOP_CONTROL_RADIUS,
            crate::theme::focus_stroke(palette),
            egui::StrokeKind::Inside,
        );
    }
    let verb_width = 64.0_f32.min(rect.width());
    let label_rect = egui::Rect::from_min_max(
        rect.min + egui::vec2(crate::theme::tokens::SPACE_M, 0.0),
        egui::pos2(rect.right() - verb_width - crate::theme::tokens::SPACE_S, rect.bottom()),
    );
    ui.painter()
        .with_clip_rect(label_rect)
        .text(
            label_rect.left_center(),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(crate::theme::tokens::FONT_DESKTOP),
            palette.text,
        );
    ui.painter().text(
        rect.right_center() - egui::vec2(crate::theme::tokens::SPACE_M, 0.0),
        egui::Align2::RIGHT_CENTER,
        verb,
        egui::FontId::proportional(crate::theme::tokens::FONT_CAPTION),
        palette.accent,
    );
    if let Some(app) = row.pinnable_app(library) {
        pin_context_menu(&response, library, app, !preview, action);
    }
    let clicked = response.clicked();
    response.on_hover_text(label);
    clicked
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
                        &mut library,
                        Rect::new(0.0, 0.0, 320.0, 600.0),
                        None,
                        &HashSet::new(),
                        preview,
                    );
                },
            );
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
        let mut request = None;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    size,
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                request = dock.show(
                    ctx,
                    library,
                    Rect::new(0.0, 0.0, f64::from(size.x), f64::from(size.y)),
                    work,
                    &HashSet::new(),
                    preview,
                );
            },
        );
        (request, output)
    }

    fn frame_output_with_work_at_and_borrowed(
        ctx: &egui::Context,
        dock: &mut ComputerLibrary,
        library: &mut Library,
        work: Option<&DeskWork>,
        preview: bool,
        borrowed: &HashSet<WindowKey>,
        size: egui::Vec2,
        events: Vec<egui::Event>,
    ) -> (Option<ComputerAction>, egui::FullOutput) {
        let mut request = None;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                ..Default::default()
            },
            |ctx| {
                request = dock.show(
                    ctx,
                    library,
                    Rect::new(0.0, 0.0, f64::from(size.x), f64::from(size.y)),
                    work,
                    borrowed,
                    preview,
                );
            },
        );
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
            let (current, next_output) = frame_output_with_work_at_and_borrowed(
                ctx,
                dock,
                library,
                None,
                false,
                borrowed,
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
        assert!(!library.is_pinned("fixture.exe"), "the owner persists the pin action");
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
        for width in [220.0, 260.0] {
            let (ctx, mut dock, mut library) = fixture();
            let _ = frame_output_with_work_at(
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
        }
    }

    #[test]
    fn borrowed_window_row_keeps_primary_restore_and_pin_actions_separate_when_narrow() {
        for width in [220.0, 260.0] {
            let (ctx, mut dock, mut library) = fixture_with_window();
            let borrowed = HashSet::from([WindowKey::new(991234, 7)]);
            let (_, output) = frame_output_with_work_at_and_borrowed(
                &ctx,
                &mut dock,
                &mut library,
                None,
                false,
                &borrowed,
                egui::vec2(width, 600.0),
                Vec::new(),
            );
            let primary = text_rect(&output, "移至此屏").expect("primary window action stays visible");
            let restore = control_rect(&ctx, restore_control_id(WindowKey::new(991234, 7)));
            let pin = control_rect(&ctx, pin_control_id("fixture.exe"));
            assert_eq!(restore.size(), pin.size());
            assert_eq!(
                pin.size(),
                egui::vec2(PIN_BUTTON_WIDTH, crate::theme::tokens::DESKTOP_TARGET)
            );
            for (label, rect) in [("restore", restore), ("pin", pin)] {
                assert!(rect.left() >= 0.0, "{label} extends left of a {width}px library: {rect:?}");
                assert!(rect.right() <= width, "{label} extends right of a {width}px library: {rect:?}");
            }
            assert_eq!(restore.center().y, pin.center().y);
            assert_eq!(
                restore.top() - primary.center().y,
                crate::theme::tokens::DESKTOP_TARGET / 2.0 + crate::theme::tokens::SPACE_S,
                "narrow actions form the next row, not a distant overlay"
            );

            let (primary_ctx, mut primary_dock, mut primary_library) = fixture_with_window();
            let borrowed = HashSet::from([WindowKey::new(991234, 7)]);
            let (_, primary_output) = frame_output_with_work_at_and_borrowed(
                &primary_ctx,
                &mut primary_dock,
                &mut primary_library,
                None,
                false,
                &borrowed,
                egui::vec2(width, 600.0),
                Vec::new(),
            );
            let primary = text_rect(&primary_output, "移至此屏").expect("primary action is visible");
            let (request, _) = pointer_click_with_borrowed(
                &primary_ctx,
                &mut primary_dock,
                &mut primary_library,
                &borrowed,
                egui::vec2(width, 600.0),
                primary.center(),
            );
            assert!(matches!(
                request,
                Some(ComputerAction::Library(LibraryAction::App(AppAction::Pull(window))))
                    if window.key == WindowKey::new(991234, 7)
            ), "the primary action text must remain inside its hit target at {width}px");

            let (restore_ctx, mut restore_dock, mut restore_library) = fixture_with_window();
            let borrowed = HashSet::from([WindowKey::new(991234, 7)]);
            let _ = frame_output_with_work_at_and_borrowed(
                &restore_ctx,
                &mut restore_dock,
                &mut restore_library,
                None,
                false,
                &borrowed,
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
            assert_eq!(restore_action, "return", "restore click missed at {width}px: {restore:?}");

            let (pin_ctx, mut pin_dock, mut pin_library) = fixture_with_window();
            let borrowed = HashSet::from([WindowKey::new(991234, 7)]);
            let _ = frame_output_with_work_at_and_borrowed(
                &pin_ctx,
                &mut pin_dock,
                &mut pin_library,
                None,
                false,
                &borrowed,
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
    fn current_screen_window_row_reports_its_selected_state() {
        let (ctx, _, library) = fixture_with_window();
        let window = library.running()[0].windows[0].clone();
        let row = Row::Window(window, true);
        let palette = crate::theme::Palette::LIGHT;
        fn draw_row(
            ctx: &egui::Context,
            row: &Row,
            library: &Library,
            palette: crate::theme::Palette,
            events: Vec<egui::Event>,
        ) -> (egui::FullOutput, egui::Id) {
            let mut row_id = None;
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(320.0, 80.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        row_id = Some(ui.make_persistent_id("primary-row-action"));
                        let mut action = None;
                        primary_row_action(
                            ui,
                            280.0,
                            row,
                            "Fixture document",
                            "切换",
                            PrimaryRowContext {
                                library,
                                preview: false,
                                palette,
                                action: &mut action,
                            },
                        );
                    });
                },
            );
            (output, row_id.expect("primary row was rendered"))
        }
        let (_, id) = draw_row(&ctx, &row, &library, palette, Vec::new());
        let target = ctx.read_response(id).unwrap().rect.center();
        let mut output = egui::FullOutput::default();
        for pressed in [true, false] {
            output = draw_row(
                &ctx,
                &row,
                &library,
                palette,
                vec![
                    egui::Event::PointerMoved(target),
                    egui::Event::PointerButton {
                        pos: target,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            )
            .0;
        }
        let info = output
            .platform_output
            .events
            .iter()
            .find_map(|event| match event {
                egui::output::OutputEvent::Clicked(info)
                    if info.label.as_deref() == Some("切换 · Fixture document") =>
                {
                    Some(info)
                }
                _ => None,
            })
            .expect("current-screen row click announces its state");
        assert_eq!(info.selected, Some(true));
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
        work: Option<&DeskWork>,
        borrowed: &HashSet<WindowKey>,
        preview: bool,
    ) -> Option<ComputerAction> {
        let mut action = None;
        let busy = work.is_some();
        egui::CentralPanel::default().show(ctx, |ui| {
            crate::theme::compact_controls(ui);
            let palette = crate::theme::palette(ui.visuals().dark_mode);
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
            let screen_heading = ui.add(
                egui::Label::new(
                    egui::RichText::new(format!("{} · 桌面模式", self.screen_name)).strong(),
                )
                .sense(if preview {
                    egui::Sense::click_and_drag()
                } else {
                    egui::Sense::hover()
                }),
            );
            if preview {
                if screen_heading.drag_started() {
                    action = Some(ComputerAction::Library(LibraryAction::MovePreview));
                }
                screen_heading
                    .on_hover_text("拖动此处移动预览")
                    .on_hover_cursor(egui::CursorIcon::Grab);
            }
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
            if let Some(work) = work {
                let (status, label) = match work.kind {
                    DeskWorkKind::Opening => ("正在打开", work.label.as_deref()),
                    DeskWorkKind::Placing => ("正在移至此屏", work.label.as_deref()),
                    DeskWorkKind::PuttingBack => ("正在还原窗口", work.label.as_deref()),
                    DeskWorkKind::Zooming => ("正在调整字号", work.label.as_deref()),
                    DeskWorkKind::Reshaping => ("正在调整屏幕", work.label.as_deref()),
                    DeskWorkKind::Dismissing => ("正在退出屏幕", work.label.as_deref()),
                };
                crate::theme::card_frame(palette, crate::theme::tokens::CARD_PADDING).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(format!(
                            "{status}{}",
                            label.map(|label| format!(" · {label}")).unwrap_or_default()
                        ));
                    });
                });
                ui.add_space(crate::theme::tokens::SPACE_S);
            }
            let search = crate::theme::card_frame(palette, crate::theme::tokens::SPACE_S)
                .fill(palette.field)
                .corner_radius(crate::theme::tokens::DESKTOP_CONTROL_RADIUS)
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.query)
                            .hint_text("搜索应用或窗口")
                            .desired_width(f32::INFINITY)
                            .frame(false),
                    )
                })
                .inner;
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
                        let mut pin_actions = HashSet::new();
                        if self.query.trim().is_empty() {
                            let pinned = library.pinned_apps();
                            if !pinned.is_empty() {
                                crate::theme::card_frame(
                                    palette,
                                    crate::theme::tokens::CARD_PADDING,
                                )
                                .show(ui, |ui| {
                                    ui.strong("置顶");
                                    ui.add_space(crate::theme::tokens::SPACE_XS);
                                    ui.horizontal_wrapped(|ui| {
                                    for app in &pinned {
                                        pin_actions.insert(app.app_id.to_ascii_lowercase());
                                        ui.horizontal(|ui| {
                                            let response = ui
                                                .add_sized(
                                                    [100.0, crate::theme::tokens::DESKTOP_TARGET],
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
                                            pin_button(
                                                ui,
                                                library,
                                                app,
                                                !preview && !busy,
                                                &mut action,
                                            );
                                        });
                                    }
                                    });
                                });
                            }
                        }
                        for (heading, group) in
                            ["此屏幕", "其他位置", "无窗口"].into_iter().zip(rows)
                        {
                            if group.is_empty() {
                                continue;
                            }
                            ui.add_space(crate::theme::tokens::SPACE_S);
                            ui.strong(heading);
                            for (index, row) in group.into_iter().enumerate() {
                                let pin_app = row.pinnable_app(library).cloned();
                                let show_pin = pin_app.as_ref().is_some_and(|app| {
                                    pin_actions.insert(app.app_id.to_ascii_lowercase())
                                });
                                let (label, verb) = row.text(library);
                                let clicked = ui
                                    .push_id((heading, index), |ui| {
                                        let restore = match &row {
                                            Row::Window(window, _) if borrowed.contains(&window.key) => {
                                                Some(window.key)
                                            }
                                            _ => None,
                                        };
                                        let pin_app = show_pin.then_some(pin_app.as_ref()).flatten();
                                        let inline = row_actions_fit_inline(
                                            ui.available_width(),
                                            restore.is_some(),
                                            pin_app.is_some(),
                                            ui.spacing().item_spacing.x,
                                        );
                                        if inline {
                                            ui.horizontal(|ui| {
                                                let action_count =
                                                    u8::from(restore.is_some()) + u8::from(pin_app.is_some());
                                                let action_width = restore
                                                    .map(|_| RESTORE_BUTTON_WIDTH)
                                                    .unwrap_or_default()
                                                    + pin_app
                                                        .map(|_| PIN_BUTTON_WIDTH)
                                                        .unwrap_or_default()
                                                    + f32::from(action_count)
                                                        * ui.spacing().item_spacing.x;
                                                let primary_width =
                                                    (ui.available_width() - action_width).max(0.0);
                                                let clicked = primary_row_action(
                                                    ui,
                                                    primary_width,
                                                    &row,
                                                    &label,
                                                    verb,
                                                    PrimaryRowContext {
                                                        library,
                                                        preview,
                                                        palette,
                                                        action: &mut action,
                                                    },
                                                );
                                                if let Some(window) = restore
                                                    && crate::mobile_library::library_icon_control(
                                                        ui,
                                                        restore_control_id(window),
                                                        "还原窗口",
                                                        crate::mobile_library::Glyph::Restore,
                                                        palette,
                                                        egui::vec2(
                                                            RESTORE_BUTTON_WIDTH,
                                                            crate::theme::tokens::DESKTOP_TARGET,
                                                        ),
                                                        false,
                                                        false,
                                                    )
                                                    .clicked()
                                                {
                                                    action = Some(ComputerAction::Return(window));
                                                }
                                                if let Some(app) = pin_app {
                                                    pin_button(
                                                        ui,
                                                        library,
                                                        app,
                                                        !preview && !busy,
                                                        &mut action,
                                                    );
                                                }
                                                clicked
                                            })
                                            .inner
                                        } else {
                                            let clicked = primary_row_action(
                                                ui,
                                                ui.available_width(),
                                                &row,
                                                &label,
                                                verb,
                                                PrimaryRowContext {
                                                    library,
                                                    preview,
                                                    palette,
                                                    action: &mut action,
                                                },
                                            );
                                            ui.horizontal(|ui| {
                                                let action_count =
                                                    u8::from(restore.is_some()) + u8::from(pin_app.is_some());
                                                let action_width = restore
                                                    .map(|_| RESTORE_BUTTON_WIDTH)
                                                    .unwrap_or_default()
                                                    + pin_app
                                                        .map(|_| PIN_BUTTON_WIDTH)
                                                        .unwrap_or_default()
                                                    + f32::from(action_count)
                                                        * ui.spacing().item_spacing.x;
                                                ui.add_space(
                                                    (ui.available_width() - action_width).max(0.0),
                                                );
                                                if let Some(window) = restore
                                                    && crate::mobile_library::library_icon_control(
                                                        ui,
                                                        restore_control_id(window),
                                                        "还原窗口",
                                                        crate::mobile_library::Glyph::Restore,
                                                        palette,
                                                        egui::vec2(
                                                            RESTORE_BUTTON_WIDTH,
                                                            crate::theme::tokens::DESKTOP_TARGET,
                                                        ),
                                                        false,
                                                        false,
                                                    )
                                                    .clicked()
                                                {
                                                    action = Some(ComputerAction::Return(window));
                                                }
                                                if let Some(app) = pin_app {
                                                    pin_button(
                                                        ui,
                                                        library,
                                                        app,
                                                        !preview && !busy,
                                                        &mut action,
                                                    );
                                                }
                                            });
                                            clicked
                                        }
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
