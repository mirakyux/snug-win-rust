//! Losslessly compressed copies of eframe 0.38.0's default font data.
//!
//! XPRESS_HUFF is expanded before font parsing and checked against the upstream
//! source hashes. Font bytes, face indices, tweaks and fallback order stay intact.

use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;

use eframe::egui::{self, FontData, FontDefinitions, FontFamily, FontTweak};
use snug_core::i18n::{self, Language};

// 同一份清单决定打包的字形、UI 可用的常量以及测试覆盖范围。
macro_rules! phosphor_icons {
    ($($name:ident),+ $(,)?) => {
        phosphor_source::subset! {
            mod subset {
                use regular::{$($name),+};
            }
        }
        pub(crate) mod icons {
            pub use super::subset::regular::{$($name),+};
            #[cfg(test)]
            pub(super) const ALL: &[&str] = &[$($name),+];
        }
    };
}

// 新增 Regular 图标时在这里加入名称，调用方使用 crate::embedded_fonts::icons::名称。
phosphor_icons! {
    APP_WINDOW, ARROW_COUNTER_CLOCKWISE, ARROW_LEFT, ARROW_RIGHT, CAMERA, CARET_UP,
    ARROW_U_UP_LEFT, CHECK, DEVICE_MOBILE, EYE, MAGNIFYING_GLASS,
    MINUS, PLUS, PUSH_PIN_SIMPLE, TEXT_T, X, X_CIRCLE,
}

/// Register the shared texture hook only once, not on every language change.
pub(crate) fn install(ctx: &egui::Context) -> std::io::Result<()> {
    ctx.on_end_pass("snug-viewport-font-atlas", Arc::new(|ui| sync_viewport_font_atlas(ui.ctx())));
    let mut fonts = definitions()?;
    let directory = snug_win::system_paths::system_directory()?.with_file_name("Fonts");
    let chinese = ["msyh.ttc", "NotoSansSC-VF.ttf", "msyhl.ttc", "simhei.ttf", "simsun.ttc", "Deng.ttf"];
    let japanese = ["meiryo.ttc", "YuGothM.ttc", "YuGothR.ttc", "NotoSansJP-VF.ttf", "msgothic.ttc"];
    for (name, files) in [("zh", &chinese[..]), ("ja", &japanese[..])] {
        if let Some(bytes) = files.iter().find_map(|file| std::fs::read(directory.join(file)).ok()) {
            fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(bytes)));
        }
    }
    if !fonts.font_data.contains_key("zh") && !fonts.font_data.contains_key("ja") {
        crate::warn!("没有找到可用的中日文字体，部分文本可能无法显示");
    }
    prioritize(&mut fonts, i18n::current());
    ctx.set_fonts(fonts);
    Ok(())
}

/// FontData is shared by Arc. Switching language only reorders existing faces.
pub(crate) fn refresh(ctx: &egui::Context) {
    let mut fonts = ctx.fonts(|fonts| fonts.definitions().clone());
    prioritize(&mut fonts, i18n::current());
    ctx.set_fonts(fonts);
}

fn prioritize(fonts: &mut FontDefinitions, language: Language) {
    // Keep both scripts for the language picker and app names. Use the native
    // Han forms for the active locale and never use the icon subset for text.
    for family in fonts.families.values_mut() {
        family.retain(|name| name != "zh" && name != "ja");
        for (locale, name) in [(Language::Chinese, "zh"), (Language::Japanese, "ja")] {
            if fonts.font_data.contains_key(name) {
                if language == locale {
                    family.insert(0, name.into());
                } else {
                    family.push(name.into());
                }
            }
        }
    }
}

/// Keep the shared font texture large enough before egui submits glyph patches.
/// DPI-specific viewports can grow the atlas beyond texture zero's current dimensions.
pub(crate) fn sync_viewport_font_atlas(ctx: &eframe::egui::Context) {
    use eframe::egui::{TextureId, epaint::ImageDelta};
    let id = TextureId::default();
    let manager = ctx.tex_manager();
    let Some(uploaded) = manager.read().meta(id).map(|meta| meta.resolution) else { return };
    let resolution = ctx.fonts(|fonts| fonts.font_image_resolution());
    if resolution[0] > uploaded[0] || resolution[1] > uploaded[1] {
        let image = ctx.fonts(|fonts| fonts.image());
        manager.write().set(id, ImageDelta::full(image, egui::TextureOptions::LINEAR));
    }
}

const HACK: &[u8] = include_bytes!("../assets/fonts/hack.xpress");
const UBUNTU: &[u8] = include_bytes!("../assets/fonts/ubuntu-light.xpress");
const NOTO_EMOJI: &[u8] = include_bytes!("../assets/fonts/noto-emoji.xpress");
const EMOJI_ICON: &[u8] = include_bytes!("../assets/fonts/emoji-icon.xpress");

struct FontAsset {
    name: &'static str,
    compressed: &'static [u8],
    original_len: usize,
    sha256: &'static str,
    scale: f32,
}

const ASSETS: [FontAsset; 4] = [
    FontAsset {
        name: "Hack",
        compressed: HACK,
        original_len: 309_408,
        sha256: "15f55cc0c85a2988d2b4b3a8cdb5d77fdfbaf319e1bb5309d725db9818fb7125",
        scale: 1.0,
    },
    FontAsset {
        name: "Ubuntu-Light",
        compressed: UBUNTU,
        original_len: 361_676,
        sha256: "80307b8da7649aa4ee4d484b232140e3ce1ec0ca093073d3c53c8f5a5ced7a70",
        scale: 1.0,
    },
    FontAsset {
        name: "NotoEmoji-Regular",
        compressed: NOTO_EMOJI,
        original_len: 418_804,
        sha256: "415dc6290378574135b64c808dc640c1df7531973290c4970c51fdeb849cb0c5",
        scale: 0.81,
    },
    FontAsset {
        name: "emoji-icon-font",
        compressed: EMOJI_ICON,
        original_len: 324_132,
        sha256: "f426bec371f484646d002717e2c555a95cd5145e635d83a48bbef83f3abf18ca",
        scale: 0.90,
    },
];

fn definitions() -> io::Result<FontDefinitions> {
    let mut font_data = BTreeMap::new();
    for asset in ASSETS {
        let bytes =
            snug_win::compression::decompress_xpress_huffman(asset.compressed, asset.original_len)?;
        let actual = snug_win::update::sha256_hex(&bytes);
        if !actual.eq_ignore_ascii_case(asset.sha256) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                trf!("内置字体 {} 的 SHA-256 不匹配", "Bundled font {} failed SHA-256 verification.",
                    "内蔵フォント {} の SHA-256 が一致しません。", asset.name),
            ));
        }
        let data = FontData::from_owned(bytes);
        let data = if asset.scale == 1.0 {
            data
        } else {
            data.tweak(FontTweak {
                scale: asset.scale,
                ..Default::default()
            })
        };
        font_data.insert(asset.name.to_owned(), Arc::new(data));
    }
    let proportional = vec![
        "Ubuntu-Light".to_owned(),
        "NotoEmoji-Regular".to_owned(),
        "emoji-icon-font".to_owned(),
    ];
    let monospace = vec![
        "Hack".to_owned(),
        "Ubuntu-Light".to_owned(),
        "NotoEmoji-Regular".to_owned(),
        "emoji-icon-font".to_owned(),
    ];
    let mut definitions = FontDefinitions {
        font_data,
        families: BTreeMap::from([
            (FontFamily::Proportional, proportional),
            (FontFamily::Monospace, monospace),
        ]),
    };
    phosphor_source::add_font_bytes_to_fonts(&mut definitions, "phosphor", &subset::regular::FONT);
    Ok(definitions)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_bundled_egui_font_metadata_and_phosphor_fallback_order() {
        let definitions = definitions().unwrap();
        assert_eq!(definitions.font_data.len(), 5);
        assert_eq!(
            definitions.families[&FontFamily::Proportional],
            ["Ubuntu-Light", "phosphor", "NotoEmoji-Regular", "emoji-icon-font"]
        );
        assert_eq!(
            definitions.families[&FontFamily::Monospace],
            [
                "Hack",
                "Ubuntu-Light",
                "NotoEmoji-Regular",
                "emoji-icon-font"
            ]
        );
        assert_eq!(definitions.font_data["Hack"].index, 0);
        assert_eq!(definitions.font_data["Ubuntu-Light"].index, 0);
        assert_eq!(definitions.font_data["NotoEmoji-Regular"].index, 0);
        assert_eq!(definitions.font_data["emoji-icon-font"].index, 0);
        let phosphor = definitions.font_data["phosphor"].as_ref().as_ref();
        assert!(
            phosphor.len() < phosphor_source::Variant::Regular.font_bytes().len(),
            "the UI must register the icon subset, not the full Phosphor font"
        );
        assert_eq!(definitions.font_data["Hack"].tweak, FontTweak::default());
        assert_eq!(
            definitions.font_data["Ubuntu-Light"].tweak,
            FontTweak::default()
        );
        assert_eq!(
            definitions.font_data["NotoEmoji-Regular"].tweak,
            FontTweak {
                scale: 0.81,
                ..Default::default()
            }
        );
        assert_eq!(
            definitions.font_data["emoji-icon-font"].tweak,
            FontTweak {
                scale: 0.90,
                ..Default::default()
            }
        );
        assert_eq!(
            definitions.font_data["phosphor"].tweak,
            FontTweak {
                y_offset_factor: 0.1,
                ..Default::default()
            }
        );
    }

    #[test]
    fn embedded_fonts_render_ascii_and_original_symbol_fallback_without_system_fonts() {
        let context = eframe::egui::Context::default();
        context.set_fonts(definitions().unwrap());
        let mut output = context.run_ui(eframe::egui::RawInput::default(), |ui| {
            ui.ctx().fonts_mut(|fonts| {
                for family in [FontFamily::Proportional, FontFamily::Monospace] {
                    let font = eframe::egui::FontId::new(16.0, family);
                    assert!(fonts.has_glyphs(&font, "Snug 0123 ABC xyz"));
                    assert!(fonts.has_glyphs(&font, "· × — • … ‹ › −"));
                }
                let proportional = eframe::egui::FontId::proportional(16.0);
                assert!(fonts.has_glyphs(&proportional, "⏏ ⚙ 📱 📷 🔍"));
                let glyphs = fonts.characters(&FontFamily::Proportional);
                for icon in icons::ALL {
                    let codepoint = icon.chars().next().unwrap();
                    assert!(
                        glyphs.get(&codepoint).is_some_and(|faces| faces.iter().any(|face| face == "phosphor")),
                        "missing Phosphor icon U+{:04X}", codepoint as u32
                    );
                }
                let monospace = eframe::egui::FontId::monospace(16.0);
                assert!(fonts.has_glyphs(&monospace, "→ ● ⏏ ⚙ 📱 📷 🔍"));
            });
        });
        output.textures_delta.clear();
    }

    #[test]
    fn alternating_dpi_viewports_can_append_glyphs_to_the_larger_atlas() {
        use eframe::egui;
        let ctx = egui::Context::default();
        ctx.set_fonts(definitions().unwrap());
        ctx.on_end_pass("snug-viewport-font-atlas", Arc::new(|ui| sync_viewport_font_atlas(ui.ctx())));
        ctx.set_embed_viewports(false);
        let child = egui::ViewportId::from_hash_of("settings");
        let frame = |viewport, dpi, text: &str| {
            let mut raw = egui::RawInput { viewport_id: viewport, ..Default::default() };
            raw.viewports.entry(viewport).or_default().native_pixels_per_point = Some(dpi);
            if viewport == child { raw.viewports.get_mut(&child).unwrap().parent = Some(egui::ViewportId::ROOT); }
            let mut output = ctx.run_ui(raw, |ui| {
                let ctx = ui.ctx();
                if viewport == egui::ViewportId::ROOT {
                    ctx.show_viewport_deferred(child, Default::default(), |_, _| {});
                }
                ctx.fonts_mut(|fonts| {
                    let _ = fonts.layout_no_wrap(text.to_owned(), egui::FontId::proportional(72.0), egui::Color32::WHITE);
                });
            });
            output.textures_delta.clear();
            ctx.tex_manager().read().meta(egui::TextureId::default()).unwrap().resolution
        };
        let large = frame(egui::ViewportId::ROOT, 2.0, "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789");
        let small = frame(child, 1.0, "A");
        assert!(large[0] > 0 && small[0] > 0);
        let after = frame(egui::ViewportId::ROOT, 2.0, "@");
        assert!(after[0] >= large[0] && after[1] >= large[1]);
    }

    #[test]
    fn language_changes_reuse_fonts_and_keep_text_ahead_of_icons() {
        let ctx = egui::Context::default();
        install(&ctx).unwrap();
        for lang in [Language::Chinese, Language::English, Language::Japanese, Language::English] {
            i18n::with_language(lang, || {
                ctx.run_ui(Default::default(), |ui| refresh(ui.ctx())).drop_without_applying_deltas();
                ctx.run_ui(Default::default(), |ui| ui.ctx().fonts_mut(|fonts| {
                    let defs = fonts.definitions();
                    let family = &defs.families[&FontFamily::Proportional];
                    for (locale, name) in [(Language::Chinese, "zh"), (Language::Japanese, "ja")] {
                        if defs.font_data.contains_key(name) {
                            assert_eq!(family.iter().filter(|s| *s == name).count(), 1);
                            if lang == locale {
                                assert_eq!(family[0], name);
                            }
                        }
                    }
                    if lang == Language::English {
                        assert_eq!(&family[..2], ["Ubuntu-Light", "phosphor"]);
                        assert_eq!(defs.families[&FontFamily::Monospace][0], "Hack");
                    }
                    let font = egui::FontId::proportional(18.0);
                    if defs.font_data.contains_key("ja") && defs.font_data.contains_key("zh") {
                        assert!(fonts.has_glyphs(&font, "简体中文 日本語 フォント あいうえお"));
                    }
                    assert!(fonts.has_glyphs(&font, "English"));
                })).drop_without_applying_deltas();
            });
        }
    }
}
