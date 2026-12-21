//! Windows 平台层。
//!
//! 显示、窗口、输入和远控探测分别归入对应模块；通用日志、主题和进程快照
//! 由私有模块提供。核心模块与 C# 版 `SnugWin.Windows` 的对应关系：
//!
//! | 本 crate 模块 | 对应 C# 类 | 主要 Win32 面 |
//! |---|---|---|
//! | `vdd` | `VirtualDisplayIpcClient` | 命名管道 `\\.\pipe\virtualdisplaydriver` |
//! | `display` | `DisplayConfigService` / `PhoneDisplayService` | `QueryDisplayConfig` / `SetDisplayConfig` / `ChangeDisplaySettingsEx` |
//! | `window` | `WindowService` | `EnumWindows` / `SetWindowPos` / `DwmGetWindowAttribute` |
//! | `touch` | `TouchHookService` | `SetWindowsHookExW(WH_MOUSE_LL)` + `SendInput` 重放 |
//! | `uia` | `UiaHelper` | UI Automation COM 接口 |
//! | `apps` | `AppService` | `IShellItemImageFactory` / `shell:AppsFolder` |
//! | `screenshot` | `ScreenshotService` | `PrintWindow` / `BitBlt` |
//! | `uu` | `UUSensor` | 覆盖窗口、UIA 控制端表、TCP peer、GameViewerServer 日志 |

pub mod apps;
pub mod asklink;
pub mod ccd_plan;
pub mod com;
pub mod compression;
pub mod crossdesk;
pub mod display;
pub mod display_diagnostics;
pub mod driver_events;
pub mod driver_health;
pub mod elevation;
mod logging;
pub mod placement;
mod process;
mod remote_host;
pub mod rustdesk;
pub mod screenshot;
pub mod selection_action;
pub mod startup;
pub mod sunlogin;
pub mod todesk;
pub mod system_paths;
mod theme;
pub mod touch;
pub mod uia;
pub mod update;
pub mod uu;
pub mod vdd;
pub mod vdd_broker;
pub mod vdd_task;
mod wide;
pub mod window;

pub use apps::WinApps;
pub use com::{init_sta, uninit as uninit_com};
pub use display::{AdapterLuid, MonitorSnapshot, WinDisplay, WinPhoneDisplays};
pub use elevation::{is_elevated, restart_elevated};
pub use placement::{PlacementRequest, apply as apply_placement, matches as placement_matches};
pub use screenshot::{WinScreens, WinScreenshot};
pub use selection_action::{WinKeyboard, WinSelectionActions};
pub use startup::{StartupError, StartupService};
pub use touch::{HookEngine, TouchHook, WinInput};
pub use uia::{Uia, UiaCloseButtons};
pub use update::{AppUpdateService, PreparedUpdate, UpdateCheckResult, UpdateError};
pub use uu::{UuProbe, UuSensor, UuSignalSet};
pub use vdd::{VddClient, VddError, VddMode, VddMonitor, VddProtocol};
pub use window::{WinDesktop, WinWindows, find_own_window, frame_of, request_own_window_redraw};

pub use logging::{info, set_info_sink, set_warn_sink, warn};
pub use theme::system_uses_light_theme;

/// Windows display language, independent of the user's regional number/date format.
pub fn system_language() -> snug_core::i18n::Language {
    let id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
    language_for_id(id)
}

fn language_for_id(id: u16) -> snug_core::i18n::Language {
    use snug_core::i18n::Language;
    // PRIMARYLANGID discards regional sublanguage bits.
    match id & 0x03ff {
        0x04 => Language::Chinese,
        0x11 => Language::Japanese,
        _ => Language::English,
    }
}

#[test]
fn windows_display_language_ignores_region_and_falls_back_to_english() {
    use snug_core::i18n::Language;
    assert_eq!(language_for_id(0x0804), Language::Chinese);
    assert_eq!(language_for_id(0x0404), Language::Chinese);
    assert_eq!(language_for_id(0x0411), Language::Japanese);
    assert_eq!(language_for_id(0x0809), Language::English);
    assert_eq!(language_for_id(0x040c), Language::English);
}

#[cfg(test)]
pub(crate) use logging::{test_infos, test_warnings};
