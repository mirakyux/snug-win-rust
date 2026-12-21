use snug_win::crossdesk::{CrossDeskActivity, CrossDeskReading};
use std::sync::{Arc, Mutex};

pub(crate) type Host = (u32, String);

#[derive(Default)]
pub(crate) struct Restart {
    pub offered: Option<Host>,
    result: Option<Result<(), String>>,
    pub requested: Option<Host>,
    running: bool,
    attempted_layout: Option<Vec<(String, u32)>>,
}

impl Restart {
    pub fn observe(
        &mut self,
        reading: Option<&CrossDeskReading>,
        idle: bool,
        automatic: bool,
        unreachable: Option<bool>,
        ready: &[(String, u32)],
    ) -> Option<Host> {
        let requested = self.requested.take();
        self.offered = reading
            .filter(|r| idle && !self.running && r.activity == CrossDeskActivity::Inactive && r.slots.is_some())
            .and_then(|r| r.host.clone());
        let host = self.offered.as_ref()?;
        let manual = requested.as_ref() == Some(host);
        let mut layout = ready.to_vec();
        layout.sort_unstable();
        if !manual
            && !(automatic
                && unreachable == Some(true)
                && !layout.is_empty()
                && self.attempted_layout.as_ref() != Some(&layout))
        {
            return None;
        }
        self.attempted_layout = Some(layout);
        self.running = true;
        self.result = None;
        self.offered.take()
    }

    fn finish(&mut self, result: Result<(), String>) {
        self.running = false;
        self.result = Some(result);
    }

    pub fn status(&self) -> Option<String> {
        if self.running {
            return Some(tr!(
                "正在重启 CrossDesk 被控端…",
                "Restarting the CrossDesk host…",
                "CrossDesk ホストを再起動しています…"
            ).into());
        }
        Some(match self.result.as_ref()? {
            Ok(()) => tr!(
                "CrossDesk 被控端已重启，可重新连接并选屏。",
                "CrossDesk restarted. Reconnect and select a display.",
                "CrossDesk ホストを再起動しました。再接続して画面を選択してください。"
            ).into(),
            Err(error) => trf!(
                "CrossDesk 重启未完成：{error}",
                "Could not restart CrossDesk: {error}",
                "CrossDesk の再起動に失敗しました：{error}"
            ),
        })
    }

    pub fn launch(state: &Arc<Mutex<Self>>, host: Host) {
        let shared = state.clone();
        if let Err(error) = std::thread::Builder::new()
            .name("snug-crossdesk-restart".into())
            .spawn(move || {
                let result = snug_win::crossdesk::restart::restart_idle_host(&host);
                let mut state = shared.lock().unwrap_or_else(|e| e.into_inner());
                state.finish(result);
                if let Some(message) = state.status() {
                    crate::info!("{message}");
                }
            })
        {
            state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .finish(Err(error.to_string()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_requires_fresh_idle_host_and_cannot_loop_after_relaunch() {
        let mut restart = Restart::default();
        let mut reading = CrossDeskReading {
            host: Some((10, "first".into())),
            activity: CrossDeskActivity::Inactive,
            slots: Some(vec!["DISPLAY1".into()]),
        };
        let screens = [("phone".to_owned(), 4)];
        assert!(
            restart
                .observe(Some(&reading), false, true, Some(true), &screens)
                .is_none()
        );
        assert!(
            restart
                .observe(Some(&reading), true, true, None, &screens)
                .is_none()
        );
        assert_eq!(
            restart.observe(Some(&reading), true, true, Some(true), &screens),
            reading.host
        );
        assert!(
            restart
                .observe(Some(&reading), true, true, Some(true), &screens)
                .is_none()
        );
        restart.finish(Ok(()));
        restart.requested = reading.host.take();
        reading.host = Some((20, "second".into()));
        assert!(
            restart
                .observe(Some(&reading), true, true, Some(true), &screens)
                .is_none()
        );
        restart.requested = reading.host.clone();
        reading.activity = CrossDeskActivity::Active;
        assert!(
            restart
                .observe(Some(&reading), true, true, Some(true), &screens)
                .is_none()
        );
        reading.activity = CrossDeskActivity::Inactive;
        restart.requested = reading.host.clone();
        assert_eq!(
            restart.observe(Some(&reading), true, false, None, &screens),
            reading.host
        );
    }
}
