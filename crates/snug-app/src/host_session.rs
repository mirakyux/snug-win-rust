use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use snug_core::session::{EpisodeChange, SessionEpisode};
use snug_win::{sunlogin, todesk};

const INTERVAL: Duration = Duration::from_secs(3);

#[derive(Clone, Copy)]
enum Activity {
    Active,
    Inactive,
    Unknown,
}

pub(crate) struct Sampler {
    thread: &'static str,
    label: &'static str,
    sample: fn() -> Activity,
}

pub(crate) const SUNLOGIN: Sampler = Sampler {
    thread: "snug-sunlogin-sampler",
    label: "向日葵",
    sample: || {
        use sunlogin::SunloginActivity::*;
        match sunlogin::sample() {
            Active => Activity::Active,
            Absent | Idle => Activity::Inactive,
            Unknown => Activity::Unknown,
        }
    },
};

pub(crate) const TODESK: Sampler = Sampler {
    thread: "snug-todesk-sampler",
    label: " ToDesk ",
    sample: || {
        use todesk::ToDeskActivity::*;
        match todesk::sample() {
            Active => Activity::Active,
            Absent | Idle => Activity::Inactive,
            Unknown => Activity::Unknown,
        }
    },
};

#[derive(Default)]
pub(crate) struct HostSession {
    pub episode: SessionEpisode,
    enabled: bool,
    generation: u64,
    first_miss: Option<f64>,
    ended: bool,
}

impl HostSession {
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.ended |= self.episode.is_active();
            self.episode = SessionEpisode::default();
            self.first_miss = None;
            self.generation = self.generation.wrapping_add(1);
            self.enabled = enabled;
        }
    }

    fn observe(&mut self, generation: u64, activity: Activity, now: f64) {
        if !self.enabled || self.generation != generation || !now.is_finite() {
            return;
        }
        self.ended |= self.episode.advance(now) == Some(EpisodeChange::Ended);
        match activity {
            Activity::Active => {
                self.first_miss = None;
                self.episode.connected(now);
            }
            Activity::Inactive => {
                if self
                    .first_miss
                    .is_some_and(|at| now - at <= INTERVAL.as_secs_f64() * 2.0)
                {
                    self.episode.disconnected(now);
                }
                self.first_miss = Some(now);
            }
            Activity::Unknown => self.first_miss = None,
        }
    }

    pub fn take_ended(&mut self, now: f64) -> bool {
        let expired = self.episode.advance(now) == Some(EpisodeChange::Ended);
        std::mem::take(&mut self.ended) || expired
    }
}

pub(crate) fn start(
    client: Sampler,
    enabled: bool,
    clock: Instant,
    running: Arc<AtomicBool>,
) -> Arc<Mutex<HostSession>> {
    let mut initial = HostSession::default();
    initial.set_enabled(enabled);
    let state = Arc::new(Mutex::new(initial));
    let sampler = Arc::clone(&state);
    let task = std::thread::Builder::new()
        .name(client.thread.into())
        .spawn(move || {
            while running.load(Ordering::Relaxed) {
                let began = Instant::now();
                let generation = {
                    let state = sampler.lock().unwrap_or_else(|e| e.into_inner());
                    state.enabled.then_some(state.generation)
                };
                if let Some(generation) = generation {
                    let observed = (client.sample)();
                    let activity = if began.elapsed() <= INTERVAL {
                        observed
                    } else {
                        Activity::Unknown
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
        crate::warn!("无法启动{}探测线程：{error}", client.label);
    }
    state
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_definite_misses_interrupt_but_unknown_never_counts_as_disconnect() {
        use Activity::*;
        let mut state = HostSession::default();
        state.set_enabled(true);
        let generation = state.generation;
        for (at, reading) in [
            (0.0, Active),
            (3.0, Inactive),
            (6.0, Unknown),
            (9.0, Inactive),
            (18.0, Inactive),
        ] {
            state.observe(generation, reading, at);
            assert!(state.episode.is_active());
            assert_eq!(state.episode.interrupted_since(), None);
        }
        state.observe(generation, Inactive, 21.0);
        assert_eq!(state.episode.interrupted_since(), Some(21.0));
        state.observe(generation, Active, 24.0);
        assert_eq!(state.episode.interrupted_since(), None);
        state.observe(generation, Inactive, 27.0);
        state.observe(generation, Inactive, 30.0);
        assert!(!state.take_ended(45.0));
        assert!(state.take_ended(45.1));
        assert!(!state.episode.is_active());
    }

    #[test]
    fn disabling_and_reenabling_discards_a_prior_sample_generation() {
        let mut state = HostSession::default();
        state.set_enabled(true);
        let old_generation = state.generation;
        state.observe(old_generation, Activity::Active, 0.0);
        state.set_enabled(false);
        state.set_enabled(true);
        state.observe(old_generation, Activity::Active, 3.0);
        assert!(!state.episode.is_active());
        assert!(state.take_ended(3.0));
    }
}
