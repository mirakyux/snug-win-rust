use super::super::*;

impl SettingsWindow {
    pub(super) fn desktop_general(&mut self, ui: &mut egui::Ui, cfg: &mut AppConfig) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(!self.show_diagnostics && !self.show_updates, "偏好")
                .clicked()
            {
                self.show_diagnostics = false;
                self.show_updates = false;
            }
            if ui
                .selectable_label(self.show_diagnostics, "驱动与日志")
                .clicked()
            {
                self.show_diagnostics = true;
                self.show_updates = false;
            }
            if ui
                .selectable_label(self.show_updates, "更新与关于")
                .clicked()
            {
                self.show_diagnostics = false;
                self.show_updates = true;
            }
        });
        ui.separator();

        if self.show_diagnostics {
            self.desktop_diagnostics(ui);
        } else if self.show_updates {
            self.desktop_updates(ui, cfg);
        } else {
            self.desktop_preferences(ui, cfg);
        }
    }

    fn desktop_preferences(&mut self, ui: &mut egui::Ui, cfg: &mut AppConfig) {
        self.editing_controls(ui);
        let theme = match cfg.theme {
            AppThemeMode::Light => "浅色",
            AppThemeMode::Dark => "深色",
            AppThemeMode::Auto => "跟随系统",
        };
        egui::Grid::new("desktop-appearance")
            .num_columns(2)
            .spacing([20.0, 8.0])
            .show(ui, |ui| {
                ui.label("外观");
                egui::ComboBox::from_id_salt("desktop-theme")
                    .selected_text(theme)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut cfg.theme, AppThemeMode::Light, "浅色");
                        ui.selectable_value(&mut cfg.theme, AppThemeMode::Dark, "深色");
                        ui.selectable_value(&mut cfg.theme, AppThemeMode::Auto, "跟随系统");
                    });
                ui.end_row();

                for (label, steps) in [
                    ("手机应用字号", &mut cfg.zoom_steps),
                    ("平板应用字号", &mut cfg.tablet_zoom_steps),
                ] {
                    let label_id = ui.label(label).id;
                    egui::ComboBox::from_id_salt(label)
                        .selected_text(zoom_label(*steps))
                        .show_ui(ui, |ui| {
                            for value in 0..=4 {
                                ui.selectable_value(steps, value, zoom_label(value));
                            }
                        }).response.labelled_by(label_id)
                        .on_hover_text("终端与代码编辑器按应用记忆字号。电脑屏使用触摸模式时沿用平板字号。");
                    ui.end_row();
                }
            });

        ui.separator();
        let mut enabled = self.status.autostart.unwrap_or(false);
        if ui
            .add_enabled(self.autostart_editable(), egui::Checkbox::new(&mut enabled, self.autostart_label()))
            .changed()
        {
            self.actions.push(SettingsAction::SetAutoStart(enabled));
        }
        ui.weak(self.autostart_description());
        self.show_autostart_error(ui);
        ui.add_space(6.0);
        ui.checkbox(&mut cfg.uu_background_wait, "UU 切后台时保留屏幕");
        ui.weak("已连接的手机失去会话信号后，最多等待 10 分钟。可从托盘立即结束。");
        ui.checkbox(&mut cfg.crossdesk_enabled, "启用 CrossDesk（实验性）");
        ui.weak("尚未经过真机远控测试。手机端请使用绝对鼠标。");
        self.crossdesk_restart_controls(ui, cfg);
        ui.checkbox(&mut cfg.rustdesk_enabled, "启用 RustDesk（实验性）");
        ui.weak("检测当前 Windows 会话的受控桌面连接。画布适配需要支持 Snug 视口协议的客户端。");
        ui.checkbox(&mut cfg.asklink_enabled, "启用连连控（实验性）")
            .on_hover_text("识别被控悬浮窗。建议提前建屏，连接后使用触控模式。");
        ui.checkbox(&mut cfg.sunlogin_enabled, "启用向日葵（实验性）");
        ui.weak("检测本机被控桌面会话，按手机屏设置建屏或收屏。");
        ui.checkbox(&mut cfg.todesk_enabled, "启用 ToDesk（实验性）");
        ui.weak("按 Windows 视频会话进程识别连接；真实连断、切屏和触摸仍待验证。");
    }

    fn desktop_driver_controls(&mut self, ui: &mut egui::Ui) {
        self.editing_controls(ui);
        ui.label(elevation_text(self.status.elevated));
        self.show_virtual_display_status(ui);
        ui.horizontal_wrapped(|ui| {
            let retry_label = if self.status.driver_reconnecting {
                "正在连接…"
            } else {
                "重试连接"
            };
            if ui
                .add_enabled(
                    !self.status.driver_reconnecting,
                    egui::Button::new(retry_label),
                )
                .clicked()
            {
                self.actions.push(SettingsAction::RetryDriverConnection);
            }
            if ui.button("安装或修复驱动").clicked() {
                self.actions.push(SettingsAction::InstallDriver);
            }
        });
        self.show_display_diagnostics(ui);
    }

    fn desktop_diagnostics(&mut self, ui: &mut egui::Ui) {
        ui.scope(|ui| self.desktop_driver_controls(ui));
        if !self.status.elevated {
            ui.collapsing("高级与权限", |ui| {
                self.editing_controls(ui);
                if ui.button("以管理员身份重启").clicked() {
                    self.actions.push(SettingsAction::RestartElevated);
                }
            });
        }
        ui.separator();
        ui.collapsing("运行日志", |ui| {
            let mut logs = self.logs.as_str();
            egui::ScrollArea::vertical()
                .id_salt("desktop-runtime-log")
                .stick_to_bottom(true)
                .max_height(176.0)
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut logs)
                            .id_salt("desktop-log-text")
                            .font(egui::TextStyle::Monospace)
                            .desired_rows(8)
                            .desired_width(ui.available_width()),
                    );
                });
        });
    }

    fn desktop_updates(&mut self, ui: &mut egui::Ui, cfg: &mut AppConfig) {
        ui.scope(|ui| {
            self.editing_controls(ui);
            self.update_controls(ui);
            ui.checkbox(&mut cfg.auto_check_updates, "启动时自动检查新版本")
                .on_hover_text("自动下载前校对 SHA-256 校验和。");
        });

        ui.separator();
        ui.strong("开源信息");
        ui.label("MIT License。参考 nicocart/snug-win、zephyr4123/snug 和 Phosphor Icons。");
        ui.label("虚拟屏组件源自 MolotovCherry/virtual-display-rs。");
        if ui.add_enabled(!self.read_only, egui::Button::new("打开 GitHub 仓库")).clicked() {
            self.actions.push(SettingsAction::OpenRepository);
        }
        ui.collapsing("随附字体与图标许可", |ui| {
            for (name, license) in [
                (
                    "Hack-Regular",
                    include_str!("../../../assets/fonts/licenses/Hack-Regular.txt"),
                ),
                (
                    "Ubuntu-Light",
                    include_str!("../../../assets/fonts/licenses/UFL.txt"),
                ),
                (
                    "Google Noto Emoji — Copyright and attribution",
                    include_str!("../../../assets/fonts/licenses/Noto-Emoji-attribution.txt"),
                ),
                (
                    "Google Noto Emoji — SIL Open Font License 1.1",
                    include_str!("../../../assets/fonts/licenses/OFL.txt"),
                ),
                (
                    "emoji-icon-font",
                    include_str!("../../../assets/fonts/licenses/emoji-icon-font-mit-license.txt"),
                ),
                (
                    "egui-phosphor — MIT",
                    include_str!("../../../assets/fonts/licenses/egui-phosphor-MIT.txt"),
                ),
                (
                    "Phosphor Icons — MIT",
                    include_str!("../../../assets/fonts/licenses/Phosphor-Icons-MIT.txt"),
                ),
            ] {
                ui.collapsing(name, |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(license).monospace()).wrap());
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desktop_frames() -> impl FnMut(&mut SettingsWindow, Vec<egui::Event>) -> egui::FullOutput {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, false);
        let mut cfg = AppConfig::default();
        move |settings, events| {
            crate::settings::test_frame(&ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(720.0, 620.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    settings.show_desktop(ui, &mut cfg);
                },
            )
        }
    }

    fn button_pos(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
        output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text() == label => {
                Some(text.galley.rect.translate(text.pos.to_vec2()).center())
            }
            _ => None,
        })
    }

    fn click(
        frame: &mut impl FnMut(&mut SettingsWindow, Vec<egui::Event>) -> egui::FullOutput,
        settings: &mut SettingsWindow,
        pos: egui::Pos2,
    ) {
        for pressed in [true, false] {
            frame(
                settings,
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
    }

    #[test]
    fn desktop_preview_can_expand_runtime_log_but_cannot_repair_driver() {
        let mut frame = desktop_frames();
        let mut settings = SettingsWindow::new();
        settings.set_read_only(true);
        settings.select_tab(SettingsTab::Home);
        settings.open();
        settings.logs = "preview log entry".into();
        for label in ["驱动与日志", "安装或修复驱动", "采集显示诊断", "运行日志"] {
            let output = frame(&mut settings, Vec::new());
            let pos = button_pos(&output, label).unwrap_or_else(|| panic!("missing {label}"));
            click(&mut frame, &mut settings, pos);
            assert!(settings.actions.is_empty());
        }
        assert!(settings.needs_logs());
        let output = frame(&mut settings, Vec::new());
        assert!(button_pos(&output, "preview log entry").is_some());
    }

    #[test]
    fn login_startup_is_changed_by_one_control_in_preferences() {
        let mut frame = desktop_frames();
        let mut settings = SettingsWindow::new();
        settings.select_tab(SettingsTab::Home);
        settings.open();
        settings.status.elevated = true;
        for enabled in [false, true] {
            settings.status.autostart = Some(enabled);
            settings.status.autostart_changing = false;
            let output = frame(&mut settings, Vec::new());
            assert!(settings.take_actions().is_empty());
            let pos = button_pos(&output, "登录后以管理员身份启动").expect("login startup control is visible");
            click(&mut frame, &mut settings, pos);
            assert_eq!(
                settings.take_actions(),
                vec![SettingsAction::SetAutoStart(!enabled)],
            );
        }

        settings.status.autostart_changing = true;
        let output = frame(&mut settings, Vec::new());
        assert!(button_pos(&output, "正在保存登录自启设置…").is_some());
        assert!(!settings.autostart_editable());

        settings.select_tab(SettingsTab::Diagnostics);
        settings.status.driver_health = Some(snug_win::driver_health::DriverHealth {
            installed: true,
            version: Some("0.4.0.13".into()),
            started: Some(false),
            problem_code: Some(31),
            access: snug_win::driver_health::PipeAccess::Missing,
        });
        settings.logs = "驱动诊断：0.4.0.13".into();
        let output = frame(&mut settings, Vec::new());
        assert!(button_pos(&output, "Windows 设备异常，可尝试修复").is_some());
        assert!(button_pos(&output, "安装或修复驱动").is_some());
        assert!(button_pos(&output, "采集显示诊断").is_some());
        assert!(button_pos(&output, "运行日志").is_some());
        assert!(!output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text().contains("0.4.0.13"))));
    }
}
