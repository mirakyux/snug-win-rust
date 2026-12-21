//! 托盘图标，移植自 C# 版 `App.xaml.cs` 的 `NotifyIcon` 部分。
//!
//! 菜单提供桌面设置、虚拟屏投影、预览、驱动与日志和检查更新。重新进入手机屏只在
//! 会话允许恢复时启用。显示模式和退出也从这里操作。
//!
//! 双击托盘 = 打开设置（C# `_trayIcon.DoubleClick`）。
//! 图标随连接状态切换（沿用 C# 的两张 ICO，预先转成 32×32 RGBA）。
//!
//! 平台细节：`tray-icon` 在创建它的线程上建一个隐藏窗口，消息由 winit/eframe
//! 的消息泵分发，所以**必须在主线程创建**（和 C# 里 NotifyIcon 属于 UI 线程同理）。

use snug_core::PhoneScreenMode;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::settings::{PHONE_SCREEN_MODES, SettingsTab, phone_screen_mode_label};
use crate::controller::ReconnectTicket;

const ICON_SIZE: u32 = 32;
const ICON_BYTES: usize = (ICON_SIZE * ICON_SIZE * 4) as usize;
/// 静态空闲图标（未连接），由 tools/generate_tray_icons.ps1 生成。
const IDLE_ICON: &[u8; ICON_BYTES] = include_bytes!("../assets/snugwin-idle-32x32.rgba");
/// 已连接图标，与旧版运行时 ICO 解码及缩放后的像素逐字节一致。
const CONNECTED_ICON: &[u8; ICON_BYTES] = include_bytes!("../assets/snugwin-connected-32x32.rgba");

type MenuLabel = fn() -> &'static str;

fn display_policy() -> &'static str {
    tr!("屏幕显示策略", "Show displays", "画面の表示条件")
}

/// 托盘上的一次用户操作。副作用由调用方落地（和 `settings` 的动作队列同风格）。
#[derive(Debug, Clone, PartialEq)]
pub enum TrayCommand {
    /// 打开设置窗并切到指定页（C# 的 `ShowSettings(index)`）。
    OpenSettings(usize),
    RebuildSettings,
    OpenProjection,
    /// 桌面预览手机界面（C# `OpenPhonePreview`）。
    OpenPreview,
    /// 重新进入手机屏：撤销"收起"（C# `ReenterScreen`）。
    Reenter,
    EndInterruptedRemote(ReconnectTicket),
    ClearPrimary(String),
    /// 选择手机屏的显示模式。
    SetPhoneScreenMode(PhoneScreenMode),
    /// 退出（先还原窗口）。
    Quit,
}

impl TrayCommand {
    pub(crate) fn available_in_preview(&self) -> bool {
        matches!(self, Self::OpenSettings(0) | Self::RebuildSettings | Self::OpenPreview | Self::Quit)
    }
}

/// 托盘本体。`None` 的语义是"这台机器没有托盘可用"，调用方如实降级即可。
pub struct Tray {
    _icon: TrayIcon,
    status_item: MenuItem,
    labels: Vec<(MenuItem, MenuLabel)>,
    modes: Submenu,
    mode_items: [(PhoneScreenMode, CheckMenuItem); 3],
    reentry_item: MenuItem,
    end_remote_item: MenuItem,
    reconnect_ticket: Option<ReconnectTicket>,
    clear_primary_item: MenuItem,
    primary_screen: Option<String>,
    settings_id: MenuId,
    rebuild_settings: MenuItem,
    update_id: MenuId,
    diagnostics_id: MenuId,
    projection_id: MenuId,
    preview_id: MenuId,
    reentry_id: MenuId,
    quit_id: MenuId,
    connected: bool,
    last_summary: String,
}

impl Tray {
    /// 建托盘。找不到 shell（如某些会话/服务环境）时返回 `None`，不 panic。
    pub fn new(connected: bool, mode: PhoneScreenMode, preview_only: bool) -> Option<Self> {
        let status = if preview_only {
            tr!("状态：只读预览", "Status: Read-only preview", "状態：読み取り専用プレビュー")
        } else {
            tr!("状态：初始化中", "Status: Starting…", "状態：起動中")
        };
        let status_item = MenuItem::new(status, false, None);
        // Keep native menu IDs, enabled state and pending commands across language changes.
        let mut labels = Vec::new();
        let mut item = |label: MenuLabel, enabled| {
            let item = MenuItem::new(label(), enabled, None);
            labels.push((item.clone(), label));
            item
        };
        let settings = item(|| tr!("打开桌面设置...", "Desktop settings…", "デスクトップ設定…"), true);
        let preview = item(|| tr!("预览手机界面...", "Preview phone screen…", "スマホ画面をプレビュー…"), true);
        let update = item(|| tr!("检查更新...", "Check for updates…", "更新を確認…"), true);
        let diagnostics = item(|| tr!("驱动与日志...", "Driver and logs…", "ドライバーとログ…"), true);
        let projection = item(|| tr!("虚拟屏投影...", "Project virtual display…", "仮想画面を投影…"), true);
        // C# 里这一项默认 `Visible = false`，只在"手机屏被收起且还在会话里"时出现。
        let reentry = item(|| tr!("重新进入手机屏", "Reopen phone screen", "スマホ画面を再表示"), false);
        let end_remote_item = item(|| tr!("立即结束本次远程", "End remote session now", "リモート接続を今すぐ終了"), false);
        let clear_primary_item = item(|| tr!("取消设为主屏", "Restore primary display", "メイン画面を元に戻す"), false);
        let mode_items = PHONE_SCREEN_MODES.map(|option| {
            let item = CheckMenuItem::new(
                phone_screen_mode_label(option),
                true,
                option == mode,
                None,
            );
            (option, item)
        });
        let modes = Submenu::new(display_policy(), true);
        for (_, item) in &mode_items {
            modes.append(item).ok()?;
        }
        let quit = if preview_only {
            item(|| tr!("退出预览", "Exit preview", "プレビューを終了"), true)
        } else {
            item(|| tr!("退出 SnugWin（先还原窗口）", "Restore windows and quit SnugWin", "ウィンドウを元に戻して SnugWin を終了"), true)
        };
        let rebuild_settings = item(|| tr!("重建设置窗口", "Recreate settings window", "設定ウィンドウを作り直す"), false);

        let menu = Menu::new();
        menu.append_items(&[
            &status_item,
            &PredefinedMenuItem::separator(),
            &settings,
            &rebuild_settings,
        ]).ok()?;
        if preview_only {
            menu.append(&preview).ok()?;
        } else {
            menu.append_items(&[
                &projection,
                &preview,
                &diagnostics,
                &update,
                &reentry,
                &end_remote_item,
                &clear_primary_item,
                &modes,
            ])
            .ok()?;
        }
        menu.append_items(&[&PredefinedMenuItem::separator(), &quit]).ok()?;

        let icon = load_icon(if connected { CONNECTED_ICON } else { IDLE_ICON })
            .or_else(|| load_icon(IDLE_ICON))?;

        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            // 这个初始值同时会成为 tray-icon 那个隐藏窗口的**窗口标题**，后续
            // `set_tooltip` 只改 szTip、不改标题。所以 UIA 里读到的是
            // "<初始值> <当前 szTip>" 两段（真机：`SnugWin - UU远程手机竖屏伴侣
            // SnugWin - 手机屏：关`）；鼠标悬停看到的是 szTip，是正确的。
            // crate 没有"改窗口标题"的接口，这里不折腾，保留产品名。
            .with_tooltip(if preview_only {
                tr!("SnugWin - 只读预览", "SnugWin - Read-only preview", "SnugWin - 読み取り専用プレビュー")
            } else {
                tr!("SnugWin - UU远程手机竖屏伴侣", "SnugWin - Phone display for UU Remote", "SnugWin - UU Remote 用スマホ画面")
            })
            .with_icon(icon)
            .build()
            .ok()?;

        Some(Self {
            _icon: tray,
            status_item,
            labels,
            modes,
            mode_items,
            reentry_id: reentry.id().clone(),
            reentry_item: reentry,
            end_remote_item,
            reconnect_ticket: None,
            clear_primary_item,
            primary_screen: None,
            settings_id: settings.id().clone(),
            rebuild_settings,
            preview_id: preview.id().clone(),
            update_id: update.id().clone(),
            diagnostics_id: diagnostics.id().clone(),
            projection_id: projection.id().clone(),
            quit_id: quit.id().clone(),
            connected,
            last_summary: String::new(),
        })
    }

    pub fn refresh_language(&self) {
        for (item, label) in &self.labels {
            item.set_text(label());
        }
        self.modes.set_text(display_policy());
        for (mode, item) in &self.mode_items {
            item.set_text(phone_screen_mode_label(*mode));
        }
    }

    /// 收一次托盘事件（每帧调）。菜单点击与双击都从这里出来。
    pub fn poll(&mut self) -> Vec<TrayCommand> {
        let mut out = Vec::new();
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if event.id == self.settings_id {
                out.push(TrayCommand::OpenSettings(0));
            } else if event.id == self.rebuild_settings.id() && self.rebuild_settings.is_enabled() {
                out.push(TrayCommand::RebuildSettings);
            } else if event.id == self.preview_id {
                out.push(TrayCommand::OpenPreview);
            } else if event.id == self.update_id {
                out.push(TrayCommand::OpenSettings(3));
            } else if event.id == self.diagnostics_id {
                out.push(TrayCommand::OpenSettings(SettingsTab::Diagnostics.index()));
            } else if event.id == self.projection_id {
                out.push(TrayCommand::OpenProjection);
            } else if event.id == self.reentry_id {
                if self.reentry_item.is_enabled() {
                    out.push(TrayCommand::Reenter);
                }
            } else if &event.id == self.clear_primary_item.id() {
                if let Some(id) = &self.primary_screen {
                    out.push(TrayCommand::ClearPrimary(id.clone()));
                }
            } else if event.id == self.quit_id {
                out.push(TrayCommand::Quit);
            } else if &event.id == self.end_remote_item.id() {
                if let Some(ticket) = self.reconnect_ticket {
                    out.push(TrayCommand::EndInterruptedRemote(ticket));
                }
            } else if let Some((mode, _)) = self
                .mode_items
                .iter()
                .find(|(_, item)| item.id() == &event.id)
            {
                out.push(TrayCommand::SetPhoneScreenMode(*mode));
            }
        }
        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            if matches!(event, TrayIconEvent::DoubleClick { ref id, button: tray_icon::MouseButton::Left, .. } if id == self._icon.id()) {
                out.push(TrayCommand::OpenSettings(0));
            }
        }
        out
    }

    /// 「重新进入手机屏」能不能点（C# `_reentryMenuItem.Visible` 的判定）。
    ///
    /// C# 隐藏它，这里禁用——理由见文件头注释。
    pub fn set_reenter_available(&mut self, available: bool) {
        if self.reentry_item.is_enabled() != available {
            self.reentry_item.set_enabled(available);
        }
    }

    pub fn set_settings_open(&self, open: bool) {
        if self.rebuild_settings.is_enabled() != open {
            self.rebuild_settings.set_enabled(open);
        }
    }

    pub(crate) fn set_reconnect_ticket(&mut self, ticket: Option<ReconnectTicket>) {
        if self.reconnect_ticket.is_some() != ticket.is_some() {
            self.end_remote_item.set_enabled(ticket.is_some());
        }
        self.reconnect_ticket = ticket;
    }

    pub(crate) fn set_primary_screen(&mut self, id: Option<&str>) {
        if self.primary_screen.as_deref() != id {
            self.clear_primary_item.set_enabled(id.is_some());
            self.primary_screen = id.map(str::to_owned);
        }
    }

    /// 刷新状态行、提示文字与图标（对应 C# `RefreshTray`）。
    pub fn set_status(&mut self, summary: &str, connected: bool) {
        let text = trf!("状态：{summary}", "Status: {summary}", "状態：{summary}");
        if text != self.status_item.text() {
            self.status_item.set_text(&text);
        }
        if summary != self.last_summary {
            // C#：`_trayIcon.Text = $"SnugWin - {summary}"`（Windows 限制 127 字符）。
            let tip = format!("SnugWin - {summary}");
            let tip: String = tip.chars().take(127).collect();
            let _ = self._icon.set_tooltip(Some(&tip));
            self.last_summary = summary.to_string();
        }
        if connected != self.connected {
            if let Some(icon) = load_icon(if connected { CONNECTED_ICON } else { IDLE_ICON }) {
                let _ = self._icon.set_icon(Some(icon));
                self.connected = connected;
            }
        }
    }

    /// 以已应用的配置为准，三个模式中只勾选当前一项。
    pub fn set_phone_screen_mode(&self, mode: PhoneScreenMode) {
        for (option, item) in &self.mode_items {
            let checked = *option == mode;
            if item.is_checked() != checked {
                item.set_checked(checked);
            }
        }
    }
}

/// 直接使用预生成的托盘 RGBA，不在运行时解码 ICO 或缩放。
///
/// Windows 托盘实际显示 16/20/24/32 像素那几帧，这里统一使用 32×32：
/// 直接送 256×256 会让部分 shell 缩放发糊。
fn load_icon(bytes: &[u8]) -> Option<Icon> {
    Icon::from_rgba(bytes.to_vec(), ICON_SIZE, ICON_SIZE).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a Windows desktop with a notification area"]
    fn live_menu_switches_language_without_losing_commands_or_display_mode() {
        use snug_core::i18n::{Language, with_language};
        let mut tray = Tray::new(false, PhoneScreenMode::Always, false).unwrap();
        let settings = tray.settings_id.clone();
        tray.set_settings_open(true);
        for (language, label, policy, status) in [
            (Language::English, "Desktop settings…", "Show displays", "Status: Display off"),
            (Language::Japanese, "デスクトップ設定…", "画面の表示条件", "状態：画面オフ"),
            (Language::Chinese, "打开桌面设置...", "屏幕显示策略", "状态：屏幕已关闭"),
        ] {
            with_language(language, || {
                tray.refresh_language();
                tray.set_status(tr!("屏幕已关闭", "Display off", "画面オフ"), false);
                let (item, _) = tray.labels.iter().find(|(item, _)| item.id() == &settings).unwrap();
                assert_eq!(item.text(), label);
                assert_eq!(tray.modes.text(), policy);
                assert_eq!(tray.status_item.text(), status);
                assert!(tray.rebuild_settings.is_enabled());
                for (mode, item) in &tray.mode_items {
                    assert_eq!(item.text(), phone_screen_mode_label(*mode));
                    assert_eq!(item.is_checked(), *mode == PhoneScreenMode::Always);
                }
            });
        }
    }

    #[test]
    fn preview_tray_only_opens_read_only_windows_or_quits() {
        assert!(TrayCommand::OpenSettings(0).available_in_preview());
        assert!(TrayCommand::RebuildSettings.available_in_preview());
        assert!(TrayCommand::OpenPreview.available_in_preview());
        assert!(TrayCommand::Quit.available_in_preview());
        assert!(!TrayCommand::OpenSettings(3).available_in_preview());
        assert!(!TrayCommand::OpenProjection.available_in_preview());
        assert!(!TrayCommand::Reenter.available_in_preview());
        assert!(!TrayCommand::ClearPrimary("phone".into()).available_in_preview());
        assert!(!TrayCommand::SetPhoneScreenMode(PhoneScreenMode::Always).available_in_preview());
    }

    #[test]
    fn both_bundled_icons_load_at_32_pixels() {
        for (name, bytes) in [("idle", IDLE_ICON), ("connected", CONNECTED_ICON)] {
            assert_eq!(bytes.len(), 32 * 32 * 4, "{name} 像素数不匹配");
            assert!(load_icon(bytes).is_some(), "{name} 送不进 tray-icon");
        }
    }

    #[test]
    fn bundled_icons_keep_the_legacy_decoded_pixels() {
        // image 0.25.10（当前 Cargo.lock）ICO 解码 + Lanczos3 的完整 RGBA 真值。
        // tools/generate_tray_icons.ps1 -Check 还会逐字节对照原始 ICO 重算结果。
        for (name, bytes, expected) in [
            (
                "idle",
                IDLE_ICON,
                "A9DDFF8AF9FD7ADD6E390D28EE8196768B7C1D6367B0313C941E17B4CADD5770",
            ),
            (
                "connected",
                CONNECTED_ICON,
                "281C1C94B9EA8CA7FBA252956A519F4B8382860B468ED799E78D284EE5BEAFEF",
            ),
        ] {
            assert_eq!(
                snug_win::update::sha256_hex(bytes),
                expected,
                "{name} 像素改变"
            );
        }
    }

    #[test]
    fn tooltip_is_truncated_to_the_windows_limit() {
        // C# 用 NotifyIcon.Text，超过 127 字符会抛异常；这里截断而不是失败。
        let long = "状".repeat(200);
        let tip: String = format!("SnugWin - {long}").chars().take(127).collect();
        assert_eq!(tip.chars().count(), 127);
    }
}
