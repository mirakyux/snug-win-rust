//! Touch library rendering. Desktop effects are returned as actions to the owner.

use eframe::egui;
use snug_core::apps::AppAction;
use snug_core::desk::{DeskNotice, DeskState};
use snug_core::windows::{AppInfo, RunningApp, WindowInfo, WindowKey};

use crate::embedded_fonts::icons;
use crate::library::{
    Library, LibraryView, not_open_label, other_apps_heading, paint_pin_badge, pinned_heading,
    running_label, tab_labels, work_status,
};
use crate::theme::{self, Palette};

#[derive(Debug, Clone, PartialEq)]
pub enum LibraryAction {
    App(AppAction),
    NewWindow(RunningApp),
    QuitApp(RunningApp),
    CloseWindow(WindowInfo),
    ReturnPlaced,
    RestorePlaced,
    SwitchToTouch,
    ZoomIn,
    ZoomOut,
    Settings,
    Screens,
    Dismiss,
    ClosePreview,
    MovePreview,
    ForceQuit { pid: i32, app: String },
    DismissNotice,
    ConfirmManualZoomReset,
    TogglePin(String),
}

const TARGET: f32 = theme::tokens::TOUCH_TARGET;
const SEARCH_TARGET: f32 = theme::tokens::FIELD_HEIGHT;
// egui's single-line editor includes a small font descent in its line box;
// raise the editor a few points so the visible glyphs sit on the same optical
// center as the magnifier and clear glyph.
const SEARCH_TEXT_RISE: f32 = theme::tokens::SPACE_XS;
// Text actions use a compact 40pt rhythm; icon-only controls retain the
// larger touch target below. A 4pt gap keeps the three labels together as one
// action group instead of making the card look like a toolbar.
const ACTION_TARGET: f32 = 40.0;
const ACTION_SURFACE: f32 = 32.0;
const COMPACT_ROW_TARGET: f32 = 48.0;
const MOBILE_CARD_PADDING: f32 = theme::tokens::SPACE_S;
const APP_ACTION_GAP: f32 = theme::tokens::SPACE_XS;
// Keep the app name readable before placing the secondary actions on the
// same line. Portrait cards stack the actions; wider panes can still share a
// row without truncating the title.
const APP_HEADER_MIN_WIDTH: f32 = 180.0;
// Keep labels readable without letting three pills dominate a narrow card.
// The shared 12pt inset is enough breathing room for CJK and Latin labels.
const APP_ACTION_PADDING: f32 = theme::tokens::SPACE_M;
const PIN_ACTION_ICON_SIZE: f32 = theme::tokens::TOUCH_ACTION_ICON;
// The three app actions use the same text-only treatment.  Keeping the icon
// out of the pin action avoids a mixed visual language (the neighboring
// "new window" and "quit" actions are labels too) and gives the card back
// enough horizontal room to stay compact on phone-sized panes.
const PIN_ACTION_WIDTH: f32 = 3.0 * theme::tokens::FONT_BODY + APP_ACTION_PADDING * 2.0;
const NEW_WINDOW_ACTION_WIDTH: f32 = 3.0 * theme::tokens::FONT_BODY + APP_ACTION_PADDING * 2.0;
const QUIT_ACTION_WIDTH: f32 = 2.0 * theme::tokens::FONT_BODY + APP_ACTION_PADDING * 2.0;
const CANCEL_ACTION_WIDTH: f32 = 2.0 * theme::tokens::FONT_BODY + APP_ACTION_PADDING * 2.0;
const CONFIRM_QUIT_ACTION_WIDTH: f32 = 2.0 * theme::tokens::FONT_BODY + APP_ACTION_PADDING * 2.0;

#[derive(Clone, Copy)]
pub(crate) enum Glyph {
    Phone,
    Window,
    Close,
    Clear,
    Restore,
    Undo,
    Pin,
    Minus,
    Plus,
    ArrowLeft,
    ArrowRight,
    Eye,
}

fn control_id(kind: &str, key: impl std::hash::Hash + std::fmt::Debug) -> egui::Id {
    egui::Id::unique(("mobile-library", kind, key))
}

pub(crate) fn paint_glyph(
    painter: &egui::Painter,
    rect: egui::Rect,
    glyph: Glyph,
    color: egui::Color32,
) {
    let symbol = match glyph {
        Glyph::Phone => icons::DEVICE_MOBILE,
        Glyph::Window => icons::APP_WINDOW,
        Glyph::Close => icons::X_CIRCLE,
        Glyph::Clear => icons::X,
        Glyph::Restore => icons::ARROW_COUNTER_CLOCKWISE,
        Glyph::Undo => icons::ARROW_U_UP_LEFT,
        Glyph::Pin => icons::PUSH_PIN_SIMPLE,
        Glyph::Minus => icons::MINUS,
        Glyph::Plus => icons::PLUS,
        Glyph::ArrowLeft => icons::ARROW_LEFT,
        Glyph::ArrowRight => icons::ARROW_RIGHT,
        Glyph::Eye => icons::EYE,
    };
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        symbol,
        egui::FontId::proportional(rect.height()),
        color,
    );
}

pub(crate) fn library_icon_control(
    ui: &mut egui::Ui,
    id: egui::Id,
    label: &str,
    glyph: Glyph,
    palette: Palette,
    size: egui::Vec2,
    selected: bool,
    destructive: bool,
) -> egui::Response {
    let (_, rect) = ui.allocate_space(size);
    let response = ui.interact(rect, id, egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, label)
    });
    let active = response.hovered() || response.has_focus() || response.is_pointer_button_down_on();
    let touch_control = size.x.min(size.y) >= theme::tokens::TOUCH_TARGET;
    let surface_size = if touch_control {
        theme::tokens::TOUCH_ACTION_SURFACE
    } else {
        (size.x.min(size.y) - theme::tokens::SPACE_M)
            .clamp(0.0, theme::tokens::TOUCH_ACTION_SURFACE)
    };
    let surface = egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(surface_size));
    let surface_fill = if selected {
        palette.selected_fill
    } else if destructive && active {
        ui.visuals().error_fg_color.gamma_multiply(0.14)
    } else if active {
        palette.card_hover
    } else {
        palette.field
    };
    if (touch_control && !destructive) || selected || active {
        ui.painter()
            .rect_filled(surface, theme::tokens::ICON_RADIUS, surface_fill);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            surface,
            theme::tokens::ICON_RADIUS,
            theme::focus_stroke(palette),
            egui::StrokeKind::Inside,
        );
    }
    let icon_size = if touch_control {
        theme::tokens::TOUCH_ACTION_ICON
    } else {
        theme::tokens::TOUCH_ACTION_ICON
            .min(size.x.min(size.y) - theme::tokens::SPACE_S)
            .max(theme::tokens::FONT_LABEL)
    };
    let interactive = response.hovered() || response.is_pointer_button_down_on();
    paint_glyph(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), egui::vec2(icon_size, icon_size)),
        glyph,
        if destructive && interactive {
            ui.visuals().error_fg_color
        } else if selected {
            palette.tint
        } else {
            palette.text_weak
        },
    );
    response.on_hover_text(label)
}

fn icon_button(
    ui: &mut egui::Ui,
    id: egui::Id,
    label: &str,
    glyph: Glyph,
    palette: Palette,
) -> egui::Response {
    library_icon_control(
        ui,
        id,
        label,
        glyph,
        palette,
        egui::vec2(TARGET, TARGET),
        false,
        matches!(glyph, Glyph::Close),
    )
}

fn row_icon_button(
    ui: &mut egui::Ui,
    id: egui::Id,
    label: &str,
    glyph: Glyph,
    palette: Palette,
) -> egui::Response {
    library_icon_control(
        ui,
        id,
        label,
        glyph,
        palette,
        egui::vec2(COMPACT_ROW_TARGET, COMPACT_ROW_TARGET),
        false,
        matches!(glyph, Glyph::Close),
    )
}

/// Keep the content of the preview legible, with dimmed action controls.
fn preview_content(ui: &mut egui::Ui) {
    if ui.is_enabled() {
        let opacity = ui.opacity();
        ui.disable();
        ui.set_opacity(opacity * 0.85);
    }
}

fn paint_magnifier(ui: &egui::Ui, center: egui::Pos2, color: egui::Color32) {
    ui.painter().text(
        center,
        egui::Align2::CENTER_CENTER,
        icons::MAGNIFYING_GLASS,
        egui::FontId::proportional(16.0),
        color,
    );
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Tab {
    #[default]
    Running,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Confirm {
    Quit(i32),
    Close(WindowKey),
}

#[derive(Default)]
pub struct MobileLibraryUi {
    tab: Tab,
    searching: bool,
    focus_search: bool,
    query: String,
    selected: Option<i32>,
    confirming: Option<Confirm>,
    previous_view: Option<(Option<u32>, bool, bool)>,
    previous_placed: Option<WindowKey>,
    portrait_notice: Option<DeskNotice>,
    view: LibraryView,
}

fn refresh_apps(view: &mut LibraryView, library: &Library, state: &DeskState) {
    let mut apps = library.ordered_running();
    let Some(placed) = &state.placed else {
        view.refresh(library, apps);
        return;
    };
    let window = &placed.window;
    // The scanner groups by AppId. The placed window can have a different
    // PID from the group and can briefly disappear from the scan.
    let index = apps
        .iter()
        .position(|app| app.windows.iter().any(|w| w.key == window.key))
        .or_else(|| {
            apps.iter().position(|app| {
                window.app_id.as_ref().map_or_else(
                    || app.pid == window.key.pid,
                    |id| app.app.app_id.eq_ignore_ascii_case(id),
                )
            })
        });
    if let Some(index) = index {
        if !apps[index].windows.iter().any(|w| w.key == window.key) {
            apps[index].windows.push(window.clone());
        }
    } else {
        apps.push(RunningApp {
            pid: window.key.pid,
            app: AppInfo {
                app_id: window
                    .app_id
                    .clone()
                    .unwrap_or_else(|| format!("pid-{}", window.key.pid)),
                name: window.app_name.clone(),
                executable_path: None,
                launch_target: None,
                arguments: None,
                working_directory: None,
            },
            windows: vec![window.clone()],
        });
    }
    view.refresh(library, apps);
    // Apply this screen's current window after merging the stable order.
    for (index, app) in view.running.iter_mut().enumerate() {
        if let Some(pos) = app.windows.iter().position(|w| w.key == window.key) {
            app.windows[..=pos].rotate_right(1);
            view.running[..=index].rotate_right(1);
            break;
        }
    }
}

fn running_group(
    library: &Library,
    app: &RunningApp,
    current: Option<WindowKey>,
    has_pins: bool,
) -> Option<&'static str> {
    if app.windows.iter().any(|w| Some(w.key) == current) {
        Some(tr!("当前应用", "Current app", "現在のアプリ"))
    } else if library.is_pinned(&app.app.app_id) {
        Some(pinned_heading())
    } else if has_pins || current.is_some() {
        Some(other_apps_heading())
    } else {
        None
    }
}

fn title(window: &WindowInfo) -> &str {
    if window.title.trim().is_empty() {
        &window.app_name
    } else {
        &window.title
    }
}

fn window_count(count: usize) -> String {
    if count == 1 {
        tr!("1 个窗口", "1 window", "ウィンドウ 1 件").to_owned()
    } else {
        trf!("{count} 个窗口", "{count} windows", "ウィンドウ {count} 件")
    }
}

fn app_actions_width(confirming: bool, quitting: bool) -> f32 {
    if confirming {
        CANCEL_ACTION_WIDTH + CONFIRM_QUIT_ACTION_WIDTH + APP_ACTION_GAP
    } else if quitting {
        92.0
    } else {
        PIN_ACTION_WIDTH + NEW_WINDOW_ACTION_WIDTH + QUIT_ACTION_WIDTH + APP_ACTION_GAP * 2.0
    }
}

fn app_card_stacks_actions(content_width: f32, actions_width: f32) -> bool {
    content_width < actions_width + APP_HEADER_MIN_WIDTH + APP_ACTION_GAP
}

fn app_action_widths(available: f32, new_label_width: f32) -> [f32; 3] {
    // Compress padding first, then share spare room with longer translations of “New window”.
    // Measure the label instead of estimating it from an English character
    // count; this keeps Japanese and CJK labels inside their hit targets.
    let base_new = NEW_WINDOW_ACTION_WIDTH.max(new_label_width);
    let base_total = PIN_ACTION_WIDTH + base_new + QUIT_ACTION_WIDTH + APP_ACTION_GAP * 2.0;
    let excess = (base_total - available.floor()).max(0.0);
    let quit_trim = (excess / 3.0).min((QUIT_ACTION_WIDTH - ACTION_TARGET).max(0.0));
    let max_trim = 2.0 * (APP_ACTION_PADDING - 3.0);
    let trim = ((excess - quit_trim) / 2.0).min(max_trim);
    let pin = PIN_ACTION_WIDTH - trim;
    let new = base_new - trim;
    let quit = QUIT_ACTION_WIDTH - quit_trim;
    let extra = (new_label_width - new).max(0.0);
    let from_pin = (max_trim - trim).min(extra);
    let from_quit = extra - from_pin;
    if quit - from_quit >= ACTION_TARGET {
        [pin - from_pin, new + extra, quit - from_quit]
    } else {
        [pin, new, quit]
    }
}

fn action_pill(
    ui: &mut egui::Ui,
    id: egui::Id,
    label: &str,
    glyph: Option<Glyph>,
    width: f32,
    selected: bool,
    destructive: bool,
    palette: Palette,
) -> egui::Response {
    action_pill_inner(
        ui,
        id,
        label,
        glyph,
        width,
        selected,
        destructive,
        palette,
        None,
        None,
        None,
    )
}

/// Draw a pill whose surface is intentionally distinct from the surrounding
/// page.  The library actions sit on cards and can use the page background as
/// their resting surface; the two navigation actions sit directly on the page
/// and need the same visible capsule treatment as the reference UI.
fn action_pill_surface(
    ui: &mut egui::Ui,
    id: egui::Id,
    label: &str,
    glyph: Option<Glyph>,
    width: f32,
    surface: egui::Color32,
    text_color: egui::Color32,
    palette: Palette,
) -> egui::Response {
    action_pill_inner(
        ui,
        id,
        label,
        glyph,
        width,
        false,
        false,
        palette,
        Some(surface),
        Some(text_color),
        Some(theme::tokens::FONT_LABEL),
    )
}

fn action_pill_inner(
    ui: &mut egui::Ui,
    id: egui::Id,
    label: &str,
    glyph: Option<Glyph>,
    width: f32,
    selected: bool,
    destructive: bool,
    palette: Palette,
    resting_surface: Option<egui::Color32>,
    resting_text: Option<egui::Color32>,
    font_size: Option<f32>,
) -> egui::Response {
    let (_, rect) = ui.allocate_space(egui::vec2(width, ACTION_TARGET));
    let response = ui.interact(rect, id, egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, label)
    });
    let capsule = rect.shrink2(egui::vec2(
        0.0,
        (ACTION_TARGET - ACTION_SURFACE) / 2.0,
    ));
    let fill = if destructive {
        ui.visuals().error_fg_color
    } else if selected {
        palette.selected_fill
    } else if response.is_pointer_button_down_on() || response.hovered() {
        palette.card_hover
    } else {
        resting_surface.unwrap_or(palette.bg)
    };
    let color = if destructive {
        egui::Color32::WHITE
    } else if selected {
        palette.accent
    } else {
        resting_text.unwrap_or(palette.text)
    };
    ui.painter()
        .rect_filled(capsule, theme::tokens::PILL_RADIUS, fill);
    if response.has_focus() {
        ui.painter().rect_stroke(
            capsule,
            theme::tokens::PILL_RADIUS,
            theme::focus_stroke(palette),
            egui::StrokeKind::Inside,
        );
    }
    let font = egui::FontId::proportional(font_size.unwrap_or(theme::tokens::FONT_BODY));
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), color);
    let icon_width = glyph.map_or(0.0, |_| PIN_ACTION_ICON_SIZE);
    let icon_gap = if glyph.is_some() {
        theme::tokens::SPACE_XS
    } else {
        0.0
    };
    let content_width = icon_width + icon_gap + galley.size().x;
    let mut content_left = capsule.center().x - content_width / 2.0;
    if let Some(glyph) = glyph {
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(content_left + icon_width / 2.0, capsule.center().y),
            egui::Vec2::splat(PIN_ACTION_ICON_SIZE),
        );
        let icon_color = if selected {
            palette.accent
        } else {
            resting_text.unwrap_or(palette.text_weak)
        };
        paint_glyph(ui.painter(), icon_rect, glyph, icon_color);
        content_left += icon_width + icon_gap;
    }
    ui.painter().galley(
        egui::pos2(content_left, capsule.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    response
}

fn compact_action_label(label: &str, max_chars: usize) -> String {
    let mut chars = label.chars();
    let compact: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{compact}…")
    } else {
        compact
    }
}

struct AppActionContext<'a> {
    library: &'a Library,
    state: &'a DeskState,
    palette: Palette,
}

fn text(ui: &egui::Ui, value: &str, rect: egui::Rect, size: f32, color: egui::Color32) {
    let mut job = egui::text::LayoutJob::simple(
        value.to_string(),
        egui::FontId::proportional(size),
        color,
        rect.width().max(1.0),
    );
    job.wrap.max_rows = 1;
    let galley = ui.painter().layout_job(job);
    let pos = rect.left_center() - egui::vec2(0.0, galley.size().y / 2.0);
    ui.painter()
        .with_clip_rect(rect.intersect(ui.clip_rect()))
        .galley(pos, galley, color);
}

fn section_divider(ui: &egui::Ui, palette: Palette) {
    let y = ui.cursor().top();
    ui.painter().line_segment(
        [
            egui::pos2(ui.min_rect().left(), y),
            egui::pos2(ui.max_rect().right(), y),
        ],
        (1.0, palette.separator),
    );
}

fn app_button(
    ui: &mut egui::Ui,
    app: &AppInfo,
    subtitle: &str,
    icon: Option<&egui::TextureHandle>,
    width: f32,
    selected: bool,
    palette: Palette,
) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(
            egui::vec2(width.max(0.0), COMPACT_ROW_TARGET),
            egui::Sense::click(),
        );
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, &app.name)
    });
    if selected {
        ui.painter()
            .rect_filled(rect, theme::tokens::CONTROL_RADIUS, palette.selected_fill);
    } else if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_filled(rect, theme::tokens::CONTROL_RADIUS, palette.card_hover);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            theme::tokens::CONTROL_RADIUS,
            theme::focus_stroke(palette),
            egui::StrokeKind::Inside,
        );
    }
    let side = theme::tokens::TOUCH_APP_ICON.min(rect.width());
    let icon_rect = egui::Rect::from_min_size(
        rect.min + egui::vec2(3.0, (COMPACT_ROW_TARGET - side) / 2.0),
        egui::vec2(side, side),
    );
    if let Some(icon) = icon {
        ui.painter().image(
            icon.id(),
            icon_rect,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    } else {
        ui.painter()
            .rect_filled(icon_rect, theme::tokens::ICON_RADIUS, palette.bg);
        ui.painter().text(
            icon_rect.center(),
            egui::Align2::CENTER_CENTER,
            app.name.chars().next().unwrap_or('?'),
            egui::FontId::proportional(theme::tokens::FONT_TOUCH_APP_TITLE),
            palette.accent,
        );
    }
    let left = (rect.left() + side + 13.0).min(rect.right());
    let split = rect.center().y
        + (theme::tokens::FONT_TOUCH_APP_TITLE - theme::tokens::FONT_TOUCH_APP_SUBTITLE) / 2.0;
    text(
        ui,
        &app.name,
        egui::Rect::from_min_max(
            egui::pos2(left, rect.top()),
            egui::pos2(rect.right(), split),
        ),
        theme::tokens::FONT_TOUCH_APP_TITLE,
        palette.text,
    );
    text(
        ui,
        subtitle,
        egui::Rect::from_min_max(
            egui::pos2(left, split),
            egui::pos2(rect.right(), rect.bottom()),
        ),
        theme::tokens::FONT_TOUCH_APP_SUBTITLE,
        palette.text_weak,
    );
    response
}

impl MobileLibraryUi {
    // Use the displayed window order. The current window comes first even
    // when another process in the same app leads the background scan.
    fn app_action(&self, state: &DeskState, app: &AppInfo) -> LibraryAction {
        match snug_core::apps::action_for(app, &self.view.running) {
            AppAction::Pull(window)
                if state
                    .placed
                    .as_ref()
                    .is_some_and(|placed| placed.window.key == window.key) =>
            {
                LibraryAction::ReturnPlaced
            }
            action => LibraryAction::App(action),
        }
    }

    pub fn hide(&mut self) {
        self.searching = false;
        self.query.clear();
        self.portrait_notice = None;
        self.view.hide();
    }

    fn validate(&mut self, apps: &[RunningApp], state: &DeskState) {
        let view = (state.display_id, state.list_visible, state.work.is_some());
        if self.previous_view.is_some_and(|previous| previous != view) {
            self.confirming = None;
            if state.list_visible {
                self.selected = None;
            }
        }
        self.previous_view = Some(view);
        if self
            .selected
            .is_some_and(|pid| !apps.iter().any(|app| app.pid == pid))
        {
            self.selected = None;
        }
        let valid = match self.confirming {
            Some(Confirm::Quit(pid)) => apps.iter().any(|app| app.pid == pid),
            Some(Confirm::Close(key)) => apps
                .iter()
                .any(|app| app.windows.iter().any(|window| window.key == key)),
            _ => true,
        };
        if !valid {
            self.confirming = None;
        }
    }

    /// Select a page for the read-only preview command-line entry point.
    pub fn set_preview_page(&mut self, all: bool, search: Option<String>, pins: bool) {
        self.tab = if all || pins { Tab::All } else { Tab::Running };
        self.searching = search.is_some();
        self.focus_search = self.searching;
        self.query = search.unwrap_or_default();
        self.confirming = None;
    }

    fn segments(&mut self, ui: &mut egui::Ui, palette: Palette) -> egui::Rect {
        let selected = usize::from(self.tab == Tab::All);
        let (rect, clicked) = theme::segmented_control(
            ui,
            control_id("tab", "library"),
            &tab_labels(),
            selected,
            None,
            palette,
        );
        if let Some(index) = clicked {
            self.tab = if index == 0 { Tab::Running } else { Tab::All };
            self.confirming = None;
        }
        rect
    }

    fn header(&mut self, ui: &mut egui::Ui, palette: Palette, compact: bool) {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(theme::tokens::SPACE_XS);
            ui.label(
                egui::RichText::new(tr!("应用", "Apps", "アプリ"))
                    .size(if compact {
                        theme::tokens::FONT_TITLE_COMPACT
                    } else {
                        theme::tokens::FONT_TITLE_LARGE
                    })
                    .strong()
                    .color(palette.text),
            );
            // Keep the title-to-search rhythm tight; the field itself already
            // carries enough visual weight to define the next section.
            ui.add_space(theme::tokens::SPACE_XS);
            let (rect, _) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), SEARCH_TARGET),
                egui::Sense::hover(),
            );
            let response = ui.interact(rect, control_id("search-entry", ()), egui::Sense::click());
            let field = rect.shrink2(egui::vec2(
                0.0,
                (SEARCH_TARGET - theme::tokens::FIELD_VISUAL_HEIGHT) * 0.5,
            ));
            ui.painter().rect_filled(
                field,
                theme::tokens::CONTROL_RADIUS,
                if response.hovered() || response.is_pointer_button_down_on() {
                    palette.card_hover
                } else {
                    palette.touch_fill
                },
            );
            if response.has_focus() {
                ui.painter().rect_stroke(
                    field,
                    theme::tokens::CONTROL_RADIUS,
                    theme::focus_stroke(palette),
                    egui::StrokeKind::Inside,
                );
            }
            paint_magnifier(
                ui,
                egui::pos2(field.left() + 16.0, field.center().y - 1.5),
                palette.text_weak,
            );
            let search = tr!("搜索", "Search", "検索");
            ui.painter().text(
                egui::pos2(field.left() + 32.0, field.center().y),
                egui::Align2::LEFT_CENTER,
                search,
                egui::FontId::proportional(theme::tokens::FONT_TOUCH_LABEL),
                palette.text_weak,
            );
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), search)
            });
            if response.clicked() {
                self.searching = true;
                self.focus_search = true;
                self.confirming = None;
            }
            ui.add_space(theme::tokens::SPACE_XS);
        });
    }

    fn app_actions(
        &mut self,
        ui: &mut egui::Ui,
        app: &RunningApp,
        context: AppActionContext<'_>,
        action: &mut Option<LibraryAction>,
    ) {
        let AppActionContext {
            library,
            state,
            palette,
        } = context;
        ui.spacing_mut().item_spacing.x = APP_ACTION_GAP;
        if !ui.is_enabled() {
            ui.multiply_opacity(0.65);
        }
        if state.quitting.contains(&app.pid) {
            ui.spinner();
            ui.label(
                egui::RichText::new(tr!("正在退出", "Quitting", "終了中"))
                    .size(theme::tokens::FONT_CAPTION),
            );
        } else if self.confirming == Some(Confirm::Quit(app.pid)) {
            if action_pill(
                ui,
                control_id("cancel-quit", app.pid),
                tr!("取消", "Cancel", "戻る"),
                None,
                CANCEL_ACTION_WIDTH,
                false,
                false,
                palette,
            )
            .clicked()
            {
                self.confirming = None;
            }
            if action_pill(
                ui,
                control_id("confirm-quit", app.pid),
                tr!("退出", "Quit", "終了"),
                None,
                CONFIRM_QUIT_ACTION_WIDTH,
                false,
                true,
                palette,
            )
            .clicked()
            {
                *action = Some(LibraryAction::QuitApp(app.clone()));
            }
        } else {
            let pinned = library.is_pinned(&app.app.app_id);
            let pin_label = if pinned {
                tr!("已置顶", "Unpin", "解除")
            } else {
                tr!("置顶", "Pin", "ピン")
            };
            let new_label = tr!("新窗口", "New window", "新規ウィンドウ");
            let font = egui::FontId::proportional(theme::tokens::FONT_BODY);
            let new_label_width = ui
                .painter()
                .layout_no_wrap(new_label.to_owned(), font, palette.text)
                .size()
                .x
                + 2.0 * theme::tokens::SPACE_XS;
            let [pin_width, new_width, quit_width] =
                app_action_widths(ui.available_width(), new_label_width);
            if action_pill(
                ui,
                control_id("pin-app", app.pid),
                pin_label,
                None,
                pin_width,
                pinned,
                false,
                palette,
            )
            .clicked()
            {
                *action = Some(LibraryAction::TogglePin(app.app.app_id.clone()));
            }
            if action_pill(
                ui,
                control_id("new-window", app.pid),
                if new_width < new_label_width {
                    tr!("新窗口", "New", "新規")
                } else {
                    new_label
                },
                None,
                new_width,
                false,
                false,
                palette,
            )
            .on_hover_text(new_label)
            .clicked()
            {
                *action = Some(LibraryAction::NewWindow(app.clone()));
            }
            if action_pill(
                ui,
                control_id("quit", app.pid),
                tr!("退出", "Quit", "終了"),
                None,
                quit_width,
                false,
                false,
                palette,
            )
            .clicked()
            {
                self.confirming = Some(Confirm::Quit(app.pid));
            }
        }
    }

    fn app_card(
        &mut self,
        ui: &mut egui::Ui,
        library: &mut Library,
        app: &RunningApp,
        state: &DeskState,
        palette: Palette,
        action: &mut Option<LibraryAction>,
    ) {
        let icon = library.icon(ui.ctx(), &app.app);
        ui.push_id(("app-card", app.pid), |ui| {
            // An 8pt inset keeps the card legible while returning one compact
            // row of vertical space on narrow touch panes.
            theme::card_frame(palette, MOBILE_CARD_PADDING).show(ui, |ui| {
                ui.set_max_width(ui.available_width());
                ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
                let confirming = self.confirming == Some(Confirm::Quit(app.pid));
                let mixed_processes = app.windows.iter().any(|w| w.key.pid != app.pid);
                let summary = if confirming {
                    if mixed_processes {
                        tr!("退出此进程？", "Quit this process?", "プロセスを終了？")
                    } else {
                        tr!("退出这个应用？", "Quit this app?", "アプリを終了？")
                    }
                    .to_owned()
                } else if app.windows.is_empty() {
                    tr!("没有窗口", "No windows", "ウィンドウなし").to_string()
                } else {
                    window_count(app.windows.len())
                };
                let content_width = ui.available_width();
                let actions_width =
                    app_actions_width(confirming, state.quitting.contains(&app.pid));
                let stacked = confirming || app_card_stacks_actions(content_width, actions_width);
                let app_width = if stacked {
                    content_width
                } else {
                    (content_width - actions_width - APP_ACTION_GAP).max(0.0)
                };
                if stacked {
                    let app_clicked = ui
                        .allocate_ui_with_layout(
                            egui::vec2(content_width, COMPACT_ROW_TARGET),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.add_enabled_ui(!state.quitting.contains(&app.pid), |ui| {
                                    app_button(
                                        ui,
                                        &app.app,
                                        &summary,
                                        icon.as_ref(),
                                        app_width,
                                        false,
                                        palette,
                                    )
                                    .clicked()
                                })
                                .inner
                            },
                        )
                        .inner;
                    if app_clicked {
                        *action = Some(self.app_action(state, &app.app));
                    }
                    if confirming && mixed_processes {
                        let target = app.windows.iter().find(|w| w.key.pid == app.pid);
                        let explanation = match target {
                            Some(window) => trf!(
                                "仅向「{}」所在进程（PID {}）发送退出请求。",
                                "Only the process for “{}” (PID {}) will be asked to quit.",
                                "「{}」のプロセス（PID {}）にだけ終了を要求します。",
                                title(window),
                                app.pid
                            ),
                            None => trf!(
                                "仅向进程 {} 发送退出请求。",
                                "Only process {} will be asked to quit.",
                                "プロセス {} にだけ終了を要求します。",
                                app.pid
                            ),
                        };
                        ui.add(egui::Label::new(explanation).wrap());
                    }
                    // The app header and its actions are two distinct jobs;
                    // keep the boundary visible without adding another card.
                    section_divider(ui, palette);
                    ui.horizontal(|ui| {
                        let action_offset = (content_width - actions_width).max(0.0);
                        if action_offset > 0.0 {
                            ui.add_space(action_offset);
                        }
                        self.app_actions(
                            ui,
                            app,
                            AppActionContext {
                                library,
                                state,
                                palette,
                            },
                            action,
                        );
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.add_enabled_ui(!state.quitting.contains(&app.pid), |ui| {
                            if app_button(
                                ui,
                                &app.app,
                                &summary,
                                icon.as_ref(),
                                app_width,
                                false,
                                palette,
                            )
                            .clicked()
                            {
                                *action = Some(self.app_action(state, &app.app));
                            }
                        });
                        self.app_actions(
                            ui,
                            app,
                            AppActionContext {
                                library,
                                state,
                                palette,
                            },
                            action,
                        );
                    });
                }
                for window in &app.windows {
                    section_divider(ui, palette);
                    self.window_row(ui, window, state, palette, action);
                    if state
                        .placed
                        .as_ref()
                        .is_some_and(|placed| placed.window.key == window.key)
                    {
                        self.placed_controls(ui, state, palette, action);
                    }
                }
            });
        });
        ui.add_space(theme::tokens::SPACE_XS);
    }

    fn window_row(
        &mut self,
        ui: &mut egui::Ui,
        window: &WindowInfo,
        state: &DeskState,
        palette: Palette,
        action: &mut Option<LibraryAction>,
    ) {
        let current = state
            .placed
            .as_ref()
            .is_some_and(|placed| placed.window.key == window.key);
        let confirming = self.confirming == Some(Confirm::Close(window.key));
        let trailing = if confirming {
            COMPACT_ROW_TARGET + theme::tokens::SPACE_XL * 3.0
        } else {
            COMPACT_ROW_TARGET
        };
        let badge_label = if current {
            Some(tr!("在此屏幕", "Here", "表示中"))
        } else if window.minimized {
            Some(tr!("已最小化", "Minimized", "最小化"))
        } else {
            None
        };
        let badge = badge_label.map_or(0.0, |label| {
            let font = egui::FontId::proportional(theme::tokens::FONT_TOUCH_LABEL);
            let text = ui
                .painter()
                .layout_no_wrap(label.into(), font, palette.text_weak);
            (text.size().x + theme::tokens::SPACE_M)
                .max(COMPACT_ROW_TARGET + theme::tokens::SPACE_M * 1.5)
        });
        let available = ui.available_width();
        let stacked = confirming && available < trailing + 38.0 + badge + APP_HEADER_MIN_WIDTH;
        let width = if stacked {
            available
        } else {
            (available - trailing).max(0.0)
        };
        let badge_below = badge > 0.0 && width < 38.0 + badge + APP_HEADER_MIN_WIDTH;
        ui.push_id(window.key, |ui| {
            ui.add_enabled_ui(
                !state.closing.contains(&window.key) && !state.quitting.contains(&window.key.pid),
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                        let (_, rect) =
                            ui.allocate_space(egui::vec2(width, COMPACT_ROW_TARGET));
                        let response = ui.interact(
                            rect,
                            control_id("window", window.key),
                            egui::Sense::click(),
                        );
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::Role::Button,
                                ui.is_enabled(),
                                current,
                                title(window),
                            )
                        });
                        if current {
                            ui.painter().rect_filled(
                                rect,
                                theme::tokens::CONTROL_RADIUS,
                                palette.selected_fill,
                            );
                        } else if response.hovered() || response.has_focus() {
                            ui.painter().rect_filled(
                                rect,
                                theme::tokens::CONTROL_RADIUS,
                                palette.card_hover,
                            );
                        }
                        if response.has_focus() {
                            ui.painter().rect_stroke(
                                rect,
                                theme::tokens::CONTROL_RADIUS,
                                theme::focus_stroke(palette),
                                egui::StrokeKind::Inside,
                            );
                        }
                        let leading = egui::Rect::from_center_size(
                            egui::pos2(rect.left() + 17.0, rect.center().y),
                            egui::Vec2::splat(theme::tokens::TOUCH_ACTION_ICON),
                        );
                        paint_glyph(
                            ui.painter(),
                            leading,
                            if current { Glyph::Phone } else { Glyph::Window },
                            if current {
                                palette.tint
                            } else {
                                palette.text_weak
                            },
                        );
                        let mut title_rect = rect;
                        title_rect.min.x += 38.0;
                        if badge_below {
                            title_rect.max.y = rect.center().y;
                        } else {
                            title_rect.max.x -= badge;
                        }
                        text(
                            ui,
                            title(window),
                            title_rect,
                            theme::tokens::FONT_TOUCH_WINDOW,
                            palette.text,
                        );
                        if let Some(label) = badge_label {
                            let color = if current {
                                palette.accent
                            } else {
                                palette.text_weak
                            };
                            let badge_rect = egui::Rect::from_center_size(
                                if badge_below {
                                    egui::pos2(
                                        title_rect.left() + badge / 2.0,
                                        rect.bottom() - 14.0,
                                    )
                                } else {
                                    egui::pos2(rect.right() - badge / 2.0, rect.center().y)
                                },
                                egui::vec2(
                                    badge - theme::tokens::SPACE_XS,
                                    theme::tokens::TOUCH_ACTION_ICON,
                                ),
                            );
                            ui.painter().rect_filled(
                                badge_rect,
                                10.0,
                                if current {
                                    palette.tint.gamma_multiply(0.12)
                                } else {
                                    palette.bg
                                },
                            );
                            ui.painter().text(
                                badge_rect.center(),
                                egui::Align2::CENTER_CENTER,
                                label,
                                egui::FontId::proportional(theme::tokens::FONT_TOUCH_LABEL),
                                color,
                            );
                        }
                        if response.clicked() {
                            *action = Some(if current {
                                LibraryAction::ReturnPlaced
                            } else {
                                LibraryAction::App(AppAction::Pull(window.clone()))
                            });
                        }
                        if confirming {
                            if stacked {
                                ui.end_row();
                                ui.add_space((available - trailing).max(0.0));
                            }
                            if ui
                                .add_sized(
                                    [COMPACT_ROW_TARGET, COMPACT_ROW_TARGET],
                                    egui::Button::new(
                                        egui::RichText::new(tr!("取消", "Cancel", "戻る"))
                                            .size(theme::tokens::FONT_CAPTION),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                self.confirming = None;
                            }
                            if ui
                                .add_sized(
                                    [72.0, COMPACT_ROW_TARGET],
                                    egui::Button::new(
                                        egui::RichText::new(tr!("确认关闭", "Close", "閉じる"))
                                            .size(theme::tokens::FONT_CAPTION)
                                            .color(ui.visuals().error_fg_color),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                *action = Some(LibraryAction::CloseWindow(window.clone()));
                            }
                        } else if row_icon_button(
                            ui,
                            control_id("close-window", window.key),
                            tr!("关闭窗口", "Close window", "ウィンドウを閉じる"),
                            Glyph::Close,
                            palette,
                        )
                        .clicked()
                        {
                            self.confirming = Some(Confirm::Close(window.key));
                        }
                    });
                },
            );
        });
    }

    fn placed_controls(
        &self,
        ui: &mut egui::Ui,
        state: &DeskState,
        palette: Palette,
        action: &mut Option<LibraryAction>,
    ) {
        let Some(placed) = &state.placed else { return };
        ui.horizontal(|ui| {
            if placed.zoomable() {
                let zoom_out =
                    ui.add_enabled_ui(placed.zoom > snug_core::config::MIN_ZOOM_STEPS, |ui| {
                        icon_button(
                            ui,
                            control_id("zoom-out", ()),
                            tr!("缩小字号", "Decrease text size", "文字を小さく"),
                            Glyph::Minus,
                            palette,
                        )
                    });
                if zoom_out.inner.clicked() {
                    *action = Some(LibraryAction::ZoomOut);
                }
                ui.label(
                    egui::RichText::new(if placed.zoom == 0 {
                        tr!("默认", "Default", "標準").to_string()
                    } else {
                        format!("+{}", placed.zoom)
                    })
                    .size(theme::tokens::FONT_SMALL)
                    .color(palette.text_weak),
                );
                let zoom_in =
                    ui.add_enabled_ui(placed.zoom < snug_core::config::MAX_ZOOM_STEPS, |ui| {
                        icon_button(
                            ui,
                            control_id("zoom-in", ()),
                            tr!("增大字号", "Increase text size", "文字を大きく"),
                            Glyph::Plus,
                            palette,
                        )
                    });
                if zoom_in.inner.clicked() {
                    *action = Some(LibraryAction::ZoomIn);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let response = icon_button(
                    ui,
                    control_id("restore-placed", ()),
                    tr!("还原窗口", "Restore window", "元の位置に戻す"),
                    Glyph::Restore,
                    palette,
                );
                if response.clicked() {
                    *action = Some(LibraryAction::RestorePlaced);
                }
            });
        });
        if !placed.zoomable() {
            ui.label(tr!(
                "此应用使用自己的字号设置。",
                "This app has its own text size settings.",
                "文字サイズはアプリ内で変更できます。"
            ));
            ui.collapsing(tr!("为什么不能在这里调字号？", "Why can’t I change it here?", "ここで変更できないのはなぜ？"), |ui| {
                ui.label(tr!(
                    "Snug 为已适配的终端和编辑器调整字号。浏览器可用 Ctrl + 加号或减号缩放网页；其他应用请在“视图”或“设置”中调整。",
                    "Snug adjusts text size in supported terminals and editors. In browsers, use Ctrl + or Ctrl − to zoom. In other apps, check View or Settings.",
                    "Snug から文字サイズを変更できるのは対応するターミナルとエディターです。ブラウザーでは Ctrl と ＋ または − で拡大・縮小できます。他のアプリでは「表示」や「設定」を確認してください。",
                ));
            });
        }
    }

    fn running_page(
        &mut self,
        ui: &mut egui::Ui,
        library: &mut Library,
        apps: &[RunningApp],
        state: &DeskState,
        palette: Palette,
        action: &mut Option<LibraryAction>,
    ) {
        if apps.is_empty() {
            ui.label(if library.scanned_once {
                tr!(
                    "没有正在运行的应用",
                    "No apps running",
                    "起動中のアプリはありません"
                )
            } else {
                tr!("正在读取应用…", "Loading apps…", "アプリを読み込み中…")
            });
        }
        let current = state.placed.as_ref().map(|placed| placed.window.key);
        let has_pins = apps.iter().any(|app| library.is_pinned(&app.app.app_id));
        let mut previous_group = None;
        for (index, app) in apps.iter().enumerate() {
            let group = running_group(library, app, current, has_pins);
            if group != previous_group {
                if let Some(group) = group {
                    ui.add_space(if index == 0 {
                        0.0
                    } else {
                        theme::tokens::SPACE_XS
                    });
                    ui.label(
                        egui::RichText::new(group)
                            .size(theme::tokens::FONT_TOUCH_LABEL)
                            .strong()
                            .color(palette.text_weak),
                    );
                }
                previous_group = group;
            }
            self.app_card(ui, library, app, state, palette, action);
        }
    }

    fn all_grid(
        &mut self,
        ui: &mut egui::Ui,
        library: &mut Library,
        state: &DeskState,
        palette: Palette,
        action: &mut Option<LibraryAction>,
    ) {
        let apps = self.view.installed.clone();
        if apps.is_empty() {
            ui.label(if library.scanned_once {
                tr!(
                    "没有找到已安装的应用",
                    "No installed apps found",
                    "インストール済みのアプリが見つかりません"
                )
            } else {
                tr!("正在读取应用…", "Loading apps…", "アプリを読み込み中…")
            });
            return;
        }
        let (pinned, other): (Vec<_>, Vec<_>) = apps
            .into_iter()
            .partition(|app| library.is_pinned(&app.app_id));
        for (heading, scope, group) in [
            (pinned_heading(), "pinned", pinned),
            (other_apps_heading(), "other", other),
        ] {
            if group.is_empty() {
                continue;
            }
            ui.label(
                egui::RichText::new(heading)
                    .size(theme::tokens::FONT_TOUCH_LABEL)
                    .strong()
                    .color(palette.text_weak),
            );
            ui.add_space(theme::tokens::SPACE_XS);
            self.app_grid(ui, library, &group, state, palette, scope, action);
            ui.add_space(theme::tokens::SPACE_XS);
        }
    }

    fn app_grid(
        &self,
        ui: &mut egui::Ui,
        library: &mut Library,
        apps: &[AppInfo],
        state: &DeskState,
        palette: Palette,
        scope: &'static str,
        action: &mut Option<LibraryAction>,
    ) {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let columns = grid_columns(ui.available_width());
            let width = ((ui.available_width() - theme::tokens::GRID_GAP * (columns - 1) as f32)
                / columns as f32)
                .max(0.0);
            for row in apps.chunks(columns) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = theme::tokens::GRID_GAP;
                    for app in row {
                        // Derive the tile from the column width so 3-column
                        // narrow screens do not inherit the roomy 4-column
                        // rhythm.  The 100pt cap keeps wide tablets calm.
                        let tile_height = theme::tokens::MOBILE_GRID_TILE
                            .min((width * 1.02).max(theme::tokens::GRID_MIN_TILE));
                        let (_, rect) = ui.allocate_space(egui::vec2(width, tile_height));
                        let response =
                            ui.interact(rect, control_id(scope, &app.app_id), egui::Sense::click());
                        let running = library
                            .running()
                            .iter()
                            .find(|running| running.app.app_id.eq_ignore_ascii_case(&app.app_id))
                            .map(|app| app.pid);
                        let pinned = library.is_pinned(&app.app_id);
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::Role::Button,
                                ui.is_enabled(),
                                format!(
                                    "{}{}{}",
                                    app.name,
                                    if pinned {
                                        tr!("，已置顶", ", pinned", "、ピン留め中")
                                    } else {
                                        ""
                                    },
                                    if running.is_some() {
                                        tr!("，运行中", ", running", "、起動中")
                                    } else {
                                        ""
                                    }
                                ),
                            )
                        });
                        if response.hovered() || response.has_focus() {
                            ui.painter().rect_filled(
                                rect,
                                theme::tokens::ICON_RADIUS,
                                palette.card_hover,
                            );
                        }
                        if response.has_focus() {
                            ui.painter().rect_stroke(
                                rect,
                                theme::tokens::ICON_RADIUS,
                                theme::focus_stroke(palette),
                                egui::StrokeKind::Inside,
                            );
                        }
                        let icon_side =
                            theme::tokens::MOBILE_GRID_ICON.min((width - 12.0).max(40.0));
                        let icon_rect = egui::Rect::from_min_size(
                            egui::pos2(
                                rect.center().x - icon_side / 2.0,
                                rect.top() + theme::tokens::GRID_ICON_INSET,
                            ),
                            egui::vec2(icon_side, icon_side),
                        );
                        if let Some(icon) = library.icon(ui.ctx(), app) {
                            ui.painter().image(
                                icon.id(),
                                icon_rect,
                                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                                egui::Color32::WHITE,
                            );
                        } else {
                            ui.painter().rect_filled(
                                icon_rect,
                                theme::tokens::CARD_RADIUS,
                                palette.card_hover,
                            );
                            ui.painter().text(
                                icon_rect.center(),
                                egui::Align2::CENTER_CENTER,
                                app.name.chars().next().unwrap_or('?'),
                                egui::FontId::proportional(theme::tokens::FONT_TOUCH_APP_TITLE),
                                palette.tint,
                            );
                        }
                        if pinned {
                            paint_pin_badge(ui, icon_rect);
                        }
                        let label_rect = egui::Rect::from_min_max(
                            egui::pos2(
                                rect.left(),
                                icon_rect.bottom() + theme::tokens::GRID_ICON_INSET,
                            ),
                            egui::pos2(
                                rect.right(),
                                icon_rect.bottom() + theme::tokens::GRID_ICON_INSET + 18.0,
                            ),
                        );
                        ui.put(
                            label_rect,
                            egui::Label::new(
                                egui::RichText::new(&app.name)
                                    .size(theme::tokens::FONT_TOUCH_LABEL)
                                    .color(palette.text),
                            )
                            .truncate()
                            .halign(egui::Align::Center)
                            .show_tooltip_when_elided(true),
                        );
                        if running.is_some() {
                            ui.painter().circle_filled(
                                egui::pos2(
                                    rect.center().x,
                                    label_rect.bottom() + theme::tokens::GRID_STATUS_OFFSET,
                                ),
                                theme::tokens::STATUS_DOT_RADIUS,
                                palette.accent,
                            );
                        }
                        if response.clicked()
                            && !running.is_some_and(|pid| state.quitting.contains(&pid))
                        {
                            *action = Some(self.app_action(state, app));
                        }
                    }
                });
                ui.add_space(theme::tokens::SPACE_XS);
            }
        });
    }

    fn search_app_result(
        &mut self,
        ui: &mut egui::Ui,
        library: &mut Library,
        apps: &[RunningApp],
        state: &DeskState,
        palette: Palette,
        app: AppInfo,
        action: &mut Option<LibraryAction>,
    ) {
        let running = apps
            .iter()
            .find(|running| running.app.app_id.eq_ignore_ascii_case(&app.app_id));
        let subtitle = running
            .map(|running| {
                format!(
                    "{} · {}",
                    running_label(),
                    window_count(running.windows.len())
                )
            })
            .unwrap_or_else(|| not_open_label().into());
        let icon = library.icon(ui.ctx(), &app);
        theme::card_frame(palette, theme::tokens::CARD_PADDING).show(ui, |ui| {
            let width = ui.available_width();
            ui.horizontal(|ui| {
                ui.add_enabled_ui(
                    !running.is_some_and(|app| state.quitting.contains(&app.pid)),
                    |ui| {
                        if app_button(ui, &app, &subtitle, icon.as_ref(), width, false, palette)
                            .clicked()
                        {
                            *action = Some(self.app_action(state, &app));
                        }
                    },
                );
            });
        });
    }

    fn search_results(
        &mut self,
        ui: &mut egui::Ui,
        library: &mut Library,
        apps: &[RunningApp],
        state: &DeskState,
        palette: Palette,
        action: &mut Option<LibraryAction>,
    ) {
        let query = self.query.trim();
        if query.is_empty() {
            if self.view.installed.is_empty() {
                ui.vertical_centered(|ui| {
                    ui.add_space(theme::tokens::SPACE_XL);
                    if library.scanned_once {
                        ui.label(tr!(
                            "没有可浏览的应用",
                            "No apps available",
                            "表示できるアプリはありません"
                        ));
                    } else {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(tr!("正在读取应用…", "Loading apps…", "アプリを読み込み中…"));
                        });
                    }
                });
                return;
            }
            for group in
                snug_core::apps::grouped_by_letter(&snug_core::apps::sorted(&self.view.installed))
            {
                ui.label(egui::RichText::new(group.letter).small().weak());
                for app in group.apps {
                    self.search_app_result(ui, library, apps, state, palette, app, action);
                }
            }
            return;
        }

        let results = snug_core::apps::search(query, &self.view.installed, apps);
        if results.is_empty() {
            ui.label(trf!(
                "没有找到与“{query}”匹配的 App 或窗口",
                "No apps or windows match “{query}”.",
                "「{query}」に一致するアプリやウィンドウはありません。"
            ));
            return;
        }
        if !results.apps.is_empty() {
            ui.label(
                egui::RichText::new(tr!("应用", "Apps", "アプリ"))
                    .size(theme::tokens::FONT_CAPTION)
                    .color(palette.text_weak),
            );
            for app in results.apps {
                self.search_app_result(ui, library, apps, state, palette, app, action);
            }
        }
        if !results.windows.is_empty() {
            ui.add_space(theme::tokens::SPACE_L);
            ui.label(
                egui::RichText::new(tr!("窗口", "Windows", "ウィンドウ"))
                    .size(theme::tokens::FONT_CAPTION)
                    .color(palette.text_weak),
            );
            for window in results.windows {
                self.window_row(ui, &window, state, palette, action);
            }
        }
    }

    fn landscape(
        &mut self,
        ui: &mut egui::Ui,
        library: &mut Library,
        apps: &[RunningApp],
        state: &DeskState,
        preview: bool,
        action: &mut Option<LibraryAction>,
    ) {
        let palette = theme::palette(ui.visuals().dark_mode);
        if !preview && let Some(notice) = &state.notice {
            notice_row(ui, notice, action);
        }
        let side = (ui.available_width() * 0.4).min(320.0);
        let height = ui.available_height();
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(side, height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_max_width(side);
                    self.header(ui, palette, true);
                    let previous_tab = self.tab;
                    self.segments(ui, palette);
                    let reveal = self.selected.is_none() || self.tab != previous_tab;
                    if self.selected.is_none() {
                        self.selected = apps.first().map(|app| app.pid);
                    }
                    egui::ScrollArea::vertical()
                        .id_salt(("library-sidebar", self.tab == Tab::All))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if self.tab == Tab::Running {
                                if apps.is_empty() {
                                    ui.label(tr!(
                                        "没有正在运行的应用",
                                        "No apps running",
                                        "起動中のアプリはありません"
                                    ));
                                }
                                let has_pins =
                                    apps.iter().any(|app| library.is_pinned(&app.app.app_id));
                                let mut previous_group = None;
                                let current = state.placed.as_ref().map(|placed| placed.window.key);
                                for app in apps {
                                    let group = running_group(library, app, current, has_pins);
                                    if group != previous_group {
                                        if let Some(group) = group {
                                            ui.label(egui::RichText::new(group).small().weak());
                                        }
                                        previous_group = group;
                                    }
                                    let icon = library.icon(ui.ctx(), &app.app);
                                    let width = ui.available_width();
                                    ui.horizontal(|ui| {
                                        let selected = self.selected == Some(app.pid);
                                        let response = app_button(
                                            ui,
                                            &app.app,
                                            &window_count(app.windows.len()),
                                            icon.as_ref(),
                                            width,
                                            selected,
                                            palette,
                                        );
                                        if reveal && selected {
                                            response.scroll_to_me_animation(
                                                None,
                                                egui::style::ScrollAnimation::none(),
                                            );
                                        }
                                        if response.clicked() {
                                            self.selected = Some(app.pid);
                                            self.confirming = None;
                                        }
                                    });
                                }
                            } else {
                                let all = self.view.installed.clone();
                                let (pinned, other): (Vec<_>, Vec<_>) = all
                                    .into_iter()
                                    .partition(|app| library.is_pinned(&app.app_id));
                                for (heading, group) in
                                    [(pinned_heading(), pinned), (other_apps_heading(), other)]
                                {
                                    if group.is_empty() {
                                        continue;
                                    }
                                    ui.label(egui::RichText::new(heading).small().weak());
                                    for app in group {
                                        let running = apps.iter().find(|running| {
                                            running.app.app_id.eq_ignore_ascii_case(&app.app_id)
                                        });
                                        let icon = library.icon(ui.ctx(), &app);
                                        let width = ui.available_width();
                                        ui.horizontal(|ui| {
                                            if preview && running.is_none() {
                                                ui.disable();
                                            }
                                            let selected = running
                                                .is_some_and(|app| Some(app.pid) == self.selected);
                                            let response = app_button(
                                                ui,
                                                &app,
                                                if running.is_some() {
                                                    running_label()
                                                } else {
                                                    not_open_label()
                                                },
                                                icon.as_ref(),
                                                width,
                                                selected,
                                                palette,
                                            );
                                            if reveal && selected {
                                                response.scroll_to_me_animation(
                                                    None,
                                                    egui::style::ScrollAnimation::none(),
                                                );
                                            }
                                            if response.clicked() {
                                                self.confirming = None;
                                                if let Some(running) = running {
                                                    self.selected = Some(running.pid);
                                                } else {
                                                    *action = Some(self.app_action(state, &app));
                                                }
                                            }
                                        });
                                    }
                                }
                            }
                        });
                },
            );
            ui.separator();
            ui.vertical(|ui| {
                ui.set_max_width(ui.available_width());
                egui::ScrollArea::vertical()
                    .id_salt(("library-window-detail", self.selected))
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if let Some(app) = self
                            .selected
                            .and_then(|pid| apps.iter().find(|app| app.pid == pid))
                        {
                            if preview {
                                preview_content(ui);
                            }
                            self.app_card(ui, library, app, state, palette, action);
                            if !preview && !app.windows.is_empty() {
                                ui.label(
                                    egui::RichText::new(tr!(
                                        "点窗口放到这块屏上",
                                        "Tap a window to move it here.",
                                        "ウィンドウをタップすると、この画面に移動します。",
                                    ))
                                    .small()
                                    .weak(),
                                );
                            }
                        } else {
                            ui.label(tr!(
                                "从左侧选择应用",
                                "Choose an app on the left.",
                                "左側でアプリを選んでください。"
                            ));
                        }
                    });
            });
        });
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        library: &mut Library,
        state: &DeskState,
        palette: Palette,
        preview: bool,
        screen_label: &str,
    ) -> Option<LibraryAction> {
        let ctx = &ui.ctx().clone();
        let placed = state.placed.as_ref().map(|placed| placed.window.key);
        if self
            .previous_view
            .is_some_and(|previous| previous.0 != state.display_id)
            || self.previous_placed != placed
        {
            self.hide();
        }
        self.previous_placed = placed;
        if preview {
            self.confirming = None;
        }
        refresh_apps(&mut self.view, library, state);
        let apps = self.view.running.clone();
        self.validate(&apps, state);
        let mut action = None;
        let busy = !preview && state.work.is_some();
        let viewport = ctx.viewport_rect();
        let landscape = viewport.width() > viewport.height();
        if preview || state.notice.is_none() {
            self.portrait_notice = None;
        }
        if !self.searching || busy {
            egui::Panel::top("library-navigation")
                .frame(egui::Frame::default().fill(palette.bg).inner_margin(
                    egui::Margin::symmetric(
                        theme::tokens::PAGE_MARGIN as i8,
                        theme::tokens::SPACE_XS as i8,
                    ),
                ))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
                    if !self.searching {
                        ui.add_enabled_ui(!busy, |ui| {
                            ui.horizontal(|ui| {
                                let preview_width = if preview { TARGET } else { 0.0 };
                                let placed = state.placed.as_ref().filter(|_| !preview);
                                let full_settings_label =
                                    tr!("屏幕设置", "Display settings", "画面設定");
                                let compact_settings_label = tr!("设置", "Settings", "設定");
                                let settings_font =
                                    egui::FontId::proportional(theme::tokens::FONT_LABEL);
                                let pill_width = |label: &str, has_icon: bool| {
                                    ui.painter()
                                        .layout_no_wrap(
                                            label.to_owned(),
                                            settings_font.clone(),
                                            palette.text,
                                        )
                                        .size()
                                        .x
                                        + if has_icon { PIN_ACTION_ICON_SIZE } else { 0.0 }
                                        + if has_icon { theme::tokens::SPACE_XS } else { 0.0 }
                                        + APP_ACTION_PADDING * 2.0
                                };
                                let full_settings_width = pill_width(full_settings_label, true).max(104.0);
                                let compact_settings_width = pill_width(compact_settings_label, true).max(104.0);
                                let return_label = placed
                                    .map(|window| window.window.app_name.as_str())
                                    .filter(|label| !label.trim().is_empty())
                                    .map(|label| compact_action_label(label, 12))
                                    .unwrap_or_else(|| tr!("返回", "Back", "戻る").to_owned());
                                let return_width = placed.map_or(0.0, |_| {
                                    pill_width(&return_label, true).clamp(116.0, 188.0)
                                });
                                // Preserve a readable screen title before opting
                                // into the longer label on a wide pane.
                                const MIN_SCREEN_LABEL_WIDTH: f32 = 132.0;
                                let labeled_settings = ui.available_width()
                                    >= return_width
                                        + preview_width
                                        + full_settings_width
                                        + MIN_SCREEN_LABEL_WIDTH;
                                let settings_width = if labeled_settings {
                                    full_settings_width
                                } else {
                                    compact_settings_width
                                };
                                let settings_label = if labeled_settings {
                                    full_settings_label
                                } else {
                                    compact_settings_label
                                };
                                let width =
                                    (ui.available_width() - settings_width - preview_width - return_width)
                                        .max(0.0);
                                if placed.is_some() {
                                    if action_pill_surface(
                                        ui,
                                        control_id("return-placed", ()),
                                        &return_label,
                                        Some(Glyph::ArrowLeft),
                                        return_width,
                                        palette.selected_fill,
                                        palette.accent,
                                        palette,
                                    )
                                    .on_hover_text(tr!("返回当前应用", "Back to app", "アプリに戻る"))
                                    .clicked()
                                    {
                                        action = Some(LibraryAction::ReturnPlaced);
                                    }
                                }
                                let (_, rect) = ui.allocate_space(egui::vec2(width, TARGET));
                                let response = ui.interact(
                                    rect,
                                    control_id("screens", ()),
                                    if preview {
                                        egui::Sense::click_and_drag()
                                    } else {
                                        egui::Sense::click()
                                    },
                                );
                                response.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::Button,
                                        ui.is_enabled(),
                                        if preview {
                                            trf!(
                                                "只读预览，点击切换屏幕 {screen_label}，拖动移动预览",
                                                "Read-only preview of {screen_label}. Click to switch displays or drag to move the preview.",
                                                "{screen_label} のプレビュー（閲覧のみ）。クリックで画面切り替え、ドラッグでプレビューを移動"
                                            )
                                        } else {
                                            trf!(
                                                "切换屏幕：{screen_label}",
                                                "Switch display: {screen_label}",
                                                "画面切り替え：{screen_label}"
                                            )
                                        },
                                    )
                                });
                                if response.hovered() || response.has_focus() {
                                    ui.painter().rect_filled(
                                        rect,
                                        theme::tokens::CONTROL_RADIUS,
                                        palette.card_hover,
                                    );
                                }
                                if response.has_focus() {
                                    ui.painter().rect_stroke(
                                        rect,
                                        theme::tokens::CONTROL_RADIUS,
                                        theme::focus_stroke(palette),
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                // Once an app is placed, the left pill names the
                                // destination app and the center becomes a quiet
                                // breathing space.  Keeping the display switch
                                // response here preserves the multi-screen path
                                // without competing with the app action.
                                if placed.is_none() {
                                    ui.painter().circle_filled(
                                        rect.left_center() + egui::vec2(7.0, 0.0),
                                        4.0,
                                        palette.tint,
                                    );
                                    let mut name_rect = egui::Rect::from_min_max(
                                        rect.min + egui::vec2(20.0, 0.0),
                                        rect.max - egui::vec2(if preview { 28.0 } else { 8.0 }, 0.0),
                                    );
                                    if preview {
                                        let grip_center = rect.right_center() + egui::vec2(-15.0, 0.0);
                                        theme::preview_grip(ui.painter(), grip_center, palette);
                                        name_rect.max.y = rect.center().y + 4.0;
                                        let mut note = name_rect;
                                        note.min.y = rect.center().y;
                                        note.max.y = rect.bottom() - 4.0;
                                        text(ui, tr!(
                                            "只读预览",
                                            "Read-only preview",
                                            "プレビュー（閲覧のみ）",
                                        ), note, theme::tokens::FONT_CAPTION, palette.accent);
                                    }
                                    text(
                                        ui,
                                        if screen_label.is_empty() {
                                            "Windows PC"
                                        } else {
                                            screen_label
                                        },
                                        name_rect,
                                        14.0,
                                        palette.text,
                                    );
                                }
                                if preview && response.drag_started() {
                                    action = Some(LibraryAction::MovePreview);
                                }
                                let response = if preview {
                                    response
                                        .on_hover_text(tr!(
                                            "点击切换屏幕；拖动此处移动预览",
                                            "Click to switch displays or drag to move the preview.",
                                            "クリックで画面切り替え、ドラッグでプレビューを移動",
                                        ))
                                        .on_hover_cursor(egui::CursorIcon::Grab)
                                } else {
                                    response.on_hover_text(tr!("切换屏幕", "Switch display", "画面切り替え"))
                                };
                                if response.clicked() {
                                    action = Some(LibraryAction::Screens);
                                }
                                if preview {
                                    if icon_button(
                                        ui,
                                        control_id("close-preview", ()),
                                        tr!("关闭预览", "Close preview", "プレビューを閉じる"),
                                        Glyph::Clear,
                                        palette,
                                    )
                                    .clicked()
                                    {
                                        action = Some(LibraryAction::ClosePreview);
                                    }
                                }
                                if action_pill_surface(
                                    ui,
                                    control_id("settings", ()),
                                    settings_label,
                                    Some(Glyph::Phone),
                                    settings_width,
                                    palette.selected_fill,
                                    palette.accent,
                                    palette,
                                )
                                .on_hover_text(tr!("屏幕设置", "Display settings", "画面設定"))
                                .clicked()
                                {
                                    action = Some(LibraryAction::Settings);
                                }
                            });
                        });
                    }
                    if busy && let Some(work) = &state.work {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.add(egui::Label::new(work_status(work, false)).wrap());
                        });
                    }
                });
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::default()
                    .fill(palette.bg)
                    .inner_margin(egui::Margin {
                        left: theme::tokens::PAGE_MARGIN as i8,
                        right: theme::tokens::PAGE_MARGIN as i8,
                        top: if self.searching {
                            theme::tokens::SPACE_S as i8
                        } else {
                            0
                        },
                        bottom: theme::tokens::SPACE_M as i8,
                    }),
            )
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width());
                ui.add_enabled_ui(!busy, |ui| {
                    if self.searching {
                        if preview {
                            ui.label(
                                egui::RichText::new(tr!(
                                    "只读预览",
                                    "Read-only preview",
                                    "プレビュー（閲覧のみ）"
                                ))
                                .small()
                                .color(palette.accent),
                            );
                        } else if let Some(notice) = &state.notice {
                            notice_row(ui, notice, &mut action);
                        }
                        let mut reset_scroll = false;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let width =
                                (ui.available_width() - ACTION_TARGET - ui.spacing().item_spacing.x)
                                    .max(0.0);
                            let (rect, _) = ui.allocate_exact_size(
                                egui::vec2(width, SEARCH_TARGET),
                                egui::Sense::hover(),
                            );
                            ui.painter().rect_filled(
                                rect.shrink2(egui::vec2(
                                    0.0,
                                    (SEARCH_TARGET - theme::tokens::FIELD_VISUAL_HEIGHT) * 0.5,
                                )),
                                theme::tokens::CONTROL_RADIUS,
                                palette.touch_fill,
                            );
                            paint_magnifier(
                                ui,
                                egui::pos2(rect.left() + 15.0, rect.center().y - 1.5),
                                palette.text_weak,
                            );
                            let field = rect.shrink2(egui::vec2(
                                0.0,
                                (SEARCH_TARGET - theme::tokens::FIELD_VISUAL_HEIGHT) * 0.5,
                            ));
                            // Keep the editor inside the painted field. Explicit
                            // vertical alignment prevents baseline drift.
                            let edit = egui::Rect::from_min_max(
                                egui::pos2(
                                    field.left() + 30.0,
                                    field.top() - SEARCH_TEXT_RISE,
                                ),
                                egui::pos2(
                                    field.right()
                                        - if self.query.is_empty() { 0.0 } else { SEARCH_TARGET },
                                    field.bottom() - SEARCH_TEXT_RISE,
                                ),
                            );
                            let response = ui.place(
                                edit,
                                egui::TextEdit::singleline(&mut self.query)
                                    .desired_width(edit.width())
                                    .font(egui::FontId::proportional(
                                        theme::tokens::FONT_TOUCH_LABEL,
                                    ))
                                    .hint_text(tr!("搜索", "Search", "検索"))
                                    .frame(egui::Frame::NONE)
                                    .align(egui::Align2::LEFT_CENTER)
                                    .min_size(egui::vec2(0.0, 24.0)),
                            );
                            if !self.query.is_empty() {
                                let clear = egui::Rect::from_min_size(
                                    egui::pos2(rect.right() - SEARCH_TARGET, rect.top()),
                                    egui::vec2(SEARCH_TARGET, SEARCH_TARGET),
                                );
                                let response = ui.interact(
                                    clear,
                                    control_id("clear-search", ()),
                                    egui::Sense::click(),
                                );
                                response.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::Button,
                                        ui.is_enabled(),
                                        tr!("清除搜索", "Clear search", "検索をクリア"),
                                    )
                                });
                                if response.hovered() || response.has_focus() {
                                    ui.painter().circle_filled(
                                        clear.center(),
                                        theme::tokens::TOUCH_ACTION_SURFACE * 0.5,
                                        palette.card_hover,
                                    );
                                }
                                if response.has_focus() {
                                    ui.painter().circle_stroke(
                                        clear.center(),
                                        theme::tokens::TOUCH_ACTION_SURFACE * 0.5,
                                        theme::focus_stroke(palette),
                                    );
                                }
                                paint_glyph(
                                    ui.painter(),
                                    egui::Rect::from_center_size(
                                        clear.center(),
                                        egui::Vec2::splat(theme::tokens::TOUCH_ACTION_ICON),
                                    ),
                                    Glyph::Clear,
                                    palette.text_weak,
                                );
                                if response.clicked() {
                                    self.query.clear();
                                    self.focus_search = true;
                                }
                            }
                            reset_scroll = self.focus_search || response.changed();
                            if self.focus_search {
                                response.request_focus();
                                self.focus_search = false;
                            }
                            if reset_scroll {
                                self.confirming = None;
                            }
                            if action_pill(
                                ui,
                                control_id("cancel-search", ()),
                                tr!("取消", "Done", "戻る"),
                                None,
                                ACTION_TARGET,
                                false,
                                false,
                                palette,
                            )
                            .clicked()
                                || ui.input(|input| input.key_pressed(egui::Key::Escape))
                            {
                                self.searching = false;
                                self.query.clear();
                                self.confirming = None;
                            }
                        });
                        let mut results = egui::ScrollArea::vertical()
                            .id_salt("library-search")
                            .scroll_bar_visibility(
                                egui::scroll_area::ScrollBarVisibility::AlwaysHidden,
                            )
                            .auto_shrink([false, false]);
                        if reset_scroll {
                            results = results.vertical_scroll_offset(0.0);
                        }
                        results.show(ui, |ui| {
                            if preview {
                                preview_content(ui);
                            }
                            self.search_results(ui, library, &apps, state, palette, &mut action);
                        });
                    } else if landscape {
                        self.landscape(ui, library, &apps, state, preview, &mut action);
                    } else {
                        let mut pin_tabs = false;
                        let notice = state.notice.as_ref().filter(|_| !preview);
                        // Keep long notices scrollable without losing the original list position.
                        let mut content = egui::ScrollArea::vertical()
                            .id_salt(("library-content", self.tab == Tab::All, notice.is_some()))
                            .scroll_bar_visibility(
                                egui::scroll_area::ScrollBarVisibility::AlwaysHidden,
                            );
                        if notice != self.portrait_notice.as_ref() {
                            self.portrait_notice.clone_from(&state.notice);
                            content = content.vertical_scroll_offset(0.0);
                        }
                        let scroll = content.auto_shrink([false, false]).show(ui, |ui| {
                            if let Some(notice) = notice {
                                notice_row(ui, notice, &mut action);
                            }
                            let tabs = ui
                                .scope(|ui| {
                                    // Header and tabs form one navigation group. Disable
                                    // egui's implicit vertical item gap here so the only
                                    // separation is the explicit 4pt token below.
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    self.header(ui, palette, false);
                                    ui.add_space(theme::tokens::SPACE_XS);
                                    let should_pin = ui.cursor().top()
                                        <= ui.clip_rect().top() + theme::tokens::SPACE_M;
                                    pin_tabs = should_pin;
                                    if should_pin {
                                        ui.allocate_exact_size(
                                            egui::vec2(
                                                ui.available_width(),
                                                theme::tokens::SEGMENTED_HEIGHT,
                                            ),
                                            egui::Sense::hover(),
                                        )
                                        .0
                                    } else {
                                        self.segments(ui, palette)
                                    }
                                })
                                .inner;
                            // Tabs already provide a strong band; avoid a
                            // second block of dead air before the first card.
                            ui.add_space(theme::tokens::SPACE_XS);
                            if preview {
                                preview_content(ui);
                            }
                            match self.tab {
                                Tab::Running => self.running_page(
                                    ui,
                                    library,
                                    &apps,
                                    state,
                                    palette,
                                    &mut action,
                                ),
                                Tab::All => self.all_grid(ui, library, state, palette, &mut action),
                            }
                            tabs
                        });
                        if pin_tabs {
                            egui::Area::new(control_id("sticky-tabs", ()))
                                .order(egui::Order::Foreground)
                                .movable(false)
                                .fixed_pos(scroll.inner_rect.left_top())
                                .show(ui, |ui| {
                                    ui.set_width(scroll.inner_rect.width());
                                    egui::Frame::new()
                                        .fill(palette.bg)
                                        .inner_margin(egui::Margin::symmetric(
                                            0,
                                            theme::tokens::SPACE_M as i8,
                                        ))
                                        .show(ui, |ui| {
                                            self.segments(ui, palette);
                                        });
                                });
                        }
                    }
                });
            });
        if action
            .as_ref()
            .is_some_and(|action| !matches!(action, LibraryAction::TogglePin(_)))
        {
            self.confirming = None;
            self.searching = false;
            self.query.clear();
        }
        action
    }
}

fn grid_columns(width: f32) -> usize {
    ((width + theme::tokens::GRID_GAP) / theme::tokens::GRID_MIN_COLUMN)
        .floor()
        .clamp(1.0, 4.0) as usize
}

pub(crate) fn notice_row(
    ui: &mut egui::Ui,
    notice: &DeskNotice,
    action: &mut Option<LibraryAction>,
) {
    let message = match notice {
        DeskNotice::WindowGone { app } => trf!(
            "{app} 的窗口已关闭",
            "The {app} window closed.",
            "{app} のウィンドウは閉じられました。"
        ),
        DeskNotice::WindowUnresponsive { app } => trf!(
            "{app} 暂无响应，请稍后再试",
            "{app} isn’t responding. Try again in a moment.",
            "{app} が応答していません。少し待ってからやり直してください。"
        ),
        DeskNotice::WindowTooLarge { app } => {
            trf!(
                "{app} 的最小宽度超出屏幕。分辨率保持固定，可在应用内调整布局或字号。",
                "{app} is too wide for this display. The resolution hasn’t changed. Try adjusting the app’s layout or text size.",
                "{app} の最小幅が画面を超えています。解像度は変更していません。アプリ内でレイアウトや文字サイズを調整してください。"
            )
        }
        DeskNotice::RecordUnwritable => tr!(
            "无法保存窗口还原记录，请检查数据目录权限",
            "Can’t save window positions. Check write access to the data folder.",
            "ウィンドウの位置を保存できません。データフォルダーの書き込み権限を確認してください。",
        )
        .into(),
        DeskNotice::ScreenNotReady => tr!(
            "屏幕尚未就绪，请稍后再试",
            "Display not ready. Try again in a moment.",
            "画面を準備中です。少し待ってからやり直してください。",
        )
        .into(),
        DeskNotice::OpenFailed { app } => trf!(
            "无法打开 {app}",
            "Couldn’t open {app}.",
            "{app} を開けませんでした。"
        ),
        DeskNotice::NoNewWindow { app } => trf!(
            "{app} 没有打开新窗口",
            "{app} didn’t open a new window.",
            "{app} で新しいウィンドウが開きませんでした。"
        ),
        DeskNotice::NoWindow { app } => trf!(
            "未找到 {app} 的窗口",
            "No window found for {app}.",
            "{app} のウィンドウが見つかりません。"
        ),
        DeskNotice::QuitRestoreFailed { app } => {
            trf!(
                "未能还原 {app} 的窗口，已取消退出。请稍后重试。",
                "Couldn’t restore the {app} window. Quit canceled. Try again in a moment.",
                "{app} のウィンドウを元に戻せなかったため、終了を取り消しました。少し待ってからやり直してください。"
            )
        }
        DeskNotice::QuitStalled { app, pid } => {
            trf!(
                "{app}（PID {pid}）尚未退出。请先处理保存对话框。强制退出会结束该进程及其子进程。",
                "{app} (PID {pid}) hasn’t quit. Check for a save dialog first. Force quit ends this process and all its child processes.",
                "{app}（PID {pid}）はまだ終了していません。まず保存ダイアログを確認してください。強制終了すると子プロセスも終了します。"
            )
        }
        DeskNotice::Reshaped => tr!(
            "屏幕分辨率已应用",
            "Resolution applied",
            "解像度を適用しました"
        )
        .into(),
        DeskNotice::ReshapeFailed => tr!(
            "未能应用分辨率，请检查驱动状态",
            "Couldn’t apply the resolution. Check the display driver.",
            "解像度を適用できませんでした。ドライバーの状態を確認してください。",
        )
        .into(),
        DeskNotice::ZoomLeftBehind { app, steps } => {
            trf!(
                "{app} 的字号保留了 {steps:+} 级，可在应用中手动还原",
                "Text size in {app} is still at {steps:+}. Reset it in the app.",
                "{app} の文字サイズは {steps:+} のままです。アプリ内で元に戻せます。"
            )
        }
        DeskNotice::ZoomUncertain { app } => {
            trf!(
                "{app} 的字号操作已中断，结果不确定。请先在该应用中手动还原字号，再点击“已手动还原字号”以继续。",
                "The text size change in {app} was interrupted. Reset the text size in the app, then tap “I reset the text size” to continue.",
                "{app} の文字サイズ変更が中断され、結果を確認できません。アプリで文字サイズを元に戻し、「文字サイズを戻しました」をタップしてください。"
            )
        }
    };
    ui.add(egui::Label::new(message).wrap());
    ui.horizontal_wrapped(|ui| {
        if matches!(notice, DeskNotice::ZoomUncertain { .. }) {
            if ui
                .add(
                    egui::Button::new(tr!(
                        "已手动还原字号",
                        "I reset the text size",
                        "文字サイズを戻しました",
                    ))
                    .min_size(egui::vec2(theme::tokens::BUTTON_HEIGHT, theme::tokens::BUTTON_HEIGHT)),
                )
                .clicked()
            {
                *action = Some(LibraryAction::ConfirmManualZoomReset);
            }
        } else if ui.button(tr!("稍后", "Later", "後で")).clicked() {
            *action = Some(LibraryAction::DismissNotice);
        }
        if let DeskNotice::QuitStalled { app, pid } = notice
            && ui
                .button(tr!("强制退出", "Force quit", "強制終了"))
                .clicked()
        {
            *action = Some(LibraryAction::ForceQuit {
                pid: *pid,
                app: app.clone(),
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use snug_core::desk::DeskWorkKind;
    use snug_core::windows::{AppInfo, WindowKey};

    fn tab_id(index: usize) -> egui::Id {
        control_id("tab", "library").with(index)
    }

    fn app_row_fill(selected: bool, hovered: bool) -> egui::Color32 {
        let ctx = egui::Context::default();
        let app = AppInfo {
            app_id: "fixture.exe".into(),
            name: "Fixture".into(),
            executable_path: None,
            launch_target: None,
            arguments: None,
            working_directory: None,
        };
        let draw = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(240.0, 120.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    app_button(ui, &app, "", None, 200.0, selected, theme::palette(false));
                },
            );
            output.textures_delta.clear();
            output
        };
        if hovered {
            let _ = draw(Vec::new());
        }
        let output = draw(if hovered {
            vec![egui::Event::PointerMoved(egui::pos2(108.0, 36.0))]
        } else {
            Vec::new()
        });
        let fill = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect)
                    if rect.rect.width() == 200.0 && rect.rect.height() == COMPACT_ROW_TARGET =>
                {
                    Some(rect.fill)
                }
                _ => None,
            })
            .expect("app row surface is rendered");
        fill
    }

    #[test]
    fn selected_app_rows_have_a_distinct_fill_from_hovered_rows() {
        let palette = theme::palette(false);
        assert_eq!(app_row_fill(true, false), palette.selected_fill);
        assert_eq!(app_row_fill(false, true), palette.card_hover);
        assert_ne!(palette.selected_fill, palette.card_hover);
    }

    fn fixture() -> Library {
        let app = AppInfo {
            app_id: "snug-fixture.exe".into(),
            name: "Fixture editor".into(),
            executable_path: None,
            launch_target: None,
            arguments: None,
            working_directory: None,
        };
        let window = |handle, title: &str| WindowInfo {
            key: WindowKey::new(991234, handle),
            app_name: app.name.clone(),
            app_id: Some(app.app_id.clone()),
            title: title.into(),
            minimized: false,
        };
        Library::with_data(
            vec![app.clone()],
            vec![RunningApp {
                app: app.clone(),
                pid: 991234,
                windows: vec![window(1, "First document"), window(2, "Second document")],
            }],
        )
    }

    fn frame(
        ctx: &egui::Context,
        view: &mut MobileLibraryUi,
        library: &mut Library,
        state: &DeskState,
        size: egui::Vec2,
        events: Vec<egui::Event>,
    ) -> (egui::FullOutput, Option<LibraryAction>) {
        frame_with_preview(ctx, view, library, state, size, events, false)
    }

    fn frame_with_preview(
        ctx: &egui::Context,
        view: &mut MobileLibraryUi,
        library: &mut Library,
        state: &DeskState,
        size: egui::Vec2,
        events: Vec<egui::Event>,
        preview: bool,
    ) -> (egui::FullOutput, Option<LibraryAction>) {
        let mut action = None;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                ..Default::default()
            },
            |ui| {
                let palette = crate::theme::palette(ui.visuals().dark_mode);
                action = view.show(ui, library, state, palette, preview, "Test screen");
            },
        );
        // These interaction tests inspect geometry, not renderer uploads.
        output.textures_delta.clear();
        (output, action)
    }

    fn text_rect(shape: &egui::epaint::Shape, text: &str) -> Option<egui::Rect> {
        match shape {
            egui::epaint::Shape::Text(shape) if shape.galley.text() == text => {
                Some(egui::Rect::from_min_size(shape.pos, shape.galley.size()))
            }
            egui::epaint::Shape::Vec(shapes) => {
                shapes.iter().find_map(|shape| text_rect(shape, text))
            }
            _ => None,
        }
    }

    fn click(
        text: &str,
        ctx: &egui::Context,
        view: &mut MobileLibraryUi,
        library: &mut Library,
        state: &DeskState,
        size: egui::Vec2,
    ) -> Option<LibraryAction> {
        frame(ctx, view, library, state, size, vec![]);
        let (output, _) = frame(ctx, view, library, state, size, vec![]);
        let rect = output
            .shapes
            .iter()
            .find_map(|shape| text_rect(&shape.shape, text))
            .unwrap_or_else(|| panic!("missing visible control {text}"));
        click_at(rect.center(), ctx, view, library, state, size)
    }

    fn click_id(
        id: egui::Id,
        ctx: &egui::Context,
        view: &mut MobileLibraryUi,
        library: &mut Library,
        state: &DeskState,
        size: egui::Vec2,
    ) -> Option<LibraryAction> {
        frame(ctx, view, library, state, size, vec![]);
        let response = ctx.read_response(id).expect("missing semantic control");
        assert!(
            response.rect.width() > 0.0 && response.rect.height() > 0.0,
            "semantic control must retain a usable hit rectangle"
        );
        click_at(response.rect.center(), ctx, view, library, state, size)
    }

    fn click_at(
        at: egui::Pos2,
        ctx: &egui::Context,
        view: &mut MobileLibraryUi,
        library: &mut Library,
        state: &DeskState,
        size: egui::Vec2,
    ) -> Option<LibraryAction> {
        let _ = frame(
            ctx,
            view,
            library,
            state,
            size,
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        frame(
            ctx,
            view,
            library,
            state,
            size,
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .1
    }

    #[test]
    fn preview_screen_header_starts_drag_without_opening_the_screen_picker() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut view = MobileLibraryUi::default();
        let mut library = fixture();
        let state = DeskState::default();
        let size = egui::vec2(375.0, 812.0);
        let mut frame_preview =
            |events| frame_with_preview(&ctx, &mut view, &mut library, &state, size, events, true);

        let _ = frame_preview(Vec::new());
        let header_rect = ctx
            .read_response(control_id("screens", ()))
            .expect("preview screen header is interactive")
            .rect;
        let grip = header_rect.right_center() - egui::vec2(15.0, 0.0);
        let target = grip - egui::vec2(24.0, 0.0);
        let _ = frame_preview(vec![
            egui::Event::PointerMoved(grip),
            egui::Event::PointerButton {
                pos: grip,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        let (_, action) = frame_preview(vec![egui::Event::PointerMoved(target)]);
        assert_eq!(action, Some(LibraryAction::MovePreview));

        let (_, action) = frame_preview(vec![egui::Event::PointerButton {
            pos: target,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert_eq!(action, None);

        let header = header_rect.center();
        let _ = frame_preview(vec![
            egui::Event::PointerMoved(header),
            egui::Event::PointerButton {
                pos: header,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        let (_, action) = frame_preview(vec![egui::Event::PointerButton {
            pos: header,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert_eq!(action, Some(LibraryAction::Screens));
    }

    #[test]
    fn preview_disables_app_effects_and_confirmation_but_keeps_navigation() {
        for size in [egui::vec2(280.0, 812.0), egui::vec2(812.0, 440.0)] {
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx, false);
            let mut view = MobileLibraryUi::default();
            let mut library = fixture();
            let state = DeskState::default();
            let key = library.running()[0].windows[0].key;
            let mut preview = |view: &mut MobileLibraryUi, events| {
                frame_with_preview(&ctx, view, &mut library, &state, size, events, true)
            };
            view.confirming = Some(Confirm::Quit(key.pid));
            let (output, _) = preview(&mut view, vec![]);
            assert!(view.confirming.is_none());
            assert!(
                output
                    .shapes
                    .iter()
                    .any(|s| text_rect(&s.shape, "只读预览").is_some())
            );
            assert!(
                !output
                    .shapes
                    .iter()
                    .any(|s| text_rect(&s.shape, "点窗口放到这块屏上").is_some())
            );
            for id in [
                control_id("pin-app", key.pid),
                control_id("new-window", key.pid),
                control_id("quit", key.pid),
                control_id("window", key),
                control_id("close-window", key),
            ] {
                let response = ctx.read_response(id).unwrap();
                assert!(!response.enabled());
                let pos = response.rect.center();
                for pressed in [true, false] {
                    let (_, action) = preview(
                        &mut view,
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
                    assert_eq!(action, None);
                    assert_eq!(view.confirming, None);
                }
            }
            for id in [
                tab_id(1),
                control_id("settings", ()),
                control_id("search-entry", ()),
            ] {
                assert!(ctx.read_response(id).unwrap().enabled());
            }
            view.set_preview_page(true, None, false);
            preview(&mut view, vec![]);
            if size.x < size.y {
                assert!(
                    !ctx.read_response(control_id("other", "snug-fixture.exe"))
                        .unwrap()
                        .enabled()
                );
            }
            view.set_preview_page(false, Some("document".into()), false);
            let (output, _) = preview(&mut view, vec![]);
            assert!(
                output
                    .shapes
                    .iter()
                    .any(|s| text_rect(&s.shape, "只读预览").is_some())
            );
            assert!(
                !ctx.read_response(control_id("window", key))
                    .unwrap()
                    .enabled()
            );
            assert!(
                ctx.read_response(control_id("cancel-search", ()))
                    .unwrap()
                    .enabled()
            );
        }
    }

    #[test]
    fn localized_app_actions_fit_and_open_the_same_window_target() {
        use snug_core::i18n::{Language, with_language};

        for (language, labels, compact) in [
            (Language::English, ["Unpin", "New window", "Quit"], "New"),
            (Language::Japanese, ["解除", "新規ウィンドウ", "終了"], "新規"),
        ] {
            with_language(language, || {
                let ctx = egui::Context::default();
                crate::embedded_fonts::install(&ctx).unwrap();
                crate::theme::apply(&ctx, false);
                let mut view = MobileLibraryUi::default();
                let mut library = fixture();
                library.toggle_pin("snug-fixture.exe");
                let state = DeskState::default();
                for width in [280.0, 375.0] {
                    let size = egui::vec2(width, 812.0);
                    frame(&ctx, &mut view, &mut library, &state, size, vec![]);
                    let (output, _) = frame(&ctx, &mut view, &mut library, &state, size, vec![]);
                let mut visible = labels;
                visible[1] = if output
                    .shapes
                    .iter()
                    .any(|shape| text_rect(&shape.shape, labels[1]).is_some())
                {
                    labels[1]
                } else {
                    compact
                };
                    for (name, label) in ["pin-app", "new-window", "quit"].into_iter().zip(visible)
                    {
                        let rect = ctx.read_response(control_id(name, 991234)).unwrap().rect;
                        let text = output
                            .shapes
                            .iter()
                            .find_map(|shape| text_rect(&shape.shape, label))
                            .unwrap_or_else(|| panic!("missing {label} at {width}"));
                        assert!(rect.width() >= ACTION_TARGET && rect.right() <= width);
                        assert!(
                            rect.contains_rect(text),
                            "{label} at {width}: {text:?} exceeds {rect:?}"
                        );
                    }
                    let expected = library.running()[0].clone();
                    assert_eq!(
                        click(visible[1], &ctx, &mut view, &mut library, &state, size),
                        Some(LibraryAction::NewWindow(expected)),
                    );
                }
            });
        }
    }

    #[test]
    fn pin_toggle_sits_on_the_running_app_and_emits_only_a_pin_action() {
        for dark in [false, true] {
            for size in [
                egui::vec2(280.0, 800.0),
                egui::vec2(375.0, 812.0),
                egui::vec2(812.0, 375.0),
            ] {
                let ctx = egui::Context::default();
                crate::theme::apply(&ctx, dark);
                let mut view = MobileLibraryUi::default();
                let mut library = fixture();
                let state = DeskState::default();
                assert_eq!(
                    click_id(
                        control_id("pin-app", 991234),
                        &ctx,
                        &mut view,
                        &mut library,
                        &state,
                        size,
                    ),
                    Some(LibraryAction::TogglePin("snug-fixture.exe".into()))
                );
                assert!(
                    !library.is_pinned("snug-fixture.exe"),
                    "the app layer persists pin state"
                );
                library.toggle_pin("snug-fixture.exe");
                let (output, action) = frame(&ctx, &mut view, &mut library, &state, size, vec![]);
                assert!(action.is_none());
                let pin = ctx
                    .read_response(control_id("pin-app", 991234))
                    .expect("pinned control remains keyboard- and pointer-reachable");
                let new_window = ctx
                    .read_response(control_id("new-window", 991234))
                    .expect("the original text-pilled new-window action remains reachable");
                assert!(
                    output
                        .shapes
                        .iter()
                        .any(|shape| text_rect(&shape.shape, "新窗口").is_some())
                );
                let quit = ctx
                    .read_response(control_id("quit", 991234))
                    .expect("the original text-pilled quit action remains reachable");
                for (rect, width) in [
                    (pin.rect, PIN_ACTION_WIDTH),
                    (new_window.rect, NEW_WINDOW_ACTION_WIDTH),
                    (quit.rect, QUIT_ACTION_WIDTH),
                ] {
                    assert_eq!(rect.height(), ACTION_TARGET);
                    assert!((ACTION_TARGET..=width).contains(&rect.width()));
                    if size.x >= 375.0 {
                        assert_eq!(rect.width(), width);
                    }
                }
                assert_eq!(pin.rect.top(), quit.rect.top());
                assert!(pin.rect.right() < new_window.rect.left());
                assert!(new_window.rect.right() < quit.rect.left());
                assert!(
                    output
                        .shapes
                        .iter()
                        .any(|shape| text_rect(&shape.shape, "已置顶").is_some())
                );
                assert!(
                    output
                        .shapes
                        .iter()
                        .any(|shape| text_rect(&shape.shape, "退出").is_some())
                );
            }
        }
    }

    #[test]
    fn daily_grid_badges_do_not_replace_the_app_target() {
        for width in [280.0, 330.0, 408.0] {
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx, false);
            let mut view = MobileLibraryUi {
                tab: Tab::All,
                ..Default::default()
            };
            let app = fixture().running()[0].app.clone();
            let mut library = Library::with_data(vec![app.clone()], Vec::new());
            library.toggle_pin(&app.app_id);
            let state = DeskState::default();
            let size = egui::vec2(width, 800.0);
            frame(&ctx, &mut view, &mut library, &state, size, vec![]);
            let response = ctx
                .read_response(control_id("pinned", &app.app_id))
                .unwrap();
            assert!(response.rect.width() >= TARGET && response.rect.height() >= TARGET);
            assert!(egui::Rect::from_min_size(egui::Pos2::ZERO, size).contains_rect(response.rect));
            assert!(matches!(
                click_at(
                    response.rect.center(),
                    &ctx,
                    &mut view,
                    &mut library,
                    &state,
                    size
                ),
                Some(LibraryAction::App(_))
            ));
            assert!(library.is_pinned(&app.app_id));
        }
    }

    #[test]
    fn preview_pins_opens_the_pinned_app_group_without_mutating_pin_state() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut view = MobileLibraryUi::default();
        let mut library = fixture();
        library.toggle_pin("snug-fixture.exe");
        view.set_preview_page(false, None, true);
        let (output, action) = frame(
            &ctx,
            &mut view,
            &mut library,
            &DeskState::default(),
            egui::vec2(375.0, 812.0),
            vec![],
        );
        assert!(
            output
                .shapes
                .iter()
                .any(|shape| text_rect(&shape.shape, "置顶").is_some())
        );
        assert!(action.is_none() && library.is_pinned("snug-fixture.exe"));
    }

    #[test]
    fn uncertain_zoom_notice_requires_explicit_manual_reset() {
        for dark in [false, true] {
            for size in [egui::vec2(375.0, 812.0), egui::vec2(812.0, 375.0)] {
                let ctx = egui::Context::default();
                crate::theme::apply(&ctx, dark);
                let mut view = MobileLibraryUi::default();
                let mut library = fixture();
                let state = DeskState {
                    notice: Some(DeskNotice::ZoomUncertain {
                        app: "Fixture editor".into(),
                    }),
                    ..Default::default()
                };
                frame(&ctx, &mut view, &mut library, &state, size, vec![]);
                let (output, action) = frame(&ctx, &mut view, &mut library, &state, size, vec![]);
                assert!(action.is_none());
                assert!(
                    output
                        .shapes
                        .iter()
                        .all(|shape| text_rect(&shape.shape, "稍后").is_none())
                );
                assert!(output.shapes.iter().any(|shape| {
                    text_rect(
                        &shape.shape,
                        "Fixture editor 的字号操作已中断，结果不确定。请先在该应用中手动还原字号，再点击“已手动还原字号”以继续。",
                    )
                    .is_some()
                }), "notice text missing: {:?}", output.shapes.iter().filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                    _ => None,
                }).collect::<Vec<_>>());
                assert_eq!(
                    click(
                        "已手动还原字号",
                        &ctx,
                        &mut view,
                        &mut library,
                        &state,
                        size
                    ),
                    Some(LibraryAction::ConfirmManualZoomReset)
                );
            }
        }
    }

    #[test]
    fn ordinary_notice_keeps_the_later_action() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut view = MobileLibraryUi::default();
        let mut library = fixture();
        let state = DeskState {
            notice: Some(DeskNotice::WindowGone {
                app: "Fixture editor".into(),
            }),
            ..Default::default()
        };
        assert_eq!(
            click(
                "稍后",
                &ctx,
                &mut view,
                &mut library,
                &state,
                egui::vec2(375.0, 812.0)
            ),
            Some(LibraryAction::DismissNotice)
        );
    }

    #[test]
    fn compact_icon_controls_keep_screen_and_new_window_actions() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut view = MobileLibraryUi::default();
        let mut library = fixture();
        let state = DeskState::default();
        let size = egui::vec2(320.0, 800.0);
        assert_eq!(
            click_id(
                control_id("settings", ()),
                &ctx,
                &mut view,
                &mut library,
                &state,
                size
            ),
            Some(LibraryAction::Settings)
        );
        assert_eq!(
            click_id(
                control_id("new-window", 991234),
                &ctx,
                &mut view,
                &mut library,
                &state,
                size
            ),
            Some(LibraryAction::NewWindow(library.running()[0].clone()))
        );
        assert_eq!(
            click_id(
                control_id("screens", ()),
                &ctx,
                &mut view,
                &mut library,
                &state,
                size
            ),
            Some(LibraryAction::Screens)
        );
    }

    #[test]
    fn running_windows_are_directly_selectable_without_a_sheet() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut view = MobileLibraryUi::default();
        let mut library = fixture();
        let state = DeskState::default();
        let size = egui::vec2(400.0, 900.0);
        assert_eq!(
            click(
                "Second document",
                &ctx,
                &mut view,
                &mut library,
                &state,
                size
            ),
            Some(LibraryAction::App(AppAction::Pull(
                library.running()[0].windows[1].clone()
            )))
        );
    }

    #[test]
    fn placed_sibling_process_is_shown_once_and_quit_identifies_its_actual_target() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut app = fixture().running()[0].clone();
        app.windows[1].key.pid += 1;
        let mut window = app.windows[1].clone();
        window.title = "Old title".into();
        let state = DeskState::default()
            .with_placed(Some(snug_core::desk::PlacedWindow { window, zoom: 0 }));
        let mut library = Library::with_data(vec![], vec![app.clone()]);
        let mut view = MobileLibraryUi::default();
        let size = egui::vec2(375.0, 960.0);
        let (output, _) = frame(&ctx, &mut view, &mut library, &state, size, vec![]);
        assert_eq!(view.view.running.len(), 1);
        assert_eq!(
            view.view.running[0].windows,
            [app.windows[1].clone(), app.windows[0].clone()]
        );
        assert!(
            output
                .shapes
                .iter()
                .any(|s| text_rect(&s.shape, "当前应用").is_some())
        );
        assert_eq!(
            click(
                "Second document",
                &ctx,
                &mut view,
                &mut library,
                &state,
                size
            ),
            Some(LibraryAction::ReturnPlaced)
        );
        assert_eq!(
            click(
                "Fixture editor",
                &ctx,
                &mut view,
                &mut library,
                &state,
                size
            ),
            Some(LibraryAction::ReturnPlaced)
        );
        click_id(
            control_id("quit", app.pid),
            &ctx,
            &mut view,
            &mut library,
            &state,
            size,
        );
        let (output, _) = frame(&ctx, &mut view, &mut library, &state, size, vec![]);
        assert!(output.shapes.iter().any(|s| {
            matches!(&s.shape, egui::Shape::Text(t) if t.galley.text().contains("First document") && t.galley.text().contains("991234"))
        }));
        let Some(LibraryAction::QuitApp(target)) = click_id(
            control_id("confirm-quit", app.pid),
            &ctx,
            &mut view,
            &mut library,
            &state,
            size,
        ) else {
            panic!("missing confirmed quit")
        };
        assert_eq!(target.pid, app.pid);
    }

    #[test]
    fn new_window_targets_the_placed_handle_after_rescans() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut app = fixture().running()[0].clone();
        let mut view = MobileLibraryUi::default();
        let size = egui::vec2(375.0, 960.0);
        for sibling in [false, true] {
            if sibling {
                app.windows[1].key.pid += 1;
            }
            let window = app.windows[1].clone();
            let state = DeskState::default().with_placed(Some(snug_core::desk::PlacedWindow {
                window: window.clone(),
                zoom: 0,
            }));
            let mut library = Library::with_data(vec![], vec![app.clone()]);
            frame(&ctx, &mut view, &mut library, &state, size, vec![]);
            let mut fresh = app.clone();
            fresh.windows[1].title = "Updated title".into();
            library = Library::with_data(vec![], vec![fresh]);
            library.toggle_pin("snug-fixture.exe");
            let Some(LibraryAction::NewWindow(target)) = click_id(
                control_id("new-window", app.pid),
                &ctx,
                &mut view,
                &mut library,
                &state,
                size,
            ) else {
                panic!("missing new window action")
            };
            assert_eq!(target.windows[0].key, window.key);
            assert_eq!(target.windows[0].title, "Updated title");
        }
    }

    #[test]
    fn narrow_current_window_confirmation_keeps_title_visible_above_the_actions() {
        for size in [
            egui::vec2(280.0, 820.0),
            egui::vec2(320.0, 820.0),
            egui::vec2(536.0, 440.0),
        ] {
            let ctx = egui::Context::default();
            crate::embedded_fonts::install(&ctx).unwrap();
            crate::theme::apply(&ctx, false);
            let mut view = MobileLibraryUi::default();
            let mut library = fixture();
            let window = library.running()[0].windows[0].clone();
            let state = DeskState::default().with_placed(Some(snug_core::desk::PlacedWindow {
                window: window.clone(),
                zoom: 0,
            }));
            click_id(
                control_id("close-window", window.key),
                &ctx,
                &mut view,
                &mut library,
                &state,
                size,
            );
            let (output, _) = frame(&ctx, &mut view, &mut library, &state, size, vec![]);
            let [title, badge, confirm] = ["First document", "在此屏幕", "确认关闭"].map(|label| {
                output
                    .shapes
                    .iter()
                    .find_map(|shape| {
                        let rect = text_rect(&shape.shape, label)?;
                        assert!(
                            shape.clip_rect.contains_rect(rect),
                            "{label} clipped at {size:?}"
                        );
                        Some(rect)
                    })
                    .unwrap_or_else(|| panic!("missing {label} at {size:?}"))
            });
            assert!(title.bottom() < confirm.top() && !title.intersects(badge));
            assert_eq!(
                click("确认关闭", &ctx, &mut view, &mut library, &state, size),
                Some(LibraryAction::CloseWindow(window))
            );
        }
    }

    #[test]
    fn closing_a_window_requires_the_second_inline_confirmation() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut view = MobileLibraryUi::default();
        let mut library = fixture();
        let state = DeskState::default();
        let size = egui::vec2(400.0, 900.0);
        assert_eq!(
            click_id(
                control_id("close-window", WindowKey::new(991234, 1)),
                &ctx,
                &mut view,
                &mut library,
                &state,
                size
            ),
            None
        );
        assert_eq!(
            click("确认关闭", &ctx, &mut view, &mut library, &state, size),
            Some(LibraryAction::CloseWindow(
                library.running()[0].windows[0].clone()
            ))
        );
    }

    #[test]
    fn app_name_and_window_count_fit_their_clip_rects_with_desktop_fonts() {
        let ctx = egui::Context::default();
        crate::embedded_fonts::install(&ctx).unwrap();
        crate::theme::apply(&ctx, false);
        let (output, _) = frame(
            &ctx,
            &mut MobileLibraryUi::default(),
            &mut fixture(),
            &DeskState::default(),
            egui::vec2(375.0, 812.0),
            vec![],
        );
        let [name, count] = ["Fixture editor", "2 个窗口"].map(|label| {
            output
                .shapes
                .iter()
                .find_map(|shape| {
                    let rect = text_rect(&shape.shape, label)?;
                    assert!(
                        shape.clip_rect.contains_rect(rect),
                        "{label} {rect:?} exceeds {:?}",
                        shape.clip_rect
                    );
                    Some(rect)
                })
                .unwrap()
        });
        assert!(name.bottom() <= count.top());
    }

    #[test]
    fn tablet_detail_keeps_app_actions_together() {
        for width in [536.0, 560.0, 720.0] {
            let ctx = egui::Context::default();
            crate::embedded_fonts::install(&ctx).unwrap();
            crate::theme::apply(&ctx, false);
            let mut view = MobileLibraryUi::default();
            let mut library = fixture();
            let state = DeskState::default();
            for _ in 0..2 {
                frame(
                    &ctx,
                    &mut view,
                    &mut library,
                    &state,
                    egui::vec2(width, 400.0),
                    vec![],
                );
            }
            let buttons = ["pin-app", "new-window", "quit"]
                .map(|name| ctx.read_response(control_id(name, 991234)).unwrap().rect);
            assert!(
                buttons.iter().all(|rect| rect.top() == buttons[0].top()
                    && rect.width() >= ACTION_TARGET
                    && rect.height() >= ACTION_TARGET
                    && rect.right() <= width - theme::tokens::PAGE_MARGIN),
                "action group at {width}: {buttons:?}"
            );
        }
    }

    #[test]
    fn landscape_all_highlights_the_app_shown_in_the_detail_pane() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut view = MobileLibraryUi {
            tab: Tab::All,
            ..Default::default()
        };
        let mut library = fixture();
        let (output, _) = frame(
            &ctx,
            &mut view,
            &mut library,
            &DeskState::default(),
            egui::vec2(940.0, 525.0),
            vec![],
        );
        let label = output
            .shapes
            .iter()
            .find_map(|s| text_rect(&s.shape, "Fixture editor"))
            .expect("running app in sidebar");
        assert!(output.shapes.iter().any(|s| matches!(
            &s.shape, egui::Shape::Rect(rect)
                if rect.fill == theme::palette(false).selected_fill
                    && rect.rect.height() == COMPACT_ROW_TARGET && rect.rect.contains(label.center())
        )));
        assert!(
            output
                .shapes
                .iter()
                .any(|s| text_rect(&s.shape, "First document").is_some())
        );
    }

    #[test]
    fn landscape_uses_an_app_sidebar_and_direct_window_detail() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut view = MobileLibraryUi::default();
        let mut library = fixture();
        let (output, _) = frame(
            &ctx,
            &mut view,
            &mut library,
            &DeskState::default(),
            egui::vec2(940.0, 525.0),
            vec![],
        );
        let locate = |text| {
            output
                .shapes
                .iter()
                .find_map(|shape| text_rect(&shape.shape, text))
                .unwrap()
        };
        assert!(
            locate("First document").left() > locate("运行中").right(),
            "landscape detail must be beside the app selector"
        );
    }

    #[test]
    fn quitting_requires_inline_confirmation_and_can_be_cancelled() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut view = MobileLibraryUi::default();
        let mut library = fixture();
        let state = DeskState::default();
        let size = egui::vec2(400.0, 900.0);
        assert_eq!(
            click_id(
                control_id("quit", 991234),
                &ctx,
                &mut view,
                &mut library,
                &state,
                size
            ),
            None
        );
        assert_eq!(
            click("取消", &ctx, &mut view, &mut library, &state, size),
            None
        );
        assert!(view.confirming.is_none());
        assert_eq!(
            click_id(
                control_id("quit", 991234),
                &ctx,
                &mut view,
                &mut library,
                &state,
                size
            ),
            None
        );
        assert_eq!(
            click("退出", &ctx, &mut view, &mut library, &state, size),
            Some(LibraryAction::QuitApp(library.running()[0].clone()))
        );
    }

    #[test]
    fn window_title_search_selects_the_exact_window_instead_of_its_first_sibling() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut view = MobileLibraryUi {
            searching: true,
            query: "second".into(),
            ..Default::default()
        };
        let mut library = fixture();
        let state = DeskState::default();
        assert_eq!(
            click(
                "Second document",
                &ctx,
                &mut view,
                &mut library,
                &state,
                egui::vec2(400.0, 900.0)
            ),
            Some(LibraryAction::App(AppAction::Pull(
                library.running()[0].windows[1].clone()
            )))
        );
        assert!(!view.searching);
    }

    #[test]
    fn search_uses_pinyin_for_window_titles_and_letters_for_an_empty_query() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut running = fixture().running().to_vec();
        running[0].windows[1].title = "备忘录".into();
        let mut library = Library::with_data(vec![running[0].app.clone()], running);
        let state = DeskState::default();
        let size = egui::vec2(400.0, 900.0);
        let mut view = MobileLibraryUi {
            searching: true,
            query: "bwl".into(),
            ..Default::default()
        };
        assert_eq!(
            click("备忘录", &ctx, &mut view, &mut library, &state, size),
            Some(LibraryAction::App(AppAction::Pull(
                library.running()[0].windows[1].clone()
            )))
        );

        view.searching = true;
        view.query.clear();
        let (output, action) = frame(&ctx, &mut view, &mut library, &state, size, vec![]);
        assert!(action.is_none());
        assert!(
            output
                .shapes
                .iter()
                .any(|shape| text_rect(&shape.shape, "F").is_some())
        );
        assert!(
            output
                .shapes
                .iter()
                .any(|shape| text_rect(&shape.shape, "Fixture editor").is_some())
        );
    }

    #[test]
    fn empty_search_includes_running_apps_missing_from_installed_scan_once() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let installed = fixture().running()[0].app.clone();
        let portable = AppInfo {
            app_id: "portable-helper.exe".into(),
            name: "Portable helper".into(),
            ..installed.clone()
        };
        let mut running = fixture().running().to_vec();
        running.push(RunningApp {
            app: portable,
            pid: 991235,
            windows: Vec::new(),
        });
        let mut library = Library::with_data(vec![installed], running);
        let mut view = MobileLibraryUi {
            searching: true,
            ..Default::default()
        };

        let (output, action) = frame(
            &ctx,
            &mut view,
            &mut library,
            &DeskState::default(),
            egui::vec2(400.0, 900.0),
            vec![],
        );
        assert!(action.is_none());
        assert_eq!(
            output
                .shapes
                .iter()
                .filter(|shape| text_rect(&shape.shape, "Portable helper").is_some())
                .count(),
            1,
            "running-only app should be listed exactly once"
        );
        assert_eq!(
            output
                .shapes
                .iter()
                .filter(|shape| text_rect(&shape.shape, "Fixture editor").is_some())
                .count(),
            1,
            "installed and running app should remain de-duplicated"
        );
    }

    #[test]
    fn empty_search_shows_loading_or_empty_state() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut view = MobileLibraryUi {
            searching: true,
            ..Default::default()
        };
        let size = egui::vec2(375.0, 812.0);

        let mut scanning = Library::default();
        let (output, _) = frame(
            &ctx,
            &mut view,
            &mut scanning,
            &DeskState::default(),
            size,
            vec![],
        );
        assert!(
            output
                .shapes
                .iter()
                .any(|shape| { text_rect(&shape.shape, "正在读取应用…").is_some() })
        );

        let mut empty = Library::with_data(Vec::new(), Vec::new());
        let (output, _) = frame(
            &ctx,
            &mut view,
            &mut empty,
            &DeskState::default(),
            size,
            vec![],
        );
        assert!(
            output
                .shapes
                .iter()
                .any(|shape| { text_rect(&shape.shape, "没有可浏览的应用").is_some() })
        );
    }

    #[test]
    fn narrow_running_card_stacks_actions_and_preserves_a_readable_app_title() {
        for width in [280.0, 320.0, 375.0] {
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx, false);
            let mut view = MobileLibraryUi::default();
            let mut running = fixture().running().to_vec();
            running[0].app.name = "A very long application name".into();
            let mut library = Library::with_data(vec![running[0].app.clone()], running);
            let state = DeskState::default();
            let (output, _) = frame(
                &ctx,
                &mut view,
                &mut library,
                &state,
                egui::vec2(width, 800.0),
                vec![],
            );
            assert!(
                app_card_stacks_actions(
                    width - 2.0 * theme::tokens::PAGE_MARGIN - 2.0 * theme::tokens::CARD_PADDING,
                    app_actions_width(false, false),
                ),
                "narrow card should stack actions at {width}"
            );
            assert!(output.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text().contains("A very long application name"))
            }), "app title missing: {:?}", output.shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                egui::Shape::Vec(shapes) => shapes.iter().filter_map(|shape| match shape {
                    egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                    _ => None,
                }).next(),
                _ => None,
            }).collect::<Vec<_>>());
            let mut actions: Vec<_> = [
                control_id("pin-app", 991234),
                control_id("new-window", 991234),
                control_id("quit", 991234),
            ]
            .into_iter()
            .map(|id| {
                ctx.read_response(id)
                    .expect("App action remains reachable")
                    .rect
            })
            .collect();
            actions.sort_by(|left, right| left.left().total_cmp(&right.left()));
            for rect in &actions {
                assert!(rect.height() >= ACTION_TARGET);
                assert!(
                    rect.left() >= theme::tokens::PAGE_MARGIN,
                    "action extends left of card at {width}: {rect:?}"
                );
                assert!(
                    rect.right() <= width - theme::tokens::PAGE_MARGIN,
                    "action extends right of card at {width}: {rect:?}"
                );
            }
            for (index, left) in actions.iter().enumerate() {
                assert!(
                    actions[index + 1..].iter().all(|right| {
                        left.right() <= right.left()
                            || right.right() <= left.left()
                            || left.bottom() <= right.top()
                            || right.bottom() <= left.top()
                    }),
                    "action hit targets overlap at {width}: {actions:?}"
                );
            }
        }
    }

    #[test]
    fn compact_portrait_running_card_stacks_readable_pills_below_the_app_header() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut view = MobileLibraryUi::default();
        let running = fixture().running().to_vec();
        let mut library = Library::with_data(vec![running[0].app.clone()], running.clone());
        let (output, _) = frame(
            &ctx,
            &mut view,
            &mut library,
            &DeskState::default(),
            egui::vec2(400.0, 800.0),
            vec![],
        );
        let app_title = output
            .shapes
            .iter()
            .find_map(|shape| text_rect(&shape.shape, &running[0].app.name))
            .expect("running card shows the App name");
        let action_rows = ["pin-app", "new-window", "quit"].map(|name| {
            ctx.read_response(control_id(name, running[0].pid))
                .expect("common action stays available on the card header")
                .rect
        });
        assert!(
            action_rows.iter().all(|rect| !rect.intersects(app_title)),
            "action pills must not cover the app title: {app_title:?} {action_rows:?}"
        );
    }

    fn scroll_fixture() -> Library {
        let template = fixture().running()[0].clone();
        let running = (0..2)
            .map(|index| {
                let mut app = template.clone();
                app.pid += index;
                app.app.name = format!("Editor {index}");
                app.app.app_id = format!("editor{index}.exe");
                app.windows = (1..=24)
                    .map(|handle| WindowInfo {
                        key: WindowKey::new(app.pid, handle),
                        app_name: app.app.name.clone(),
                        app_id: Some(app.app.app_id.clone()),
                        title: format!("Document {index}-{handle}"),
                        minimized: false,
                    })
                    .collect();
                app
            })
            .collect();
        Library::with_data(Vec::new(), running)
    }

    fn scroll_down(
        ctx: &egui::Context,
        view: &mut MobileLibraryUi,
        library: &mut Library,
        state: &DeskState,
        size: egui::Vec2,
    ) -> egui::FullOutput {
        let pointer = egui::Event::PointerMoved(egui::pos2(size.x * 0.75, size.y * 0.6));
        frame(ctx, view, library, state, size, vec![pointer]);
        // Small, smooth deltas avoid a wheel animation spilling into the next interaction.
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -6.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        };
        frame(ctx, view, library, state, size, vec![wheel; 80]);
        frame(ctx, view, library, state, size, vec![]).0
    }

    fn visible(output: &egui::FullOutput, label: &str) -> bool {
        output.shapes.iter().any(|shape| {
            text_rect(&shape.shape, label)
                .is_some_and(|rect| shape.clip_rect.contains(rect.center()))
        })
    }

    #[test]
    fn portrait_scroll_reveals_new_failure_once_and_restores_the_list_on_dismiss() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut view = MobileLibraryUi::default();
        let mut library = scroll_fixture();
        let state = DeskState::default();
        let size = egui::vec2(280.0, 420.0);
        let scrolled = scroll_down(&ctx, &mut view, &mut library, &state, size);
        assert!(!visible(&scrolled, "搜索"));
        let failed = state
            .clone()
            .with_notice(Some(DeskNotice::QuitRestoreFailed {
                app: "Editor 0".into(),
            }));
        let (output, _) = frame(&ctx, &mut view, &mut library, &failed, size, vec![]);
        assert!(visible(
            &output,
            "未能还原 Editor 0 的窗口，已取消退出。请稍后重试。"
        ));
        assert!(visible(&output, "稍后"));
        let more = scroll_down(&ctx, &mut view, &mut library, &failed, size);
        assert!(!visible(&more, "稍后"));
        let next = state.clone().with_notice(Some(DeskNotice::ScreenNotReady));
        assert_eq!(
            click("稍后", &ctx, &mut view, &mut library, &next, size),
            Some(LibraryAction::DismissNotice)
        );
        let (restored, _) = frame(&ctx, &mut view, &mut library, &state, size, vec![]);
        assert!(!visible(&restored, "搜索"));
    }

    #[test]
    fn landscape_scroll_stays_with_each_selected_app() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut view = MobileLibraryUi::default();
        let mut library = scroll_fixture();
        let state = DeskState::default();
        let size = egui::vec2(940.0, 525.0);
        let scrolled = scroll_down(&ctx, &mut view, &mut library, &state, size);
        assert!(!visible(&scrolled, "Document 0-1"));
        click("Editor 1", &ctx, &mut view, &mut library, &state, size);
        let (output, _) = frame(&ctx, &mut view, &mut library, &state, size, vec![]);
        assert!(visible(&output, "Document 1-1"));
        click("Editor 0", &ctx, &mut view, &mut library, &state, size);
        let (output, _) = frame(&ctx, &mut view, &mut library, &state, size, vec![]);
        assert!(!visible(&output, "Document 0-1"));
    }

    #[test]
    fn search_scroll_resets_on_typing_and_clearing() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut view = MobileLibraryUi::default();
        let template = fixture().running()[0].app.clone();
        let apps = (0..24)
            .map(|i| AppInfo {
                name: format!("Editor {i:02}"),
                app_id: format!("app{i}.exe"),
                ..template.clone()
            })
            .collect();
        let mut library = Library::with_data(apps, Vec::new());
        let state = DeskState::default();
        let size = egui::vec2(375.0, 600.0);
        click("搜索", &ctx, &mut view, &mut library, &state, size);
        let scrolled = scroll_down(&ctx, &mut view, &mut library, &state, size);
        assert!(!visible(&scrolled, "Editor 00"));
        let events = vec![egui::Event::Text("Editor".into())];
        let (results, _) = frame(&ctx, &mut view, &mut library, &state, size, events);
        assert_eq!(view.query, "Editor");
        assert!(visible(&results, "Editor 00"));
        let scrolled = scroll_down(&ctx, &mut view, &mut library, &state, size);
        assert!(!visible(&scrolled, "Editor 00"));
        click_id(
            control_id("clear-search", ()),
            &ctx,
            &mut view,
            &mut library,
            &state,
            size,
        );
        let (cleared, _) = frame(&ctx, &mut view, &mut library, &state, size, vec![]);
        assert!(visible(&cleared, "Editor 00"));
    }

    #[test]
    fn portrait_header_scrolls_until_the_tab_picker_pins() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut view = MobileLibraryUi::default();
        let mut running = fixture().running()[0].clone();
        running.windows = (0..24)
            .map(|handle| WindowInfo {
                key: WindowKey::new(running.pid, handle),
                app_name: running.app.name.clone(),
                app_id: Some(running.app.app_id.clone()),
                title: format!("Document {handle}"),
                minimized: false,
            })
            .collect();
        let mut library = Library::with_data(vec![running.app.clone()], vec![running]);
        let size = egui::vec2(375.0, 812.0);
        let (output, _) = frame(
            &ctx,
            &mut view,
            &mut library,
            &DeskState::default(),
            size,
            vec![],
        );
        let find = |output: &egui::FullOutput, text: &str| {
            output
                .shapes
                .iter()
                .find_map(|shape| text_rect(&shape.shape, text))
                .unwrap_or_else(|| {
                    panic!(
                        "expected visible element {text}; rendered: {:?}",
                        output
                            .shapes
                            .iter()
                            .filter_map(|shape| match &shape.shape {
                                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                                _ => None,
                            })
                            .collect::<Vec<_>>()
                    )
                })
        };
        let title_before = find(&output, "应用");
        let search_before = find(&output, "搜索");
        let tabs_before = ctx
            .read_response(tab_id(0))
            .expect("running tab remains reachable")
            .rect;
        assert!(
            title_before.top() < search_before.top() && search_before.bottom() < tabs_before.top(),
            "the original portrait hierarchy is title, search, then tabs: title={title_before:?}, search={search_before:?}, tabs={tabs_before:?}"
        );
        let _ = frame(
            &ctx,
            &mut view,
            &mut library,
            &DeskState::default(),
            size,
            vec![egui::Event::PointerMoved(egui::pos2(180.0, 300.0))],
        );
        let _ = frame(
            &ctx,
            &mut view,
            &mut library,
            &DeskState::default(),
            size,
            vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -400.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let _ = frame(
            &ctx,
            &mut view,
            &mut library,
            &DeskState::default(),
            size,
            vec![],
        );
        // The sticky Area asks egui for a repaint after its sizing pass; let that
        // pass settle before reading the live segment target.
        let mut after = None;
        for _ in 0..4 {
            let (output, _) = frame(
                &ctx,
                &mut view,
                &mut library,
                &DeskState::default(),
                size,
                vec![],
            );
            after = Some(output);
        }
        let after = after.expect("sticky tabs render after the scroll settles");
        let tabs_after = ctx
            .read_response(tab_id(0))
            .expect("pinned running tab remains reachable")
            .rect;
        let sticky_area = ctx
            .memory(|memory| memory.area_rect(control_id("sticky-tabs", ())))
            .expect("pinned tabs create their overlay area");
        let viewport_top = after
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect)
                    if rect.rect.left() == 0.0
                        && rect.rect.width() == size.x
                        && rect.rect.bottom() == size.y =>
                {
                    Some(rect.rect.top())
                }
                _ => None,
            })
            .expect("portrait scroll viewport has a background surface");
        assert_eq!(sticky_area.left(), theme::tokens::PAGE_MARGIN);
        assert_eq!(sticky_area.top(), viewport_top);
        assert!(tabs_after.top() >= sticky_area.top() + theme::tokens::SPACE_M);
        assert!(
            tabs_after.top() < tabs_before.top() - 60.0,
            "the tabs should pin at the scroll viewport after the header scrolls away: before={tabs_before:?}, after={tabs_after:?}"
        );
        assert!(
            !after
                .shapes
                .iter()
                .any(|shape| text_rect(&shape.shape, "应用").is_some()),
            "the title should have scrolled out before the tabs pin"
        );
        let _ = frame(
            &ctx,
            &mut view,
            &mut library,
            &DeskState::default(),
            size,
            vec![
                egui::Event::PointerMoved(egui::pos2(180.0, 300.0)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, 1000.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let mut at_top = None;
        for _ in 0..20 {
            let (output, _) = frame(
                &ctx,
                &mut view,
                &mut library,
                &DeskState::default(),
                size,
                vec![],
            );
            let tabs_restored = ctx
                .read_response(tab_id(0))
                .expect("running tab remains reachable while scrolling home")
                .rect;
            if tabs_restored.top() >= tabs_before.top() - 1.0 {
                at_top = Some(output);
                break;
            }
        }
        let at_top = at_top.expect("scrolling back reaches the header");
        let title_restored = find(&at_top, "应用");
        let search_restored = find(&at_top, "搜索");
        let tabs_restored = ctx
            .read_response(tab_id(0))
            .expect("running tab returns to the scroll content")
            .rect;
        assert!(
            title_restored.top() < search_restored.top()
                && search_restored.bottom() < tabs_restored.top(),
            "scrolling to the top should restore the original hierarchy: title={title_restored:?}, search={search_restored:?}, tabs={tabs_restored:?}"
        );
        assert!(
            tabs_restored.top() > tabs_after.top() + 60.0,
            "scrolling to the top should unpin the tabs"
        );
    }

    #[test]
    fn all_apps_appear_once_in_pinned_and_other_groups() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let first = fixture().running()[0].app.clone();
        let second = AppInfo {
            app_id: "other.exe".into(),
            name: "Another App".into(),
            ..first.clone()
        };
        let mut library = Library::with_data(vec![first.clone(), second.clone()], Vec::new());
        library.toggle_pin(&first.app_id);
        let mut view = MobileLibraryUi {
            tab: Tab::All,
            ..Default::default()
        };
        let size = egui::vec2(400.0, 900.0);
        let (output, _) = frame(
            &ctx,
            &mut view,
            &mut library,
            &DeskState::default(),
            size,
            vec![],
        );
        assert!(
            ctx.read_response(control_id("pinned", &first.app_id))
                .is_some()
        );
        assert!(
            ctx.read_response(control_id("other", &second.app_id))
                .is_some()
        );
        assert_eq!(
            output
                .shapes
                .iter()
                .filter(|shape| text_rect(&shape.shape, &first.name).is_some())
                .count(),
            1
        );
        assert_eq!(
            output
                .shapes
                .iter()
                .filter(|shape| text_rect(&shape.shape, &second.name).is_some())
                .count(),
            1
        );
    }

    #[test]
    fn focused_segment_has_a_visible_focus_ring_in_light_and_dark_themes() {
        for dark in [false, true] {
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx, dark);
            let mut view = MobileLibraryUi::default();
            let mut library = fixture();
            let size = egui::vec2(400.0, 800.0);
            let id = tab_id(0);
            ctx.memory_mut(|memory| memory.request_focus(id));
            let (output, _) = frame(
                &ctx,
                &mut view,
                &mut library,
                &DeskState::default(),
                size,
                vec![],
            );
            let response = ctx.read_response(id).expect("tab remains accessible");
            assert!(response.has_focus());
            let track = egui::Rect::from_center_size(
                response.rect.center(),
                egui::vec2(
                    response.rect.width(),
                    theme::tokens::SEGMENTED_VISUAL_HEIGHT,
                ),
            );
            let ring = egui::Rect::from_min_max(
                egui::pos2(response.rect.left() + 2.0, track.top() + 2.0),
                egui::pos2(response.rect.right() - 2.0, track.bottom() - 2.0),
            );
            let color = theme::focus_stroke(theme::palette(dark)).color;
            assert!(
                output.shapes.iter().any(|clipped| {
                    matches!(
                        &clipped.shape,
                        egui::Shape::Rect(shape)
                            if shape.rect == ring && shape.stroke.color == color
                    )
                }),
                "focused tab needs a distinct focus outline in dark={dark}"
            );
        }
    }

    #[test]
    fn focused_search_entry_has_a_visible_focus_ring_in_light_and_dark_themes() {
        for dark in [false, true] {
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx, dark);
            let mut view = MobileLibraryUi::default();
            let mut library = fixture();
            let size = egui::vec2(400.0, 800.0);
            let id = control_id("search-entry", ());
            ctx.memory_mut(|memory| memory.request_focus(id));
            let (output, _) = frame(
                &ctx,
                &mut view,
                &mut library,
                &DeskState::default(),
                size,
                vec![],
            );
            let response = ctx
                .read_response(id)
                .expect("search entry remains accessible");
            assert!(response.has_focus());
            let ring = response.rect.shrink2(egui::vec2(
                0.0,
                (SEARCH_TARGET - theme::tokens::FIELD_VISUAL_HEIGHT) * 0.5,
            ));
            let color = theme::focus_stroke(theme::palette(dark)).color;
            assert!(
                output.shapes.iter().any(|clipped| {
                    matches!(
                        &clipped.shape,
                        egui::Shape::Rect(shape)
                            if shape.rect == ring && shape.stroke.color == color
                    )
                }),
                "focused search entry needs a visible outline in dark={dark}"
            );
        }
    }

    #[test]
    fn search_clear_and_cancel_remain_separate_at_narrow_widths() {
        for width in [280.0, 320.0, 400.0] {
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx, false);
            let mut view = MobileLibraryUi::default();
            view.set_preview_page(false, Some("Fixture".into()), false);
            let mut library = fixture();
            let state = DeskState::default();
            let size = egui::vec2(width, 800.0);
            let (output, _) = frame(&ctx, &mut view, &mut library, &state, size, vec![]);
            assert!(
                output
                    .shapes
                    .iter()
                    .any(|shape| text_rect(&shape.shape, "取消").is_some())
            );
            let clear = ctx
                .read_response(control_id("clear-search", ()))
                .unwrap()
                .rect;
            let cancel = ctx
                .read_response(control_id("cancel-search", ()))
                .expect("search cancel remains accessible")
                .rect;
            assert!(
                clear.right() < cancel.left(),
                "clear and cancel overlap at {width}"
            );
            click_id(
                control_id("clear-search", ()),
                &ctx,
                &mut view,
                &mut library,
                &state,
                size,
            );
            assert!(view.searching && view.query.is_empty());
            view.query = "Fixture".into();
            click_id(
                control_id("cancel-search", ()),
                &ctx,
                &mut view,
                &mut library,
                &state,
                size,
            );
            assert!(!view.searching && view.query.is_empty());
        }
    }

    #[test]
    fn busy_work_disables_window_actions_and_names_the_operation() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut view = MobileLibraryUi::default();
        let mut library = fixture();
        let state = DeskState::default().with_work(Some(snug_core::desk::DeskWork::with_label(
            DeskWorkKind::Opening,
            "Fixture editor",
        )));
        let size = egui::vec2(400.0, 900.0);
        assert_eq!(
            click(
                "Second document",
                &ctx,
                &mut view,
                &mut library,
                &state,
                size
            ),
            None
        );
        let (output, _) = frame(&ctx, &mut view, &mut library, &state, size, vec![]);
        assert!(
            output
                .shapes
                .iter()
                .any(|shape| text_rect(&shape.shape, "正在打开 · Fixture editor").is_some())
        );
    }

    #[test]
    fn stale_window_confirmation_and_app_selection_are_removed_before_rendering() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut view = MobileLibraryUi {
            selected: Some(991234),
            confirming: Some(Confirm::Close(WindowKey::new(991234, 2))),
            ..Default::default()
        };
        let mut library = Library::with_data(Vec::new(), Vec::new());
        frame(
            &ctx,
            &mut view,
            &mut library,
            &DeskState::default(),
            egui::vec2(400.0, 900.0),
            vec![],
        );
        assert!(view.confirming.is_none());
        assert!(view.selected.is_none());
    }

    #[test]
    fn cards_search_confirmation_and_grid_fit_small_portrait_and_landscape() {
        for dark in [false, true] {
            for size in [
                egui::vec2(280.0, 800.0),
                egui::vec2(320.0, 800.0),
                egui::vec2(400.0, 900.0),
                egui::vec2(560.0, 320.0),
                egui::vec2(940.0, 525.0),
            ] {
                for mode in 0..5 {
                    let ctx = egui::Context::default();
                    crate::theme::apply(&ctx, dark);
                    let mut view = MobileLibraryUi::default();
                    let mut library = fixture();
                    let mut apps = library.running().to_vec();
                    apps[0].app.name = "A very long application name that must never push controls outside the display".into();
                    apps[0].windows[0].title = "A very long document title that must be truncated before the close control".into();
                    let installed = (0..9)
                        .map(|index| AppInfo {
                            app_id: format!("fixture-grid-{index}.exe"),
                            ..apps[0].app.clone()
                        })
                        .collect();
                    library = Library::with_data(installed, apps);
                    match mode {
                        1 => view.tab = Tab::All,
                        2 => {
                            view.searching = true;
                            view.query = "document".into();
                        }
                        3 => view.confirming = Some(Confirm::Close(WindowKey::new(991234, 1))),
                        4 => {
                            library.toggle_pin("fixture-grid-0.exe");
                        }
                        _ => {}
                    }
                    let mut output = egui::FullOutput::default();
                    for _ in 0..3 {
                        output = frame(
                            &ctx,
                            &mut view,
                            &mut library,
                            &DeskState::default(),
                            size,
                            vec![],
                        )
                        .0;
                    }
                    if mode == 1 {
                        let app_label = output
                            .shapes
                            .iter()
                            .find_map(|clipped| match &clipped.shape {
                                egui::Shape::Text(shape)
                                    if shape.galley.job.text
                                        == "A very long application name that must never push controls outside the display" =>
                                {
                                    Some(&shape.galley)
                                }
                                _ => None,
                            })
                            .expect("all-apps grid includes the fixture label");
                        assert_eq!(app_label.rows.len(), 1);
                    }
                    let right = output
                        .shapes
                        .iter()
                        .map(|shape| shape.shape.visual_bounding_rect().right())
                        .fold(0.0_f32, f32::max);
                    assert!(
                        right <= size.x + 1.0,
                        "content reaches {right} at {size:?} mode={mode} dark={dark}"
                    );
                }
            }
        }
    }

    #[test]
    fn current_window_returns_without_repulling_and_keeps_restore_and_zoom_controls() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut view = MobileLibraryUi::default();
        let mut library = fixture();
        let mut window = library.running()[0].windows[1].clone();
        window.app_id = Some("Code.exe".into());
        let mut state = DeskState::default()
            .with_placed(Some(snug_core::desk::PlacedWindow { window, zoom: 0 }));
        let size = egui::vec2(400.0, 1000.0);
        assert_eq!(
            click(
                "Second document",
                &ctx,
                &mut view,
                &mut library,
                &state,
                size
            ),
            Some(LibraryAction::ReturnPlaced)
        );
        assert_eq!(
            click_id(
                control_id("restore-placed", ()),
                &ctx,
                &mut view,
                &mut library,
                &state,
                size,
            ),
            Some(LibraryAction::RestorePlaced)
        );
        assert_eq!(
            click_id(
                control_id("zoom-out", ()),
                &ctx,
                &mut view,
                &mut library,
                &state,
                size,
            ),
            None
        );
        assert_eq!(
            click_id(
                control_id("zoom-in", ()),
                &ctx,
                &mut view,
                &mut library,
                &state,
                size,
            ),
            Some(LibraryAction::ZoomIn)
        );
        state.placed.as_mut().unwrap().zoom = snug_core::config::MAX_ZOOM_STEPS;
        assert_eq!(
            click_id(
                control_id("zoom-in", ()),
                &ctx,
                &mut view,
                &mut library,
                &state,
                size,
            ),
            None
        );
    }
}
