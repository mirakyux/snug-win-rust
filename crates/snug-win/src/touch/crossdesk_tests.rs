use super::crossdesk::{FeedKind, Normalized};
use super::*;
use snug_core::MomentumPhase;

fn pointer(kind: PointerKind, x: f64, y: f64, time: f64) -> PointerEvent {
    PointerEvent {
        kind,
        point: Point::new(x, y),
        time,
    }
}

fn kinds(normalized: Normalized) -> Vec<&'static str> {
    normalized
        .before
        .into_iter()
        .chain(normalized.current)
        .map(|input| match input {
            FingerInput::Hold => "hold",
            FingerInput::Slide => "slide",
            FingerInput::Touch(TouchInput {
                kind: TouchInputKind::Press,
                ..
            }) => "press",
            FingerInput::Touch(TouchInput {
                kind: TouchInputKind::Drag,
                ..
            }) => "drag",
            FingerInput::Touch(TouchInput {
                kind: TouchInputKind::Release,
                ..
            }) => "release",
        })
        .collect()
}

fn android_down(
    touch: &mut CrossDeskTouch,
    x: f64,
    y: f64,
    time: f64,
    lead: f64,
) -> Vec<&'static str> {
    assert!(kinds(touch.normalize(pointer(PointerKind::Move, x, y, time))).is_empty());
    assert!(kinds(touch.normalize(pointer(PointerKind::Move, x, y, time + lead))).is_empty());
    kinds(touch.normalize(pointer(PointerKind::Down, x, y, time + lead + 0.0005)))
}

#[test]
fn android_button_feed_accepts_slow_landing_and_never_invents_an_ios_hold() {
    for lead in [0.04, 0.55] {
        let mut touch = CrossDeskTouch::default();
        assert_eq!(android_down(&mut touch, 300.0, 400.0, 1.0, lead), ["press"]);
        assert_eq!(touch.feed, FeedKind::Button);
        assert_eq!(
            kinds(touch.normalize(pointer(PointerKind::Drag, 300.0, 360.0, 1.6))),
            ["drag"]
        );
        assert_eq!(
            kinds(touch.normalize(pointer(PointerKind::Up, 300.0, 360.0, 1.65))),
            ["release"]
        );
        assert!(touch.deadline().is_none());
    }
}

#[test]
fn ios_tap_stationary_noise_hold_and_virtual_mouse_bar_stay_distinct() {
    let mut touch = CrossDeskTouch::default();
    assert!(kinds(touch.normalize(pointer(PointerKind::Move, 200.0, 300.0, 1.0))).is_empty());
    assert_eq!(
        kinds(touch.normalize(pointer(PointerKind::Down, 200.0, 300.0, 1.0005))),
        ["press"]
    );
    assert!(kinds(touch.normalize(pointer(PointerKind::Drag, 200.0, 300.0, 1.05))).is_empty());
    assert_eq!(
        kinds(touch.normalize(pointer(PointerKind::Up, 200.0, 300.0, 1.051))),
        ["release"]
    );

    touch.normalize(pointer(PointerKind::Move, 200.0, 300.0, 2.0));
    assert_eq!(
        kinds(touch.normalize(pointer(PointerKind::Down, 200.0, 300.0, 2.0005))),
        ["press"]
    );
    assert_eq!(
        kinds(touch.normalize(pointer(PointerKind::Up, 200.0, 300.0, 2.16))),
        ["hold", "release"]
    );

    let mut touch = CrossDeskTouch::default();
    for event in [
        pointer(PointerKind::Down, 200.0, 300.0, 1.0),
        pointer(PointerKind::Drag, 230.0, 300.0, 1.2),
        pointer(PointerKind::Up, 230.0, 300.0, 1.4),
    ] {
        assert!(
            kinds(touch.normalize(event)).is_empty(),
            "virtual bar input must remain native"
        );
    }
}

#[test]
fn button_feed_can_switch_to_ios_finger_or_relative_cursor_feed() {
    let mut touch = CrossDeskTouch::default();
    android_down(&mut touch, 300.0, 400.0, 1.0, 0.04);
    touch.normalize(pointer(PointerKind::Drag, 300.0, 360.0, 1.06));
    touch.normalize(pointer(PointerKind::Up, 300.0, 300.0, 1.1));
    let mut inputs = Vec::new();
    for i in 0..8 {
        inputs.extend(kinds(touch.normalize(pointer(
            PointerKind::Move,
            600.0,
            900.0 - i as f64 * 15.0,
            3.0 + i as f64 * 0.016,
        ))));
    }
    assert_eq!(touch.feed, FeedKind::Finger);
    assert_eq!(&inputs[..2], &["press", "slide"]);
    assert!(matches!(
        &touch.tick(4.0)[..],
        [FingerInput::Touch(TouchInput {
            kind: TouchInputKind::Release,
            ..
        })]
    ));

    let mut touch = CrossDeskTouch::default();
    android_down(&mut touch, 300.0, 400.0, 1.0, 0.04);
    touch.normalize(pointer(PointerKind::Drag, 300.0, 360.0, 1.06));
    touch.normalize(pointer(PointerKind::Up, 300.0, 300.0, 1.1));
    for i in 0..3 {
        touch.normalize(pointer(
            PointerKind::Move,
            300.0,
            300.0 + i as f64 * 20.0,
            2.0 + i as f64,
        ));
        touch.normalize(pointer(
            PointerKind::Move,
            300.0,
            320.0 + i as f64 * 20.0,
            2.016 + i as f64,
        ));
    }
    assert_eq!(touch.feed, FeedKind::Cursor);
    assert!(touch.deadline().is_none());
}

fn engine() -> HookEngine {
    let mut engine = HookEngine::new();
    engine.set_region(Some(TouchRegion {
        frame: Rect::new(-3000.0, -3000.0, 6000.0, 6000.0),
        scale: 2.0,
        close_button: None,
    }));
    engine
}

fn raw_event(engine: &mut HookEngine, event: PointerEvent) -> HookBatch {
    let kind = match event.kind {
        PointerKind::Move | PointerKind::Drag => TouchInputKind::Drag,
        PointerKind::Down => TouchInputKind::Press,
        PointerKind::Up => TouchInputKind::Release,
    };
    engine.crossdesk_event(kind, event.point, event.time)
}

fn finger_warmup(engine: &mut HookEngine) {
    for event in [
        pointer(PointerKind::Move, 100.0, 100.0, 0.0),
        pointer(PointerKind::Down, 100.0, 100.0, 0.0005),
        pointer(PointerKind::Up, 100.0, 100.0, 0.001),
        pointer(PointerKind::Move, 300.0, 400.0, 1.0),
    ] {
        raw_event(engine, event);
    }
    assert_eq!(engine.crossdesk_touch.feed, FeedKind::Finger);
}

#[test]
fn ios_move_only_slide_uses_deadlines_and_scroll_disabled_never_fabricates_buttons() {
    for allow_scroll in [true, false] {
        let mut engine = engine();
        finger_warmup(&mut engine);
        engine.set_options(TouchOptions {
            allow_scroll,
            ..Default::default()
        });
        let batch = raw_event(&mut engine, pointer(PointerKind::Move, 302.0, 402.2, 1.08));
        assert!(
            batch.actions.is_empty(),
            "a small wobble must wait for a possible Android down"
        );
        let due = engine.crossdesk_touch.deadline().unwrap();
        assert!(replay_timeout(&engine, false, 1.08) <= Duration::from_millis(21));
        let batch = engine.crossdesk_tick(due);
        assert_eq!(batch.actions.iter().filter(|action| matches!(action, ReplayAction::Scroll(step) if step.phase == ScrollPhase::Began)).count(), usize::from(allow_scroll));
        let batch = raw_event(&mut engine, pointer(PointerKind::Move, 300.0, 490.0, 1.116));
        assert_eq!(batch.pass_original, !allow_scroll);
        assert!(
            batch
                .actions
                .iter()
                .all(|action| matches!(action, ReplayAction::Scroll(_)))
        );
        let due = engine.crossdesk_touch.deadline().unwrap();
        let batch = engine.crossdesk_tick(due);
        assert_eq!(batch.actions.iter().filter(|action| matches!(action, ReplayAction::Scroll(step) if step.phase == ScrollPhase::Ended)).count(), usize::from(allow_scroll));
        assert!(engine.crossdesk_touch.deadline().is_none());
    }
}

#[test]
fn android_wobble_after_ios_slide_does_not_start_a_synthetic_scroll() {
    let mut engine = engine();
    finger_warmup(&mut engine);
    raw_event(&mut engine, pointer(PointerKind::Move, 300.0, 440.0, 1.016));
    raw_event(&mut engine, pointer(PointerKind::Move, 300.0, 490.0, 1.032));
    let due = engine.crossdesk_touch.deadline().unwrap();
    engine.crossdesk_tick(due);
    while engine.momentum_frame().is_some() {}
    for event in [
        pointer(PointerKind::Move, 600.0, 900.0, 2.0),
        pointer(PointerKind::Move, 602.0, 902.2, 2.08),
        pointer(PointerKind::Down, 602.0, 902.2, 2.0805),
    ] {
        let batch = raw_event(&mut engine, event);
        assert!(!batch.actions.iter().any(|action| matches!(action, ReplayAction::Scroll(step) if step.phase == ScrollPhase::Began)));
    }
    let batch = raw_event(&mut engine, pointer(PointerKind::Up, 602.0, 902.2, 2.081));
    assert!(batch.actions.iter().any(|action| matches!(
        action,
        ReplayAction::Injection(Injection::Button {
            down: true,
            right: false,
            ..
        })
    )));
    assert!(
        !batch
            .actions
            .iter()
            .any(|action| matches!(action, ReplayAction::Scroll(_)))
    );
}

#[derive(Default, Debug)]
struct Stats {
    clicks: usize,
    selections: usize,
    right_clicks: usize,
    closes: usize,
    slides: usize,
    flings: usize,
    coast_stops: usize,
    swallowed_moves: usize,
}

fn count(stats: &mut Stats, batch: &HookBatch, kind: Option<PointerKind>, coasting: bool) {
    let left_down = batch.actions.iter().any(|action| {
        matches!(
            action,
            ReplayAction::Injection(Injection::Button {
                down: true,
                right: false,
                ..
            })
        )
    });
    if left_down {
        if kind == Some(PointerKind::Up) {
            stats.clicks += 1;
        } else {
            stats.selections += 1;
        }
    }
    for action in &batch.actions {
        match action {
            ReplayAction::Injection(Injection::Button {
                down: true,
                right: true,
                ..
            }) => stats.right_clicks += 1,
            ReplayAction::CloseWindow { .. } => stats.closes += 1,
            ReplayAction::Scroll(step) if step.phase == ScrollPhase::Began => stats.slides += 1,
            ReplayAction::Scroll(step) if step.phase == ScrollPhase::Ended && coasting => {
                stats.flings += 1
            }
            ReplayAction::Scroll(step)
                if step.momentum == MomentumPhase::End && kind == Some(PointerKind::Down) =>
            {
                stats.coast_stops += 1
            }
            _ => {}
        }
    }
    if kind == Some(PointerKind::Move) && !batch.pass_original {
        stats.swallowed_moves += 1;
    }
}

fn advance(engine: &mut HookEngine, stats: &mut Stats, coast_clock: &mut f64, target: f64) {
    loop {
        let frame = engine
            .is_coasting()
            .then_some(*coast_clock + 1.0 / Momentum::FRAME_RATE);
        let due = engine.crossdesk_touch.deadline();
        if let Some(frame) =
            frame.filter(|frame| *frame <= target && *frame < due.unwrap_or(f64::INFINITY))
        {
            *coast_clock = frame;
            engine.momentum_frame();
        } else if let Some(due) = due.filter(|due| *due <= target) {
            let batch = engine.crossdesk_tick(due);
            let flings = stats.flings;
            count(stats, &batch, None, engine.is_coasting());
            if stats.flings != flings {
                *coast_clock = due;
            }
        } else {
            break;
        }
    }
}

fn recording(fixture: &str, close_button: Option<CloseButton>) -> (Stats, FeedKind) {
    let mut engine = engine();
    engine.regions[0].close_button = close_button;
    let mut stats = Stats::default();
    let mut coast_clock = 0.0;
    let mut time = 0.0;
    let mut grammar = false;
    let mut normalizer = CrossDeskTouch::default();
    let mut grammar_input = |input: FingerInput| match input {
        FingerInput::Touch(TouchInput {
            kind: TouchInputKind::Press,
            ..
        }) => {
            assert!(!grammar, "nested press in recorded protocol");
            grammar = true;
        }
        FingerInput::Touch(TouchInput {
            kind: TouchInputKind::Release,
            ..
        }) => {
            assert!(grammar, "release without press in recorded protocol");
            grammar = false;
        }
        _ => assert!(
            grammar,
            "gesture evidence without press in recorded protocol"
        ),
    };
    for line in fixture.lines().filter(|line| !line.starts_with('#')) {
        let mut fields = line.split_whitespace();
        let event_time = fields.next().unwrap().parse::<f64>().unwrap();
        let kind = match fields.next().unwrap() {
            "move" => PointerKind::Move,
            "Ldown" => PointerKind::Down,
            "Ldrag" => PointerKind::Drag,
            "Lup" => PointerKind::Up,
            _ => unreachable!(),
        };
        let (x, y) = fields.next().unwrap().split_once(',').unwrap();
        let event = pointer(kind, x.parse().unwrap(), y.parse().unwrap(), event_time);
        while let Some(due) = normalizer.deadline().filter(|due| *due <= event.time) {
            for input in normalizer.tick(due) {
                grammar_input(input);
            }
        }
        let normalized = normalizer.normalize(event);
        for input in normalized.before.into_iter().chain(normalized.current) {
            grammar_input(input);
        }

        advance(&mut engine, &mut stats, &mut coast_clock, event.time);
        let batch = raw_event(&mut engine, event);
        let flings = stats.flings;
        count(&mut stats, &batch, Some(event.kind), engine.is_coasting());
        if stats.flings != flings {
            coast_clock = event.time;
        }
        time = event.time;
    }
    while let Some(due) = normalizer.deadline() {
        for input in normalizer.tick(due) {
            grammar_input(input);
        }
    }
    assert!(!grammar, "unterminated touch in recorded protocol");
    advance(&mut engine, &mut stats, &mut coast_clock, time + 5.0);
    (stats, engine.crossdesk_touch.feed)
}

#[test]
fn recorded_crossdesk_protocols_preserve_upstream_gesture_counts() {
    let (ios, _) = recording(include_str!("fixtures/ios-1.7.6-absolute.txt"), None);
    assert_eq!(
        (
            ios.clicks,
            ios.coast_stops,
            ios.right_clicks,
            ios.selections,
            ios.slides
        ),
        (11, 2, 4, 1, 14),
        "{ios:?}"
    );
    assert!(ios.flings > 0);

    let (relative, _) = recording(include_str!("fixtures/ios-1.7.6-relative.txt"), None);
    assert_eq!(
        (
            relative.slides,
            relative.swallowed_moves,
            relative.clicks,
            relative.selections
        ),
        (0, 0, 10, 3),
        "{relative:?}"
    );

    let (close, _) = recording(
        include_str!("fixtures/ios-1.7.6-absolute.txt"),
        Some(CloseButton {
            frame: Rect::new(733.0, -550.0, 20.0, 20.0),
            window_handle: 7,
            window_frame: Rect::ZERO,
        }),
    );
    assert_eq!((close.closes, close.clicks), (2, 9), "{close:?}");

    let (android, feed) = recording(include_str!("fixtures/android-1.7.8-absolute.txt"), None);
    assert_eq!(
        (
            android.selections,
            android.slides,
            android.clicks,
            android.coast_stops,
            android.right_clicks
        ),
        (0, 3, 5, 1, 0),
        "{android:?}"
    );
    assert!(android.flings > 0);
    assert_eq!(feed, FeedKind::Button);
}

#[test]
fn session_reset_during_injection_releases_the_in_flight_down_before_any_later_action() {
    #[derive(Default)]
    struct ResetOnDown {
        output: Mutex<Vec<Injection>>,
        hook: Mutex<Option<std::sync::Weak<TouchHook>>>,
    }
    impl InputInjector for ResetOnDown {
        fn apply(&self, injection: Injection) {
            self.output.lock().unwrap().push(injection);
            if matches!(injection, Injection::Button { down: true, right: false, .. }) {
                let hook = self.hook.lock().unwrap().take().and_then(|hook| hook.upgrade());
                if let Some(hook) = hook {
                    // Force the exact interleaving after the down is accepted,
                    // before the replay loop checks its following action.
                    hook.reset_session();
                }
            }
        }
    }
    let recorder = Arc::new(ResetOnDown::default());
    let injector: Arc<dyn InputInjector> = recorder.clone();
    let hook = Arc::new(TouchHook::with_parts(injector.clone(), Arc::new(NoopEvents)));
    hook.set_crossdesk_enabled(true);
    *recorder.hook.lock().unwrap() = Some(Arc::downgrade(&hook));
    let route = hook.input_route.load(Ordering::Acquire);
    let at = Point::new(300.0, 350.0);
    let down = Injection::Button { at, down: true, right: false };
    let job = ReplayJob {
        route,
        actions: vec![
            ReplayAction::Injection(down),
            ReplayAction::Wait(Duration::from_millis(4)),
            ReplayAction::Injection(Injection::MoveTo(Point::new(300.0, 410.0))),
        ],
    };
    let mut buttons = ReplayButtons { input_route: hook.input_route.clone(), route, held: [false; 2] };
    let mut accumulator = ScrollAccumulator::default();
    for _ in 0..2 {
        run_actions(&injector, &hook.engine, &hook.desktop, &hook.events, &mut accumulator, &job, &mut buttons);
    }
    assert_eq!(*recorder.output.lock().unwrap(), vec![down, Injection::ReleaseButton { right: false }]);
    assert_eq!(buttons.held, [false; 2]);
    assert_ne!(route, hook.input_route.load(Ordering::Acquire));
}
