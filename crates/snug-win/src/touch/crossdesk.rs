//! CrossDesk's recorded absolute-pointer protocol, ported from snug-win
//! f350bdd77d32 CrossDeskTouch (upstream iOS 1.7.6 / Android 1.7.8).
//! Only the selected provider's injected, CrossDesk-marked events reach here.

use snug_core::{
    Point,
    touch::{TouchInput, TouchInputKind, TouchTranslator},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PointerKind {
    Move,
    Down,
    Drag,
    Up,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct PointerEvent {
    pub kind: PointerKind,
    pub point: Point,
    pub time: f64,
}

impl PointerEvent {
    fn input(self, kind: TouchInputKind) -> FingerInput {
        FingerInput::Touch(TouchInput::new(kind, self.point.x, self.point.y, self.time))
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) enum FingerInput {
    Touch(TouchInput),
    Hold,
    Slide,
}

#[derive(Debug, Default)]
pub(super) struct Normalized {
    pub before: Vec<FingerInput>,
    pub current: Option<FingerInput>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum FeedKind {
    #[default]
    Unknown,
    Finger,
    Button,
    Cursor,
}

const CLIENT_HOLD: f64 = 0.35;
const HOLD_AFTER_DOWN: f64 = TouchTranslator::HOLD_DURATION - CLIENT_HOLD;
const TOUCH_MOVE_LEAD: f64 = 0.02;
const BUTTON_PRESS_LAG: f64 = 0.6;
const SLIDE_END: f64 = 0.3;
const LANDING_GAP: f64 = 0.15;
const LANDING_JUMP: f64 = 80.0;
const PAUSE_GAP: f64 = 0.06;
const GESTURE_GAP: f64 = 0.25;
const SAME_PLACE: f64 = 0.5;

#[derive(Debug, Default)]
pub(super) struct CrossDeskTouch {
    pub feed: FeedKind,
    has_press: bool,
    virtual_press: bool,
    press_down: Option<PointerEvent>,
    press_held: bool,
    slide: Option<PointerEvent>,
    paused: Option<PointerEvent>,
    candidate: Option<PointerEvent>,
    landing: Option<PointerEvent>,
    last: Option<PointerEvent>,
    cursor_run: usize,
    strays: usize,
}

impl CrossDeskTouch {
    pub fn deadline(&self) -> Option<f64> {
        self.paused
            .map(|p| p.time + TOUCH_MOVE_LEAD)
            .or_else(|| self.slide.map(|s| s.time + SLIDE_END))
    }

    pub fn tick(&mut self, time: f64) -> Vec<FingerInput> {
        let mut inputs = Vec::new();
        if let Some(p) = self.paused
            && time >= p.time + TOUCH_MOVE_LEAD
        {
            self.paused = None;
            inputs.extend(self.slide_on(p));
        }
        if let Some(s) = self.slide
            && time >= s.time + SLIDE_END
        {
            self.slide = None;
            inputs.push(s.input(TouchInputKind::Release));
        }
        inputs
    }

    pub fn normalize(&mut self, event: PointerEvent) -> Normalized {
        let normalized = self.take(event);
        self.track_landing(event);
        self.last = Some(event);
        normalized
    }

    fn take(&mut self, ev: PointerEvent) -> Normalized {
        let mut before = self.settle_paused(ev);
        if ev.kind == PointerKind::Down
            && self.feed != FeedKind::Button
            && self.presses_like_button(ev)
        {
            before.extend(self.interrupt_slide(ev.time));
            self.candidate = None;
            self.has_press = false;
            self.virtual_press = false;
            self.press_held = false;
            self.strays = 0;
            self.feed = FeedKind::Button;
        }
        self.vote(ev);
        if self.feed == FeedKind::Button && self.escapes_button(ev) {
            self.feed = FeedKind::Finger;
            self.candidate = self.last;
        }
        if self.feed == FeedKind::Button {
            let current = match ev.kind {
                PointerKind::Down => Some(ev.input(TouchInputKind::Press)),
                PointerKind::Drag => Some(ev.input(TouchInputKind::Drag)),
                PointerKind::Up => Some(ev.input(TouchInputKind::Release)),
                PointerKind::Move => None,
            };
            return Normalized { before, current };
        }
        let current = match ev.kind {
            PointerKind::Move => return self.handle_move(ev, before),
            PointerKind::Down => {
                before.extend(self.interrupt_slide(ev.time));
                self.candidate = None;
                self.has_press = true;
                if self.last.is_some_and(|last| {
                    last.kind == PointerKind::Move
                        && last.point.distance_to(ev.point) <= SAME_PLACE
                        && ev.time - last.time <= TOUCH_MOVE_LEAD
                }) {
                    self.virtual_press = false;
                    self.press_down = Some(ev);
                    self.press_held = false;
                    Some(ev.input(TouchInputKind::Press))
                } else {
                    // Relative cursor and virtual mouse bar clicks stay native.
                    self.virtual_press = true;
                    None
                }
            }
            PointerKind::Drag => {
                if !self.has_press || self.virtual_press {
                    return Normalized {
                        before,
                        current: None,
                    };
                }
                let down = self.press_down.expect("non-virtual press");
                if !self.press_held && down.point.distance_to(ev.point) <= SAME_PLACE {
                    return Normalized {
                        before,
                        current: None,
                    };
                }
                if !self.press_held {
                    self.press_held = true;
                    before.push(FingerInput::Hold);
                }
                Some(ev.input(TouchInputKind::Drag))
            }
            PointerKind::Up => {
                let current = if self.has_press && !self.virtual_press {
                    if !self.press_held
                        && ev.time - self.press_down.expect("non-virtual press").time
                            >= HOLD_AFTER_DOWN
                    {
                        before.push(FingerInput::Hold);
                    }
                    Some(ev.input(TouchInputKind::Release))
                } else {
                    None
                };
                self.has_press = false;
                self.virtual_press = false;
                self.press_held = false;
                current
            }
        };
        Normalized { before, current }
    }

    fn handle_move(&mut self, ev: PointerEvent, mut before: Vec<FingerInput>) -> Normalized {
        self.has_press = false;
        self.virtual_press = false;
        self.press_held = false;
        if self.feed != FeedKind::Finger {
            self.slide = None;
            self.candidate = None;
            return Normalized {
                before,
                current: None,
            };
        }
        if let Some(s) = self.slide {
            if landed(ev, s) {
                before.extend(self.interrupt_slide(ev.time));
                self.candidate = Some(ev);
                return Normalized {
                    before,
                    current: None,
                };
            }
            if ev.time - s.time >= PAUSE_GAP {
                self.paused = Some(ev);
                return Normalized {
                    before,
                    current: Some(PointerEvent { time: ev.time, ..s }.input(TouchInputKind::Drag)),
                };
            }
            self.slide = Some(ev);
            return Normalized {
                before,
                current: Some(ev.input(TouchInputKind::Drag)),
            };
        }
        if let Some(c) = self.candidate
            && ev.time - c.time < SLIDE_END
            && !landed(ev, c)
        {
            let distance = c.point.distance_to(ev.point);
            if distance <= SAME_PLACE {
                return Normalized {
                    before,
                    current: None,
                };
            }
            if distance < TouchTranslator::SLOP {
                self.paused = Some(ev);
                return Normalized {
                    before,
                    current: None,
                };
            }
            let mut inputs = self.slide_on(ev);
            let current = inputs.pop();
            before.extend(inputs);
            return Normalized { before, current };
        }
        self.candidate = Some(ev);
        Normalized {
            before,
            current: None,
        }
    }

    fn settle_paused(&mut self, ev: PointerEvent) -> Vec<FingerInput> {
        let Some(p) = self.paused.take() else {
            return Vec::new();
        };
        if ev.kind == PointerKind::Down
            && p.point.distance_to(ev.point) <= SAME_PLACE
            && ev.time - p.time <= TOUCH_MOVE_LEAD
        {
            Vec::new()
        } else {
            self.slide_on(p)
        }
    }

    fn slide_on(&mut self, ev: PointerEvent) -> Vec<FingerInput> {
        let mut inputs = Vec::new();
        if self.slide.is_none()
            && let Some(c) = self.candidate.take()
        {
            inputs.push(c.input(TouchInputKind::Press));
            inputs.push(FingerInput::Slide);
        }
        self.slide = Some(ev);
        inputs.push(ev.input(TouchInputKind::Drag));
        inputs
    }

    fn interrupt_slide(&mut self, time: f64) -> Vec<FingerInput> {
        self.slide
            .take()
            .map(|s| vec![PointerEvent { time, ..s }.input(TouchInputKind::Release)])
            .unwrap_or_default()
    }

    fn presses_like_button(&self, down: PointerEvent) -> bool {
        let (Some(land), Some(last)) = (self.landing, self.last) else {
            return false;
        };
        last.kind == PointerKind::Move
            && last.time > land.time
            && down.time - last.time <= TOUCH_MOVE_LEAD
            && last.point.distance_to(down.point) <= SAME_PLACE
            && land.point.distance_to(down.point) <= SAME_PLACE
            && last.time - land.time <= BUTTON_PRESS_LAG
    }

    fn escapes_button(&mut self, ev: PointerEvent) -> bool {
        let Some(last) = self.last.filter(|_| ev.kind == PointerKind::Move) else {
            self.strays = 0;
            return false;
        };
        let distance = last.point.distance_to(ev.point);
        if ev.time - last.time >= GESTURE_GAP {
            self.strays = usize::from(distance >= LANDING_JUMP);
        } else if self.strays > 0 && distance > SAME_PLACE {
            self.strays += 1;
        }
        if self.strays < 3 {
            return false;
        }
        self.strays = 0;
        true
    }

    fn track_landing(&mut self, ev: PointerEvent) {
        if ev.kind != PointerKind::Move {
            self.landing = None;
            return;
        }
        if self
            .landing
            .is_some_and(|land| land.point.distance_to(ev.point) <= SAME_PLACE)
        {
            return;
        }
        let quiet = self.last.is_none_or(|last| {
            last.kind != PointerKind::Move || ev.time - last.time >= GESTURE_GAP
        });
        self.landing = quiet.then_some(ev);
    }

    fn vote(&mut self, ev: PointerEvent) {
        if ev.kind != PointerKind::Move || self.has_press || self.slide.is_some() {
            return;
        }
        let Some(last) = self.last else {
            return;
        };
        if !(GESTURE_GAP..=10.0).contains(&(ev.time - last.time)) {
            return;
        }
        let distance = last.point.distance_to(ev.point);
        if distance <= SAME_PLACE {
            self.cursor_run += 1;
            if self.cursor_run >= 3 {
                self.feed = FeedKind::Cursor;
            }
        } else {
            self.cursor_run = 0;
            if distance >= LANDING_JUMP && self.feed != FeedKind::Button {
                self.feed = FeedKind::Finger;
            }
        }
    }
}

fn landed(ev: PointerEvent, previous: PointerEvent) -> bool {
    ev.time - previous.time >= LANDING_GAP && ev.point.distance_to(previous.point) >= LANDING_JUMP
}
