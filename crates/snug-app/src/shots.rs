//! 相机键：截图 → 预览 → 裁剪 → 剪贴板。
//!
//! 对应 C# 版 `ScreenshotOverlayWindow` + `CropWindow` + `SnugWin.Core.Screenshots` 的界面部分。
//! 状态机（什么时候过期、什么时候作废上一次截图）全在 `snug_core::screenshots` 里，
//! 这里只负责画：预览图、裁剪框、提示语和三个按钮。

use std::sync::Arc;

use eframe::egui;
use snug_core::screenshots::{ScreenshotNotice, ScreenshotOverlay, Screenshots};
use snug_core::windows::WindowInfo;
use snug_core::Rect;
use snug_win::WinScreenshot;

/// 裁剪时拖出的选区在屏幕上的位置；`None` 表示还没拖。
#[derive(Default)]
struct Drag {
    start: Option<egui::Pos2>,
    current: Option<egui::Pos2>,
}

pub struct Shots {
    inner: Screenshots,
    /// 当前预览图的纹理，跟着截图内容换，避免同长度的新截图误用旧纹理。
    texture: Option<(snug_core::CapturedImage, egui::TextureHandle)>,
    drag: Drag,
}

impl Shots {
    pub fn new(on_change: Arc<dyn Fn() + Send + Sync>) -> Self {
        let system: Arc<dyn snug_core::ScreenshotControl> = Arc::new(WinScreenshot::new());
        Self {
            inner: Screenshots::new(system, None, Some(Arc::new(move |_overlay| on_change()))),
            texture: None,
            drag: Drag::default(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.inner.overlay().is_some()
    }

    /// 相机键：抓这个窗口（C# `TakeAsync`）。
    pub fn take(&mut self, window: &WindowInfo) {
        crate::info!("截图：抓取 {}", window.label());
        self.drag = Drag::default();
        self.inner.take(window);
    }

    /// 每帧调一次，让"5 秒后自动收起"这件事有机会跑。
    pub fn poll(&mut self) {
        self.inner.expire();
    }

    /// 画覆盖层。它会盖在手机屏界面上（对应 C# 的 `ScreenshotOverlayWindow`）。
    pub fn show(&mut self, ctx: &egui::Context) {
        let Some(overlay) = self.inner.overlay().cloned() else { return };

        // Successful captures stay as a compact affordance above the home bar;
        // entering crop is explicit instead of immediately taking over the screen.
        if let ScreenshotOverlay::Preview(image) = &overlay {
            self.show_preview_card(ctx, image);
            return;
        }

        egui::Area::new(egui::Id::unique("snug-screenshot-overlay"))
            .order(egui::Order::Foreground)
            .interactable(true)
            .show(ctx, |ui| {
                let screen = ctx.viewport_rect();
                egui::Frame::default()
                    .fill(egui::Color32::from_black_alpha(210))
                    .show(ui, |ui| {
                        ui.set_min_size(screen.size());
                        ui.vertical_centered(|ui| match overlay {
                            ScreenshotOverlay::Preview(_) => unreachable!("preview is rendered as a thumbnail card"),
                            ScreenshotOverlay::Cropping(image) => {
                                ui.label(tr!(
                                    "拖动框选要裁剪的区域",
                                    "Drag to select an area to crop",
                                    "ドラッグして切り抜く範囲を選択",
                                ));
                                let image_rect = self.show_image(ctx, ui, &image, screen);
                                let response = ui.allocate_rect(
                                    image_rect,
                                    egui::Sense::click_and_drag(),
                                );
                                if response.drag_started() {
                                    self.drag.start = response.interact_pointer_pos();
                                    self.drag.current = self.drag.start;
                                }
                                if response.dragged() {
                                    self.drag.current = response.interact_pointer_pos();
                                }
                                if let (Some(start), Some(current)) = (self.drag.start, self.drag.current)
                                {
                                    let selection = egui::Rect::from_two_pos(start, current);
                                    ui.painter().rect_stroke(
                                        selection,
                                        0.0,
                                        egui::Stroke::new(1.5_f32, egui::Color32::LIGHT_BLUE),
                                        egui::StrokeKind::Middle,
                                    );
                                }
                                let finished = response.drag_stopped();
                                ui.horizontal(|ui| {
                                    if ui.button(tr!("取消", "Cancel", "キャンセル")).clicked() {
                                        self.inner.cancel_crop();
                                        self.drag = Drag::default();
                                    }
                                    if finished {
                                        if let (Some(start), Some(current), Some(unit)) = (
                                            self.drag.start,
                                            self.drag.current,
                                            unit_selection(self.drag.start, self.drag.current, image_rect),
                                        ) {
                                            let _ = (start, current);
                                            crate::info!("截图：裁剪到 {unit:?}");
                                            self.inner.finish_crop(unit);
                                            self.drag = Drag::default();
                                        }
                                    }
                                });
                            }
                            ScreenshotOverlay::Notice(notice) => {
                                ui.label(egui::RichText::new(notice_text(notice)).size(16.0));
                                if ui.button(tr!("关闭", "Close", "閉じる")).clicked() {
                                    self.inner.dismiss();
                                }
                            }
                        });
                    });
            });
    }

    fn show_preview_card(&mut self, ctx: &egui::Context, image: &snug_core::CapturedImage) {
        let screen = ctx.viewport_rect();
        let texture = self.texture_for(ctx, image);
        let position = egui::pos2(
            screen.left() + 12.0,
            // Leave the home bar's gesture area unobstructed.  The card is a
            // transient confirmation, not a second navigation surface.
            (screen.bottom() - 116.0).max(screen.top() + 12.0),
        );
        egui::Area::new(egui::Id::unique("snug-screenshot-thumbnail"))
            .order(egui::Order::Foreground)
            .fixed_pos(position)
            .interactable(true)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(egui::Color32::from_black_alpha(232))
                    .corner_radius(16)
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (thumb, _) = ui.allocate_exact_size(
                                egui::vec2(48.0, 48.0),
                                egui::Sense::click(),
                            );
                            if let Some(texture) = &texture {
                                ui.painter().image(
                                    texture.id(),
                                    thumb,
                                    egui::Rect::from_min_max(
                                        egui::Pos2::ZERO,
                                        egui::pos2(1.0, 1.0),
                                    ),
                                    egui::Color32::WHITE,
                                );
                            } else {
                                ui.painter().rect_filled(
                                    thumb,
                                    10.0,
                                    egui::Color32::from_gray(64),
                                );
                                ui.painter().text(
                                    thumb.center(),
                                    egui::Align2::CENTER_CENTER,
                                    crate::embedded_fonts::icons::CAMERA,
                                    egui::FontId::proportional(22.0),
                                    egui::Color32::WHITE,
                                );
                            }
                            ui.painter().rect_stroke(
                                thumb,
                                10.0,
                                egui::Stroke::new(1.0, egui::Color32::from_white_alpha(48)),
                                egui::StrokeKind::Inside,
                            );
                            let thumb_response = ui.interact(
                                thumb,
                                ui.make_persistent_id("snug-screenshot-thumbnail-open"),
                                egui::Sense::click(),
                            );
                            ui.vertical(|ui| {
                                ui.label(
                                    egui::RichText::new(tr!(
                                        "已复制截图",
                                        "Screenshot copied",
                                        "スクリーンショットをコピーしました",
                                    ))
                                    .color(egui::Color32::WHITE)
                                    .strong(),
                                );
                                ui.label(
                                    egui::RichText::new(tr!(
                                        "点击缩略图可裁剪",
                                        "Tap the thumbnail to crop",
                                        "サムネイルをタップして切り抜き",
                                    ))
                                    .size(11.0)
                                    .color(egui::Color32::from_white_alpha(170)),
                                );
                                ui.horizontal(|ui| {
                                    if shot_action(
                                        ui,
                                        "snug-screenshot-crop",
                                        tr!("裁剪", "Crop", "切り抜き"),
                                    )
                                    .clicked()
                                        || thumb_response.clicked()
                                    {
                                        self.inner.open_crop();
                                    }
                                    if shot_action(
                                        ui,
                                        "snug-screenshot-close",
                                        tr!("关闭", "Close", "閉じる"),
                                    )
                                    .clicked()
                                    {
                                        self.inner.dismiss();
                                    }
                                });
                            });
                        });
                    });
            });
    }

    fn texture_for(
        &mut self,
        ctx: &egui::Context,
        image: &snug_core::CapturedImage,
    ) -> Option<egui::TextureHandle> {
        match &self.texture {
            Some((cached, texture)) if cached == image => Some(texture.clone()),
            _ => {
                let pixels = snug_win::screenshot::decode_png(&image.png)?;
                let size = [pixels.width.max(1) as usize, pixels.height.max(1) as usize];
                let color = pixels
                    .rgba
                    .chunks_exact(4)
                    .map(|px| egui::Color32::from_rgba_unmultiplied(px[0], px[1], px[2], px[3]))
                    .collect();
                let texture = ctx.load_texture(
                    "snug-shot-preview",
                    egui::ColorImage::new(size, color)
                        .with_source_size(egui::Vec2::new(size[0] as f32, size[1] as f32)),
                    egui::TextureOptions::LINEAR,
                );
                self.texture = Some((image.clone(), texture.clone()));
                Some(texture)
            }
        }
    }

    /// 把预览图画出来，返回它占的屏幕矩形（裁剪要用这个矩形换算单位坐标）。
    fn show_image(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        image: &snug_core::CapturedImage,
        screen: egui::Rect,
    ) -> egui::Rect {
        let Some(texture) = self.texture_for(ctx, image) else {
            crate::warn!("截图：PNG 解码失败，无法预览");
            return egui::Rect::NOTHING;
        };

        // 等比缩放到屏幕里（留出按钮的位置）。
        let available = egui::vec2(screen.width() - 40.0, screen.height() - 120.0);
        let size = egui::vec2(image.pixel_width as f32, image.pixel_height as f32);
        let scale = (available.x / size.x).min(available.y / size.y).min(1.0);
        let shown = size * scale;
        let (rect, _) = ui.allocate_exact_size(shown, egui::Sense::hover());
        ui.painter().image(
            texture.id(),
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
        rect
    }
}

fn shot_action(ui: &mut egui::Ui, salt: &'static str, label: &str) -> egui::Response {
    let (_, rect) = ui.allocate_space(egui::vec2(56.0, 28.0));
    let response = ui.interact(
        rect,
        ui.make_persistent_id(salt),
        egui::Sense::click(),
    );
    let fill = if response.hovered() || response.is_pointer_button_down_on() {
        egui::Color32::from_white_alpha(48)
    } else {
        egui::Color32::from_white_alpha(24)
    };
    ui.painter().rect_filled(rect, 14.0, fill);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(13.0),
        egui::Color32::WHITE,
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    response
}

/// 屏幕上的选区 → 图片内的单位矩形（0..1），按显示矩形换算。
fn unit_selection(
    start: Option<egui::Pos2>,
    current: Option<egui::Pos2>,
    image_rect: egui::Rect,
) -> Option<Rect> {
    let (start, current) = (start?, current?);
    if image_rect.width() <= 0.0 || image_rect.height() <= 0.0 {
        return None;
    }
    let selection = egui::Rect::from_two_pos(start, current);
    let left = ((selection.left() - image_rect.left()) / image_rect.width()).clamp(0.0, 1.0);
    let right = ((selection.right() - image_rect.left()) / image_rect.width()).clamp(0.0, 1.0);
    let top = ((selection.top() - image_rect.top()) / image_rect.height()).clamp(0.0, 1.0);
    let bottom = ((selection.bottom() - image_rect.top()) / image_rect.height()).clamp(0.0, 1.0);
    if right - left < 0.01 || bottom - top < 0.01 {
        return None;
    }
    Some(Rect::new(left as f64, top as f64, (right - left) as f64, (bottom - top) as f64))
}

/// 中文提示文案与 C# `ScreenshotOverlayWindow` 对齐。
fn notice_text(notice: ScreenshotNotice) -> &'static str {
    match notice {
        ScreenshotNotice::Cropped => tr!(
            "已裁剪并复制到剪贴板",
            "Cropped and copied to clipboard",
            "切り抜いてクリップボードにコピーしました",
        ),
        ScreenshotNotice::NeedsPermission => tr!(
            "没有截屏权限：请检查系统的屏幕捕获权限",
            "Allow screen capture in Windows settings.",
            "Windows の設定で画面キャプチャを許可してください。",
        ),
        ScreenshotNotice::WindowGone => tr!("窗口已经不在了", "The window is no longer open.", "ウィンドウはすでに閉じています。"),
        ScreenshotNotice::Failed => tr!("截图失败", "Couldn’t take a screenshot.", "スクリーンショットを撮れませんでした。"),
        ScreenshotNotice::CopyFailed => tr!(
            "截图成功，但写入剪贴板失败",
            "Screenshot taken, but it couldn’t be copied to the clipboard.",
            "撮影しましたが、クリップボードにコピーできませんでした。",
        ),
        ScreenshotNotice::CropFailed => tr!("裁剪失败", "Couldn’t crop the screenshot.", "画像を切り抜けませんでした。"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_selection_normalizes_to_the_image_rect() {
        let image = egui::Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(200.0, 400.0));
        // 拖出正中间的四分之一区域。
        let got = unit_selection(
            Some(egui::pos2(150.0, 150.0)),
            Some(egui::pos2(250.0, 250.0)),
            image,
        )
        .expect("应当给出选区");
        assert!((got.x - 0.25).abs() < 1e-6);
        assert!((got.y - 0.25).abs() < 1e-6);
        assert!((got.width - 0.5).abs() < 1e-6);
        assert!((got.height - 0.25).abs() < 1e-6);
    }

    #[test]
    fn tiny_selection_is_rejected() {
        let image = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(100.0, 100.0));
        assert!(unit_selection(
            Some(egui::pos2(10.0, 10.0)),
            Some(egui::pos2(10.5, 60.0)),
            image
        )
        .is_none());
    }

    #[test]
    fn selection_is_clamped_inside_the_image() {
        let image = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(100.0, 100.0));
        let got = unit_selection(
            Some(egui::pos2(-50.0, -50.0)),
            Some(egui::pos2(50.0, 50.0)),
            image,
        )
        .expect("夹回图内应当有效");
        assert!((got.x - 0.0).abs() < 1e-6);
        assert!((got.width - 0.5).abs() < 1e-6);
    }

    #[test]
    fn notices_have_distinct_texts() {
        let texts: Vec<&str> = [
            ScreenshotNotice::Cropped,
            ScreenshotNotice::NeedsPermission,
            ScreenshotNotice::WindowGone,
            ScreenshotNotice::Failed,
            ScreenshotNotice::CopyFailed,
            ScreenshotNotice::CropFailed,
        ]
        .into_iter()
        .map(notice_text)
        .collect();
        let unique: std::collections::HashSet<&str> = texts.iter().copied().collect();
        assert_eq!(unique.len(), texts.len(), "提示文案不能有重复");
    }
}
