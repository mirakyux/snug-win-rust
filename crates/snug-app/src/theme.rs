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
        home_bar: egui::Color32::from_rgb(28, 28, 30),
        dark: true,
    };

    pub const LIGHT: Palette = Palette {
        bg: egui::Color32::from_rgb(242, 242, 247),
        card: egui::Color32::WHITE,
        card_hover: egui::Color32::from_rgb(228, 238, 249),
        selected_fill: egui::Color32::from_rgb(215, 232, 255),
        tint: egui::Color32::from_rgb(0, 122, 255),
        field: egui::Color32::from_rgb(227, 227, 233),
        separator: egui::Color32::from_rgb(242, 242, 247),
        touch_fill: egui::Color32::from_rgb(227, 227, 233),
        segment: egui::Color32::WHITE,
        text: egui::Color32::from_rgb(28, 28, 30),
        text_weak: egui::Color32::from_rgb(96, 99, 107),
        accent: egui::Color32::from_rgb(0, 96, 184),
        warn: egui::Color32::from_rgb(145, 80, 0),
        home_bar: egui::Color32::from_rgb(255, 255, 255),
        dark: false,
    };
}

/// Shared sizing and shape tokens for Snug's touch surfaces. Desktop-only controls
/// keep a denser target; screen-side touch controls follow the upstream 56 pt target.
pub(crate) mod tokens {
    pub const SPACE_XS: f32 = 4.0;
    pub const SPACE_S: f32 = 8.0;
    pub const SPACE_M: f32 = 12.0;
    pub const SPACE_L: f32 = 16.0;
    pub const PAGE_MARGIN: f32 = 20.0;
    pub const SPACE_XL: f32 = 24.0;
    pub const CARD_PADDING: f32 = 12.0;
    pub const HOME_BAR_PADDING_Y: f32 = 6.0;
    pub const CARD_RADIUS: u8 = 12;
    pub const CONTROL_RADIUS: u8 = 12;
    pub const PILL_RADIUS: u8 = 28;
    pub const DESKTOP_CONTROL_RADIUS: u8 = 6;
    pub const ICON_RADIUS: u8 = 13;
    pub const FOCUS_RING_WIDTH: f32 = 1.5;
    pub const TOUCH_TARGET: f32 = 56.0;
    pub const FIELD_HEIGHT: f32 = 48.0;
    pub const SETTINGS_ROW_TARGET: f32 = 48.0;
    pub const DESKTOP_TARGET: f32 = 44.0;
    pub const FONT_BODY: f32 = 16.0;
    pub const FONT_LABEL: f32 = 14.0;
    pub const FONT_CAPTION: f32 = 12.0;
    pub const FONT_SMALL: f32 = 12.0;
    pub const FONT_SECTION: f32 = 17.0;
    pub const FONT_TITLE_LARGE: f32 = 28.0;
    pub const FONT_TITLE_COMPACT: f32 = 20.0;
    pub const FONT_TOUCH_APP_TITLE: f32 = 18.0;
    pub const FONT_TOUCH_APP_SUBTITLE: f32 = 14.0;
    pub const FONT_TOUCH_WINDOW: f32 = 16.0;
    pub const TOUCH_APP_ICON: f32 = 40.0;
    pub const FONT_DESKTOP: f32 = 14.0;
    pub const FONT_DESKTOP_SMALL: f32 = 12.0;
}

/// Filled card surface shared by resource-library cards and screen-list rows.
pub(crate) fn card_frame(palette: Palette, padding: f32) -> egui::Frame {
    egui::Frame::new()
        .fill(palette.card)
        .corner_radius(tokens::CARD_RADIUS)
        .inner_margin(padding)
}

/// Shared surface geometry for the compact return bar shown on each screen.
pub(crate) fn home_bar_frame(palette: Palette) -> egui::Frame {
    egui::Frame::default().fill(palette.home_bar).inner_margin(egui::Margin::symmetric(
        tokens::SPACE_S as i8,
        tokens::HOME_BAR_PADDING_Y as i8,
    ))
}

/// Visible focus treatment shared by custom-drawn controls.
pub(crate) fn focus_stroke(palette: Palette) -> egui::Stroke {
    egui::Stroke::new(tokens::FOCUS_RING_WIDTH, palette.accent)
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
        style.text_styles.insert(kind, egui::FontId::proportional(size));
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
    ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
    let mut visuals = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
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
    ctx.set_visuals(visuals);
    // 控件沿用原版 12 点圆角，避免卡片和按钮各自一套形状。
    let mut style = (*ctx.style()).clone();
    style.spacing.interact_size = egui::vec2(tokens::TOUCH_TARGET, tokens::TOUCH_TARGET);
    style.spacing.button_padding = egui::vec2(tokens::SPACE_M, 10.0);
    style.spacing.item_spacing = egui::vec2(tokens::SPACE_S, tokens::SPACE_S);
    style.spacing.icon_width = 22.0;
    style.spacing.icon_width_inner = 14.0;
    style.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(tokens::FONT_BODY));
    style.text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(tokens::FONT_LABEL));
    style.text_styles.insert(egui::TextStyle::Small, egui::FontId::proportional(tokens::FONT_CAPTION));
    style.text_styles.insert(
        egui::TextStyle::Heading,
        egui::FontId::proportional(tokens::FONT_TITLE_COMPACT),
    );
    style.visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(tokens::CONTROL_RADIUS);
    style.visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(tokens::CONTROL_RADIUS);
    style.visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(tokens::CONTROL_RADIUS);
    style.visuals.widgets.active.corner_radius = egui::CornerRadius::same(tokens::CONTROL_RADIUS);
    ctx.set_style(style);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_theme_keeps_the_same_visuals_on_subsequent_frames() {
        let ctx = egui::Context::default();
        for dark in [false, true, false] {
            apply(&ctx, dark);
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                assert_eq!(ctx.style().visuals.dark_mode, dark);
                assert_eq!(ctx.style().visuals.panel_fill, palette(dark).bg);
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
        assert_eq!(tokens::PAGE_MARGIN, 20.0);
        assert_eq!(tokens::CARD_PADDING, 12.0);
        assert_eq!(tokens::CARD_RADIUS, 12);
        assert_eq!(tokens::CONTROL_RADIUS, 12);
        assert_eq!(tokens::PILL_RADIUS, 28);
        assert_eq!(tokens::DESKTOP_CONTROL_RADIUS, 6);
        assert_eq!(tokens::ICON_RADIUS, 13);
        assert_eq!(tokens::FIELD_HEIGHT, 48.0);
        assert_eq!(tokens::SETTINGS_ROW_TARGET, 48.0);
        assert_eq!(tokens::FONT_BODY, 16.0);
        assert_eq!(tokens::FONT_LABEL, 14.0);
        assert_eq!(tokens::FONT_CAPTION, 12.0);
        assert_eq!(tokens::FONT_SMALL, 12.0);
        assert_eq!(tokens::FONT_SECTION, 17.0);
        assert_eq!(tokens::FONT_TITLE_LARGE, 28.0);
        assert_eq!(tokens::FONT_TITLE_COMPACT, 20.0);
        assert_eq!(tokens::FONT_TOUCH_APP_TITLE, 18.0);
        assert_eq!(tokens::FONT_TOUCH_APP_SUBTITLE, 14.0);
        assert_eq!(tokens::FONT_TOUCH_WINDOW, 16.0);
        assert_eq!(tokens::TOUCH_APP_ICON, 40.0);
    }

    #[test]
    fn shared_surfaces_follow_upstream_grouped_colors() {
        assert_eq!(Palette::LIGHT.bg, egui::Color32::from_rgb(242, 242, 247));
        assert_eq!(Palette::LIGHT.card, egui::Color32::WHITE);
        assert_eq!(Palette::LIGHT.segment, egui::Color32::WHITE);
        assert_eq!(Palette::DARK.bg, egui::Color32::BLACK);
        assert_eq!(Palette::DARK.card, egui::Color32::from_rgb(28, 28, 30));
        assert_eq!(Palette::DARK.touch_fill, Palette::DARK.card);
        assert_eq!(Palette::DARK.segment, egui::Color32::from_rgb(99, 99, 102));
        assert_eq!(Palette::DARK.separator, egui::Color32::from_rgb(74, 74, 78));
        assert_eq!(Palette::LIGHT.separator, Palette::LIGHT.bg);
        assert_ne!(Palette::DARK.selected_fill, Palette::DARK.card_hover);
        assert_ne!(Palette::LIGHT.selected_fill, Palette::LIGHT.card_hover);
        assert_eq!(Palette::LIGHT.accent, egui::Color32::from_rgb(0, 96, 184));
        assert_eq!(Palette::LIGHT.tint, egui::Color32::from_rgb(0, 122, 255));
        assert_eq!(Palette::DARK.tint, egui::Color32::from_rgb(87, 170, 255));
    }

    fn luminance(color: egui::Color32) -> f64 {
        let channel = |value: u8| {
            let value = f64::from(value) / 255.0;
            if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
    }

    #[test]
    fn both_themes_keep_body_and_secondary_text_readable_on_their_surfaces() {
        for palette in [Palette::LIGHT, Palette::DARK] {
            for foreground in [palette.text, palette.text_weak, palette.accent, palette.warn] {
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
            assert!(ratio >= 4.5, "selected segment text on {:?}: {ratio:.2}", palette.segment);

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
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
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
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut checked = false;
                for response in [ui.button("设置"), ui.checkbox(&mut checked, "自动开屏")] {
                    assert!(response.rect.height() >= tokens::TOUCH_TARGET, "{:?}", response.rect);
                }
                assert_eq!(ui.visuals().weak_text_color(), Palette::LIGHT.text_weak);
            });
        });
    }
}
