use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use snug_core::session::{EpisodeChange, SessionEpisode};
use snug_win::todesk::{self, ToDeskActivity};

const INTERVAL: Duration = Duration::from_secs(3);

#[derive(Default)]
pub(crate) struct ToDeskSession {
    pub episode: SessionEpisode,
    enabled: bool,
    generation: u64,
    first_miss: Option<f64>,
    ended: bool,
}

impl ToDeskSession {
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.ended |= self.episode.is_active();
            self.episode = SessionEpisode::default();
            self.first_miss = None;
            self.generation = self.generation.wrapping_add(1);
            self.enabled = enabled;
        }
    }

    fn observe(&mut self, generation: u64, activity: ToDeskActivity, now: f64) {
        if !self.enabled || self.generation != generation || !now.is_finite() {
            return;
        }
        self.ended |= self.episode.advance(now) == Some(EpisodeChange::Ended);
        match activity {
            ToDeskActivity::Active => {
                self.first_miss = None;
                self.episode.connected(now);
            }
            ToDeskActivity::Absent | ToDeskActivity::Idle => {
                if self
                    .first_miss
                    .is_some_and(|at| now - at <= INTERVAL.as_secs_f64() * 2.0)
                {
                    self.episode.disconnected(now);
                }
                self.first_miss = Some(now);
            }
            ToDeskActivity::Unknown => self.first_miss = None,
        }
    }

    pub fn take_ended(&mut self, now: f64) -> bool {
        let expired = self.episode.advance(now) == Some(EpisodeChange::Ended);
        std::mem::take(&mut self.ended) || expired
    }
}

pub(crate) fn start(
    enabled: bool,
    clock: Instant,
    running: Arc<AtomicBool>,
) -> Arc<Mutex<ToDeskSession>> {
    let mut initial = ToDeskSession::default();
    initial.set_enabled(enabled);
    let state = Arc::new(Mutex::new(initial));
    let sampler = Arc::clone(&state);
    let task = std::thread::Builder::new()
        .name("snug-todesk-sampler".into())
        .spawn(move || {
            while running.load(Ordering::Relaxed) {
                let began = Instant::now();
                let generation = {
                    let state = sampler.lock().unwrap_or_else(|e| e.into_inner());
                    state.enabled.then_some(state.generation)
                };
                if let Some(generation) = generation {
                    let observed = todesk::sample();
                    let activity = if began.elapsed() <= INTERVAL {
                        observed
                    } else {
                        ToDeskActivity::Unknown
                    };
                    sampler.lock().unwrap_or_else(|e| e.into_inner()).observe(
                        generation,
                        activity,
                        clock.elapsed().as_secs_f64(),
                    );
                }
                std::thread::sleep(INTERVAL.saturating_sub(began.elapsed()));
            }
        });
    if let Err(error) = task {
        crate::warn!("无法启动 ToDesk 探测线程：{error}");
    }
    state
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_definite_misses_interrupt_but_unknown_never_counts_as_disconnect() {
        use ToDeskActivity::*;
        let mut state = ToDeskSession::default();
        state.set_enabled(true);
        let generation = state.generation;
        for (at, reading) in [
            (0.0, Active),
            (3.0, Idle),
            (6.0, Unknown),
            (9.0, Absent),
            (18.0, Idle),
        ] {
            state.observe(generation, reading, at);
            assert!(state.episode.is_active());
            assert_eq!(state.episode.interrupted_since(), None);
        }
        state.observe(generation, Absent, 21.0);
        assert_eq!(state.episode.interrupted_since(), Some(21.0));
        state.observe(generation, Active, 24.0);
        assert_eq!(state.episode.interrupted_since(), None);
        state.observe(generation, Idle, 27.0);
        state.observe(generation, Absent, 30.0);
        assert!(!state.take_ended(45.0));
        assert!(state.take_ended(45.1));
        assert!(!state.episode.is_active());
    }

    #[test]
    fn disabling_and_reenabling_discards_a_prior_sample_generation() {
        let mut state = ToDeskSession::default();
        state.set_enabled(true);
        let old_generation = state.generation;
        state.observe(old_generation, ToDeskActivity::Active, 0.0);
        state.set_enabled(false);
        state.set_enabled(true);
        state.observe(old_generation, ToDeskActivity::Active, 3.0);
        assert!(!state.episode.is_active());
        assert!(state.take_ended(3.0));
    }
}
