//! RustDesk sampling never blocks the controller's display/input loop.
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use snug_core::session::{EpisodeChange, SessionEpisode};
use snug_win::rustdesk::{RemoteViewport, RustDeskSensor, SessionIdentity, SessionSample};

const INTERVAL: Duration = Duration::from_secs(1);
const FRESHNESS: f64 = 12.0;
const VIEWPORT_SETTLE: f64 = 0.3;

#[derive(Default)]
pub(crate) struct RustDeskSession {
    pub episode: SessionEpisode,
    enabled: bool,
    generation: u64,
    session_id: Option<SessionIdentity>,
    last_active: Option<f64>,
    viewport: Option<(RemoteViewport, f64)>,
    ended: bool,
    interrupted: bool,
    replaced: bool,
}

impl RustDeskSession {
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.ended |= self.episode.is_active();
            self.interrupted |= self.episode.is_active();
            self.episode = SessionEpisode::default();
            self.session_id = None;
            self.last_active = None;
            self.viewport = None;
            self.generation = self.generation.wrapping_add(1);
            self.enabled = enabled;
        }
    }

    fn observe(&mut self, generation: u64, sample: SessionSample, now: f64) {
        if !self.enabled || self.generation != generation || !now.is_finite() {
            return;
        }
        self.expire(now);
        match sample {
            SessionSample::Active {
                session_id,
                viewport,
            } if session_id.is_valid() => {
                if self
                    .session_id
                    .is_some_and(|previous| previous != session_id)
                {
                    self.replaced |= self.episode.is_active();
                    self.ended |= self.episode.is_active();
                    self.interrupted |= self.episode.is_active();
                    self.episode = SessionEpisode::default();
                    self.viewport = None;
                }
                self.session_id = Some(session_id);
                self.last_active = Some(now);
                self.episode.connected(now);
                match viewport.filter(|v| v.display_mode().is_some()) {
                    Some(viewport) if self.viewport.is_none_or(|(old, _)| old != viewport) => {
                        self.viewport = Some((viewport, now));
                    }
                    None => self.viewport = None,
                    _ => {}
                }
            }
            SessionSample::Idle => {
                self.viewport = None;
                self.interrupted |=
                    self.episode.disconnected(now) == Some(EpisodeChange::Interrupted);
            }
            SessionSample::Unavailable | SessionSample::Active { .. } => {}
        }
    }

    fn expire(&mut self, now: f64) {
        // Unknown is not proof of a disconnect, but it cannot maintain a screen
        // forever either. Use the last confirmed sample's deadline, not each
        // subsequent failed query's time, to avoid extending the grace period.
        if let Some(at) = self.last_active.filter(|at| now - at > FRESHNESS) {
            self.interrupted |=
                self.episode.disconnected(at + FRESHNESS) == Some(EpisodeChange::Interrupted);
            self.viewport = None;
        }
        if self.episode.advance(now) == Some(EpisodeChange::Ended) {
            self.ended = true;
            self.session_id = None;
            self.last_active = None;
            self.viewport = None;
        }
    }

    #[cfg(test)]
    pub fn session_id(&self) -> Option<SessionIdentity> {
        self.session_id
    }

    /// Only the extension's authenticated controller canvas is returned. Stock
    /// RustDesk connection/log evidence provides no canvas and returns None.
    pub fn viewport(&self, now: f64) -> Option<RemoteViewport> {
        if !self.enabled
            || self.episode.interrupted_since().is_some()
            || !self
                .last_active
                .is_some_and(|at| now >= at && now - at <= FRESHNESS)
        {
            return None;
        }
        self.viewport
            .filter(|(_, since)| now - since >= VIEWPORT_SETTLE)
            .map(|(viewport, _)| viewport)
    }

    pub fn take_ended(&mut self, now: f64) -> bool {
        self.expire(now);
        std::mem::take(&mut self.ended)
    }

    /// Consume on the input/controller loop to clear held gestures immediately.
    pub fn take_interrupted(&mut self) -> bool {
        std::mem::take(&mut self.interrupted)
    }

    pub fn take_replaced(&mut self) -> bool {
        std::mem::take(&mut self.replaced)
    }
}

pub(crate) fn start(
    enabled: bool,
    clock: Instant,
    running: Arc<AtomicBool>,
) -> Arc<Mutex<RustDeskSession>> {
    let mut initial = RustDeskSession::default();
    initial.set_enabled(enabled);
    let state = Arc::new(Mutex::new(initial));
    let sampler = Arc::clone(&state);
    let task = std::thread::Builder::new()
        .name("snug-rustdesk-sampler".into())
        .spawn(move || {
            let mut sensor = RustDeskSensor::new();
            while running.load(Ordering::Relaxed) {
                let began = Instant::now();
                let generation = {
                    let state = sampler.lock().unwrap_or_else(|e| e.into_inner());
                    state.enabled.then_some(state.generation)
                };
                if let Some(generation) = generation {
                    let sample = sensor.sample();
                    let sample = if began.elapsed() <= Duration::from_secs(3) {
                        sample
                    } else {
                        SessionSample::Unavailable
                    };
                    sampler.lock().unwrap_or_else(|e| e.into_inner()).observe(
                        generation,
                        sample,
                        clock.elapsed().as_secs_f64(),
                    );
                }
                std::thread::sleep(INTERVAL.saturating_sub(began.elapsed()));
            }
        });
    if let Err(error) = task {
        crate::warn!("无法启动 RustDesk 探测线程：{error}");
    }
    state
}

#[cfg(test)]
mod tests {
    use super::*;
    use snug_win::rustdesk::HostIdentity;

    const HOST: HostIdentity = HostIdentity {
        pid: 42,
        created: 123,
    };

    fn active(session: u32, width: u32, height: u32) -> SessionSample {
        SessionSample::Active {
            session_id: SessionIdentity {
                host: HOST,
                controller: Some(session),
            },
            viewport: Some(RemoteViewport {
                session,
                width,
                height,
            }),
        }
    }

    fn enabled() -> RustDeskSession {
        let mut state = RustDeskSession::default();
        state.set_enabled(true);
        state
    }

    #[test]
    fn a_short_disconnect_keeps_the_screen_but_clears_the_controller_canvas() {
        let mut state = enabled();
        let g = state.generation;
        state.observe(g, active(74, 1080, 2340), 0.);
        assert!(state.viewport(0.299).is_none());
        assert!(state.viewport(0.301).is_some());
        state.observe(g, SessionSample::Idle, 1.);
        assert!(state.take_interrupted());
        assert!(state.viewport(2.).is_none());
        assert!(state.episode.is_active());
        state.observe(g, active(74, 1080, 2340), 10.);
        assert_eq!(state.episode.interrupted_since(), None);
        assert!(!state.take_ended(11.));
    }

    #[test]
    fn failures_cannot_create_or_indefinitely_extend_a_session() {
        let mut state = enabled();
        let g = state.generation;
        state.observe(g, SessionSample::Unavailable, 0.);
        assert!(!state.episode.is_active());
        state.observe(g, active(74, 1080, 2340), 1.);
        state.observe(g, SessionSample::Unavailable, 13.);
        assert!(state.episode.interrupted_since().is_none());
        state.observe(g, SessionSample::Unavailable, 14.);
        assert_eq!(state.episode.interrupted_since(), Some(13.));
        assert!(state.take_interrupted());
        assert!(!state.take_ended(28.));
        assert!(state.take_ended(28.1));
        assert!(!state.episode.is_active());
    }

    #[test]
    fn controller_replacement_and_toggle_discard_previous_generation_state() {
        let mut state = enabled();
        let g = state.generation;
        state.observe(g, active(74, 1080, 2340), 0.);
        state.observe(g, active(75, 2340, 1080), 1.);
        assert!(state.take_replaced());
        assert!(state.take_interrupted());
        assert!(state.take_ended(1.));
        assert_eq!(
            state.session_id(),
            Some(SessionIdentity {
                host: HOST,
                controller: Some(75)
            })
        );
        assert!(state.viewport(1.2).is_none());
        state.set_enabled(false);
        state.set_enabled(true);
        state.observe(g, active(74, 1080, 2340), 3.);
        assert!(!state.episode.is_active());
        assert!(state.viewport(4.).is_none());
    }

    #[test]
    fn a_restarted_host_cannot_reuse_the_previous_controller_session() {
        for host in [
            HostIdentity {
                created: HOST.created + 1,
                ..HOST
            },
            HostIdentity {
                pid: HOST.pid + 1,
                ..HOST
            },
        ] {
            let mut state = enabled();
            let g = state.generation;
            state.observe(g, active(74, 1080, 2340), 0.);
            assert!(state.viewport(0.5).is_some());
            let replacement = SessionSample::Active {
                session_id: SessionIdentity {
                    host,
                    controller: Some(74),
                },
                viewport: Some(RemoteViewport {
                    session: 74,
                    width: 1080,
                    height: 2340,
                }),
            };

            // There was no intervening Idle sample, and the controller ID and
            // canvas are identical. The host change must still release input
            // and restart the viewport settle window before it can be applied.
            state.observe(g, replacement, 1.);
            assert!(state.take_replaced());
            assert!(state.take_interrupted());
            assert!(state.take_ended(1.));
            assert!(state.episode.is_active());
            assert!(state.viewport(1.2).is_none());
            assert!(state.viewport(1.4).is_some());

            state.observe(g, replacement, 2.);
            assert!(!state.take_replaced(), "the same host is a continuation");
            assert!(!state.take_interrupted());
            assert!(!state.take_ended(2.));
        }
    }

    #[test]
    fn stock_connections_can_be_active_without_inventing_a_canvas() {
        let mut state = enabled();
        state.observe(
            state.generation,
            SessionSample::Active {
                session_id: SessionIdentity {
                    host: HOST,
                    controller: None,
                },
                viewport: None,
            },
            1.,
        );
        assert!(state.episode.is_active());
        assert!(state.viewport(2.).is_none());
    }
}
