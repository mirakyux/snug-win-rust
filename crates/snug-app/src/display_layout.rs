use std::collections::BTreeMap;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use eframe::egui;
use snug_core::Rect;
use snug_win::display::{PhysicalMonitors, WinDisplay, WinPhoneDisplays};

const DESKTOP_REFRESH: Duration = Duration::from_secs(1);
const PHONE_REFRESH: Duration = Duration::from_millis(150);

#[derive(Clone)]
struct Request {
    desktop: bool,
    phones: Vec<u32>,
}

struct Sample {
    request: Request,
    desktop: Option<Arc<PhysicalMonitors>>,
    phones: BTreeMap<u32, (Rect, Rect, i32)>,
}

pub(crate) struct DisplayLayout {
    requests: mpsc::Sender<Request>,
    samples: mpsc::Receiver<Sample>,
    pending: bool,
    desktop: Option<Arc<PhysicalMonitors>>,
    phone_ids: Vec<u32>,
    phones: BTreeMap<u32, (Rect, Rect, i32)>,
    next_desktop: Instant,
    next_phone: Instant,
}

impl DisplayLayout {
    pub(crate) fn start(
        displays: Arc<WinPhoneDisplays>,
        ctx: egui::Context,
    ) -> std::io::Result<Self> {
        let (requests, request_rx) = mpsc::channel::<Request>();
        let (sample_tx, samples) = mpsc::channel();
        std::thread::Builder::new()
            .name("snug-display-layout".into())
            .spawn(move || {
                let display = WinDisplay::new();
                while let Ok(request) = request_rx.recv() {
                    let desktop = request
                        .desktop
                        .then(|| display.verified_physical_monitors())
                        .flatten()
                        .map(Arc::new);
                    let phones = request
                        .phones
                        .iter()
                        .filter_map(|&id| {
                            displays
                                .phone_layout_and_scale_of(id)
                                .map(|layout| (id, layout))
                        })
                        .collect();
                    if sample_tx
                        .send(Sample {
                            request,
                            desktop,
                            phones,
                        })
                        .is_err()
                    {
                        break;
                    }
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                }
            })?;
        let now = Instant::now();
        Ok(Self {
            requests,
            samples,
            pending: false,
            desktop: None,
            phone_ids: Vec::new(),
            phones: BTreeMap::new(),
            next_desktop: now,
            next_phone: now,
        })
    }

    pub(crate) fn refresh(&mut self, desktop_open: bool, phone_ids: &[u32]) {
        let now = Instant::now();
        if !desktop_open {
            self.desktop = None;
            self.next_desktop = now;
        }
        if self.phone_ids != phone_ids {
            self.phone_ids = phone_ids.to_vec();
            self.phones.retain(|id, _| phone_ids.contains(id));
            self.next_phone = now;
        }
        if let Ok(sample) = self.samples.try_recv() {
            self.pending = false;
            if sample.request.desktop && desktop_open {
                self.desktop = sample.desktop;
            }
            if !sample.request.phones.is_empty() && sample.request.phones == phone_ids {
                self.phones = sample.phones;
            }
        }
        if self.pending {
            return;
        }
        let request = Request {
            desktop: desktop_open && now >= self.next_desktop,
            phones: if now >= self.next_phone {
                phone_ids.to_vec()
            } else {
                Vec::new()
            },
        };
        if (request.desktop || !request.phones.is_empty())
            && self.requests.send(request.clone()).is_ok()
        {
            self.pending = true;
            if request.desktop {
                self.next_desktop = now + DESKTOP_REFRESH;
            }
            if !request.phones.is_empty() {
                self.next_phone = now + PHONE_REFRESH;
            }
        }
    }

    pub(crate) fn phone_bounds(&self, display_id: u32) -> Option<(Rect, Rect)> {
        self.phones
            .get(&display_id)
            .map(|&(bounds, bar, _)| (bounds, bar))
    }

    pub(crate) fn phone_scale_percent(&self, display_id: u32) -> Option<i32> {
        self.phones.get(&display_id).map(|&(_, _, scale)| scale)
    }

    pub(crate) fn desktop_monitors(&mut self) -> Option<Arc<PhysicalMonitors>> {
        if !self.desktop.as_ref()?.geometry_is_current() {
            self.desktop = None;
            self.next_desktop = Instant::now();
            return None;
        }
        self.desktop.clone()
    }
}

#[cfg(test)]
#[test]
fn phone_layout_ignores_an_in_flight_result_for_the_previous_screen() {
    let (requests, request_rx) = mpsc::channel();
    let (sample_tx, samples) = mpsc::channel();
    let now = Instant::now();
    let mut layout = DisplayLayout {
        requests,
        samples,
        pending: false,
        desktop: None,
        phone_ids: Vec::new(),
        phones: BTreeMap::new(),
        next_desktop: now,
        next_phone: now,
    };
    layout.refresh(false, &[1]);
    assert_eq!(layout.phone_bounds(1), None);
    let first = request_rx.try_recv().unwrap();
    assert_eq!(first.phones, vec![1]);
    layout.refresh(false, &[2, 3]);
    assert_eq!(layout.phone_bounds(2), None);
    assert!(request_rx.try_recv().is_err());

    let bounds = (
        Rect::new(-100.0, 0.0, 100.0, 200.0),
        Rect::new(-100.0, 190.0, 100.0, 10.0),
    );
    sample_tx
        .send(Sample {
            request: first,
            desktop: None,
            phones: BTreeMap::from([(1, (bounds.0, bounds.1, 100))]),
        })
        .unwrap();
    layout.refresh(false, &[2, 3]);
    assert_eq!(layout.phone_bounds(2), None);
    assert_eq!(layout.phone_scale_percent(1), None);
    assert_eq!(layout.phone_scale_percent(2), None);
    let second = request_rx.try_recv().unwrap();
    assert_eq!(second.phones, vec![2, 3]);
    sample_tx
        .send(Sample {
            request: second,
            desktop: None,
            phones: BTreeMap::from([
                (2, (bounds.0, bounds.1, 175)),
                (3, (bounds.1, bounds.0, 150)),
            ]),
        })
        .unwrap();
    layout.refresh(false, &[2, 3]);
    assert_eq!(layout.phone_bounds(2), Some(bounds));
    assert_eq!(layout.phone_scale_percent(3), Some(150));
    assert_eq!(layout.phone_scale_percent(2), Some(175));
    layout.refresh(false, &[]);
    assert_eq!(layout.phone_bounds(3), None);
    assert_eq!(layout.phone_scale_percent(2), None);
}
