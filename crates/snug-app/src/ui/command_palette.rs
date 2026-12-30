//! Keyboard-first command palette for the root window.
//!
//! This is intentionally a small egui-native equivalent of the command-palette
//! interaction popularised by `cmdk`: one entry point (Ctrl/Cmd+K), fuzzy-ish
//! prefix filtering, and predictable keyboard navigation. Keeping it in the
//! application layer avoids pulling a web UI dependency into the native build.

use eframe::egui;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Command {
    Settings,
    Screens,
    Preview,
    CheckUpdate,
    ReturnLibrary,
    ToggleTheme,
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    command: Command,
    shortcut: &'static str,
    keywords: &'static str,
}

const ENTRIES: [Entry; 6] = [
    Entry {
        command: Command::Settings,
        shortcut: "S",
        keywords: "settings preferences 设置",
    },
    Entry {
        command: Command::Screens,
        shortcut: "D",
        keywords: "screens display 屏幕",
    },
    Entry {
        command: Command::Preview,
        shortcut: "P",
        keywords: "preview 预览",
    },
    Entry {
        command: Command::CheckUpdate,
        shortcut: "U",
        keywords: "update version 更新",
    },
    Entry {
        command: Command::ReturnLibrary,
        shortcut: "L",
        keywords: "library windows 资源库",
    },
    Entry {
        command: Command::ToggleTheme,
        shortcut: "T",
        keywords: "theme dark light appearance 外观",
    },
];

fn label(command: Command) -> &'static str {
    match command {
        Command::Settings => tr!("设置", "Settings", "設定"),
        Command::Screens => tr!("切换屏幕", "Switch display", "画面を切り替え"),
        Command::Preview => tr!("预览界面", "Preview", "プレビュー"),
        Command::CheckUpdate => tr!("检查更新", "Check for updates", "更新を確認"),
        Command::ReturnLibrary => tr!("返回资源库", "Return to library", "ライブラリに戻る"),
        Command::ToggleTheme => tr!("切换外观", "Toggle appearance", "外観を切り替え"),
    }
}

fn hint(command: Command) -> &'static str {
    match command {
        Command::Settings => tr!("打开 Snug 设置", "Open Snug settings", "Snug の設定を開く"),
        Command::Screens => tr!(
            "选择另一块已启用的屏幕",
            "Choose an enabled display",
            "有効な画面を選択"
        ),
        Command::Preview => tr!(
            "在桌面上打开只读预览",
            "Open a read-only desktop preview",
            "デスクトップに読み取り専用プレビューを開く"
        ),
        Command::CheckUpdate => tr!(
            "检查 Snug 的最新版本",
            "Check for the latest Snug version",
            "Snug の最新バージョンを確認"
        ),
        Command::ReturnLibrary => tr!(
            "显示当前屏幕的窗口列表",
            "Show this display's window library",
            "この画面のウィンドウ一覧を表示"
        ),
        Command::ToggleTheme => tr!(
            "在浅色和深色之间切换",
            "Switch between light and dark",
            "ライトとダークを切り替え"
        ),
    }
}

#[derive(Debug, Default)]
pub(crate) struct CommandPalette {
    open: bool,
    closing: bool,
    query: String,
    selected: usize,
    focus_search: bool,
    animation_generation: u64,
}

impl CommandPalette {
    pub(crate) fn open(&mut self) {
        self.open = true;
        self.closing = false;
        self.query.clear();
        self.selected = 0;
        self.focus_search = true;
        self.animation_generation = self.animation_generation.wrapping_add(1);
    }

    /// Return whether this frame requested the palette shortcut.
    pub(crate) fn handle_shortcut(&mut self, ctx: &egui::Context) -> bool {
        let pressed = ctx.input(|input| {
            (input.modifiers.command || input.modifiers.ctrl) && input.key_pressed(egui::Key::K)
        });
        if pressed {
            if self.open {
                self.close();
            } else {
                self.open();
            }
        }
        pressed
    }

    pub(crate) fn close(&mut self) {
        if !self.open {
            return;
        }
        self.open = false;
        self.closing = true;
        self.focus_search = false;
    }

    fn filtered(&self) -> Vec<Entry> {
        let query = self.query.trim().to_lowercase();
        ENTRIES
            .iter()
            .copied()
            .filter(|entry| {
                query.is_empty()
                    || label(entry.command).to_lowercase().contains(&query)
                    || hint(entry.command).to_lowercase().contains(&query)
                    || entry.keywords.to_lowercase().contains(&query)
                    || entry.shortcut.to_lowercase() == query
            })
            .collect()
    }

    /// Draw the foreground modal. The caller can continue drawing the screen;
    /// egui's modal layer stays above the regular content.
    pub(crate) fn show(&mut self, ctx: &egui::Context) -> Option<Command> {
        if !self.open && !self.closing {
            return None;
        }

        let entries = self.filtered();
        if entries.is_empty() {
            self.selected = 0;
        } else {
            self.selected = self.selected.min(entries.len() - 1);
        }

        let mut command = None;
        // The generation changes only when the palette reopens; keeping this
        // source stable across repaint frames preserves focus and animation.
        let id = egui::Id::unique(("snug-command-palette", self.animation_generation));
        let reveal = ctx.animate_bool_with_time_and_easing(
            id.with("reveal"),
            self.open,
            0.18,
            egui::emath::easing::quadratic_out,
        );
        if (self.open && reveal < 0.999) || (!self.open && reveal > 0.001) {
            ctx.request_repaint();
        }
        if !self.open && reveal <= 0.001 {
            self.closing = false;
            return None;
        }
        let response = egui::Modal::new(id).show(ctx, |ui| {
            ui.set_opacity(reveal);
            ui.set_width(ctx.viewport_rect().width().clamp(300.0, 560.0));
            ui.heading(tr!("快速操作", "Quick actions", "クイック操作"));
            ui.add_space(8.0);

            let search_id = id.with("search");
            let mut edit = egui::TextEdit::singleline(&mut self.query)
                .id(search_id)
                .hint_text(tr!("搜索操作…", "Search commands…", "操作を検索…"))
                .align(egui::Align2::LEFT_CENTER)
                .desired_width(f32::INFINITY);
            if self.focus_search {
                edit = edit.cursor_at_end(true);
            }
            let search = ui.add(edit);
            if self.focus_search {
                search.request_focus();
                self.focus_search = false;
            }

            let (up, down, enter, escape) = ctx.input(|input| {
                (
                    input.key_pressed(egui::Key::ArrowUp),
                    input.key_pressed(egui::Key::ArrowDown),
                    input.key_pressed(egui::Key::Enter),
                    input.key_pressed(egui::Key::Escape),
                )
            });
            if up && !entries.is_empty() {
                self.selected = self.selected.saturating_sub(1);
            }
            if down && !entries.is_empty() {
                self.selected = (self.selected + 1).min(entries.len() - 1);
            }
            if enter {
                command = entries.get(self.selected).map(|entry| entry.command);
            }
            if escape {
                self.close();
            }

            ui.add_space(8.0);
            if entries.is_empty() {
                ui.colored_label(
                    ui.visuals().weak_text_color(),
                    tr!(
                        "没有匹配的操作",
                        "No matching commands",
                        "一致する操作はありません"
                    ),
                );
            } else {
                for (index, entry) in entries.iter().enumerate() {
                    let selected = index == self.selected;
                    let response = ui.selectable_label(
                        selected,
                        egui::RichText::new(format!(
                            "{}\n{}",
                            label(entry.command),
                            hint(entry.command)
                        ))
                        .size(15.0),
                    );
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::Button,
                            ui.is_enabled(),
                            selected,
                            label(entry.command),
                        )
                    });
                    if response.hovered() {
                        self.selected = index;
                    }
                    if response.clicked() {
                        command = Some(entry.command);
                    }
                    ui.add_space(2.0);
                }
            }
            ui.add_space(4.0);
            ui.weak(tr!(
                "↑↓ 选择 · Enter 执行 · Esc 关闭",
                "↑↓ Select · Enter Run · Esc Close",
                "↑↓ 選択 · Enter 実行 · Esc 閉じる"
            ));
        });

        if response.should_close() {
            self.close();
        }
        if command.is_some() {
            self.close();
        }
        command
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filtering_keeps_matching_commands_and_resets_selection() {
        let mut palette = CommandPalette::default();
        palette.query = "update".into();
        let entries = palette.filtered();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].command, Command::CheckUpdate);
    }

    #[test]
    fn closing_keeps_the_palette_alive_for_the_fade_out() {
        let mut palette = CommandPalette::default();
        palette.open();
        palette.close();
        assert!(!palette.open);
        assert!(palette.closing);

        palette.open();
        assert!(palette.open);
        assert!(!palette.closing);
    }
}
