//! Losslessly compressed copies of eframe 0.38.0's default font data.
//!
//! XPRESS_HUFF is expanded before font parsing and checked against the upstream
//! source hashes. Font bytes, face indices, tweaks and fallback order stay intact.

use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;

use eframe::egui::{self, FontData, FontDefinitions, FontFamily, FontTweak};

/// 恢复原版 egui 字体后备，再优先选用系统中文字体（如果可用）。
pub(crate) fn install(ctx: &egui::Context) -> std::io::Result<()> {
    ctx.on_end_pass("snug-viewport-font-atlas", Arc::new(|ui| sync_viewport_font_atlas(ui.ctx())));
    let candidates = [
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\msyhl.ttc",
        r"C:\Windows\Fonts\simhei.ttf",
        r"C:\Windows\Fonts\simsun.ttc",
        r"C:\Windows\Fonts\Deng.ttf",
    ];
    for path in candidates {
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        let fonts = definitions(Some(bytes))?;
        ctx.set_fonts(fonts);
        crate::info!("已加载中文字体：{path}");
        return Ok(());
    }
    crate::warn!("没有找到可用的中文字体，界面中文可能显示为方块");
    // Keep bundled Latin and symbol fallback available without OS fonts.
    ctx.set_fonts(definitions(None)?);
    Ok(())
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

pub fn definitions(cjk_font: Option<Vec<u8>>) -> io::Result<FontDefinitions> {
    let mut font_data = BTreeMap::new();
    for asset in ASSETS {
        let bytes =
            snug_win::compression::decompress_xpress_huffman(asset.compressed, asset.original_len)?;
        let actual = snug_win::update::sha256_hex(&bytes);
        if !actual.eq_ignore_ascii_case(asset.sha256) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("内置字体 {} 的 SHA-256 不匹配", asset.name),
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
    let mut proportional = vec![
        "Ubuntu-Light".to_owned(),
        "NotoEmoji-Regular".to_owned(),
        "emoji-icon-font".to_owned(),
    ];
    let mut monospace = vec![
        "Hack".to_owned(),
        "Ubuntu-Light".to_owned(),
        "NotoEmoji-Regular".to_owned(),
        "emoji-icon-font".to_owned(),
    ];
    if let Some(bytes) = cjk_font {
        font_data.insert("cjk".to_owned(), Arc::new(FontData::from_owned(bytes)));
        proportional.insert(0, "cjk".to_owned());
        monospace.insert(0, "cjk".to_owned());
    }
    let mut definitions = FontDefinitions {
        font_data,
        families: BTreeMap::from([
            (FontFamily::Proportional, proportional),
            (FontFamily::Monospace, monospace),
        ]),
    };
    egui_phosphor::add_to_fonts(&mut definitions, egui_phosphor::Variant::Regular);
    Ok(definitions)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_bundled_egui_font_metadata_and_phosphor_fallback_order() {
        let definitions = definitions(None).unwrap();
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
        context.set_fonts(definitions(None).unwrap());
        let mut output = context.run_ui(eframe::egui::RawInput::default(), |ui| {
            ui.ctx().fonts_mut(|fonts| {
                for family in [FontFamily::Proportional, FontFamily::Monospace] {
                    let font = eframe::egui::FontId::new(16.0, family);
                    assert!(fonts.has_glyphs(&font, "Snug 0123 ABC xyz"));
                    assert!(fonts.has_glyphs(&font, "· × — • … ‹ › −"));
                }
                let proportional = eframe::egui::FontId::proportional(16.0);
                assert!(fonts.has_glyphs(&proportional, "⏏ ⚙ 📱 📷 🔍"));
                assert!(fonts.has_glyphs(
                    &proportional,
                    egui_phosphor::regular::PUSH_PIN_SIMPLE
                ));
                assert!(fonts.has_glyphs(&proportional, egui_phosphor::regular::ARROW_LEFT));
                assert!(fonts.has_glyphs(&proportional, egui_phosphor::regular::ARROW_UP));
                assert!(fonts.has_glyphs(
                    &proportional,
                    egui_phosphor::regular::MAGNIFYING_GLASS
                ));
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
        ctx.set_fonts(definitions(None).unwrap());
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
    fn cjk_font_is_inserted_first_but_never_required_for_embedded_fallbacks() {
        let bundled = definitions(None).unwrap();
        let ubuntu_bytes = bundled.font_data["Ubuntu-Light"].as_ref().as_ref().to_vec();
        let with_cjk = definitions(Some(ubuntu_bytes)).unwrap();
        assert_eq!(with_cjk.families[&FontFamily::Proportional][0], "cjk");
        assert_eq!(with_cjk.families[&FontFamily::Monospace][0], "cjk");
        assert_eq!(with_cjk.font_data.len(), 6);
        assert_eq!(bundled.font_data.len(), 5);
    }
}
