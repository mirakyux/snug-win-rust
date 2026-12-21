use super::{AppConfig, SettingsTab, SettingsWindow, egui};
use crate::theme::compact_controls;

mod general;
mod screens;

impl SettingsWindow {
    pub(super) fn desktop_layout(&mut self, ui: &mut egui::Ui, cfg: &mut AppConfig) {
        let palette = crate::theme::palette(ui.visuals().dark_mode);
        egui::Panel::left("desktop-settings-navigation")
            .exact_size(144.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(palette.card)
                    .inner_margin(egui::Margin::same(crate::theme::tokens::CARD_PADDING as i8)),
            )
            .show(ui, |ui| {
                compact_controls(ui);
                for tab in SettingsTab::ALL {
                    let button = egui::Button::new(tab.nav_title())
                        .selected(self.tab == tab)
                        .min_size(egui::vec2(ui.available_width(), 30.0));
                    if ui.add(button).clicked() && self.tab != tab {
                        self.select_tab(tab);
                    }
                }
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(palette.bg)
                    .inner_margin(egui::Margin::same(crate::theme::tokens::PAGE_MARGIN as i8)),
            )
            .show(ui, |ui| {
                compact_controls(ui);
                ui.heading(self.tab.page_title());
                if self.read_only {
                    ui.label(egui::RichText::new(tr!(
                        "只读预览 · 正常启动后可修改设置",
                        "Read-only preview · Start Snug normally to edit settings.",
                        "読み取り専用プレビュー · 設定を変更するには通常起動してください。",
                    )).color(palette.accent));
                } else {
                    self.show_config_save_error(ui);
                }
                ui.add_space(6.0);
                let mut scroll = egui::ScrollArea::vertical()
                    .id_salt(("desktop-settings-page", self.tab.index()))
                    .auto_shrink([false, false]);
                if std::mem::take(&mut self.reset_scroll) {
                    scroll = scroll.vertical_scroll_offset(0.0);
                }
                scroll.show(ui, |ui| match self.tab {
                    SettingsTab::Screens => self.desktop_screens(ui, cfg),
                    SettingsTab::Gestures => self.desktop_gestures(ui, cfg),
                    SettingsTab::Home | SettingsTab::Diagnostics | SettingsTab::About => {
                        self.desktop_general(ui, cfg);
                    }
                });
            });
    }

    fn desktop_gestures(&mut self, ui: &mut egui::Ui, cfg: &mut AppConfig) {
        self.editing_controls(ui);
        ui.checkbox(&mut cfg.gestures, tr!("开启触控手势", "Enable touch gestures", "タッチジェスチャーを有効にする"));
        ui.add_enabled_ui(cfg.gestures, |ui| {
            ui.indent("desktop-gesture-options", |ui| {
                ui.checkbox(&mut cfg.gesture_scroll, tr!(
                    "单指滑动与惯性滚动",
                    "One-finger swipes and inertial scrolling",
                    "1本指のスワイプと慣性スクロール",
                ));
                ui.checkbox(&mut cfg.gesture_long_press_right_click, tr!(
                    "长按松手触发右键",
                    "Right-click when you release a long press",
                    "長押しして離すと右クリック",
                ));
                ui.checkbox(&mut cfg.copy_after_selection, tr!(
                    "划选后显示复制、粘贴和删除",
                    "Show Copy, Paste and Delete after selecting text",
                    "文字選択後にコピー、貼り付け、削除を表示",
                ));
                ui.checkbox(&mut cfg.gestures_injected_only, tr!(
                    "仅处理远控注入的输入",
                    "Handle only remote input",
                    "リモートからの入力だけを処理",
                ));
            });
        });
        ui.add_space(8.0);
        ui.separator();
        ui.checkbox(&mut cfg.screenshot, tr!(
            "在底栏显示截图按钮",
            "Show the screenshot button on the bottom bar",
            "下部バーにスクリーンショットボタンを表示",
        ));
    }
}
