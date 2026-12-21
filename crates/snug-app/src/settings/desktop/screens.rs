use super::super::{
    phone_screen_mode_controls, resolution_presets, screen_list_row, screen_name, screen_spec_text,
    AppConfig, ResolutionDraft, ScreenConfig, SettingsAction,
    SettingsTab, SettingsWindow, egui,
};
use crate::theme::tokens;
use snug_core::DeviceKind;

impl SettingsWindow {
    pub(super) fn desktop_screens(&mut self, ui: &mut egui::Ui, cfg: &mut AppConfig) {
        let palette = crate::theme::palette(ui.visuals().dark_mode);
        if self.adding_screen {
            if crate::mobile_library::library_icon_control(
                ui,
                egui::Id::unique(("settings", "desktop", "back-to-screens")),
                tr!("返回已配置屏幕", "Back to your screens", "画面一覧に戻る"),
                crate::mobile_library::Glyph::ArrowLeft,
                palette,
                egui::vec2(tokens::SETTINGS_ROW_TARGET, tokens::SETTINGS_ROW_TARGET),
                false,
                false,
            )
            .clicked()
            {
                self.select_tab(SettingsTab::Screens);
                return;
            }
            ui.add_space(tokens::SPACE_S);
            self.desktop_add_screen(ui, cfg);
            return;
        }

        let screens = cfg.effective_screens();
        if let Some(id) = self.screen_detail.clone() {
            let Some(screen) = screens.into_iter().find(|screen| screen.id == id) else {
                self.select_tab(SettingsTab::Screens);
                return;
            };
            if crate::mobile_library::library_icon_control(
                ui,
                egui::Id::unique(("settings", "desktop", "back-to-screens")),
                tr!("返回已配置屏幕", "Back to your screens", "画面一覧に戻る"),
                crate::mobile_library::Glyph::ArrowLeft,
                palette,
                egui::vec2(tokens::SETTINGS_ROW_TARGET, tokens::SETTINGS_ROW_TARGET),
                false,
                false,
            )
            .clicked()
            {
                self.select_tab(SettingsTab::Screens);
                return;
            }
            ui.add_space(tokens::SPACE_S);
            ui.heading(screen_name(&screen.name));
            ui.label(
                egui::RichText::new(format!(
                    "{} · {}",
                    screen.device.kind.display_name(),
                    screen_spec_text(&screen)
                ))
                .small()
                .weak(),
            );
            ui.add_space(tokens::SPACE_M);
            self.editing_controls(ui);
            self.desktop_edit_screen(ui, cfg, screen);
            return;
        }

        let row_width = ui.available_width();
        ui.allocate_ui_with_layout(
            egui::vec2(row_width, tokens::SETTINGS_ROW_TARGET),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(
                    egui::RichText::new(tr!("已配置屏幕", "Your screens", "設定済みの画面"))
                        .size(tokens::FONT_SECTION)
                        .strong(),
                );
                if self.read_only {
                    return;
                }
                let add = ui.add_enabled_ui(screens.len() < ScreenConfig::LIMIT, |ui| {
                    crate::mobile_library::library_icon_control(
                        ui,
                        egui::Id::unique(("settings", "desktop", "add-screen")),
                        tr!("添加屏幕", "Add screen", "画面を追加"),
                        crate::mobile_library::Glyph::Plus,
                        palette,
                        egui::vec2(tokens::SETTINGS_ROW_TARGET, tokens::SETTINGS_ROW_TARGET),
                        false,
                        false,
                    )
                });
                if add.inner.clicked() {
                    self.last_hint = None;
                    self.adding_screen = true;
                    self.reset_scroll = true;
                }
                if crate::mobile_library::library_icon_control(
                    ui,
                    egui::Id::unique(("settings", "desktop", "preview-screen")),
                    tr!("预览界面", "Preview", "プレビュー"),
                    crate::mobile_library::Glyph::Eye,
                    palette,
                    egui::vec2(tokens::SETTINGS_ROW_TARGET, tokens::SETTINGS_ROW_TARGET),
                    false,
                    false,
                )
                .clicked()
                {
                    self.actions.push(SettingsAction::OpenPreview);
                }
            },
        );
        if screens.is_empty() {
            ui.label(tr!(
                "还没有屏幕。添加一块虚拟屏后，可按屏幕设置方向、分辨率和远控适配方式。",
                "Add a screen to set its orientation, resolution and remote display options.",
                "画面を追加すると、画面ごとに向きや解像度、リモート表示を設定できます。",
            ));
        }
        for screen in &screens {
            let screen_id = screen.id.clone();
            let summary = format!(
                "{} · {}",
                screen.device.kind.display_name(),
                screen_spec_text(screen)
            );
            let pending = self
                .resolution_drafts
                .get(&screen.id)
                .is_some_and(|draft| draft.has_pending_changes(screen));
            ui.push_id(("desktop-screen-row", screen_id), |ui| {
                crate::theme::card_frame(palette, tokens::CARD_PADDING)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let watching = self.status.watched_screen.as_deref()
                                == Some(screen.id.as_str());
                            let spacing = ui.spacing().item_spacing.x;
                            let status_width = if watching { 54.0 + spacing } else { 0.0 };
                            let row_width = (ui.available_width() - 82.0 - status_width - spacing)
                                .max(0.0);
                            ui.allocate_ui_with_layout(
                                egui::vec2(row_width, tokens::SETTINGS_ROW_TARGET),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    if screen_list_row(
                                        ui,
                                        screen,
                                        &summary,
                                        tokens::SETTINGS_ROW_TARGET,
                                        pending,
                                    ) {
                                        self.select_screen_detail(screen);
                                    }
                                },
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    self.editing_controls(ui);
                                    let mut enabled = screen.enabled;
                                    if ui
                                        .add_sized(
                                            [82.0, tokens::SETTINGS_ROW_TARGET],
                                            egui::Checkbox::new(&mut enabled, tr!("启用", "Enable", "有効")),
                                        )
                                        .changed()
                                    {
                                        let id = screen.id.clone();
                                        *cfg = cfg.with_screen_updated(&id, |mut current| {
                                            current.enabled = enabled;
                                            current
                                        });
                                    }
                                    if watching {
                                        ui.label(
                                            egui::RichText::new(tr!("正在看", "Viewing", "表示中"))
                                                .small()
                                                .strong()
                                                .color(ui.visuals().hyperlink_color),
                                        );
                                    }
                                },
                            );
                        });
                    });
            });
            ui.add_space(tokens::SPACE_S);
        }

        ui.add_space(tokens::SPACE_S);
        ui.label(
            egui::RichText::new(tr!("显示与运行状态", "Display & status", "表示と動作状況"))
                .size(tokens::FONT_SECTION)
                .strong(),
        );
        ui.scope(|ui| {
            self.editing_controls(ui);
            self.desktop_screen_status_controls(ui, cfg);
            ui.add_space(tokens::SPACE_S);
            phone_screen_mode_controls(ui, cfg);
        });

        ui.add_space(tokens::SPACE_S);
        ui.collapsing(tr!("Windows 专属显示行为", "Windows display options", "Windows の表示オプション"), |ui| {
            self.editing_controls(ui);
            ui.label(egui::RichText::new(
                tr!(
                    "这些选项控制 Windows 虚拟屏、远控会话和系统显示，不改变各屏自己的方向与分辨率。",
                    "These settings affect virtual displays, remote sessions and Windows display options. Each screen keeps its own orientation and resolution.",
                    "仮想ディスプレイ、リモート接続、Windows の表示設定に適用します。画面ごとの向きと解像度は変わりません。",
                )
            ).small().weak());
            ui.add_space(tokens::SPACE_S);
            self.windows_behavior_controls(ui, cfg);
        });
        self.show_windows_primary_status(ui);
    }

    fn desktop_screen_status_controls(&mut self, ui: &mut egui::Ui, cfg: &mut AppConfig) {
        let palette = crate::theme::palette(ui.visuals().dark_mode);
        crate::theme::card_frame(palette, crate::theme::tokens::CARD_PADDING)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(&self.status.status_summary).strong());
                    if ui.button(tr!("虚拟屏投影", "Project screen", "仮想画面を投影")).clicked() {
                        self.actions.push(SettingsAction::OpenProjection);
                    }
                    if !cfg.use_uu_super_screen
                        && !self.status.pipe_available
                        && ui.button(tr!("安装 / 修复驱动", "Install or repair driver", "ドライバーをインストール・修復")).clicked()
                    {
                        self.actions.push(SettingsAction::InstallDriver);
                    }
                    if self.status.phone_screen_ready {
                        if ui.button(tr!("收起手机屏", "Hide phone screen", "スマホ画面を隠す")).clicked() {
                            self.confirm_dismiss = true;
                        }
                    } else {
                        self.confirm_dismiss = false;
                        if self.status.can_reenter && ui.button(tr!("重新进入手机屏", "Reopen phone screen", "スマホ画面を再表示")).clicked() {
                            self.actions.push(SettingsAction::ReenterScreen);
                        }
                    }
                });
                if !cfg.use_uu_super_screen && !self.status.pipe_available {
                    ui.weak(tr!("虚拟显示器驱动未就绪。", "Virtual display driver not ready.", "仮想ディスプレイドライバーの準備ができていません。"));
                }
                if self.confirm_dismiss {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(tr!(
                            "收起手机屏并还原窗口？",
                            "Hide the phone screen and restore its windows?",
                            "スマホ画面を隠してウィンドウを元に戻しますか？",
                        ));
                        if ui.button(tr!("确认收起", "Hide", "隠す")).clicked() {
                            self.actions.push(SettingsAction::DismissScreen);
                            self.confirm_dismiss = false;
                        }
                        if ui.button(tr!("取消", "Cancel", "キャンセル")).clicked() {
                            self.confirm_dismiss = false;
                        }
                    });
                }
                self.show_windows_display_scale(ui, cfg.use_uu_super_screen);
            });
    }

    fn desktop_edit_screen(
        &mut self,
        ui: &mut egui::Ui,
        cfg: &mut AppConfig,
        mut screen: ScreenConfig,
    ) {
        let id = screen.id.clone();
        let mut changed = false;
        ui.push_id(("desktop-screen-editor", &id), |ui| {
            ui.label(egui::RichText::new(tr!("屏幕名称与识别", "Screen identity", "画面の名前と識別")).strong());
            changed |= ui.horizontal_wrapped(|ui| {
                self.edit_screen_name(ui, &mut screen, true)
            }).inner;
            changed |= self.edit_display_name(ui, cfg, &mut screen, true);
            changed |= ui.checkbox(&mut screen.enabled, tr!("启用这块屏", "Enable this screen", "この画面を有効にする")).changed();
            ui.add_space(tokens::SPACE_M);
            self.edit_screen_options(ui, cfg, &mut screen, changed, tokens::SETTINGS_ROW_TARGET);
        });
        Self::add_other_direction(ui, cfg, &screen);

        ui.add_space(tokens::SPACE_XS);
        if self.confirm_delete {
            ui.label(tr!(
                "删除这块屏？屏幕会撤除，应用窗口归位。",
                "Remove this screen? Its windows will return to their original screens.",
                "この画面を削除しますか？ウィンドウは元の位置に戻ります。",
            ));
            ui.horizontal_wrapped(|ui| {
                if ui.button(tr!("确认删除", "Remove", "削除する")).clicked() {
                    self.remove_screen(cfg, &id);
                }
                if ui.button(tr!("取消", "Cancel", "キャンセル")).clicked() {
                    self.confirm_delete = false;
                }
            });
        } else if ui
            .button(egui::RichText::new(tr!("删除这块屏", "Remove screen", "この画面を削除")).color(ui.visuals().error_fg_color))
            .on_hover_text(tr!(
                "撤除这块虚拟屏并尝试归还屏幕上的窗口",
                "Remove this virtual screen and try to restore its windows",
                "仮想画面を削除してウィンドウを元に戻す",
            ))
            .clicked()
        {
            self.confirm_delete = true;
        }
    }

    fn desktop_add_screen(&mut self, ui: &mut egui::Ui, cfg: &mut AppConfig) {
        ui.heading(tr!("添加屏幕", "Add screen", "画面を追加"));
        let previous_kind = self.new_screen_kind;
        ui.horizontal_wrapped(|ui| {
            ui.label(tr!("设备", "Device", "デバイス"));
            egui::ComboBox::from_id_salt("desktop-new-device")
                .selected_text(self.new_screen_kind.display_name())
                .show_ui(ui, |ui| {
                    for kind in [DeviceKind::Phone, DeviceKind::Tablet, DeviceKind::Computer] {
                        ui.selectable_value(&mut self.new_screen_kind, kind, kind.display_name());
                    }
                });
        });
        self.sync_new_screen_kind(previous_kind);
        ui.horizontal_wrapped(|ui| {
            ui.label(tr!("名称", "Name", "名前"));
            ui.add(
                egui::TextEdit::singleline(&mut self.new_screen_name)
                    .desired_width(180.0)
                    .hint_text(tr!("可选", "Optional", "任意")),
            );
        });
        let display_name = self.new_display_name_field(ui, cfg, true);
        desktop_resolution(ui, &mut self.new_screen_resolution);
        self.new_model_controls(ui, tokens::SETTINGS_ROW_TARGET);
        ui.horizontal_wrapped(|ui| {
            self.confirm_add_screen(ui, cfg, display_name, egui::Button::new(tr!("确认添加", "Add", "追加する")));
            if ui.button(tr!("取消", "Cancel", "キャンセル")).clicked() {
                self.select_tab(SettingsTab::Screens);
            }
        });
    }
}

fn desktop_resolution(ui: &mut egui::Ui, draft: &mut ResolutionDraft) {
    ui.horizontal_wrapped(|ui| {
        ui.label(tr!("分辨率", "Resolution", "解像度"));
        egui::ComboBox::from_id_salt("desktop-resolution")
            .selected_text(draft.label())
            .show_ui(ui, |ui| {
                for (index, &(_, _, label)) in resolution_presets().iter().enumerate() {
                    if ui.selectable_label(draft.label() == label, label).clicked() {
                        draft.select_preset(index);
                    }
                }
                if ui.selectable_label(draft.custom, tr!("自定义", "Custom", "カスタム")).clicked() {
                    draft.custom = true;
                }
            });
    });
    if draft.custom {
        ui.horizontal_wrapped(|ui| {
            ui.label(tr!("宽", "Width", "幅"));
            ui.add(egui::TextEdit::singleline(&mut draft.width).desired_width(65.0));
            ui.label(tr!("高", "Height", "高さ"));
            ui.add(egui::TextEdit::singleline(&mut draft.height).desired_width(65.0));
        });
        if draft.resolution().is_none() {
            ui.colored_label(
                ui.visuals().error_fg_color,
                tr!(
                    "宽高须为 320–8192 之间的偶数。",
                    "Use even numbers from 320 to 8192 for both dimensions.",
                    "幅と高さには320～8192の偶数を入力してください。",
                ),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snug_core::config::ScreenResolution;

    #[test]
    fn desktop_resolution_changes_are_committed_only_on_apply() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut cfg = AppConfig::default().sanitize();
        let screen_id = cfg.effective_screens()[0].id.clone();
        let screen = &mut cfg.screens.as_mut().unwrap()[0];
        screen.resolution = Some(ScreenResolution {
            width: 720,
            height: 1280,
        });
        let mut settings = SettingsWindow::new();
        settings.open();
        settings.screen_detail = Some(screen_id.clone());
        settings.screen_name_draft = screen.name.clone();

        fn frame(
            ctx: &egui::Context,
            settings: &mut SettingsWindow,
            cfg: &mut AppConfig,
            events: Vec<egui::Event>,
        ) -> egui::FullOutput {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(720.0, 900.0),
                )),
                events,
                ..Default::default()
            };
            crate::settings::test_frame(&ctx,input, |ui| {
                settings.show_desktop(ui, cfg);
            })
        }

        for (text, expected) in [
            (
                "↺",
                ScreenResolution {
                    width: 720,
                    height: 1280,
                },
            ),
            ("应用分辨率", ScreenResolution::DEFAULT),
        ] {
            let output = frame(&ctx, &mut settings, &mut cfg, Vec::new());
            let pos = if text == "↺" {
                ctx.read_response(egui::Id::unique((
                    "settings",
                    "desktop",
                    "resolution-default",
                    screen_id.as_str(),
                )))
                .expect("default resolution icon remains accessible")
                .rect
                .center()
            } else {
                output
                    .shapes
                    .iter()
                    .find_map(|clipped| match &clipped.shape {
                        egui::Shape::Text(shape) if shape.galley.text() == text => {
                            Some(shape.galley.rect.translate(shape.pos.to_vec2()).center())
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("missing desktop button {text}"))
            };
            for pressed in [true, false] {
                frame(
                    &ctx,
                    &mut settings,
                    &mut cfg,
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
            assert_eq!(cfg.effective_screens()[0].resolution, Some(expected));
        }
    }

    #[test]
    fn screen_card_toggle_updates_only_that_screen() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut cfg = AppConfig::default().sanitize();
        let mut initial_screens = cfg.effective_screens();
        let mut second_screen = initial_screens[0].clone();
        second_screen.id = "second-screen".into();
        second_screen.name = "第二屏".into();
        second_screen.enabled = false;
        initial_screens.push(second_screen);
        cfg.screens = Some(initial_screens.clone());
        let before = cfg.clone();
        let mut expected = initial_screens;
        expected[1].enabled = true;
        expected[1].display_number = 2;
        let mut settings = SettingsWindow::new();
        settings.open();

        let frame =
            |settings: &mut SettingsWindow, cfg: &mut AppConfig, events: Vec<egui::Event>| {
                crate::settings::test_frame(&ctx,
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(720.0, 900.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        settings.show_desktop(ui, cfg);
                    },
                )
            };

        let output = frame(&mut settings, &mut cfg, Vec::new());
        let positions: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(shape) if shape.galley.text() == "启用" => {
                    Some(shape.galley.rect.translate(shape.pos.to_vec2()).center())
                }
                _ => None,
            })
            .collect();
        let pos = *positions
            .get(1)
            .expect("each screen card exposes its own enable checkbox");
        for pressed in [true, false] {
            frame(
                &mut settings,
                &mut cfg,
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

        let screens = cfg.effective_screens();
        assert_eq!(screens, expected);
        assert_eq!(
            crate::settings::classify_change(&before, &cfg),
            crate::settings::ChangeImpact::Screens
        );
    }

    #[test]
    fn screen_list_marks_only_the_exact_watched_screen() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut cfg = AppConfig::default().sanitize();
        let mut screens = cfg.effective_screens();
        let mut second = screens[0].clone();
        second.id = "second-screen".into();
        second.name = "第二屏".into();
        screens.push(second);
        cfg.screens = Some(screens);
        let mut settings = SettingsWindow::new();
        settings.open();

        let frame = |settings: &mut SettingsWindow, cfg: &mut AppConfig| {
            crate::settings::test_frame(&ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(720.0, 900.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    settings.show_desktop(ui, cfg);
                },
            )
        };
        let contains_text = |output: &egui::FullOutput, expected: &str| {
            output.shapes.iter().any(|shape| {
                matches!(
                    &shape.shape,
                    egui::Shape::Text(text) if text.galley.text() == expected
                )
            })
        };

        settings.status.watched_screen = Some("second-screen".into());
        let watched = frame(&mut settings, &mut cfg);
        assert!(contains_text(&watched, "正在看"));
        let watched_y = watched
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "正在看" => {
                    Some(text.galley.rect.translate(text.pos.to_vec2()).center().y)
                }
                _ => None,
            })
            .expect("the watched-screen marker is visible");
        let first_y = watched
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text)
                    if text.galley.text() == cfg.effective_screens()[0].name =>
                {
                    Some(text.galley.rect.translate(text.pos.to_vec2()).center().y)
                }
                _ => None,
            })
            .expect("the first screen row is visible");
        let second_y = watched
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "第二屏" => {
                    Some(text.galley.rect.translate(text.pos.to_vec2()).center().y)
                }
                _ => None,
            })
            .expect("the second screen row is visible");
        assert!(
            (watched_y - second_y).abs() < (watched_y - first_y).abs(),
            "the marker belongs to the screen whose id matches the signal"
        );

        settings.status.watched_screen = None;
        let unknown = frame(&mut settings, &mut cfg);
        assert!(!contains_text(&unknown, "正在看"));

        settings.status.watched_screen = Some("unconfigured-screen".into());
        let unavailable = frame(&mut settings, &mut cfg);
        assert!(!contains_text(&unavailable, "正在看"));
    }

    #[test]
    fn desktop_screen_list_opens_a_separate_details_page_and_returns() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut cfg = AppConfig::default().sanitize();
        let mut settings = SettingsWindow::new();
        settings.open();
        let size = egui::vec2(720.0, 900.0);

        let frame =
            |settings: &mut SettingsWindow, cfg: &mut AppConfig, events: Vec<egui::Event>| {
                crate::settings::test_frame(&ctx,
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        settings.show_desktop(ui, cfg);
                    },
                )
            };
        let center_of = |output: &egui::FullOutput, label: &str| {
            output
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(shape) if shape.galley.text() == label => {
                        Some(shape.galley.rect.translate(shape.pos.to_vec2()).center())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing visible control {label}"))
        };
        let click = |settings: &mut SettingsWindow, cfg: &mut AppConfig, label: &str| {
            let output = frame(settings, cfg, Vec::new());
            let pos = center_of(&output, label);
            for pressed in [true, false] {
                frame(
                    settings,
                    cfg,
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
        };
        let click_control = |settings: &mut SettingsWindow, cfg: &mut AppConfig, id: egui::Id| {
            let _ = frame(settings, cfg, Vec::new());
            let pos = ctx
                .read_response(id)
                .expect("icon-only control keeps a stable hit target")
                .rect
                .center();
            for pressed in [true, false] {
                frame(
                    settings,
                    cfg,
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
        };

        let output = frame(&mut settings, &mut cfg, Vec::new());
        let add_screen_id = egui::Id::unique(("settings", "desktop", "add-screen"));
        assert!(ctx.read_response(add_screen_id).is_some());
        assert!(output.shapes.iter().all(|shape| !matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text() == "应用分辨率")));
        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text() == "Windows 专属显示行为")));

        let screen_name = cfg.effective_screens()[0].name.clone();
        click(&mut settings, &mut cfg, &screen_name);
        let detail = frame(&mut settings, &mut cfg, Vec::new());
        assert!(detail.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text() == "应用分辨率")));
        let back_id = egui::Id::unique(("settings", "desktop", "back-to-screens"));
        assert!(ctx.read_response(back_id).is_some());
        assert!(detail.shapes.iter().all(|shape| !matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text() == "添加屏幕")));

        settings.last_hint = Some("屏幕设置已保存");
        click_control(&mut settings, &mut cfg, back_id);
        assert_eq!(settings.last_hint, None);
        let list = frame(&mut settings, &mut cfg, Vec::new());
        assert!(ctx.read_response(add_screen_id).is_some());
        assert!(list.shapes.iter().all(|shape| !matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text() == "应用分辨率")));
        assert!(settings.screen_detail.is_none());
    }
}
