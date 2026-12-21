use serde::{Deserialize, Serialize};
use snug_core::Paths;
use snug_core::desk::DeskSet;
use snug_core::store::JsonFileStore;
use snug_win::WinPhoneDisplays;
use snug_win::display::primary::{PrimaryLayoutState, PrimaryPlan};
use std::sync::{Arc, Mutex};

#[derive(Clone, Serialize, Deserialize)]
struct Record {
    screen: String,
    stage: Stage,
}

#[derive(Clone, Serialize, Deserialize)]
enum Stage {
    Prepared(PrimaryPlan),
    Applied(PrimaryPlan),
    Restoring(PrimaryPlan),
    UserChanged,
}

impl Stage {
    fn plan(&self) -> Option<&PrimaryPlan> {
        match self {
            Self::Prepared(plan) | Self::Applied(plan) | Self::Restoring(plan) => Some(plan),
            Self::UserChanged => None,
        }
    }
}

/// The primary may stay pinned across language changes. Render the status when
/// the settings window asks for it, without repeating the display operation.
#[derive(PartialEq, Eq)]
pub(crate) enum PrimaryStatus {
    LayoutChanged,
    Waiting,
    Applied,
    Restored,
    Unreadable(String),
    Retained(String),
    ApplyFailed(String),
    Pending(String),
    SaveFailed(String),
}

impl PrimaryStatus {
    pub fn text(&self) -> String {
        match self {
            Self::LayoutChanged => tr!(
                "显示布局已变更，保留 Windows 当前设置。可重新选择主屏。",
                "The layout changed. Snug kept your Windows settings. You can select the main display again.",
                "画面の配置が変わったため、Windows の設定を維持しました。メイン画面を選び直せます。"
            ).into(),
            Self::Waiting => tr!(
                "等待所选虚拟屏上线。",
                "Waiting for the selected virtual display.",
                "選択した仮想画面の接続を待っています。"
            ).into(),
            Self::Applied => tr!(
                "所选虚拟屏已是 Windows 主屏。",
                "The selected virtual display is now the main display in Windows.",
                "選択した仮想画面が Windows のメイン画面になりました。"
            ).into(),
            Self::Restored => tr!("已恢复原主屏。", "Restored the original main display.", "元のメイン画面に戻しました。").into(),
            Self::Unreadable(error) => trf!(
                "无法读取 windows-primary.json：{error}。请核对 Windows 主屏，修复或移走该记录后重启 Snug。",
                "Cannot read windows-primary.json: {error}. Check the main display in Windows, fix or move the file, then restart Snug.",
                "windows-primary.json を読み込めません：{error}。Windows のメイン画面を確認し、ファイルを修正または移動してから Snug を再起動してください。"
            ),
            Self::Retained(error) => trf!(
                "主屏恢复记录已保留：{error}",
                "Kept the main display recovery file: {error}",
                "メイン画面の復元記録を保持しました：{error}"
            ),
            Self::ApplyFailed(error) => trf!(
                "切换主屏未完成：{error}。可取消选择后重试。",
                "Could not change the main display: {error}. Clear the selection and try again.",
                "メイン画面を切り替えられません：{error}。選択を解除してからもう一度お試しください。"
            ),
            Self::Pending(error) => trf!(
                "待确认 Windows 当前显示布局：{error}",
                "Waiting for Windows to confirm the display layout: {error}",
                "Windows の画面配置を確認中です：{error}"
            ),
            Self::SaveFailed(error) => error.clone(),
        }
    }
}

pub(crate) struct PrimarySession {
    displays: Arc<WinPhoneDisplays>,
    store: JsonFileStore<Record>,
    record: Option<Record>,
    attempted: Option<(String, u32)>,
    healthy: bool,
    pub status: Arc<Mutex<Option<PrimaryStatus>>>,
}

impl PrimarySession {
    pub fn new(paths: &Paths, displays: Arc<WinPhoneDisplays>) -> Self {
        Self {
            displays,
            store: JsonFileStore::new(paths.data_dir().join("windows-primary.json")),
            record: None,
            attempted: None,
            healthy: true,
            status: Arc::default(),
        }
    }

    fn report(&self, status: Option<PrimaryStatus>) {
        let mut current = self.status.lock().unwrap_or_else(|err| err.into_inner());
        if *current != status {
            if let Some(msg) = &status {
                crate::info!("Windows 主屏：{}", msg.text());
            }
            *current = status;
        }
    }

    fn save(&mut self, value: Option<Record>) -> Result<(), String> {
        let result = match &value {
            Some(record) => self.store.save(record),
            None => self.store.try_delete(),
        };
        result.map_err(|error| trf!(
            "无法保存主屏恢复记录：{error}",
            "Could not save the main display recovery file: {error}",
            "メイン画面の復元記録を保存できません：{error}"
        ))?;
        self.record = value;
        Ok(())
    }

    fn change(
        displays: Arc<WinPhoneDisplays>,
        desks: &DeskSet,
        plan: &PrimaryPlan,
        restore: bool,
    ) -> Result<(), String> {
        let plan = plan.clone();
        desks.change_desktop_origin(move || displays.apply_primary(&plan, restore))
    }

    pub fn can_cleanup_orphans(&self) -> bool {
        self.healthy
    }

    fn load(&mut self) {
        let loaded = self
            .store
            .try_load_strict()
            .map_err(|e| e.to_string())
            .and_then(|record| {
                if let Some(record) = &record {
                    if record.screen.trim().is_empty() {
                        return Err(tr!(
                            "主屏记录缺少屏幕 ID",
                            "The recovery file has no display ID",
                            "復元記録に画面 ID がありません"
                        ).into());
                    }
                    if let Some(plan) = record.stage.plan() {
                        plan.validate_recovery()?;
                    }
                }
                Ok(record)
            });
        match loaded {
            Ok(record) => {
                self.record = record;
                self.healthy = true;
            }
            Err(error) => {
                self.record = None;
                self.healthy = false;
                self.report(Some(PrimaryStatus::Unreadable(error)));
            }
        }
    }

    pub fn startup(&mut self, desks: &DeskSet) -> bool {
        self.load();
        !self.healthy || self.finish(desks)
    }

    fn restore_with(
        &mut self,
        state: impl FnOnce(&PrimaryPlan) -> Result<PrimaryLayoutState, String>,
        apply: impl FnOnce(&PrimaryPlan) -> Result<(), String>,
    ) -> Result<(), String> {
        let Some(Record { screen, stage }) = self.record.clone() else {
            return Ok(());
        };
        let Some(plan) = stage.plan() else {
            return Ok(());
        };
        match state(plan)? {
            PrimaryLayoutState::Applied => {
                self.save(Some(Record {
                    screen,
                    stage: Stage::Restoring(plan.clone()),
                }))?;
                apply(plan)?;
            }
            // A crash after the inverse CCD write needs only to clear its journal.
            PrimaryLayoutState::Original if matches!(stage, Stage::Restoring(_)) => {}
            // Even Prepared + Original is ambiguous after a crash: Windows may
            // have switched, then the user moved the primary back. Re-selection
            // gives an explicit way to try again in both cases.
            PrimaryLayoutState::Changed | PrimaryLayoutState::Original => {
                self.save(Some(Record {
                    screen,
                    stage: Stage::UserChanged,
                }))?;
                self.report(Some(PrimaryStatus::LayoutChanged));
                return Ok(());
            }
        }
        self.save(None)?;
        self.report(Some(PrimaryStatus::Restored));
        Ok(())
    }

    pub fn finish(&mut self, desks: &DeskSet) -> bool {
        let displays = self.displays.clone();
        let change_displays = displays.clone();
        if let Err(error) = self.restore_with(
            |plan| displays.primary_layout_state(plan),
            |plan| Self::change(change_displays, desks, plan, true),
        ) {
            self.report(Some(PrimaryStatus::Retained(error)));
            return false;
        }
        true
    }

    // Before removing or replacing a configured desk, its driver reservation
    // and active CCD path are both still available for the inverse translation.
    pub fn reconcile(&mut self, desks: &DeskSet, selected: Option<&str>) -> bool {
        if !self.healthy {
            return true;
        }
        if self
            .record
            .as_ref()
            .is_some_and(|r| Some(r.screen.as_str()) != selected)
        {
            if !self.finish(desks) {
                return false;
            }
            if let Err(error) = self.save(None) {
                self.report(Some(PrimaryStatus::SaveFailed(error)));
                return false;
            }
            self.attempted = None;
        }
        let Some(screen) = selected else {
            self.attempted = None;
            self.report(None);
            return true;
        };
        if let Some(record) = &self.record {
            if matches!(record.stage, Stage::UserChanged) {
                self.report(Some(PrimaryStatus::LayoutChanged));
            }
            return true;
        }
        let Some(id) = desks
            .state_of(screen)
            .filter(|s| s.screen_phase == snug_core::desk::PhoneScreenPhase::Ready)
            .and_then(|s| s.display_id)
        else {
            self.report(Some(PrimaryStatus::Waiting));
            self.attempted = None;
            return true;
        };
        if self
            .attempted
            .as_ref()
            .is_some_and(|(last, n)| last == screen && *n == id)
        {
            return true;
        }
        self.attempted = Some((screen.into(), id));
        let result = (|| {
            if let Some(plan) = self.displays.plan_primary(id)? {
                let displays = self.displays.clone();
                self.apply_with(screen, plan, |plan| {
                    Self::change(displays, desks, plan, false)
                })?;
            }
            Ok::<(), String>(())
        })();
        self.report(Some(match result {
            Ok(()) => PrimaryStatus::Applied,
            Err(error) => PrimaryStatus::ApplyFailed(error),
        }));
        true
    }

    fn apply_with(
        &mut self,
        screen: &str,
        plan: PrimaryPlan,
        apply: impl FnOnce(&PrimaryPlan) -> Result<(), String>,
    ) -> Result<(), String> {
        self.save(Some(Record {
            screen: screen.into(),
            stage: Stage::Prepared(plan.clone()),
        }))?;
        apply(&plan)?;
        self.save(Some(Record {
            screen: screen.into(),
            stage: Stage::Applied(plan),
        }))
    }

    pub fn topology_changed(&mut self) {
        let Some(record) = &self.record else { return };
        let Some(plan) = record.stage.plan() else {
            return;
        };
        let state = self.displays.primary_layout_state(plan);
        match state {
            Ok(PrimaryLayoutState::Applied) => {}
            Ok(_) => {
                let screen = record.screen.clone();
                let message = match self.save(Some(Record {
                    screen,
                    stage: Stage::UserChanged,
                })) {
                    Ok(()) => PrimaryStatus::LayoutChanged,
                    Err(err) => PrimaryStatus::SaveFailed(err),
                };
                self.report(Some(message));
            }
            Err(error) => self.report(Some(PrimaryStatus::Pending(error))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn changing_language_updates_an_existing_primary_status() {
        use snug_core::i18n::{Language, with_language};
        let status = PrimaryStatus::Applied;
        for (language, expected) in [
            (Language::English, "main display in Windows"),
            (Language::Japanese, "Windows のメイン画面"),
            (Language::Chinese, "Windows 主屏"),
        ] {
            assert!(with_language(language, || status.text()).contains(expected));
        }
    }

    struct Fixture(Paths);

    impl Fixture {
        fn new() -> Self {
            let dir = std::env::temp_dir()
                .join(format!("snug-primary-{}", snug_core::config::new_guid()));
            fs::create_dir(&dir).unwrap();
            Self(Paths::with_data_dir(dir))
        }

        fn session(&self) -> PrimarySession {
            PrimarySession::new(&self.0, Arc::new(WinPhoneDisplays::with_paths(&self.0)))
        }

        fn plan(&self) -> PrimaryPlan {
            let file = self.0.data_dir().join("fixture-plan.json");
            fs::write(
                &file,
                r#"{"display_id":4,"owner":"1234567890abcdef1234567890abcdef","original":[
                    {"path":"physical","source":[1,0,0],"target":[1,0,0],"position":[0,0],
                     "size":[1920,1080],"pixel_format":3,"rotation":1,"scaling":1,"refresh":[60,1]},
                    {"path":"virtual","source":[2,0,0],"target":[2,0,0],"position":[1920,0],
                     "connector":4,"container":"0123456789abcdef0123456789abcdef",
                     "size":[1080,1920],"pixel_format":3,"rotation":1,"scaling":1,"refresh":[60,1]}
                ]}"#,
            )
            .unwrap();
            JsonFileStore::new(file).try_load_strict().unwrap().unwrap()
        }

        fn desks(&self, session: &PrimarySession) -> DeskSet {
            DeskSet::new(
                session.displays.clone(),
                Arc::new(snug_win::WinWindows::new()),
                Arc::new(snug_win::WinApps::new()),
                &self.0,
                Default::default(),
            )
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(self.0.data_dir());
        }
    }

    #[test]
    fn unwritable_journal_prevents_apply_and_corrupt_journal_allows_unrelated_work() {
        let f = Fixture::new();
        let mut session = f.session();
        let desks = f.desks(&session);
        assert!(session.startup(&desks));
        assert!(session.record.is_none());
        fs::create_dir(session.store.path()).unwrap();
        assert!(
            session
                .apply_with("A", f.plan(), |_| panic!(
                    "no journal to recover this write"
                ))
                .is_err()
        );
        fs::remove_dir(session.store.path()).unwrap();
        fs::write(session.store.path(), b"{incomplete").unwrap();
        assert!(session.startup(&desks));
        assert!(!session.can_cleanup_orphans());
        assert!(session.reconcile(&desks, Some("A")));
        assert_eq!(fs::read(session.store.path()).unwrap(), b"{incomplete");
    }

    #[test]
    fn invalid_recovery_contents_do_not_block_startup_or_overwrite_the_journal() {
        let f = Fixture::new();
        let mut session = f.session();
        let desks = f.desks(&session);
        for contents in [
            r#"{"screen":"A","stage":{"Applied":{"display_id":4,"owner":"1234567890abcdef1234567890abcdef","original":[]}}}"#,
            r#"{"screen":" ","stage":"UserChanged"}"#,
        ] {
            session.apply_with("A", f.plan(), |_| Ok(())).unwrap();
            fs::write(session.store.path(), contents).unwrap();
            assert!(session.startup(&desks));
            assert!(!session.can_cleanup_orphans());
            assert!(session.record.is_none());
            assert!(session.reconcile(&desks, None));
            assert!(session.finish(&desks));
            assert_eq!(fs::read_to_string(session.store.path()).unwrap(), contents);
        }
    }

    #[test]
    fn recovery_checks_real_journal_at_each_crash_boundary() {
        for confirmed in [false, true] {
            for current in [
                PrimaryLayoutState::Original,
                PrimaryLayoutState::Applied,
                PrimaryLayoutState::Changed,
            ] {
                let f = Fixture::new();
                let mut session = f.session();
                let store = JsonFileStore::<Record>::new(session.store.path());
                let result = session.apply_with("A", f.plan(), |_| {
                    assert!(matches!(
                        store.try_load_strict().unwrap().unwrap().stage,
                        Stage::Prepared(_)
                    ));
                    if confirmed {
                        Ok(())
                    } else {
                        Err("lost acknowledgement".into())
                    }
                });
                assert_eq!(result.is_ok(), confirmed);
                drop(session);
                let mut restart = f.session();
                restart.load();
                let stage = &restart.record.as_ref().unwrap().stage;
                assert_eq!(matches!(stage, Stage::Applied(_)), confirmed);
                let mut restored = false;
                restart
                    .restore_with(
                        |_| Ok(current),
                        |_| {
                            assert!(matches!(
                                store.try_load_strict().unwrap().unwrap().stage,
                                Stage::Restoring(_)
                            ));
                            restored = true;
                            Ok(())
                        },
                    )
                    .unwrap();
                assert_eq!(restored, current == PrimaryLayoutState::Applied);
                let disk = store.try_load_strict().unwrap();
                if restored {
                    assert!(disk.is_none());
                } else {
                    assert!(matches!(disk.unwrap().stage, Stage::UserChanged));
                    let desks = f.desks(&restart);
                    assert!(restart.reconcile(&desks, Some("A")));
                    assert!(matches!(
                        store.try_load_strict().unwrap().unwrap().stage,
                        Stage::UserChanged
                    ));
                    assert!(restart.reconcile(&desks, None));
                    assert!(store.try_load_strict().unwrap().is_none());
                    restart.apply_with("A", f.plan(), |_| Ok(())).unwrap();
                    assert!(matches!(
                        store.try_load_strict().unwrap().unwrap().stage,
                        Stage::Applied(_)
                    ));
                }
            }
        }
    }

    #[test]
    fn incomplete_restore_survives_a_retry_and_completed_restore_is_only_cleared() {
        let f = Fixture::new();
        let mut session = f.session();
        session.apply_with("A", f.plan(), |_| Ok(())).unwrap();
        assert!(
            session
                .restore_with(
                    |_| Err("no desktop".into()),
                    |_| panic!("no verified layout")
                )
                .is_err()
        );
        assert!(matches!(
            session.store.try_load_strict().unwrap().unwrap().stage,
            Stage::Applied(_)
        ));
        assert!(
            session
                .restore_with(|_| Ok(PrimaryLayoutState::Applied), |_| Err("busy".into()))
                .is_err()
        );
        assert!(matches!(
            session.store.try_load_strict().unwrap().unwrap().stage,
            Stage::Restoring(_)
        ));
        let mut restarted = f.session();
        restarted.load();
        restarted
            .restore_with(
                |_| Ok(PrimaryLayoutState::Original),
                |_| panic!("inverse translation already happened before the crash"),
            )
            .unwrap();
        assert!(restarted.store.try_load_strict().unwrap().is_none());
    }
}
