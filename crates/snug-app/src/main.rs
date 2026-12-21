//! snug —— SnugWin 的 Rust 重写（托盘程序 + 手机屏界面）。
//!
//! 此入口负责命令分发、权限检查、单实例和界面启动；平台副作用由 `snug-win` 实现。
//! 屏幕按用户指定的分辨率工作；旧机型资料只用于读取和迁移历史配置。

#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[macro_use(tr, trf)]
extern crate snug_core;

mod bubble;
mod controller;
mod desktop_settings;
mod display_layout;
mod driver;
mod embedded_fonts;
mod host_session;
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
mod startup;
mod tray;
mod ui;

use eframe::egui;
use snug_core::Paths;

fn main() -> eframe::Result<()> {
    let system_language = snug_win::system_language();
    snug_core::i18n::activate(snug_core::i18n::Language::System, system_language);
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.first().is_some_and(|arg| matches!(arg.as_str(), "--check-remote" | "--dump-remote")) {
        let config = startup::load_config(&Paths::default(), false);
        snug_core::i18n::activate(config.language, system_language);
        std::process::exit(remote_check::run(&arguments));
    }
    let preview_settings = arguments.iter().find_map(|argument| startup::phone_settings_preview(argument));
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
    let start_minimized = startup::has_minimized_flag(arguments.iter().cloned());
    let update_mode = arguments.as_slice() == [snug_win::apps::UPDATE_MODE_ARG];
    let launch_mode = if preview_requested {
        ui::LaunchMode::Preview
    } else if update_mode {
        ui::LaunchMode::Update
    } else {
        ui::LaunchMode::Normal
    };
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
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput,
                tr!("缺少先前实例的进程号", "Missing process ID for the previous instance.", "前のプロセスの ID が指定されていません。")))
            .and_then(snug_win::elevation::wait_for_same_executable_process);
        if let Err(error) = wait {
            snug_win::elevation::show_error_dialog(&error.to_string());
            return Err(eframe::Error::AppCreation(Box::new(error)));
        }
    }
    let elevated = snug_win::elevation::try_is_elevated()
        .map_err(|error| eframe::Error::AppCreation(Box::new(error)))?;
    match startup::startup_permission(elevated, start_minimized, preview_requested || isolated, update_mode) {
        startup::StartupPermission::Elevate => {
            match snug_win::restart_elevated(&arguments) {
                Ok(()) => return Ok(()),
                Err(error) if (error.code().0 as u32 & 0xffff) == 5 => return Ok(()),
                Err(error) => {
                    snug_win::elevation::show_error_dialog(&trf!("无法以管理员身份启动 Snug：{error}",
                        "Couldn't start Snug as administrator: {error}", "管理者として Snug を起動できませんでした：{error}"));
                    return Err(eframe::Error::AppCreation(Box::new(error)));
                }
            }
        }
        startup::StartupPermission::RejectElevatedUpdate => {
            snug_win::elevation::show_error_dialog(tr!("请从普通权限的桌面打开更新模式。",
                "Open the updater without administrator privileges.", "管理者権限を使わずに更新を開始してください。"));
            return Ok(());
        }
        startup::StartupPermission::SkipOrdinaryBackground => return Ok(()),
        startup::StartupPermission::Continue => {}
    }
    let paths = Paths::default();
    if let Err(err) = paths.ensure_dirs() {
        snug_win::elevation::show_error_dialog(&trf!(
            "无法创建数据目录 {}：{err}",
            "Couldn't create the data folder {}: {err}",
            "データフォルダー {} を作成できませんでした：{err}",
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

    let _instance_guard = match startup::acquire_single_instance(&paths, update_mode) {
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
    if elevated && !isolated && !start_minimized && launch_mode == ui::LaunchMode::Normal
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

    let mut config = startup::load_config(&paths, launch_mode == ui::LaunchMode::Normal);
    snug_core::i18n::activate(config.language, system_language);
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
        .with_title(ui::window_title())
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
        glow_options: eframe::egui_glow::GlowConfiguration { vsync: false, ..Default::default() },
        ..Default::default()
    };

    let result = eframe::run_native(
        "Snug",
        options,
        Box::new(move |cc| {
            if let Some(gl) = &cc.gl {
                use eframe::glow::{HasContext, RENDERER, VERSION};
                // eframe keeps the OpenGL context current on the app creation thread.
                let (renderer, version) = unsafe {
                    (gl.get_parameter_string(RENDERER), gl.get_parameter_string(VERSION))
                };
                crate::info!("界面渲染器 OpenGL {version}，{renderer}");
            }
            embedded_fonts::install(&cc.egui_ctx)?;
            let repaint_ctx = cc.egui_ctx.clone();
            // 托盘、退出请求和搬窗仍由主线程处理。egui 会合并未消费的重绘请求，
            // 心跳因此还向本进程窗口异步投递原生重绘，避免撤屏后一直等不到下一帧。
            let ui_heartbeat = ui::UiHeartbeat::start(cc.egui_ctx.clone())?;
            let controller = controller::Controller::start(
                &config,
                &paths,
                launch_mode,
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
                launch_mode,
            );
            if launch_mode == ui::LaunchMode::Normal {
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
        snug_win::elevation::show_error_dialog(&trf!(
            "Snug 无法正常启动或运行：\n{err}\n\n请查看日志了解详情。",
            "Snug couldn't run:\n{err}\n\nCheck the log for details.",
            "Snug を実行できませんでした：\n{err}\n\n詳しくはログをご確認ください。"));
    } else {
        crate::info!("事件循环已退出");
    }
    if com_owned {
        snug_win::uninit_com();
    }
    logging::shutdown();
    result
}
