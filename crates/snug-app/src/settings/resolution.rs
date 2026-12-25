use super::{ResolutionDraft, ScreenConfig, ScreenResolution, egui};
use snug_core::{PhoneCatalog, PhoneChoice, PhoneScreenSpec, ScreenOrientation};

pub(super) fn remote_controls(
    ui: &mut egui::Ui,
    draft: &mut ResolutionDraft,
    screen: &ScreenConfig,
    rustdesk_viewport: Option<(u32, u32)>,
) {
    use snug_core::remote_viewport::FitRemote;
    if !screen.device.kind.is_touch() {
        return;
    }
    ui.push_id(("fit-remote", &screen.id), |ui| {
        ui.label(tr!("适配远控", "Fit to remote client", "リモートアプリに合わせる"));
        egui::ComboBox::from_id_salt("profile")
            .selected_text(draft.fit_remote.map_or(tr!("保留当前比例", "Keep current ratio", "現在の比率を維持"), FitRemote::name))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut draft.fit_remote, None, tr!("保留当前比例", "Keep current ratio", "現在の比率を維持"));
                for remote in FitRemote::ALL {
                    ui.selectable_value(&mut draft.fit_remote, Some(remote), remote.name());
                }
            });
        let proposed = draft
            .fit_remote
            .and_then(|remote| remote.propose(screen, draft.resolution()?));
        if ui
            .add_enabled(
                proposed.is_some(),
                egui::Button::new(tr!("按远控比例填入", "Use remote aspect ratio", "リモートの比率を入力")).min_size(egui::vec2(144., 44.)),
            )
            .clicked()
            && let Some(size) = proposed
        {
            draft.fill_size(size);
        }
        if draft.fit_remote == Some(FitRemote::FullScreen) {
            ui.weak(tr!(
                "按机型原生比例铺满整屏，不为远控工具栏留边。请先隐藏工具栏，再点击应用分辨率。",
                "Fill the full screen at the device's native aspect ratio. Hide the remote toolbar first, then select Apply.",
                "機種本来の比率で画面全体に合わせ、リモートのツールバー分は空けません。ツールバーを隠してから「適用」を押してください。",
            ));
        } else {
            ui.weak(tr!(
                "按所选机型避让远控工具栏，保持短边清晰度。点击应用分辨率后生效。",
                "Leave room for the toolbar while keeping the same short-edge resolution. Select Apply to use this size.",
                "機種に合わせてツールバーの領域を確保し、短辺の解像度を維持します。「適用」で反映します。",
            ));
        }
        if draft.fit_remote == Some(FitRemote::RustDesk) {
            let canvas = rustdesk_viewport.and_then(|(width, height)| {
                let size = ScreenResolution {
                    width: width.try_into().ok()?,
                    height: height.try_into().ok()?,
                };
                size.is_valid().then_some(size)
            });
            if ui
                .add_enabled(
                    canvas.is_some(),
                    egui::Button::new(tr!("使用当前 RustDesk 画布", "Use current RustDesk canvas", "現在の RustDesk キャンバスを使う")).min_size(egui::vec2(192., 44.)),
                )
                .clicked()
                && let Some(size) = canvas
            {
                draft.fill_size(size);
            }
            if canvas.is_none() {
                ui.weak(tr!(
                    "尚未读取到控制端画布；需启用 RustDesk 检测并使用支持画布协议的版本。",
                    "No canvas detected. Enable RustDesk detection and use a client that supports the canvas protocol.",
                    "キャンバスを検出できません。RustDesk の検出を有効にし、キャンバスプロトコル対応版をお使いください。",
                ));
            }
        }
    });
}

// Only named devices whose saved pixel dimensions agree with the catalog can
// supply a native-pixel reference. A manually entered ratio cannot.
fn panel_pixels(choice: &PhoneChoice) -> Option<PhoneScreenSpec> {
    let model = PhoneCatalog::bundled().find_model_of_kind(choice.model.as_deref()?, choice.kind)?;
    (model.screen.width == choice.screen.width && model.screen.height == choice.screen.height)
        .then_some(model.screen)
}

fn short_edge(size: ScreenResolution) -> i32 {
    size.width.min(size.height)
}

fn scaled(basis: ScreenResolution, short: i32) -> Option<ScreenResolution> {
    let long =
        f64::from(basis.width.max(basis.height)) * f64::from(short) / f64::from(short_edge(basis));
    let size = ScreenResolution {
        width: short,
        height: (long / 2.0).round() as i32 * 2,
    };
    let size = if basis.width > basis.height {
        size.rotated()
    } else {
        size
    };
    size.is_valid().then_some(size)
}

fn sharpest(basis: ScreenResolution, panel: PhoneScreenSpec) -> Option<ScreenResolution> {
    // Aspect-fit to the configured panel. At native density at least one axis
    // spans all available pixels without resampling the other axis.
    let scale = (f64::from(panel.width) / f64::from(short_edge(basis)))
        .min(f64::from(panel.height) / f64::from(basis.width.max(basis.height)));
    let short = ((f64::from(short_edge(basis)) * scale / 2.0).round() as i32) * 2;
    scaled(basis, short)
}

fn steps(
    basis: ScreenResolution,
    current: ScreenResolution,
    native: Option<ScreenResolution>,
) -> Vec<ScreenResolution> {
    let mut sizes: Vec<_> = [
        320, 480, 600, 720, 900, 1080, 1200, 1440, 1600, 1920, 2160, 2560, 3200, 3840,
    ]
    .into_iter()
    .filter_map(|short| scaled(basis, short))
    .collect();
    sizes.extend([Some(basis), Some(current), native].into_iter().flatten());
    sizes.sort_unstable_by_key(|size| (short_edge(*size), size.width, size.height));
    sizes.dedup();
    sizes
}

pub(super) fn clarity_controls(
    ui: &mut egui::Ui,
    draft: &mut ResolutionDraft,
    screen: &ScreenConfig,
) {
    if !screen.device.kind.is_touch() {
        return;
    }
    ui.push_id(("clarity", &screen.id), |ui| {
        ui.collapsing(tr!("调整清晰度", "Adjust clarity", "鮮明さを調整"), |ui| {
            let Some(mut current) = draft.resolution() else {
                ui.label(tr!("请先填写有效的宽高。", "Enter a valid width and height first.", "先に有効な幅と高さを入力してください。"));
                return;
            };
            if current.width != current.height {
                ui.horizontal_wrapped(|ui| {
                    for direction in [ScreenOrientation::Portrait, ScreenOrientation::Landscape] {
                        let selected = current.orientation() == direction;
                        if ui
                            .selectable_label(selected, direction.display_name())
                            .clicked()
                            && !selected
                        {
                            current = draft.select_direction(screen, direction);
                        }
                    }
                });
            }
            let basis = draft
                .scale_basis
                .filter(|(_, selected)| *selected == current)
                .map_or(current, |(basis, _)| basis);
            let native = panel_pixels(&screen.device).and_then(|panel| sharpest(basis, panel));
            let sizes = steps(basis, current, native);
            let mut index = sizes.iter().position(|size| *size == current).unwrap_or(0);
            let label = ui.label(tr!("固定比例调节", "Scale at a fixed ratio", "比率を固定して調整"));
            ui.spacing_mut().slider_width = ui.available_width().clamp(40.0, 320.0);
            let slider = egui::Slider::new(&mut index, 0..=sizes.len() - 1)
                .integer()
                .show_value(false);
            if ui.add(slider).labelled_by(label.id).changed() {
                current = sizes[index];
                draft.fill_size(current);
                draft.scale_basis = Some((basis, current));
            }
            if let Some(native) = native {
                let button = trf!("最清晰 · {} × {}（按机型）", "Sharpest · {} × {} (device)", "最高画質 · {} × {}（機種別）", native.width, native.height);
                let response = ui
                    .add_sized(
                        [ui.available_width(), super::tokens::TOUCH_TARGET],
                        egui::Button::selectable(current == native, button).wrap(),
                    );
                if response.clicked() && current != native {
                    current = native;
                    draft.fill_size(current);
                    draft.scale_basis = Some((basis, current));
                }
            }
            ui.label(trf!("预览 {} × {}", "Preview: {} × {}", "プレビュー {} × {}", current.width, current.height));
            preview(ui, current);
        });
    });
}

fn preview(ui: &mut egui::Ui, size: ScreenResolution) {
    // Show a fixed-size desktop text sample inside a scaled viewport. Higher
    // resolution fits more rows, independently of the settings window's DPI.
    let scale =
        (ui.available_width().min(240.0) / size.width as f32).min(110.0 / size.height as f32);
    let extent = egui::vec2(size.width as f32, size.height as f32) * scale;
    let (rect, _) = ui.allocate_exact_size(extent, egui::Sense::hover());
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.rect_filled(rect, 3.0, ui.visuals().extreme_bg_color);
    let line = (64.0 * scale).clamp(2.0, 32.0);
    let inset = line.min(rect.width() / 8.0);
    let left = rect.left() + inset;
    let width = (rect.width() - 2.0 * inset).max(1.0);
    let mut y = rect.top() + line;
    let mut row = 0;
    while y < rect.bottom() {
        let fraction = [0.64, 0.94, 0.80][row % 3];
        painter.line_segment(
            [egui::pos2(left, y), egui::pos2(left + width * fraction, y)],
            egui::Stroke::new((line * 0.3).max(1.0), ui.visuals().text_color()),
        );
        y += line;
        row += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_button_fills_only_the_draft_until_explicit_apply() {
        use snug_core::remote_viewport::FitRemote;
        for viewport in [None, Some((2340, 1080)), Some((256, 16384))] {
            let ctx = egui::Context::default();
            let screen = ScreenConfig::default();
            let before = screen.clone();
            let mut draft = ResolutionDraft::from_screen(&screen);
            draft.fit_remote = Some(FitRemote::RustDesk);
            let mut frame = |events| {
                crate::settings::test_frame(&ctx,
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(400., 600.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            remote_controls(ui, &mut draft, &screen, viewport);
                        });
                    },
                )
            };
            let _ = frame(Vec::new());
            let output = frame(Vec::new());
            let pos = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == "使用当前 RustDesk 画布" => {
                        Some(text.galley.rect.translate(text.pos.to_vec2()).center())
                    }
                    _ => None,
                })
                .unwrap();
            for pressed in [true, false] {
                frame(vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
            }
            assert_eq!(screen, before);
            let mut applied = screen.clone();
            assert!(draft.apply(&mut applied));
            assert_eq!(applied.fit_remote, Some(FitRemote::RustDesk));
            assert_eq!(
                applied.applied_resolution(),
                if viewport == Some((2340, 1080)) {
                    ScreenResolution {
                        width: 2340,
                        height: 1080,
                    }
                } else {
                    before.applied_resolution()
                }
            );
        }
    }

    #[test]
    fn slider_keeps_custom_sizes_and_enforces_even_driver_bounds() {
        let basis = ScreenResolution {
            width: 1114,
            height: 2402,
        };
        let native = sharpest(basis, PhoneChoice::standard().screen).unwrap();
        let sizes = steps(basis, basis, Some(native));
        assert!(sizes.contains(&basis));
        assert!(sizes.contains(&native));
        for size in sizes {
            assert!(size.is_valid());
            let expected_long =
                f64::from(size.width) * f64::from(basis.height) / f64::from(basis.width);
            assert!((f64::from(size.height) - expected_long).abs() <= 1.0);
        }
        let extreme = ScreenResolution {
            width: 8192,
            height: 320,
        };
        assert_eq!(steps(extreme, extreme, None), vec![extreme]);
    }

    #[test]
    fn clarity_reference_requires_matching_named_catalog_device() {
        let mut choice = PhoneChoice::standard();
        assert_eq!(panel_pixels(&choice), Some(choice.screen));
        let basis = ScreenResolution::DEFAULT;
        let expected = ScreenResolution {
            width: 1320,
            height: 2346,
        };
        assert_eq!(sharpest(basis, choice.screen), Some(expected));
        assert_eq!(
            sharpest(basis.rotated(), choice.screen),
            Some(expected.rotated())
        );
        choice.screen.width = 1080;
        assert_eq!(panel_pixels(&choice), None);
        choice.model = None;
        assert_eq!(panel_pixels(&choice), None);
    }
}
