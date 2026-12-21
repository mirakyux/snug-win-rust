//! Checks, downloads and installs application updates from background tasks.

use super::PhoneHomeApp;

/// 后台检查更新的结果。
pub type UpdateCheckOutcome = Result<snug_win::UpdateCheckResult, snug_win::UpdateError>;

/// 下载线程发回的消息：先是一串进度，最后是结果。
#[derive(Debug)]
pub enum InstallOutcome {
    Progress(f64),
    Done(Result<snug_win::PreparedUpdate, snug_win::UpdateError>),
}

impl PhoneHomeApp {
    /// 后台查一次新版（C# `OnCheckUpdate`：`await _updates.CheckAsync()` 之后刷界面）。
    ///
    /// 默认检查 Rust 版的 GitHub Releases，定制构建可覆盖更新源。
    pub(crate) fn check_for_updates_at_startup(&mut self) {
        if self.config.auto_check_updates {
            self.start_update_check();
        }
    }

    pub(super) fn start_update_check(&mut self) {
        use crate::settings::UpdateUiState;

        if self.update_rx.is_some() || self.install_rx.is_some() {
            return;
        }
        let service =
            snug_win::update::AppUpdateService::new(snug_win::update::CurlHttpClient::default());
        if !service.is_configured() {
            crate::warn!("设置：更新检查不可用，构建时指定的发布仓库无效");
            self.settings
                .set_update_state(UpdateUiState::CheckFailed(tr!(
                    "未配置发布仓库",
                    "No release repository configured",
                    "リリース元が未設定です"
                ).into()));
            return;
        }

        crate::info!("设置：开始检查更新");
        self.settings.set_update_state(UpdateUiState::Checking);
        let (tx, rx) = std::sync::mpsc::channel();
        self.update_rx = Some(rx);
        if let Err(err) = std::thread::Builder::new()
            .name("snug-update-check".to_string())
            .spawn(move || {
                let _ = tx.send(service.check_for_update());
            })
        {
            self.update_rx = None;
            crate::warn!("设置：无法启动更新检查线程 {err}");
            self.settings
                .set_update_state(UpdateUiState::CheckFailed(err.to_string()));
        }
    }

    /// 每帧收一次后台检查的结果。
    pub(super) fn poll_update_check(&mut self) {
        use crate::settings::UpdateUiState;
        use std::sync::mpsc::TryRecvError;

        let Some(rx) = &self.update_rx else { return };
        let outcome = match rx.try_recv() {
            Ok(outcome) => outcome,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.update_rx = None;
                self.install_after_update_check = false;
                crate::warn!("设置：更新检查线程异常结束");
                self.settings
                    .set_update_state(UpdateUiState::CheckFailed(tr!(
                        "检查线程异常结束",
                        "The update check stopped unexpectedly",
                        "更新の確認が予期せず終了しました"
                    ).into()));
                return;
            }
        };
        self.update_rx = None;
        let install_after_check = std::mem::take(&mut self.install_after_update_check);

        match outcome {
            Ok(result) if result.has_update => {
                let downloadable = result.is_downloadable();
                crate::info!(
                    "设置：发现新版本 v{}（当前 v{}）",
                    result.latest_version,
                    result.current_version
                );
                self.settings.set_update_state(UpdateUiState::Available {
                    version: result.latest_version.clone(),
                    downloadable,
                });
                self.settings.set_release_notes(&result.release_notes);
                self.last_update = Some(result);
                if install_after_check && downloadable {
                    self.start_install_update();
                }
            }
            Ok(result) => {
                crate::info!("设置：已是最新版本 v{}", result.current_version);
                self.settings.set_update_state(UpdateUiState::UpToDate);
                self.last_update = None;
            }
            Err(err) => {
                crate::warn!("设置：检查更新失败 {err}");
                self.settings
                    .set_update_state(UpdateUiState::CheckFailed(err.to_string()));
                self.last_update = None;
            }
        }
    }

    /// 下载 + 校验 + 解包，成功后交给 `apply-update.ps1` 并退出（C# `OnInstallUpdate`）。
    pub(super) fn start_install_update(&mut self) {
        use crate::settings::UpdateUiState;

        let Some(check) = self.last_update.clone() else {
            crate::warn!("设置：还没有检查结果，无法安装更新");
            return;
        };
        let version = check.latest_version.clone();
        if self.elevated {
            let result = match snug_win::startup::is_elevated_login_executable() {
                Ok(true) => snug_win::apps::open_web_url(&check.release_url),
                Ok(false) => {
                    snug_win::apps::open_update_mode().inspect(|_| self.request_exit = true)
                }
                Err(error) => Err(error),
            };
            if let Err(error) = result {
                self.settings
                    .set_update_state(UpdateUiState::InstallFailed {
                        version,
                        message: trf!(
                            "无法打开更新入口：{error}",
                            "Could not open the updater: {error}",
                            "更新画面を開けません：{error}"
                        ),
                    });
            }
            return;
        }
        crate::info!("设置：开始下载 v{version}");

        let service =
            snug_win::update::AppUpdateService::new(snug_win::update::CurlHttpClient::default());
        if !service.is_configured() {
            self.settings
                .set_update_state(UpdateUiState::InstallFailed {
                    version,
                    message: tr!("未配置发布仓库", "No release repository configured", "リリース元が未設定です").into(),
                });
            return;
        }

        self.settings.set_update_state(UpdateUiState::Downloading {
            version: version.clone(),
            progress: 0.0,
        });
        let (tx, rx) = std::sync::mpsc::channel();
        self.install_rx = Some(rx);
        let progress_tx = tx.clone();
        if let Err(err) = std::thread::Builder::new()
            .name("snug-update-download".to_string())
            .spawn(move || {
                let mut progress = |fraction: f64| {
                    let _ = progress_tx.send(InstallOutcome::Progress(fraction));
                };
                let outcome = service.download_and_prepare(&check, &mut progress);
                let _ = tx.send(InstallOutcome::Done(outcome));
            })
        {
            self.install_rx = None;
            crate::warn!("设置：无法启动下载线程 {err}");
            self.settings
                .set_update_state(UpdateUiState::InstallFailed {
                    version,
                    message: err.to_string(),
                });
        }
    }

    /// 每帧收一次下载进度与结果。
    pub(super) fn poll_install_update(&mut self) {
        use crate::settings::UpdateUiState;
        use std::sync::mpsc::TryRecvError;

        loop {
            let Some(rx) = &self.install_rx else { return };
            let message = match rx.try_recv() {
                Ok(message) => message,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.install_rx = None;
                    crate::warn!("设置：下载线程异常结束");
                    let version = self
                        .last_update
                        .as_ref()
                        .map(|check| check.latest_version.clone())
                        .unwrap_or_default();
                    self.settings
                        .set_update_state(UpdateUiState::InstallFailed {
                            version,
                            message: tr!(
                                "下载线程异常结束",
                                "The download stopped unexpectedly",
                                "ダウンロードが予期せず終了しました"
                            ).into(),
                        });
                    return;
                }
            };
            match message {
                InstallOutcome::Progress(fraction) => {
                    let version = self
                        .last_update
                        .as_ref()
                        .map(|check| check.latest_version.clone())
                        .unwrap_or_default();
                    self.settings.set_update_state(UpdateUiState::Downloading {
                        version,
                        progress: fraction as f32,
                    });
                }
                InstallOutcome::Done(outcome) => {
                    self.install_rx = None;
                    match outcome {
                        Ok(prepared) => {
                            crate::info!(
                                "设置：v{} 已下载并校验通过，交给 apply-update.ps1 后退出",
                                prepared.version
                            );
                            self.settings.set_update_state(UpdateUiState::Ready);
                            // 用户已点击安装，替换完成后按普通应用入口重新打开并请求 UAC。
                            match snug_win::update::launch_apply_script(&prepared, false) {
                                Ok(script) => {
                                    crate::info!(
                                        "设置：替换脚本已启动 {}，本进程退出",
                                        script.display()
                                    );
                                    self.request_exit = true;
                                }
                                Err(err) => {
                                    crate::warn!("设置：启动替换脚本失败 {err}");
                                    self.settings
                                        .set_update_state(UpdateUiState::InstallFailed {
                                            version: prepared.version,
                                            message: err.to_string(),
                                        });
                                }
                            }
                        }
                        Err(err) => {
                            crate::warn!("设置：下载/校验失败 {err}");
                            let version = self
                                .last_update
                                .as_ref()
                                .map(|check| check.latest_version.clone())
                                .unwrap_or_default();
                            self.settings
                                .set_update_state(UpdateUiState::InstallFailed {
                                    version,
                                    message: err.to_string(),
                                });
                        }
                    }
                    return;
                }
            }
        }
    }
}
