//! 远控会话连续性、重连结束票据和新增屏幕提示。

use snug_core::session::{EpisodeChange, SessionEpisode};
use snug_win::crossdesk::{CrossDeskActivity, CrossDeskReading};

use super::UU_SAMPLE_MAX_AGE;

pub(super) fn remote_episode_replaced<const N: usize>(
    previous: [bool; N],
    current: [bool; N],
    ended: [bool; N],
) -> bool {
    previous.contains(&true)
        && current.contains(&true)
        && !(0..N).any(|i| previous[i] && current[i] && !ended[i])
}

/// Input continuity ends immediately, independently of the display's reconnect grace.
pub(super) fn input_session_reset<const N: usize>(
    previous: [bool; N],
    interrupted: [bool; N],
    ended: [bool; N],
) -> bool {
    ended.contains(&true) || (0..N).any(|i| interrupted[i] && !previous[i])
}

#[derive(Default)]
pub(super) struct CrossDeskSession {
    pub(super) episode: SessionEpisode,
    last_active_at: Option<f64>,
}

/// Identifies the exact interruptions the tray offered to end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ReconnectTicket {
    since: [Option<f64>; 6],
}

impl ReconnectTicket {
    fn current(episodes: [&SessionEpisode; 6]) -> Option<Self> {
        if episodes
            .iter()
            .any(|e| e.is_active() && e.interrupted_since().is_none())
        {
            return None;
        }
        let since = episodes.map(SessionEpisode::interrupted_since);
        since.iter().any(Option::is_some).then_some(Self { since })
    }
}

#[derive(Default)]
pub(super) struct ReconnectControl {
    pub(super) offered: Option<ReconnectTicket>,
    pub(super) requested: Option<ReconnectTicket>,
}

impl ReconnectControl {
    /// Recheck every source so a queued click cannot end a resumed connection.
    pub(super) fn reconcile(
        &mut self,
        uu: &mut snug_core::RemoteSession,
        crossdesk: &mut CrossDeskSession,
        sunlogin: &mut SessionEpisode,
        asklink: &mut SessionEpisode,
        rustdesk: &mut SessionEpisode,
        todesk: &mut SessionEpisode,
    ) -> bool {
        self.offered = ReconnectTicket::current([
            uu.episode(),
            &crossdesk.episode,
            sunlogin,
            asklink,
            rustdesk,
            todesk,
        ]);
        let Some(requested) = self.requested.take() else {
            return false;
        };
        if self.offered != Some(requested) {
            return false;
        }
        uu.end_if_interrupted();
        crossdesk.episode.end_if_interrupted();
        sunlogin.end_if_interrupted();
        asklink.end_if_interrupted();
        rustdesk.end_if_interrupted();
        todesk.end_if_interrupted();
        self.offered = None;
        true
    }
}

#[derive(Default)]
pub(super) struct CrossDeskScreenNotice {
    generation: Option<(u32, String)>,
    ready_at_start: Vec<(String, u32)>,
    late_screens: Vec<(String, u32)>,
    last_seen: f64,
}

impl CrossDeskScreenNotice {
    pub(super) fn observe(
        &mut self,
        enabled: bool,
        reading: Option<&CrossDeskReading>,
        ready: &[(String, u32)],
        now: f64,
    ) -> bool {
        if !enabled || now - self.last_seen > UU_SAMPLE_MAX_AGE {
            *self = Self::default();
        }
        if !enabled {
            return false;
        }
        if let Some(reading) = reading {
            let Some(host) = &reading.host else {
                if reading.activity == CrossDeskActivity::Inactive {
                    *self = Self::default();
                } else {
                    self.late_screens.clear();
                }
                return false;
            };
            if self.generation.as_ref() != Some(host) {
                self.generation = Some(host.clone());
                self.ready_at_start = ready.to_vec();
            }
            self.last_seen = now;
            self.ready_at_start.retain(|screen| ready.contains(screen));
            self.late_screens = ready
                .iter()
                .filter(|screen| !self.ready_at_start.contains(screen))
                .cloned()
                .collect();
        } else if self.generation.is_none() {
            return false;
        }
        self.late_screens
            .iter()
            .any(|screen| ready.contains(screen))
    }
}

pub(super) fn asklink_new_display(
    at_connect: &mut Option<Vec<(String, u32)>>,
    activity: CrossDeskActivity,
    ready: &[(String, u32)],
) -> bool {
    match activity {
        CrossDeskActivity::Active => {
            let initial = at_connect.get_or_insert_with(|| ready.to_vec());
            initial.retain(|screen| ready.contains(screen));
            ready.iter().any(|screen| !initial.contains(screen))
        }
        CrossDeskActivity::Inactive => {
            *at_connect = None;
            false
        }
        CrossDeskActivity::Unknown => false,
    }
}

impl CrossDeskSession {
    pub(super) fn update(&mut self, enabled: bool, activity: CrossDeskActivity, now: f64) -> bool {
        if !enabled {
            let ended = self.episode.is_active();
            *self = Self::default();
            return ended;
        }
        let ended = self.episode.advance(now) == Some(EpisodeChange::Ended);
        match activity {
            CrossDeskActivity::Active => {
                self.last_active_at = Some(now);
                self.episode.connected(now);
            }
            CrossDeskActivity::Inactive => {
                self.last_active_at = None;
                self.episode.disconnected(now);
            }
            CrossDeskActivity::Unknown => {
                if self
                    .last_active_at
                    .is_some_and(|at| now - at > UU_SAMPLE_MAX_AGE)
                {
                    self.last_active_at = None;
                    self.episode.disconnected(now);
                }
            }
        }
        ended
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interruptions_clear_input_before_the_display_grace_ends() {
        assert!(super::input_session_reset(
            [false; 6],
            [false, true, false, false, false, false],
            [false; 6]
        ));
        assert!(!super::input_session_reset(
            [false, true, false, false, false, false],
            [false, true, false, false, false, false],
            [false; 6]
        ));
        assert!(super::input_session_reset(
            [false; 6],
            [false; 6],
            [false, false, false, false, true, false]
        ));
        assert!(super::input_session_reset(
            [false; 6],
            [false, false, false, false, false, true],
            [false; 6]
        ));
    }

    #[test]
    fn rustdesk_reconnect_ticket_cannot_end_a_newly_resumed_session() {
        use super::*;
        let mut uu = snug_core::RemoteSession::default();
        let mut cross = CrossDeskSession::default();
        let mut sun = SessionEpisode::default();
        let mut ask = SessionEpisode::default();
        let mut rust = SessionEpisode::default();
        let mut todesk = SessionEpisode::default();
        let mut control = ReconnectControl::default();
        rust.connected(0.);
        rust.disconnected(1.);
        control.reconcile(
            &mut uu,
            &mut cross,
            &mut sun,
            &mut ask,
            &mut rust,
            &mut todesk,
        );
        control.requested = control.offered;
        rust.connected(2.);
        assert!(!control.reconcile(
            &mut uu,
            &mut cross,
            &mut sun,
            &mut ask,
            &mut rust,
            &mut todesk
        ));
        assert!(rust.is_active());
        rust.disconnected(3.);
        control.reconcile(
            &mut uu,
            &mut cross,
            &mut sun,
            &mut ask,
            &mut rust,
            &mut todesk,
        );
        control.requested = control.offered;
        assert!(control.reconcile(
            &mut uu,
            &mut cross,
            &mut sun,
            &mut ask,
            &mut rust,
            &mut todesk
        ));
        assert!(!rust.is_active());
    }

    #[test]
    fn todesk_reconnect_ticket_cannot_end_while_a_session_is_live() {
        let mut uu = snug_core::RemoteSession::default();
        let mut cross = CrossDeskSession::default();
        let mut sun = SessionEpisode::default();
        let mut ask = SessionEpisode::default();
        let mut rust = SessionEpisode::default();
        let mut todesk = SessionEpisode::default();
        let mut control = ReconnectControl::default();
        cross.update(true, CrossDeskActivity::Active, 0.);
        cross.update(true, CrossDeskActivity::Inactive, 1.);
        todesk.connected(0.5);
        assert!(!control.reconcile(
            &mut uu,
            &mut cross,
            &mut sun,
            &mut ask,
            &mut rust,
            &mut todesk
        ));
        assert!(control.offered.is_none());
        todesk.disconnected(2.);
        control.reconcile(
            &mut uu,
            &mut cross,
            &mut sun,
            &mut ask,
            &mut rust,
            &mut todesk,
        );
        let ticket = control.offered.expect("all sessions are now interrupted");
        control.requested = Some(ticket);
        assert!(control.reconcile(
            &mut uu,
            &mut cross,
            &mut sun,
            &mut ask,
            &mut rust,
            &mut todesk
        ));
        assert!(!cross.episode.is_active());
        assert!(!todesk.is_active());
    }

    #[test]
    fn crossdesk_unknown_sample_keeps_the_reconnect_window() {
        let mut session = CrossDeskSession::default();
        assert!(!session.update(false, CrossDeskActivity::Active, 0.0));
        assert!(!session.episode.is_active());
        assert!(!session.update(true, CrossDeskActivity::Active, 1.0));
        assert!(!session.update(true, CrossDeskActivity::Unknown, 7.0));
        assert!(session.episode.is_active());
        assert!(!session.update(true, CrossDeskActivity::Active, 8.0));
        assert!(!session.update(true, CrossDeskActivity::Inactive, 9.0));
        assert!(!session.update(true, CrossDeskActivity::Inactive, 24.0));
        assert!(session.update(true, CrossDeskActivity::Inactive, 24.1));
        assert!(!session.episode.is_active());
    }

    #[test]
    fn tray_ends_only_the_offered_reconnect_window() {
        use snug_core::session::{ControllerTable, RemoteSession, SessionTransition, UUSignals};
        let mut uu = RemoteSession::new();
        let mut other = CrossDeskSession::default();
        let mut asklink = super::SessionEpisode::default();
        let mut rustdesk = super::SessionEpisode::default();
        let mut todesk = super::SessionEpisode::default();
        let mut control = super::ReconnectControl::default();
        let mut sunlogin = super::SessionEpisode::default();
        let mut signals = UUSignals {
            overlay_visible: false,
            controllers: ControllerTable::from_names(["phone"]),
            capture_active: None,
            capture_evidence: Default::default(),
        };
        uu.update(&signals, 0.0);
        signals.controllers = ControllerTable::from_names(Vec::<String>::new());
        uu.update(&signals, 2.0);
        control.reconcile(
            &mut uu,
            &mut other,
            &mut sunlogin,
            &mut asklink,
            &mut rustdesk,
            &mut todesk,
        );
        let first = control.offered.expect("UU is waiting for reconnection");
        control.requested = Some(first);
        other.update(true, CrossDeskActivity::Active, 3.0);
        assert!(
            !control.reconcile(
                &mut uu,
                &mut other,
                &mut sunlogin,
                &mut asklink,
                &mut rustdesk,
                &mut todesk
            ),
            "a live remote has priority"
        );
        assert!(uu.in_episode() && other.episode.is_active());
        assert!(control.offered.is_none());

        other.update(true, CrossDeskActivity::Inactive, 4.0);
        control.reconcile(
            &mut uu,
            &mut other,
            &mut sunlogin,
            &mut asklink,
            &mut rustdesk,
            &mut todesk,
        );
        let both = control.offered.unwrap();
        control.requested = Some(first);
        assert!(
            !control.reconcile(
                &mut uu,
                &mut other,
                &mut sunlogin,
                &mut asklink,
                &mut rustdesk,
                &mut todesk
            ),
            "the set of interrupted sessions changed"
        );
        control.requested = Some(both);
        assert!(control.reconcile(
            &mut uu,
            &mut other,
            &mut sunlogin,
            &mut asklink,
            &mut rustdesk,
            &mut todesk
        ));
        assert!(
            !control.reconcile(
                &mut uu,
                &mut other,
                &mut sunlogin,
                &mut asklink,
                &mut rustdesk,
                &mut todesk
            ),
            "only one cleanup transition"
        );
        assert!(!uu.in_episode() && !other.episode.is_active());
        assert!(uu.episode_began_at().is_none() && uu.episode_controllers(4.0).is_empty());

        signals.controllers = ControllerTable::from_names(["new"]);
        assert_eq!(
            uu.update(&signals, 5.0),
            vec![SessionTransition::Began(vec!["new".into()])]
        );
        signals.controllers = ControllerTable::from_names(Vec::<String>::new());
        uu.update(&signals, 8.0);
        control.requested = Some(first);
        assert!(
            !control.reconcile(
                &mut uu,
                &mut other,
                &mut sunlogin,
                &mut asklink,
                &mut rustdesk,
                &mut todesk
            ),
            "a new UU interruption is distinct"
        );
        assert!(uu.in_episode());
        control.requested = control.offered;
        signals.controllers = ControllerTable::from_names(["new"]);
        uu.update(&signals, 9.0);
        assert!(
            !control.reconcile(
                &mut uu,
                &mut other,
                &mut sunlogin,
                &mut asklink,
                &mut rustdesk,
                &mut todesk
            ),
            "a resumed session wins a race with a tray click"
        );
        assert!(uu.is_connected());
        let mut no_uu = RemoteSession::new();
        other.update(true, CrossDeskActivity::Active, 10.);
        other.update(true, CrossDeskActivity::Inactive, 11.);
        sunlogin.connected(10.);
        assert!(!control.reconcile(
            &mut no_uu,
            &mut other,
            &mut sunlogin,
            &mut asklink,
            &mut rustdesk,
            &mut todesk,
        ));
        assert!(control.offered.is_none(), "Sunlogin desktop remains live");
        sunlogin.disconnected(12.);
        control.reconcile(
            &mut no_uu,
            &mut other,
            &mut sunlogin,
            &mut asklink,
            &mut rustdesk,
            &mut todesk,
        );
        control.requested = Some(control.offered.unwrap());
        assert!(control.reconcile(
            &mut no_uu,
            &mut other,
            &mut sunlogin,
            &mut asklink,
            &mut rustdesk,
            &mut todesk
        ));
        assert!(!sunlogin.is_active());
    }

    #[test]
    fn one_continuing_source_keeps_shared_desks_alive() {
        use super::remote_episode_replaced;
        assert!(!remote_episode_replaced(
            [true, false, true],
            [false, false, true],
            [true, false, false]
        ));
        assert!(remote_episode_replaced(
            [true, false, false],
            [false, false, true],
            [true, false, false]
        ));
        assert!(remote_episode_replaced(
            [false, false, true],
            [false, false, true],
            [false, false, true]
        ));
    }

    #[test]
    fn asklink_reconnect_refreshes_the_remote_display_inventory() {
        let a = ("a".to_owned(), 0);
        let b = ("b".to_owned(), 1);
        let mut at_connect = None;
        assert!(!super::asklink_new_display(
            &mut at_connect,
            CrossDeskActivity::Active,
            std::slice::from_ref(&a)
        ));
        assert!(super::asklink_new_display(
            &mut at_connect,
            CrossDeskActivity::Active,
            &[a.clone(), b.clone()]
        ));
        assert!(!super::asklink_new_display(
            &mut at_connect,
            CrossDeskActivity::Inactive,
            &[]
        ));
        assert!(!super::asklink_new_display(
            &mut at_connect,
            CrossDeskActivity::Active,
            &[a, b]
        ));
    }

    #[test]
    fn crossdesk_hint_follows_screens_created_after_the_idle_host_or_during_sharing() {
        use super::CrossDeskReading;
        let mut notice = super::CrossDeskScreenNotice::default();
        let first = [("phone".to_owned(), 1)];
        let second = [("tablet".to_owned(), 1)];
        let both = [first[0].clone(), ("computer".to_owned(), 3)];
        let mut host = CrossDeskReading {
            host: Some((7, "first start".into())),
            activity: CrossDeskActivity::Inactive,
            slots: None,
        };
        assert!(!notice.observe(true, Some(&host), &first, 0.));
        assert!(
            notice.observe(true, Some(&host), &both, 1.),
            "idle host predates the prebuilt screen"
        );
        assert!(
            !notice.observe(true, Some(&host), &first, 2.),
            "late screen disappeared"
        );
        host.activity = CrossDeskActivity::Active;
        assert!(
            notice.observe(true, Some(&host), &second, 3.),
            "different screen even with a recycled id"
        );
        host.host = Some((7, "second start".into()));
        assert!(
            !notice.observe(true, Some(&host), &second, 4.),
            "restart with reused PID resets baseline"
        );
        assert!(
            !notice.observe(true, None, &both, 5.),
            "no evidence for a new screen while sampler is pending"
        );
        assert!(notice.observe(true, Some(&host), &both, 6.));
        assert!(
            notice.observe(true, None, &both, 7.),
            "brief gap preserves an already proven notice"
        );
        assert!(!notice.observe(true, None, &both, 12.), "stale host");
        assert!(
            !notice.observe(true, Some(&host), &both, 13.),
            "fresh baseline after a long gap"
        );
        assert!(notice.observe(true, Some(&host), &second, 14.));
        let absent = CrossDeskReading {
            host: None,
            activity: CrossDeskActivity::Inactive,
            slots: None,
        };
        assert!(!notice.observe(true, Some(&absent), &second, 15.));
        assert!(!notice.observe(true, Some(&host), &second, 16.));
        assert!(notice.observe(true, Some(&host), &both, 17.));
        assert!(!notice.observe(false, Some(&host), &both, 18.));
        assert!(!notice.observe(true, Some(&host), &both, 19.));
    }
}
