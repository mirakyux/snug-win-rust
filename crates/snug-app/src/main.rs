//! snug —— SnugWin 的 Rust 重写（托盘程序 + 手机屏界面）。
//!
//! 阶段：核心逻辑层与虚拟屏管道已移植；显示配置、搬窗、钩子等平台层由 `snug-win` 逐步补齐。
//! 屏幕按用户指定的分辨率工作；旧机型资料只用于读取和迁移历史配置。

#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod bubble;
mod controller;
mod sunlogin_session;
mod desktop_settings;
mod display_layout;
mod driver;
mod embedded_fonts;
mod library;
mod computer_library;
mod logging;
mod mobile_library;
mod privileged;
mod primary_session;
mod projection;
mod remote_check;
mod rustdesk_session;
mod settings;
mod theme;
mod shots;
mod tray;
mod ui;

use std::fs::File;

use eframe::egui;
use snug_core::{AppConfig, Paths};
#[cfg(test)]
use snug_core::PhoneCatalog;

fn main() -> eframe::Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.first().is_some_and(|arg| matches!(arg.as_str(), "--check-remote" | "--dump-remote")) {
        std::process::exit(remote_check::run(&arguments));
    }
    let preview_settings = arguments.iter().find_map(|argument| phone_settings_preview(argument));
    let preview_all = arguments.iter().any(|argument| argument == "--preview-all");
    let preview_pins = arguments.iter().any(|argument| argument == "--preview-pins");
    let preview_desktop_settings = arguments.iter().any(|argument| argument == "--preview-desktop-settings");
    let preview_search = arguments
        .iter()
        .find_map(|argument| argument.strip_prefix("--preview-search="))
        .map(str::to_owned);
    let preview_output = arguments
        .iter()
        .find_map(|argument| argument.strip_prefix("--preview-output="))
        .map(std::path::PathBuf::from);
    let phone_preview_requested = preview_settings.is_some()
        || preview_all
        || preview_pins
        || preview_search.is_some()
        || preview_output.is_some()
        || arguments.iter().any(|argument| argument == "--preview");
    let preview_requested = phone_preview_requested || preview_desktop_settings;
    let start_minimized = has_minimized_flag(arguments.iter().cloned());
    let update_mode = arguments.as_slice() == [snug_win::apps::UPDATE_MODE_ARG];
    let isolated = std::env::var_os("SNUGWIN_HOME").is_some();
    match privileged::dispatch(&arguments) {
        Ok(true) => return Ok(()),
        Ok(false) => {}
        Err(error) => {
            if !privileged::is_background_request(&arguments) {
                snug_win::elevation::show_error_dialog(&error.to_string());
            }
            return Err(eframe::Error::AppCreation(Box::new(error)));
        }
    }
    if let Some(index) = arguments.iter().position(|arg| arg == "--wait-for-parent") {
        let wait = arguments.get(index + 1).and_then(|arg| arg.parse().ok())
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "缺少先前实例的进程号"))
            .and_then(snug_win::elevation::wait_for_same_executable_process);
        if let Err(error) = wait {
            snug_win::elevation::show_error_dialog(&error.to_string());
            return Err(eframe::Error::AppCreation(Box::new(error)));
        }
    }
    let elevated = snug_win::elevation::try_is_elevated()
        .map_err(|error| eframe::Error::AppCreation(Box::new(error)))?;
    match startup_permission(elevated, start_minimized, preview_requested || isolated, update_mode) {
        StartupPermission::Elevate => {
            match snug_win::restart_elevated(&arguments) {
                Ok(()) => return Ok(()),
                Err(error) if (error.code().0 as u32 & 0xffff) == 5 => return Ok(()),
                Err(error) => {
                    snug_win::elevation::show_error_dialog(&format!("无法以管理员身份启动 Snug：{error}"));
                    return Err(eframe::Error::AppCreation(Box::new(error)));
                }
            }
        }
        StartupPermission::RejectElevatedUpdate => {
            snug_win::elevation::show_error_dialog("请从普通权限的桌面打开更新模式。");
            return Ok(());
        }
        StartupPermission::SkipOrdinaryBackground => return Ok(()),
        StartupPermission::Continue => {}
    }
    let paths = Paths::default();
    if let Err(err) = paths.ensure_dirs() {
        snug_win::elevation::show_error_dialog(&format!(
            "无法创建数据目录 {}：{err}",
            paths.data_dir().display(),
        ));
    }
    logging::init(paths.log_directory());
    // 崩溃要留痕：GUI 进程没有控制台，默认的 panic 输出会直接丢掉。
    std::panic::set_hook(Box::new(|info| {
        crate::error!("未捕获的 panic：{info}");
    }));
    // 平台层（snug-win）是库，没有日志后端：不接这一行，它的告警只会进 stderr，
    // 而 GUI 程序没有控制台，等于把这些告警丢掉。
    snug_win::set_warn_sink(|message| crate::warn!("{message}"));
    // 信息通道同理：平台层的成功路径（如"已按归属记录清理残留手机屏"）也要进日志。
    snug_win::set_info_sink(|message| crate::info!("{message}"));
    crate::info!("SnugWin (Rust) 启动 v{}", snug_core::version::APP_VERSION);
    crate::info!("进程权限：{}", if elevated { "管理员" } else { "普通用户" });

    let _instance_guard = match acquire_single_instance(&paths, update_mode) {
        Some(guard) => guard,
        None => {
            crate::warn!("已有实例在运行，本次退出");
            logging::shutdown();
            return Ok(());
        }
    };

    // The GUI thread uses Shell COM for icons. Each successful STA request owns one reference.
    let com_owned = snug_win::init_sta();
    if !com_owned {
        crate::warn!("无法在主线程初始化 STA，部分应用图标可能不可用");
    }

    // Global startup tasks must not be rewritten by an isolated test instance.
    if elevated && !isolated && !start_minimized && !preview_requested && !update_mode
        && let Err(error) = std::thread::Builder::new()
            .name("snug-startup-refresh".into())
            .spawn(|| {
                if snug_win::StartupService::for_current_exe().refresh_path_if_enabled() {
                    crate::info!("已同步登录自启的管理员副本");
                }
            })
    {
        crate::warn!("无法启动开机任务迁移检查：{error}");
    }

    // `--minimized` 是开机自启那条计划任务的参数（C# `StartupTaskDefinition.MinimizedArg`）。
    // 以前这个参数没人解析，等于自启和手动启动长得一样；现在它决定"要不要闪一次窗"。
    crate::info!(
        "启动形态：{}",
        if start_minimized {
            "开机自启（--minimized，不闪窗、不抢焦点）"
        } else {
            "手动启动"
        }
    );

    crate::debug!("数据目录 {}", paths.data_dir().display());

    let mut config = load_config(&paths);
    if arguments.iter().any(|arg| arg == "--uu-super-screen") {
        config.use_uu_super_screen = true;
        config.windows_primary_screen = None;
    }
    let needs_snug_driver = !config.use_uu_super_screen;
    let screen = config.primary_touch_screen()
        .or_else(|| config.effective_screens().into_iter().next())
        .unwrap_or_default();
    let fit = snug_core::ScreenPlan::fit_of(&screen);
    let (pixel_width, pixel_height) = fit.pixel_size(fit.base_width());
    crate::info!(
        "配置：手机屏={:?} 手势={} 分辨率={}×{}",
        config.phone_screen_mode(),
        config.gestures,
        pixel_width,
        pixel_height
    );

    let pipe_ready = needs_snug_driver && snug_win::vdd::is_driver_pipe_available(snug_win::vdd::DEFAULT_PIPE_NAME);
    if needs_snug_driver {
        crate::info!("虚拟屏驱动管道：{}", if pipe_ready { "就绪" } else { "未检测到" });
    } else {
        crate::info!("屏幕来源：复用现有 UU 超级屏");
    }

    let logical = fit.size(fit.base_width());

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(ui::WINDOW_TITLE)
        .with_decorations(false)
        // 不进任务栏：手机屏界面不是"应用程序窗口"，和 C# 的 HomeBar/PhoneHome 一样。
        .with_taskbar(false)
        .with_inner_size([logical.width as f32, logical.height as f32])
        .with_min_inner_size([540.0, 800.0]);
    if !update_mode {
        // The root belongs to the remote screen. Its first native frame must wait
        // off the desktop until the target or an explicit preview is positioned.
        viewport = viewport.with_position([-30_000.0, -30_000.0]).with_active(false);
    }

    let options = eframe::NativeOptions {
        viewport,
        persist_window: false,
        // Decouple both windows from the display's next vblank, including an off-screen root.
        vsync: false,
        ..Default::default()
    };

    let result = eframe::run_native(
        "Snug",
        options,
        Box::new(move |cc| {
            install_fonts(&cc.egui_ctx)?;
            let repaint_ctx = cc.egui_ctx.clone();
            // 托盘、退出请求和搬窗仍由主线程处理。egui 会合并未消费的重绘请求，
            // 心跳因此还向本进程窗口异步投递原生重绘，避免撤屏后一直等不到下一帧。
            let ui_heartbeat = ui::UiHeartbeat::start(cc.egui_ctx.clone())?;
            let controller = controller::Controller::start(
                &config,
                &paths,
                (!preview_requested || update_mode) && needs_snug_driver,
                !preview_requested && !update_mode,
                move || repaint_ctx.request_repaint(),
                |line: &str| crate::info!("desk: {line}"),
            )?;
            crate::info!("控制器已启动");
            let display_layout = display_layout::DisplayLayout::start(
                controller.display_service(), cc.egui_ctx.clone(),
            )?;
            let mut app = ui::PhoneHomeApp::new(
                config,
                paths.clone(),
                pipe_ready,
                controller,
                ui_heartbeat,
                display_layout,
                update_mode,
            );
            if !preview_requested && !update_mode {
                if needs_snug_driver {
                    app.prepare_driver_at_startup(&cc.egui_ctx, elevated && !start_minimized && !isolated);
                }
                app.check_for_updates_at_startup();
            }
            if update_mode {
                app.open_update_settings();
            }
            if phone_preview_requested {
                app.open_preview(&cc.egui_ctx);
                app.set_preview_library(preview_all, preview_search, preview_pins);
            }
            if let Some(tab) = preview_settings {
                app.settings.select_tab(tab);
                app.settings.open();
            }
            if preview_desktop_settings {
                app.open_desktop_settings(settings::SettingsTab::Home);
            }
            if let Some(path) = preview_output {
                app.capture_preview_to(path);
            }
            Ok(Box::new(app))
        }),
    );

    if let Err(err) = &result {
        crate::error!("界面异常退出：{err}");
        snug_win::elevation::show_error_dialog(&format!("Snug 无法正常启动或运行：\n{err}\n\n请查看日志了解详情。"));
    } else {
        crate::info!("事件循环已退出");
    }
    if com_owned {
        snug_win::uninit_com();
    }
    logging::shutdown();
    result
}

fn phone_settings_preview(argument: &str) -> Option<settings::SettingsTab> {
    let tab = match argument {
        "--preview-settings" => "",
        other => other.strip_prefix("--preview-settings=")?,
    };
    Some(match tab {
        "general" => settings::SettingsTab::Home,
        "interaction" => settings::SettingsTab::Gestures,
        "diagnostics" => settings::SettingsTab::Diagnostics,
        _ => settings::SettingsTab::Screens,
    })
}

fn load_config(paths: &Paths) -> AppConfig {
    let file = paths.config_file();
    match std::fs::read_to_string(&file) {
        Ok(json) => {
            let cfg = AppConfig::from_json_or_default(&json);
            crate::info!("已读取配置 {}", file.display());
            cfg
        }
        Err(_) => {
            crate::info!("首次运行：使用默认配置");
            AppConfig::default()
        }
    }
}

#[cfg(test)]
fn load_catalog_from(external: Option<&std::path::Path>) -> Option<PhoneCatalog> {
    if let Some(path) = external.filter(|path| path.exists()) {
        match PhoneCatalog::load_from_file(path) {
            Ok(catalog) => {
                crate::info!(
                    "外部机型库已加载：{} 个品牌 / {} 款机型",
                    catalog.brands.len(),
                    catalog.models().count()
                );
                return Some(catalog);
            }
            Err(err) => crate::warn!("机型库读取失败 {}：{err}，改用内置库", path.display()),
        }
    }

    match PhoneCatalog::from_json(include_str!("../../../assets/phone-models.json")) {
        Ok(catalog) => {
            crate::info!(
                "内置机型库已加载：{} 个品牌 / {} 款机型",
                catalog.brands.len(),
                catalog.models().count()
            );
            Some(catalog)
        }
        Err(err) => {
            crate::warn!("内置机型库读取失败：{err}");
            None
        }
    }
}

/// 恢复原版 egui 字体后备，再优先选用系统中文字体（如果可用）。
fn install_fonts(ctx: &egui::Context) -> std::io::Result<()> {
    ctx.on_end_pass("snug-viewport-font-atlas", std::sync::Arc::new(embedded_fonts::sync_viewport_font_atlas));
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
        let fonts = embedded_fonts::definitions(Some(bytes))?;
        ctx.set_fonts(fonts);
        crate::info!("已加载中文字体：{path}");
        return Ok(());
    }
    crate::warn!("没有找到可用的中文字体，界面中文可能显示为方块");
    // Keep bundled Latin and symbol fallback available without OS fonts.
    ctx.set_fonts(embedded_fonts::definitions(None)?);
    Ok(())
}

/// 单实例：持有数据目录下的锁文件句柄。
fn acquire_single_instance(paths: &Paths, wait_for_update_handoff: bool) -> Option<File> {
    let lock_path = paths.data_dir().join("snug.lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .ok()?;
    let started = std::time::Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Some(file),
            Err(std::fs::TryLockError::WouldBlock)
                if wait_for_update_handoff
                    && started.elapsed() < std::time::Duration::from_secs(20) =>
            {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(_) => return None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum StartupPermission {
    Continue,
    Elevate,
    SkipOrdinaryBackground,
    RejectElevatedUpdate,
}

fn startup_permission(
    elevated: bool,
    minimized: bool,
    preview_or_isolated: bool,
    update: bool,
) -> StartupPermission {
    if elevated && update {
        StartupPermission::RejectElevatedUpdate
    } else if elevated || preview_or_isolated || update {
        StartupPermission::Continue
    } else if minimized {
        // A legacy standard-permission logon task must neither prompt nor occupy the GUI lock.
        StartupPermission::SkipOrdinaryBackground
    } else {
        StartupPermission::Elevate
    }
}
/// 命令行里有没有 `--minimized`。
///
/// C# 用 `StringComparison.OrdinalIgnoreCase` 比，这里也一样：计划任务里写的是小写，
/// 但有人手动拼 `--MINIMIZED` 也应当认。
fn has_minimized_flag(args: impl IntoIterator<Item = String>) -> bool {
    args.into_iter().any(|arg| arg.eq_ignore_ascii_case("--minimized"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn mobile_settings_preview_flags_do_not_select_the_desktop_window() {
        use crate::settings::SettingsTab;
        assert_eq!(super::phone_settings_preview("--preview-settings"), Some(SettingsTab::Screens));
        assert_eq!(super::phone_settings_preview("--preview-settings=general"), Some(SettingsTab::Home));
        assert_eq!(super::phone_settings_preview("--preview"), None);
        assert_eq!(super::phone_settings_preview("--preview-desktop-settings"), None);
    }
    use super::{has_minimized_flag, load_catalog_from};

    #[test]
    fn manual_launch_requests_elevation_but_login_preview_and_update_do_not() {
        use super::{StartupPermission::*, startup_permission};
        assert_eq!(startup_permission(false, false, false, false), Elevate);
        assert_eq!(startup_permission(true, false, false, false), Continue);
        assert_eq!(startup_permission(false, true, false, false), SkipOrdinaryBackground);
        assert_eq!(startup_permission(true, true, false, false), Continue);
        assert_eq!(startup_permission(false, false, true, false), Continue);
        assert_eq!(startup_permission(false, false, false, true), Continue);
        assert_eq!(startup_permission(true, false, false, true), RejectElevatedUpdate);
    }

    struct CatalogDirectory(std::path::PathBuf);

    impl CatalogDirectory {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "snug-catalog-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            ));
            std::fs::create_dir(&path).expect("isolated catalog directory");
            Self(path)
        }

        fn file(&self) -> std::path::PathBuf {
            self.0.join("phone-models.json")
        }
    }

    impl Drop for CatalogDirectory {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(self.file());
            let _ = std::fs::remove_dir(&self.0);
        }
    }

    #[test]
    fn catalog_embedded_is_available_without_external_files() {
        let directory = CatalogDirectory::new();
        let missing = directory.file();
        assert!(!missing.exists());
        for catalog in [load_catalog_from(None), load_catalog_from(Some(&missing))] {
            let catalog = catalog.expect("embedded catalog requires no runtime source path");
            assert_eq!(catalog.models().count(), 853);
            for kind in [
                snug_core::phone_models::DeviceKind::Phone,
                snug_core::phone_models::DeviceKind::Tablet,
                snug_core::phone_models::DeviceKind::Computer,
            ] {
                assert!(catalog.models().any(|model| model.kind == kind));
            }
        }
        assert!(std::fs::read_dir(&directory.0).expect("empty directory").next().is_none());
    }

    #[test]
    fn catalog_external_file_overrides_the_embedded_catalog() {
        let directory = CatalogDirectory::new();
        let path = directory.file();
        let json = r#"{"brands":[{"name":"Custom","models":[{"name":"Test phone","screen":[1080,1920]}]}]}"#;
        std::fs::write(&path, json).expect("external override");

        let catalog = load_catalog_from(Some(&path)).expect("external catalog");

        assert_eq!(catalog.models().count(), 1);
        assert!(catalog.find_model("Custom Test phone").is_some());
        assert_eq!(std::fs::read_to_string(path).expect("unchanged override"), json);
    }

    #[test]
    fn catalog_invalid_external_file_falls_back_to_embedded_catalog() {
        let directory = CatalogDirectory::new();
        let path = directory.file();
        for invalid in ["not JSON", "{}"] {
            std::fs::write(&path, invalid).expect("invalid external override");

            let catalog = load_catalog_from(Some(&path)).expect("embedded fallback");

            assert_eq!(catalog.models().count(), 853);
            assert_eq!(std::fs::read_to_string(&path).expect("unchanged override"), invalid);
        }
    }

    #[test]
    fn minimized_flag_is_recognized_regardless_of_case() {
        assert!(has_minimized_flag(["--minimized".to_string()]));
        assert!(has_minimized_flag(["--MINIMIZED".to_string()]));
        assert!(has_minimized_flag(["--Minimized".to_string()]));
    }

    #[test]
    fn minimized_flag_needs_other_args_to_be_ignored() {
        assert!(!has_minimized_flag(Vec::new()));
        assert!(!has_minimized_flag(["--other".to_string(), "minimized".to_string()]));
        assert!(has_minimized_flag([
            "--other".to_string(),
            "--minimized".to_string()
        ]));
    }
}
