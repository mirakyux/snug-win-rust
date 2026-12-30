//! 明暗主题（对应 C# v1.3.0 的 `Light` / `Dark` / `Auto` 三档）。
//!
//! C# 那边是三套 XAML 资源字典（`ThemeLight.xaml` / `ThemeDark.xaml` /
//! `DarkModern.xaml`），运行时换 `DynamicResource`。egui 这边等价物是
//! `Visuals` + 我们自己的一小份调色板：`Visuals` 管控件默认外观，调色板管界面里
//! 那些手写的颜色（资源库网格的格子、底部条、强调色）。
//!
//! `Auto` 跟随 Windows「设置 → 个性化 → 颜色 → 应用模式」，读的是
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\AppsUseLightTheme`
//! （`snug_win::system_uses_light_theme`，读不到按浅色）。

use eframe::egui;
use snug_core::AppThemeMode;

/// 跨资源库与设置页共用的语义色，浅深两套取自 v2.16.0 分组表面并适配 Windows。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// 窗口底色（资源库列表、设置窗背景）。
    pub bg: egui::Color32,
    /// 卡片 / 图标格子的底色。
    pub card: egui::Color32,
    /// 悬停时的卡片底色。
    pub card_hover: egui::Color32,
    /// 当前选中行或状态控件的强调底色，与悬停色区分。
    pub selected_fill: egui::Color32,
    /// 图标、状态点等非文本强调色；比文字强调色更接近原版系统蓝。
    pub tint: egui::Color32,
    /// 搜索框、分段轨道等轻凹底色。
    pub field: egui::Color32,
    /// 卡片内的分隔线。
    pub separator: egui::Color32,
    /// 触摸屏黑色分组背景上的浅填充。
    pub touch_fill: egui::Color32,
    /// 触摸屏分段控件的选中块。
    pub segment: egui::Color32,
    /// 正文色。
    pub text: egui::Color32,
    /// 次要文字（"N 个窗口"、说明行）。
    pub text_weak: egui::Color32,
    /// 强调色（可点的链接、当前页签）。
    pub accent: egui::Color32,
    /// 提示色（预览横幅、警告）。
    pub warn: egui::Color32,
    /// 底部指示条的底色。
    pub home_bar: egui::Color32,
    /// 底部指示条中承载主要操作的深色导航带。
    pub home_nav: egui::Color32,
    /// 底部导航带上的正文色。
    pub home_nav_text: egui::Color32,
    /// 是否深色（界面里少数几处要按这个分支）。
    pub dark: bool,
}

impl Palette {
    pub const DARK: Palette = Palette {
        bg: egui::Color32::BLACK,
        card: egui::Color32::from_rgb(28, 28, 30),
        card_hover: egui::Color32::from_rgb(34, 56, 78),
        selected_fill: egui::Color32::from_rgb(29, 70, 110),
        tint: egui::Color32::from_rgb(87, 170, 255),
        field: egui::Color32::from_rgb(50, 50, 52),
        separator: egui::Color32::from_rgb(74, 74, 78),
        touch_fill: egui::Color32::from_rgb(28, 28, 30),
        segment: egui::Color32::from_rgb(99, 99, 102),
        text: egui::Color32::from_rgb(245, 245, 247),
        text_weak: egui::Color32::from_rgb(184, 184, 192),
        accent: egui::Color32::from_rgb(151, 198, 255),
        warn: egui::Color32::from_rgb(255, 196, 120),
        home_bar: egui::Color32::BLACK,
        home_nav: egui::Color32::from_rgb(10, 10, 11),
        home_nav_text: egui::Color32::from_rgb(245, 245, 247),
        dark: true,
    };

    pub const LIGHT: Palette = Palette {
        bg: egui::Color32::from_rgb(242, 242, 247),
        card: egui::Color32::WHITE,
        card_hover: egui::Color32::from_rgb(228, 238, 249),
        selected_fill: egui::Color32::from_rgb(215, 232, 255),
        tint: egui::Color32::from_rgb(0, 122, 255),
        field: egui::Color32::from_rgb(227, 227, 233),
        // A divider must read against the white card surface as well as the
        // page background; the old value matched the background and vanished
        // between app rows on light themes.
        separator: egui::Color32::from_rgb(210, 210, 218),
        touch_fill: egui::Color32::from_rgb(227, 227, 233),
        segment: egui::Color32::WHITE,
        text: egui::Color32::from_rgb(28, 28, 30),
        text_weak: egui::Color32::from_rgb(96, 99, 107),
        accent: egui::Color32::from_rgb(0, 96, 184),
        warn: egui::Color32::from_rgb(145, 80, 0),
        home_bar: egui::Color32::from_rgb(242, 242, 247),
        home_nav: egui::Color32::from_rgb(18, 18, 20),
        home_nav_text: egui::Color32::from_rgb(245, 245, 247),
        dark: false,
    };
}

/// Shared sizing and shape tokens for Snug's touch surfaces. Desktop-only controls
/// keep a denser target; screen-side touch controls follow the upstream 56 pt target.
pub(crate) mod tokens {
    // Use this finite scale for all component gaps. Platform geometry (such
    // as a 56pt touch target) is named separately rather than re-created as a
    // magic number at each call site.
    pub const SPACE_XS: f32 = 4.0;
    pub const SPACE_S: f32 = 8.0;
    pub const SPACE_M: f32 = 12.0;
    pub const SPACE_L: f32 = 16.0;
    pub const PAGE_MARGIN: f32 = 16.0;
    pub const SPACE_XL: f32 = 24.0;
    pub const GRID_GAP: f32 = 8.0;
    pub const GRID_MIN_COLUMN: f32 = 80.0;
    pub const GRID_MIN_TILE: f32 = 92.0;
    pub const GRID_ICON_INSET: f32 = 4.0;
    pub const GRID_STATUS_OFFSET: f32 = 4.0;
    pub const STATUS_DOT_RADIUS: f32 = 2.0;
    pub const CARD_PADDING: f32 = 16.0;
    pub const HOME_BAR_PADDING_Y: f32 = 2.0;
    pub const CARD_RADIUS: u8 = 16;
    pub const CONTROL_RADIUS: u8 = 12;
    pub const PILL_RADIUS: u8 = 18;
    pub const DESKTOP_CONTROL_RADIUS: u8 = 8;
    pub const ICON_RADIUS: u8 = 12;
    pub const FOCUS_RING_WIDTH: f32 = 1.5;
    pub const TOUCH_TARGET: f32 = 56.0;
    pub const ICON_CONTROL_TARGET: f32 = TOUCH_TARGET;
    pub const SEGMENTED_HEIGHT: f32 = TOUCH_TARGET;
    // Touch controls keep a generous invisible hit area, while their painted
    // surface follows the denser visual rhythm of the rest of the page.
    pub const BUTTON_HEIGHT: f32 = 44.0;
    pub const FIELD_HEIGHT: f32 = 44.0;
    pub const SETTINGS_ROW_TARGET: f32 = 48.0;
    pub const DESKTOP_TARGET: f32 = 44.0;
    pub const DESKTOP_ROW_ICON: f32 = 32.0;
    pub const DESKTOP_GRID_TILE: f32 = 96.0;
    pub const DESKTOP_GRID_ICON: f32 = 40.0;
    pub const DESKTOP_HEADER_HEIGHT: f32 = 32.0;
    // Touch typography is intentionally one step below the old v1 scale.  The
    // previous 18/15 body-label pair made controls read like headings in the
    // 340pt phone viewport, while the desktop surface already has its own
    // compact scale below.
    pub const FONT_BODY: f32 = 16.0;
    pub const FONT_LABEL: f32 = 14.0;
    pub const FONT_CAPTION: f32 = 13.0;
    pub const FONT_SMALL: f32 = 12.0;
    pub const FONT_SECTION: f32 = 18.0;
    pub const FONT_TITLE_LARGE: f32 = 28.0;
    pub const FONT_TITLE_COMPACT: f32 = 22.0;
    // Match the original touch hierarchy: large title, app headline, body and label.
    pub const FONT_TOUCH_APP_TITLE: f32 = 20.0;
    pub const FONT_TOUCH_APP_SUBTITLE: f32 = 16.0;
    pub const FONT_TOUCH_WINDOW: f32 = 16.0;
    pub const FONT_TOUCH_LABEL: f32 = 14.0;
    pub const TOUCH_ACTION_ICON: f32 = 20.0;
    // Keep a 56pt hit target, but make the visible glyph surface proportionate
    // to a label instead of presenting a second oversized button beside it.
    pub const TOUCH_ACTION_SURFACE: f32 = 36.0;
    pub const TOUCH_APP_ICON: f32 = 36.0;
    pub const SWITCH_TRACK_WIDTH: f32 = 48.0;
    pub const SWITCH_TRACK_HEIGHT: f32 = 24.0;
    pub const SWITCH_KNOB: f32 = 16.0;
    pub const SWITCH_KNOB_OFFSET: f32 = 12.0;
    pub const SEGMENTED_VISUAL_HEIGHT: f32 = 40.0;
    pub const FIELD_VISUAL_HEIGHT: f32 = 40.0;
    pub const MOBILE_GRID_ICON: f32 = 56.0;
    pub const MOBILE_GRID_TILE: f32 = 100.0;
    pub const FONT_DESKTOP: f32 = 14.0;
    pub const FONT_DESKTOP_SMALL: f32 = 12.0;
}

/// Filled card surface shared by resource-library cards and screen-list rows.
pub(crate) fn card_frame(palette: Palette, padding: f32) -> egui::Frame {
    egui::Frame::new()
        .fill(palette.card)
        .stroke(egui::Stroke::new(1.0, palette.separator))
        .corner_radius(tokens::CARD_RADIUS)
        .inner_margin(padding)
}

/// Shared surface geometry for the compact return bar shown on each screen.
pub(crate) fn home_bar_frame(palette: Palette) -> egui::Frame {
    egui::Frame::default()
        .fill(palette.home_bar)
        .inner_margin(egui::Margin::symmetric(
            tokens::SPACE_S as i8,
            tokens::HOME_BAR_PADDING_Y as i8,
        ))
}

/// Draw mutually exclusive choices with the surface's existing control density.
/// Touch controls keep their full-width 56 pt targets; desktop choices only use
/// the width needed by the longest label.
pub(crate) fn segmented_control(
    ui: &mut egui::Ui,
    id: egui::Id,
    labels: &[&str],
    selected: usize,
    accented: Option<usize>,
    palette: Palette,
) -> (egui::Rect, Option<usize>) {
    let compact = ui.spacing().interact_size.y < tokens::TOUCH_TARGET;
    let height = if compact {
        tokens::DESKTOP_TARGET
    } else {
        tokens::SEGMENTED_HEIGHT
    };
    let font = egui::FontId::proportional(if compact {
        tokens::FONT_DESKTOP
    } else {
        tokens::FONT_TOUCH_LABEL
    });
    let width = if compact {
        let label_width = labels
            .iter()
            .map(|label| {
                ui.painter()
                    .layout_no_wrap((*label).to_owned(), font.clone(), palette.text)
                    .size()
                    .x
            })
            .fold(0.0_f32, f32::max);
        ((label_width + 2.0 * tokens::SPACE_L) * labels.len() as f32).min(ui.available_width())
    } else {
        ui.available_width()
    };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let visual_height = if compact {
        32.0
    } else {
        tokens::SEGMENTED_VISUAL_HEIGHT
    };
    let track =
        egui::Rect::from_center_size(rect.center(), egui::vec2(rect.width(), visual_height));
    let radius = if compact {
        tokens::DESKTOP_CONTROL_RADIUS
    } else {
        8
    };
    ui.painter().rect_filled(track, radius, palette.field);

    let width = rect.width() / labels.len() as f32;
    let mut clicked = None;
    for (index, label) in labels.iter().enumerate() {
        let segment = egui::Rect::from_min_size(
            rect.min + egui::vec2(index as f32 * width, 0.0),
            egui::vec2(width, height),
        );
        let response = ui.interact(segment, id.with(index), egui::Sense::click());
        let is_selected = selected == index;
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::Role::RadioButton,
                ui.is_enabled(),
                is_selected,
                *label,
            )
        });

        if is_selected || response.hovered() || response.has_focus() {
            let surface = egui::Rect::from_min_max(
                egui::pos2(segment.left() + 2.0, track.top() + 2.0),
                egui::pos2(segment.right() - 2.0, track.bottom() - 2.0),
            );
            let fill = if is_selected {
                palette.segment
            } else {
                palette.card_hover
            };
            ui.painter()
                .rect_filled(surface, radius.saturating_sub(2), fill);
            if is_selected {
                ui.painter().rect_stroke(
                    surface,
                    radius.saturating_sub(2),
                    egui::Stroke::new(1.0_f32, palette.separator),
                    egui::StrokeKind::Inside,
                );
            }
        }
        if response.has_focus() {
            ui.painter().rect_stroke(
                egui::Rect::from_min_max(
                    egui::pos2(segment.left() + 2.0, track.top() + 2.0),
                    egui::pos2(segment.right() - 2.0, track.bottom() - 2.0),
                ),
                radius.saturating_sub(2),
                focus_stroke(palette),
                egui::StrokeKind::Inside,
            );
        }
        ui.painter().text(
            segment.center(),
            egui::Align2::CENTER_CENTER,
            *label,
            font.clone(),
            if accented == Some(index) {
                palette.accent
            } else {
                palette.text
            },
        );
        if response.clicked() {
            clicked = Some(index);
        }
    }
    (rect, clicked)
}

/// Visible focus treatment shared by custom-drawn controls.
pub(crate) fn focus_stroke(palette: Palette) -> egui::Stroke {
    egui::Stroke::new(tokens::FOCUS_RING_WIDTH, palette.accent)
}

/// Keep 56pt targets for custom/icon controls, but let ordinary text buttons
/// use the denser 44pt height. The scope lowers egui's minimum interaction
/// height so `Button` does not silently expand back to the touch target.
pub(crate) fn dense_controls<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = tokens::BUTTON_HEIGHT;
        add(ui)
    })
    .inner
}

pub(crate) fn preview_grip(painter: &egui::Painter, center: egui::Pos2, palette: Palette) {
    for x in [-2.0, 2.0] {
        for y in [-4.0, 0.0, 4.0] {
            painter.circle_filled(center + egui::vec2(x, y), 1.5, palette.text_weak);
        }
    }
}

pub(crate) fn compact_controls(ui: &mut egui::Ui) {
    let style = ui.style_mut();
    style.spacing.interact_size = egui::vec2(32.0, 24.0);
    style.spacing.button_padding = egui::vec2(tokens::SPACE_S, tokens::SPACE_XS);
    style.spacing.item_spacing = egui::vec2(tokens::SPACE_S, tokens::SPACE_S);
    style.spacing.icon_width = 16.0;
    style.spacing.icon_width_inner = 12.0;
    for (kind, size) in [
        (egui::TextStyle::Body, tokens::FONT_DESKTOP),
        (egui::TextStyle::Button, tokens::FONT_DESKTOP),
        (egui::TextStyle::Small, tokens::FONT_DESKTOP_SMALL),
    ] {
        style
            .text_styles
            .insert(kind, egui::FontId::proportional(size));
    }
    for widget in [
        &mut style.visuals.widgets.noninteractive,
        &mut style.visuals.widgets.inactive,
        &mut style.visuals.widgets.hovered,
        &mut style.visuals.widgets.active,
        &mut style.visuals.widgets.open,
    ] {
        widget.corner_radius = egui::CornerRadius::same(tokens::DESKTOP_CONTROL_RADIUS);
    }
}

/// 这一档主题最终是不是深色。`Auto` 去问系统。
pub fn resolve_dark(mode: AppThemeMode) -> bool {
    match mode {
        AppThemeMode::Light => false,
        AppThemeMode::Dark => true,
        AppThemeMode::Auto => !snug_win::system_uses_light_theme(),
    }
}

pub fn palette(dark: bool) -> Palette {
    if dark { Palette::DARK } else { Palette::LIGHT }
}

/// 把这一档主题应用到 egui（控件默认外观 + 共享触控圆角与间距）。
pub fn apply(ctx: &egui::Context, dark: bool) {
    let theme = if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.set_theme(theme);
    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    let p = palette(dark);
    visuals.panel_fill = p.bg;
    visuals.window_fill = p.bg;
    visuals.extreme_bg_color = p.bg;
    visuals.override_text_color = Some(p.text);
    // `.weak()` 也用实色，避免默认 alpha 混合后在卡片上低于可读对比度。
    visuals.weak_text_color = Some(p.text_weak);
    visuals.hyperlink_color = p.accent;
    visuals.warn_fg_color = p.warn;
    visuals.text_edit_bg_color = Some(p.field);
    let border = if dark {
        egui::Color32::from_rgb(72, 72, 72)
    } else {
        egui::Color32::from_rgb(229, 229, 229)
    };
    visuals.window_stroke = egui::Stroke::new(1.0_f32, border);
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, border);
    visuals.widgets.inactive.bg_fill = p.card;
    visuals.widgets.inactive.weak_bg_fill = p.card;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, border);
    visuals.widgets.hovered.bg_fill = p.card_hover;
    visuals.widgets.hovered.weak_bg_fill = p.card_hover;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, p.accent);
    // 选中态用强调色，和原版页签的蓝一致。
    visuals.selection.bg_fill = p.selected_fill;
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, p.accent);
    ctx.set_visuals_of(theme, visuals);
    // 控件沿用原版 12 点圆角，避免卡片和按钮各自一套形状。
    let mut style = (*ctx.style_of(theme)).clone();
    style.spacing.interact_size = egui::vec2(tokens::TOUCH_TARGET, tokens::TOUCH_TARGET);
    style.spacing.button_padding = egui::vec2(tokens::SPACE_M, tokens::SPACE_S);
    style.spacing.item_spacing = egui::vec2(tokens::SPACE_S, tokens::SPACE_S);
    style.spacing.icon_width = tokens::TOUCH_ACTION_ICON;
    style.spacing.icon_width_inner = tokens::SPACE_M;
    style.text_styles.insert(
        egui::TextStyle::Body,
        egui::FontId::proportional(tokens::FONT_BODY),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        egui::FontId::proportional(tokens::FONT_LABEL),
    );
    style.text_styles.insert(
        egui::TextStyle::Small,
        egui::FontId::proportional(tokens::FONT_CAPTION),
    );
    style.text_styles.insert(
        egui::TextStyle::Heading,
        egui::FontId::proportional(tokens::FONT_TITLE_COMPACT),
    );
    style.visuals.widgets.noninteractive.corner_radius =
        egui::CornerRadius::same(tokens::CONTROL_RADIUS);
    style.visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(tokens::CONTROL_RADIUS);
    style.visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(tokens::CONTROL_RADIUS);
    style.visuals.widgets.active.corner_radius = egui::CornerRadius::same(tokens::CONTROL_RADIUS);
    ctx.set_style_of(theme, style);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_ui_clean(
        ctx: &egui::Context,
        mut input: egui::RawInput,
        f: impl FnMut(&mut egui::Ui),
    ) -> egui::FullOutput {
        if let Some(rect) = input.screen_rect {
            let viewport = input.viewports.entry(input.viewport_id).or_default();
            viewport.inner_rect = Some(rect);
            viewport.outer_rect = Some(rect);
        }
        let mut output = ctx.run_ui(input, f);
        output.textures_delta.clear();
        output
    }

    #[test]
    fn explicit_theme_keeps_the_same_visuals_on_subsequent_frames() {
        let ctx = egui::Context::default();
        for dark in [false, true, false] {
            apply(&ctx, dark);
            let _ = run_ui_clean(&ctx, egui::RawInput::default(), |ui| {
                assert_eq!(ui.visuals().dark_mode, dark);
                assert_eq!(ui.visuals().panel_fill, palette(dark).bg);
            });
        }
    }

    #[test]
    fn explicit_modes_do_not_consult_the_system() {
        assert!(!resolve_dark(AppThemeMode::Light));
        assert!(resolve_dark(AppThemeMode::Dark));
    }

    #[test]
    fn palettes_differ_in_contrast_direction() {
        // 深色底要暗、字要亮；浅色反过来。这条钉住"别把两套颜色抄反"。
        assert!(Palette::DARK.bg.r() < 64 && Palette::DARK.text.r() > 200);
        assert!(Palette::LIGHT.bg.r() > 200 && Palette::LIGHT.text.r() < 64);
        assert_eq!(palette(true), Palette::DARK);
        assert_eq!(palette(false), Palette::LIGHT);
    }

    #[test]
    fn touch_targets_keep_upstream_geometry_with_a_compact_type_scale() {
        assert_eq!(tokens::TOUCH_TARGET, 56.0);
        assert_eq!(tokens::ICON_CONTROL_TARGET, 56.0);
        assert_eq!(tokens::SEGMENTED_HEIGHT, 56.0);
        assert_eq!(tokens::BUTTON_HEIGHT, 44.0);
        assert_eq!(tokens::PAGE_MARGIN, 16.0);
        assert_eq!(tokens::CARD_PADDING, 16.0);
        assert_eq!(tokens::CARD_RADIUS, 16);
        assert_eq!(tokens::CONTROL_RADIUS, 12);
        assert_eq!(tokens::PILL_RADIUS, 18);
        assert_eq!(tokens::DESKTOP_CONTROL_RADIUS, 8);
        assert_eq!(tokens::ICON_RADIUS, 12);
        assert_eq!(tokens::GRID_GAP, 8.0);
        assert_eq!(tokens::GRID_MIN_COLUMN, 80.0);
        assert_eq!(tokens::GRID_MIN_TILE, 92.0);
        assert_eq!(tokens::GRID_ICON_INSET, 4.0);
        assert_eq!(tokens::GRID_STATUS_OFFSET, 4.0);
        assert_eq!(tokens::STATUS_DOT_RADIUS, 2.0);
        assert_eq!(tokens::FIELD_HEIGHT, 44.0);
        assert_eq!(tokens::SETTINGS_ROW_TARGET, 48.0);
        assert_eq!(tokens::FONT_BODY, 16.0);
        assert_eq!(tokens::FONT_LABEL, 14.0);
        assert_eq!(tokens::FONT_CAPTION, 13.0);
        assert_eq!(tokens::FONT_SMALL, 12.0);
        assert_eq!(tokens::FONT_SECTION, 18.0);
        assert_eq!(tokens::FONT_TITLE_LARGE, 28.0);
        assert_eq!(tokens::FONT_TITLE_COMPACT, 22.0);
        assert_eq!(tokens::FONT_TOUCH_APP_TITLE, 20.0);
        assert_eq!(tokens::FONT_TOUCH_APP_SUBTITLE, 16.0);
        assert_eq!(tokens::FONT_TOUCH_WINDOW, 16.0);
        assert_eq!(tokens::FONT_TOUCH_LABEL, 14.0);
        assert!(
            (tokens::FONT_TITLE_LARGE / tokens::FONT_TOUCH_APP_TITLE - 28.0 / 20.0).abs() < 0.01
        );
        assert!(
            (tokens::FONT_TOUCH_APP_TITLE / tokens::FONT_TOUCH_APP_SUBTITLE - 20.0 / 16.0).abs()
                < 0.01
        );
        assert_eq!(tokens::TOUCH_ACTION_ICON, 20.0);
        assert_eq!(tokens::TOUCH_ACTION_SURFACE, 36.0);
        assert_eq!(tokens::TOUCH_APP_ICON, 36.0);
        assert_eq!(tokens::SWITCH_TRACK_WIDTH, 48.0);
        assert_eq!(tokens::SWITCH_TRACK_HEIGHT, 24.0);
        assert_eq!(tokens::SWITCH_KNOB, 16.0);
        assert_eq!(tokens::SWITCH_KNOB_OFFSET, 12.0);
        assert_eq!(tokens::SEGMENTED_VISUAL_HEIGHT, 40.0);
        assert_eq!(tokens::FIELD_VISUAL_HEIGHT, 40.0);
        assert_eq!(tokens::MOBILE_GRID_ICON, 56.0);
        assert_eq!(tokens::MOBILE_GRID_TILE, 100.0);
    }

    #[test]
    fn shared_segments_keep_a_56_point_hit_area_and_switch_on_tap() {
        let ctx = egui::Context::default();
        apply(&ctx, false);
        let id = egui::Id::unique(("test", "segments"));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(360.0, 120.0));
        let _ = run_ui_clean(
            &ctx,
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let (rect, clicked) = segmented_control(
                        ui,
                        id,
                        &["屏幕", "交互", "通用"],
                        0,
                        None,
                        Palette::LIGHT,
                    );
                    assert_eq!(rect.height(), tokens::SEGMENTED_HEIGHT);
                    assert_eq!(clicked, None);
                });
            },
        );
        let target = ctx.read_response(id.with(1)).unwrap().rect;
        assert!(target.width() >= tokens::ICON_CONTROL_TARGET);
        assert_eq!(target.height(), tokens::SEGMENTED_HEIGHT);

        let mut clicked = None;
        for pressed in [true, false] {
            let _ = run_ui_clean(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![
                        egui::Event::PointerMoved(target.center()),
                        egui::Event::PointerButton {
                            pos: target.center(),
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        let (_, selected) = segmented_control(
                            ui,
                            id,
                            &["屏幕", "交互", "通用"],
                            0,
                            None,
                            Palette::LIGHT,
                        );
                        clicked = selected;
                    });
                },
            );
        }
        assert_eq!(clicked, Some(1));
    }

    #[test]
    fn desktop_segments_fit_their_labels_without_stretching_the_page() {
        let ctx = egui::Context::default();
        apply(&ctx, false);
        let id = egui::Id::unique(("test", "desktop-segments"));
        let output = run_ui_clean(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(760.0, 120.0),
                )),
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    compact_controls(ui);
                    let available = ui.available_width();
                    let (rect, clicked) = segmented_control(
                        ui,
                        id,
                        &["关闭", "连接时显示", "始终显示"],
                        1,
                        None,
                        Palette::LIGHT,
                    );
                    assert!(rect.width() < available * 0.75);
                    assert_eq!(rect.height(), tokens::DESKTOP_TARGET);
                    assert_eq!(clicked, None);
                });
            },
        );
        let first = ctx.read_response(id.with(0)).unwrap().rect;
        for index in 1..3 {
            let rect = ctx.read_response(id.with(index)).unwrap().rect;
            assert!((rect.width() - first.width()).abs() < 0.01);
        }
        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Rect(rect) if rect.fill == Palette::LIGHT.field && rect.rect.height() == 32.0)));
        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Rect(rect) if rect.fill == Palette::LIGHT.segment && rect.rect.height() == 28.0)));
    }

    #[test]
    fn shared_surfaces_follow_upstream_grouped_colors() {
        assert_eq!(Palette::LIGHT.bg, egui::Color32::from_rgb(242, 242, 247));
        assert_eq!(Palette::LIGHT.home_bar, Palette::LIGHT.bg);
        assert_eq!(Palette::LIGHT.card, egui::Color32::WHITE);
        assert_eq!(Palette::LIGHT.segment, egui::Color32::WHITE);
        assert_eq!(Palette::DARK.bg, egui::Color32::BLACK);
        assert_eq!(Palette::DARK.home_bar, Palette::DARK.bg);
        assert_eq!(Palette::DARK.card, egui::Color32::from_rgb(28, 28, 30));
        assert_eq!(Palette::DARK.touch_fill, Palette::DARK.card);
        assert_eq!(Palette::DARK.segment, egui::Color32::from_rgb(99, 99, 102));
        assert_eq!(Palette::DARK.separator, egui::Color32::from_rgb(74, 74, 78));
        assert_eq!(
            Palette::LIGHT.separator,
            egui::Color32::from_rgb(210, 210, 218)
        );
        assert_ne!(Palette::DARK.selected_fill, Palette::DARK.card_hover);
        assert_ne!(Palette::LIGHT.selected_fill, Palette::LIGHT.card_hover);
        assert_eq!(Palette::LIGHT.accent, egui::Color32::from_rgb(0, 96, 184));
        assert_eq!(Palette::LIGHT.tint, egui::Color32::from_rgb(0, 122, 255));
        assert_eq!(Palette::DARK.tint, egui::Color32::from_rgb(87, 170, 255));
    }

    fn luminance(color: egui::Color32) -> f64 {
        let channel = |value: u8| {
            let value = f64::from(value) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
    }

    #[test]
    fn both_themes_keep_body_and_secondary_text_readable_on_their_surfaces() {
        for palette in [Palette::LIGHT, Palette::DARK] {
            for foreground in [
                palette.text,
                palette.text_weak,
                palette.accent,
                palette.warn,
            ] {
                for background in [
                    palette.bg,
                    palette.card,
                    palette.card_hover,
                    palette.selected_fill,
                    palette.field,
                    palette.touch_fill,
                ] {
                    let a = luminance(foreground);
                    let b = luminance(background);
                    let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                    assert!(ratio >= 4.5, "{foreground:?} on {background:?}: {ratio:.2}");
                }
            }
            let text = luminance(palette.text);
            let segment = luminance(palette.segment);
            let ratio = (text.max(segment) + 0.05) / (text.min(segment) + 0.05);
            assert!(
                ratio >= 4.5,
                "selected segment text on {:?}: {ratio:.2}",
                palette.segment
            );

            let tint = luminance(palette.tint);
            for background in [
                palette.bg,
                palette.card,
                palette.card_hover,
                palette.selected_fill,
                palette.touch_fill,
            ] {
                let ratio = (tint.max(luminance(background)) + 0.05)
                    / (tint.min(luminance(background)) + 0.05);
                assert!(ratio >= 3.0, "icon tint on {background:?}: {ratio:.2}");
            }
        }
    }

    #[test]
    fn focus_stroke_meets_non_text_contrast_on_custom_control_surfaces() {
        for palette in [Palette::LIGHT, Palette::DARK] {
            let focus = luminance(focus_stroke(palette).color);
            for background in [
                palette.card,
                palette.card_hover,
                palette.selected_fill,
                palette.field,
                palette.touch_fill,
                palette.segment,
            ] {
                let surface = luminance(background);
                let ratio = (focus.max(surface) + 0.05) / (focus.min(surface) + 0.05);
                assert!(ratio >= 3.0, "focus ring on {background:?}: {ratio:.2}");
            }
        }
    }

    #[test]
    fn compact_controls_keep_desktop_density_and_corner_radius() {
        let ctx = egui::Context::default();
        let _ = run_ui_clean(&ctx, egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                compact_controls(ui);
                assert_eq!(ui.spacing().interact_size, egui::vec2(32.0, 24.0));
                assert_eq!(
                    ui.visuals().widgets.inactive.corner_radius,
                    egui::CornerRadius::same(tokens::DESKTOP_CONTROL_RADIUS)
                );
            });
        });
    }

    #[test]
    fn theme_gives_standard_buttons_and_checkboxes_touch_height() {
        let ctx = egui::Context::default();
        apply(&ctx, false);
        let _ = run_ui_clean(&ctx, egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let mut checked = false;
                for response in [ui.button("设置"), ui.checkbox(&mut checked, "自动开屏")] {
                    assert!(
                        response.rect.height() >= tokens::TOUCH_TARGET,
                        "{:?}",
                        response.rect
                    );
                }
                assert_eq!(ui.visuals().weak_text_color(), Palette::LIGHT.text_weak);
            });
        });
    }
}
