//! Background status probes keep Windows queries off the UI thread.

use eframe::egui;
use std::thread::JoinHandle;

pub(super) struct DriverProbe {
    pub(super) pipe_ready: bool,
    pub(super) health: Option<snug_win::driver_health::DriverHealth>,
}

pub(super) struct DriverProbeWorker {
    requests: std::sync::mpsc::Sender<bool>,
    results: std::sync::mpsc::Receiver<DriverProbe>,
    pub(super) pending: bool,
}

impl DriverProbeWorker {
    pub(super) fn start(ctx: &egui::Context) -> std::io::Result<Self> {
        Self::start_with_probe(ctx.clone(), |probe_health| DriverProbe {
            pipe_ready: crate::driver::pipe_available(),
            health: probe_health.then(snug_win::driver_health::DriverHealth::probe),
        })
        .map(|(worker, _thread)| worker)
    }

    fn start_with_probe(
        ctx: egui::Context,
        mut probe: impl FnMut(bool) -> DriverProbe + Send + 'static,
    ) -> std::io::Result<(Self, JoinHandle<()>)> {
        let (requests, request_rx) = std::sync::mpsc::channel();
        let (result_tx, results) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("snug-driver-status".into())
            .spawn(move || {
                while let Ok(probe_health) = request_rx.recv() {
                    if result_tx.send(probe(probe_health)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            })?;
        // Windows health queries can block. Dropping the channels asks the worker
        // to exit after its current probe; app shutdown must never join it.
        Ok((
            Self {
                requests,
                results,
                pending: false,
            },
            thread,
        ))
    }

    pub(super) fn request(&mut self, probe_health: bool) -> bool {
        if self.pending || self.requests.send(probe_health).is_err() {
            return false;
        }
        self.pending = true;
        true
    }

    pub(super) fn try_recv(&mut self) -> Result<DriverProbe, std::sync::mpsc::TryRecvError> {
        let result = self.results.try_recv();
        if !matches!(result, Err(std::sync::mpsc::TryRecvError::Empty)) {
            self.pending = false;
        }
        result
    }
}

#[cfg(test)]
mod driver_probe_worker_tests {
    use super::*;
    use std::sync::mpsc::{self, TryRecvError};
    use std::time::{Duration, Instant};

    fn receive(worker: &mut DriverProbeWorker) -> DriverProbe {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match worker.try_recv() {
                Ok(probe) => return probe,
                Err(TryRecvError::Empty) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(1));
                }
                _ => panic!("driver probe did not return"),
            }
        }
    }

    #[test]
    fn driver_probe_reuses_one_worker_and_forwards_each_health_request() {
        let (calls, observed) = mpsc::channel();
        let (mut worker, thread) =
            DriverProbeWorker::start_with_probe(egui::Context::default(), move |health| {
                calls.send((std::thread::current().id(), health)).unwrap();
                DriverProbe {
                    pipe_ready: true,
                    health: None,
                }
            })
            .unwrap();
        let mut identity = None;
        for health in [false, true, false, true] {
            assert!(worker.request(health));
            assert!(receive(&mut worker).pipe_ready);
            let (id, requested_health) = observed.recv_timeout(Duration::from_secs(2)).unwrap();
            assert_eq!(requested_health, health);
            assert_ne!(id, std::thread::current().id());
            assert_eq!(*identity.get_or_insert(id), id);
        }
        drop(worker);
        thread.join().unwrap();
    }

    #[test]
    fn driver_probe_ui_never_waits_or_queues_more_than_one_request() {
        let (entered, started) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        let (mut worker, thread) =
            DriverProbeWorker::start_with_probe(egui::Context::default(), move |_| {
                entered.send(()).unwrap();
                blocked.recv_timeout(Duration::from_secs(2)).unwrap();
                DriverProbe {
                    pipe_ready: true,
                    health: None,
                }
            })
            .unwrap();
        assert!(worker.request(false));
        started.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(matches!(worker.try_recv(), Err(TryRecvError::Empty)));
        for _ in 0..100 {
            assert!(!worker.request(true));
        }
        release.send(()).unwrap();
        assert!(receive(&mut worker).pipe_ready);
        assert!(
            started.try_recv().is_err(),
            "no second request may have queued"
        );
        drop(worker);
        thread.join().unwrap();
    }

    #[test]
    fn driver_probe_drop_does_not_join_a_blocked_windows_probe() {
        let (entered, started) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        let (mut worker, thread) =
            DriverProbeWorker::start_with_probe(egui::Context::default(), move |_| {
                entered.send(()).unwrap();
                blocked.recv_timeout(Duration::from_secs(2)).unwrap();
                DriverProbe {
                    pipe_ready: true,
                    health: None,
                }
            })
            .unwrap();
        assert!(worker.request(false));
        started.recv_timeout(Duration::from_secs(2)).unwrap();
        let (dropped, confirmed) = mpsc::channel();
        let dropper = std::thread::spawn(move || {
            drop(worker);
            dropped.send(()).unwrap();
        });
        let returned_without_probe = confirmed.recv_timeout(Duration::from_millis(500)).is_ok();
        release.send(()).unwrap();
        dropper.join().unwrap();
        thread.join().unwrap();
        assert!(
            returned_without_probe,
            "closing settings state must not wait for Windows"
        );
    }

    #[test]
    fn driver_probe_stops_after_result_channel_disconnects() {
        let (calls, observed) = mpsc::channel();
        let (worker, thread) =
            DriverProbeWorker::start_with_probe(egui::Context::default(), move |_| {
                calls.send(()).unwrap();
                DriverProbe {
                    pipe_ready: true,
                    health: None,
                }
            })
            .unwrap();
        let DriverProbeWorker {
            requests, results, ..
        } = worker;
        drop(results);
        requests.send(false).unwrap();
        thread.join().unwrap();
        assert_eq!(observed.try_iter().count(), 1);
        assert!(
            requests.send(true).is_err(),
            "worker must stop even while requests remain connected"
        );
    }
}

pub(super) fn start_settings_probe<T: Send + 'static>(
    ctx: &egui::Context,
    name: &str,
    probe: impl FnOnce() -> T + Send + 'static,
) -> std::io::Result<std::sync::mpsc::Receiver<T>> {
    let (sender, receiver) = std::sync::mpsc::channel();
    let repaint = ctx.clone();
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let result = probe();
            if sender.send(result).is_ok() {
                repaint.request_repaint();
            }
        })?;
    Ok(receiver)
}

#[test]
fn settings_status_probe_does_not_wait_for_windows() {
    use std::sync::mpsc::{self, TryRecvError};
    use std::time::Duration;

    let (release, waiting) = mpsc::channel();
    let result = start_settings_probe(
        &egui::Context::default(),
        "test-settings-probe",
        move || waiting.recv_timeout(Duration::from_secs(2)) == Ok(()),
    )
    .unwrap();
    assert_eq!(result.try_recv(), Err(TryRecvError::Empty));
    release.send(()).unwrap();
    assert_eq!(result.recv_timeout(Duration::from_secs(2)), Ok(true));
}
