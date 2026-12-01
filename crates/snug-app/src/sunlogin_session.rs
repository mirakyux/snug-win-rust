use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use snug_core::session::{EpisodeChange, SessionEpisode};
use snug_win::sunlogin::{self, SunloginActivity};

const INTERVAL: Duration = Duration::from_secs(3);

#[derive(Default)]
pub(crate) struct SunloginSession {
    pub episode: SessionEpisode,
    enabled: bool,
    generation: u64,
    first_miss: Option<f64>,
    ended: bool,
}

impl SunloginSession {
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.ended |= self.episode.is_active();
            self.episode = SessionEpisode::default();
            self.first_miss = None;
            self.generation = self.generation.wrapping_add(1);
            self.enabled = enabled;
        }
    }

    fn observe(&mut self, generation: u64, activity: SunloginActivity, now: f64) {
        if !self.enabled || self.generation != generation {
            return;
        }
        self.ended |= self.episode.advance(now) == Some(EpisodeChange::Ended);
        match activity {
            SunloginActivity::Active => {
                self.first_miss = None;
                self.episode.connected(now);
            }
            SunloginActivity::Absent | SunloginActivity::Idle => {
                if self
                    .first_miss
                    .is_some_and(|at| now - at <= INTERVAL.as_secs_f64() * 2.0)
                {
                    self.episode.disconnected(now);
                }
                self.first_miss = Some(now);
            }
            SunloginActivity::Unknown => self.first_miss = None,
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
) -> Arc<Mutex<SunloginSession>> {
    let mut initial = SunloginSession::default();
    initial.set_enabled(enabled);
    let state = Arc::new(Mutex::new(initial));
    let sampler = Arc::clone(&state);
    let task = std::thread::Builder::new()
        .name("snug-sunlogin-sampler".into())
        .spawn(move || {
            while running.load(Ordering::Relaxed) {
                let began = Instant::now();
                let generation = {
                    let state = sampler.lock().unwrap_or_else(|e| e.into_inner());
                    state.enabled.then_some(state.generation)
                };
                if let Some(generation) = generation {
                    let observed = sunlogin::sample();
                    let activity = if began.elapsed() <= INTERVAL {
                        observed
                    } else {
                        SunloginActivity::Unknown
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
        crate::warn!("无法启动向日葵探测线程：{error}");
    }
    state
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_two_consecutive_definite_misses_interrupt_the_session() {
        use SunloginActivity::*;
        let mut s = SunloginSession::default();
        s.set_enabled(true);
        let generation = s.generation;
        for (at, reading) in [
            (0., Active),
            (3., Idle),
            (6., Unknown),
            (9., Absent),
            (19., Idle),
        ] {
            s.observe(generation, reading, at);
            assert!(s.episode.is_active());
            assert_eq!(s.episode.interrupted_since(), None);
        }
        s.observe(generation, Absent, 22.);
        assert_eq!(s.episode.interrupted_since(), Some(22.));
        s.observe(generation, Active, 25.);
        assert_eq!(s.episode.interrupted_since(), None);
        s.observe(generation, Idle, 28.);
        s.observe(generation, Absent, 31.);
        assert!(!s.take_ended(46.));
        assert!(s.take_ended(46.1));
        assert!(!s.episode.is_active());
        s.set_enabled(false);
        s.set_enabled(true);
        s.observe(generation, Active, 49.);
        assert!(
            !s.episode.is_active(),
            "discard a query started before a settings toggle"
        );
    }
}
