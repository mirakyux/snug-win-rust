use super::*;
use crate::desk::test_support::Harness;
use std::time::Duration;

#[test]
fn set_wanted_adds_screen_and_reports_ready() {
    let harness = Harness::new();
    assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Off);

    harness.desk.set_wanted(true);
    harness.desk.idle();

    let state = harness.desk.state();
    assert_eq!(state.screen_phase, PhoneScreenPhase::Ready);
    assert_eq!(state.display_id, Some(1001));
    assert!(state.list_visible);
    assert!(harness.displays.is_online(1001));
    assert_eq!(harness.displays.create_calls(), 1);
    assert_eq!(
        harness.displays.create_names(),
        vec![harness.desk.screen_name()]
    );
    assert_eq!(
        harness.displays.width_of(1001),
        Some(harness.desk.fit().base_width()),
        "建屏用当前 fit 的基础宽度"
    );
}

#[test]
fn set_wanted_uses_the_current_configured_screen_name() {
    let harness = Harness::new();
    harness
        .desk
        .update_wish("书房平板", ScreenFit::standard(), harness.desk.behavior());
    ready_screen(&harness);

    harness.desk.set_wanted(false);
    harness.desk.idle();
    harness
        .desk
        .update_wish("客厅平板", ScreenFit::standard(), harness.desk.behavior());
    ready_screen(&harness);

    assert_eq!(
        harness.displays.create_names(),
        vec!["书房平板", "客厅平板"]
    );
}

#[test]
fn set_wanted_false_retires_screen_and_resets_lists() {
    let harness = Harness::new();
    harness.desk.set_wanted(true);
    harness.desk.idle();

    harness.desk.set_wanted(false);
    harness.desk.idle();

    let state = harness.desk.state();
    assert_eq!(state.screen_phase, PhoneScreenPhase::Off);
    assert_eq!(state.display_id, None);
    assert!(state.list_visible);
    assert!(state.quitting.is_empty());
    assert!(state.closing.is_empty());
    assert_eq!(harness.displays.retire_calls(), 1);
    assert!(!harness.displays.is_online(1001));
}

#[test]
fn create_failure_is_retried_three_times_then_given_up() {
    let harness = Harness::new();
    harness.displays.fail_creates(100);

    harness.desk.set_wanted(true);
    harness.desk.idle();

    let state = harness.desk.state();
    assert_eq!(state.screen_phase, PhoneScreenPhase::Failed);
    assert_eq!(
        state.screen_failure,
        Some(PhoneScreenErrorKind::CreateFailed)
    );
    assert!(state.screen_retry_exhausted);
    assert_eq!(harness.displays.create_calls(), 4, "首次 + 三次重试");
    // 放弃后不再挂着重试任务。
    assert!(harness.desk.pending_retry_is_none());

    harness.desk.set_wanted(false);
    harness.desk.idle();
    let state = harness.desk.state();
    assert_eq!(state.screen_phase, PhoneScreenPhase::Off);
    assert_eq!(state.screen_failure, None);
    assert!(!state.screen_retry_exhausted);
}

#[test]
fn late_cleanup_does_not_restart_exhausted_creation_retries() {
    for (failure, attempts) in [
        (PhoneScreenErrorKind::NeverOnline, 4),
        (PhoneScreenErrorKind::TargetInactive, 4),
        (PhoneScreenErrorKind::SharedSource, 4),
        (PhoneScreenErrorKind::PhysicalDisplayLost, 1),
        (PhoneScreenErrorKind::PrimaryChanged, 1),
        (PhoneScreenErrorKind::PhysicalIdentityUncertain, 1),
    ] {
        let harness = Harness::new();
        harness.displays.fail_creates(attempts - 1);
        harness.displays.fail_after_online_with(failure);

        harness.desk.set_wanted(true);
        harness.desk.idle();
        assert_eq!(harness.displays.create_calls(), attempts);
        assert!(harness.desk.retiring());
        assert!(harness.desk.state().screen_retry_exhausted, "{failure:?}");

        harness.displays.bring_offline();
        harness.desk.settle_displays();
        harness.desk.displays_changed();
        harness.desk.settle_displays();
        harness.desk.idle();

        assert!(!harness.desk.retiring());
        assert_eq!(harness.displays.retire_calls(), 1);
        assert_eq!(harness.displays.create_calls(), attempts);
        let state = harness.desk.state();
        assert_eq!(state.screen_phase, PhoneScreenPhase::Failed);
        assert_eq!(state.screen_failure, Some(failure));
        assert!(state.screen_retry_exhausted);
        assert!(harness.desk.pending_retry_is_none());

        harness.desk.retry_exhausted_screen();
        harness.desk.idle();
        assert_eq!(harness.displays.create_calls(), attempts + 1);
        let state = harness.desk.state();
        assert_eq!(state.screen_phase, PhoneScreenPhase::Ready);
        assert_eq!(state.screen_failure, None);
        assert!(!state.screen_retry_exhausted);
        assert!(harness.states().iter().all(|state| {
            state.screen_phase != PhoneScreenPhase::Preparing
                || (state.screen_failure.is_none() && !state.screen_retry_exhausted)
        }));
    }
}

#[test]
fn persistent_physical_loss_waits_for_explicit_retry() {
    let harness = Harness::new();
    harness
        .displays
        .physical_loss_on_create
        .store(true, Ordering::SeqCst);
    harness.desk.set_wanted(true);
    harness.desk.idle();
    assert!(harness.desk.state().screen_retry_exhausted);
    harness.desk.inner.slot.call(|core| core.reconcile());
    harness.desk.retry_failed_screen();
    let requested = ScreenFit::new(0.75);
    harness.desk.set_fit(requested.clone());
    harness.desk.idle();
    assert_eq!(harness.displays.create_calls(), 1);
    harness.desk.retry_exhausted_screen();
    harness.desk.idle();
    assert_eq!(harness.displays.create_calls(), 2);
    assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Ready);
    assert_eq!(harness.displays.fit_of(1001), Some(requested));
}

#[test]
fn queued_manual_retries_restart_the_exhausted_budget_once() {
    let harness = Harness::new();
    harness.displays.fail_creates(8);
    harness.desk.set_wanted(true);
    harness.desk.idle();
    assert_eq!(harness.displays.create_calls(), 4);

    let desk = harness.desk.clone();
    harness.desk.inner.slot.call(move |_| {
        desk.retry_exhausted_screen();
        desk.retry_exhausted_screen();
    });
    harness.desk.idle();

    assert_eq!(harness.displays.create_calls(), 8);
    assert!(harness.desk.state().screen_retry_exhausted);
}

#[test]
fn create_failure_retries_and_then_recovers() {
    let harness = Harness::new();
    harness.displays.fail_creates(1);

    harness.desk.set_wanted(true);
    harness.desk.idle();

    assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Ready);
    assert_eq!(harness.displays.create_calls(), 2);
}

#[test]
fn explicit_driver_recovery_retries_after_creation_backoff_is_exhausted() {
    let harness = Harness::new();
    harness.displays.fail_creates(4);
    harness.desk.set_wanted(true);
    harness.desk.idle();
    assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Failed);
    assert_eq!(harness.displays.create_calls(), 4);

    harness.desk.retry_failed_screen();
    harness.desk.idle();
    assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Ready);
    assert_eq!(harness.displays.create_calls(), 5);
}

#[test]
fn screen_lives_at_least_minimum_lifetime() {
    let harness = Harness::new();
    harness.desk.set_wanted(true);
    harness.desk.idle();

    harness.desk.set_wanted(false);
    harness.desk.idle();

    assert!(
        harness.timeline.now() >= MINIMUM_LIFETIME,
        "撤屏时间 {:?} 早于最短存活 {:?}",
        harness.timeline.now(),
        MINIMUM_LIFETIME
    );
}

#[test]
fn shutdown_turns_the_screen_off_synchronously() {
    let harness = Harness::new();
    harness.desk.set_wanted(true);
    harness.desk.idle();

    harness.desk.shutdown();

    assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Off);
    assert_eq!(harness.desk.state().display_id, None);
}

#[test]
fn state_changes_are_pushed_to_the_callback() {
    let harness = Harness::new();
    harness.desk.set_wanted(true);
    harness.desk.idle();

    let phases: Vec<PhoneScreenPhase> = harness
        .states()
        .iter()
        .map(|state| state.screen_phase)
        .collect();
    assert_eq!(
        phases,
        vec![PhoneScreenPhase::Preparing, PhoneScreenPhase::Ready],
        "C# 里 State setter 只在内容变化时触发"
    );
}

#[test]
fn other_display_modes_are_restored_after_topology_change() {
    let harness = Harness::new();
    let original = harness.displays.push_other_display(3003, "主屏");
    // 系统在建票时"顺手"改了别的屏模式，加屏后应恢复。
    harness
        .displays
        .drift_others_on_create(3003, 1280, 720, 60.0);

    harness.desk.set_wanted(true);
    harness.desk.idle();

    let sets = harness.displays.mode_sets();
    assert!(
        sets.iter()
            .any(|(id, mode, permanently)| *id == 3003 && *mode == original && !permanently),
        "应把被动改掉的模式恢复回原样，实际 {:?}",
        sets
    );
}

#[test]
fn layout_repair_runs_after_modes_and_before_windows_on_add_and_remove() {
    let harness = Harness::new();
    let original = harness.displays.push_other_display(3003, "主屏");
    harness
        .displays
        .drift_others_on_create(3003, 1280, 720, 60.0);
    let observations = Arc::new(Mutex::new(Vec::new()));
    let observe_next = || {
        let observations = observations.clone();
        let windows = harness.windows.clone();
        let timeline = harness.timeline.clone();
        harness.displays.on_next_layout(move |displays, notify| {
            observations.lock().unwrap().push((
                displays.other_displays()[0].mode,
                windows.restore_calls().len(),
                timeline.now(),
            ));
            notify();
            true
        });
    };

    observe_next();
    ready_screen(&harness);
    let ready_at = harness.timeline.now();
    assert_eq!(ready_at, 3.0 * TOPOLOGY_SETTLE);

    observe_next();
    harness.desk.set_wanted(false);
    harness.desk.idle();
    let removed_at = ready_at.max(MINIMUM_LIFETIME);
    assert_eq!(
        *observations.lock().unwrap(),
        [
            (original, 0, 2.0 * TOPOLOGY_SETTLE),
            (original, 1, removed_at + TOPOLOGY_SETTLE)
        ]
    );
    assert_eq!(harness.timeline.now(), removed_at + 2.0 * TOPOLOGY_SETTLE);
    assert_eq!(harness.windows.restore_calls().len(), 2);
}

#[test]
fn offline_retire_is_settled_later_when_system_reports_online() {
    let harness = Harness::new();
    harness.displays.keep_online_after_retire();

    harness.desk.set_wanted(true);
    harness.desk.idle();
    let repaired = Arc::new(AtomicBool::new(false));
    let called = repaired.clone();
    harness.displays.on_next_layout(move |_, _| {
        called.store(true, Ordering::SeqCst);
        true
    });
    harness.desk.set_wanted(false);
    harness.desk.idle();

    // 撤屏时系统还没下线：先记着，等它下线再善后。
    assert!(harness.desk.retiring(), "系统还说它在线上，应留下善后记录");
    harness.desk.settle_displays();
    harness.desk.idle();
    assert!(harness.desk.retiring(), "还在线上时不做善后");

    harness.displays.bring_offline();
    harness.desk.settle_displays();
    harness.desk.idle();
    assert!(!harness.desk.retiring(), "下线后善后完成");
    assert!(!repaired.load(Ordering::SeqCst), "延迟下线不能重放旧布局");
}

#[test]
fn failed_create_keeps_pending_retirement_until_confirmed_offline() {
    let harness = Harness::new();
    harness.displays.fail_after_online();
    harness.desk.set_wanted(true);
    harness.desk.idle();
    assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Failed);
    assert!(!harness.desk.state().screen_retry_exhausted);
    assert!(harness.desk.retiring());
    assert_eq!(harness.displays.create_calls(), 1);

    harness.desk.settle_displays();
    harness.desk.idle();
    assert_eq!(
        harness.displays.create_calls(),
        1,
        "must not create another screen while the failed one is online"
    );

    harness.displays.bring_offline();
    harness.desk.displays_changed();
    harness.desk.settle_displays();
    harness.desk.idle();
    assert!(!harness.desk.retiring());
    assert_eq!(harness.displays.create_calls(), 2);
    assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Ready);
}

#[test]
fn failed_offline_cleanup_is_throttled_after_the_first_attempt() {
    let harness = Harness::new();
    harness.displays.fail_creates(3);
    harness.displays.fail_after_online();
    harness.desk.set_wanted(true);
    harness.desk.idle();

    harness.displays.bring_offline();
    harness.displays.fail_offline_retire(true);
    harness.desk.settle_displays();
    harness.desk.idle();
    assert_eq!(
        harness.displays.retire_calls(),
        1,
        "the first cleanup is immediate"
    );
    assert!(harness.desk.retiring());

    harness.timeline.advance(RETIRE_RETRY_DELAY - 1.0);
    harness.desk.displays_changed();
    harness.desk.settle_displays();
    harness.desk.idle();
    assert_eq!(harness.displays.retire_calls(), 1);
    assert!(harness.desk.retiring());

    harness.timeline.advance(1.0);
    harness.displays.fail_offline_retire(false);
    harness.desk.settle_displays();
    harness.desk.idle();
    assert_eq!(harness.displays.retire_calls(), 2);
    assert!(!harness.desk.retiring());
    assert_eq!(harness.displays.create_calls(), 4);
}

#[test]
fn reenter_waits_for_pending_retirement_before_creating_another_screen() {
    let harness = Harness::new();
    harness.desk.set_wanted(true);
    harness.desk.idle();
    harness.displays.keep_online_after_retire();
    harness.desk.dismiss_screen();
    harness.desk.idle();
    assert!(harness.desk.retiring());

    harness.desk.reenter_screen();
    harness.desk.idle();
    assert_eq!(
        harness.displays.create_calls(),
        1,
        "旧屏仍在线时不能覆盖善后记录"
    );
    assert!(harness.desk.retiring());

    harness.displays.bring_offline();
    harness.desk.settle_displays();
    harness.desk.idle();
    assert_eq!(harness.displays.create_calls(), 2);
    assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Ready);
    assert!(!harness.desk.retiring());
}

// ---- 摆放分块 ----

fn window(key: WindowKey, app_id: Option<&str>, title: &str) -> WindowInfo {
    WindowInfo {
        key,
        app_name: "VS Code".into(),
        app_id: app_id.map(str::to_string),
        title: title.into(),
        minimized: false,
    }
}

fn ready_screen(harness: &Harness) {
    harness.desk.set_wanted(true);
    harness.desk.idle();
    assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Ready);
}

fn verify_foreground(h: &Harness, key: WindowKey) {
    *h.windows.foreground.lock().unwrap() = Some(key);
    h.desk.verify_placement();
    h.desk.idle();
}

#[test]
fn follow_new_foreground_viewer_then_restore_original_on_close() {
    for via_snug in [true, false] {
        let h = Harness::new();
        ready_screen(&h);
        h.desk.set_remote(true);
        let main = window(WindowKey::new(40, 1), Some("Chat.exe"), "chat");
        let viewer = window(WindowKey::new(40, 2), Some("Chat.exe"), "viewer");
        let home = Rect::new(40.0, 55.0, 810.0, 670.0);
        h.windows.insert_window(main.clone(), home);
        h.desk.pull(main.clone());
        h.desk.idle();
        verify_foreground(&h, main.key);
        h.windows.insert_window(viewer.clone(), home);
        verify_foreground(&h, viewer.key);
        assert_eq!(h.desk.state().placed.unwrap().window.key, viewer.key);
        assert_eq!(h.windows.frame_of(main.key), Some(home));
        if via_snug {
            h.desk.close_placed(viewer.key.handle);
        } else {
            h.windows.remove(viewer.key);
            h.desk.verify_placement();
        }
        h.desk.idle();
        assert_eq!(h.desk.state().placed.unwrap().window.key, main.key);
        assert!(!h.desk.state().list_visible);
    }
}

#[test]
fn follow_does_not_chain_viewers_or_steal_focus_after_switching_away() {
    let h = Harness::new();
    ready_screen(&h);
    h.desk.set_remote(true);
    let home = Rect::new(40.0, 55.0, 810.0, 670.0);
    let main = window(WindowKey::new(40, 1), Some("Chat.exe"), "chat");
    let viewer = window(WindowKey::new(40, 2), Some("Chat.exe"), "viewer");
    h.windows.insert_window(main.clone(), home);
    h.desk.pull(main.clone());
    h.desk.idle();
    verify_foreground(&h, main.key);
    h.windows.insert_window(viewer.clone(), home);
    verify_foreground(&h, viewer.key);
    verify_foreground(&h, viewer.key);
    let popup = window(WindowKey::new(40, 3), Some("Chat.exe"), "other");
    h.windows.insert_window(popup.clone(), home);
    verify_foreground(&h, popup.key);
    assert_eq!(h.desk.state().placed.unwrap().window.key, viewer.key);
    h.windows.remove(viewer.key);
    verify_foreground(&h, WindowKey::new(41, 1));
    assert!(h.desk.state().placed.is_none());
    assert_eq!(h.windows.frame_of(main.key), Some(home));
}

#[test]
fn follow_replacement_does_not_reclaim_a_pre_existing_hidden_window() {
    let h = Harness::new();
    ready_screen(&h);
    h.desk.set_remote(true);
    let main = window(WindowKey::new(40, 1), Some("Chat.exe"), "chat");
    let old = window(WindowKey::new(40, 2), Some("Chat.exe"), "previously hidden");
    let home = Rect::new(40.0, 55.0, 810.0, 670.0);
    h.windows.insert_window(main.clone(), home);
    h.windows.insert(old.key, home);
    h.desk.pull(main.clone());
    h.desk.idle();
    verify_foreground(&h, main.key);
    h.windows.insert_window(old.clone(), home);
    verify_foreground(&h, old.key);
    h.windows.remove(main.key);
    h.desk.verify_placement();
    h.desk.check_returns();
    h.desk.idle();
    assert!(h.desk.state().placed.is_none());
    let next = window(WindowKey::new(40, 3), Some("Chat.exe"), "replacement");
    h.windows.insert_window(next.clone(), home);
    h.desk.check_returns();
    h.desk.idle();
    assert_eq!(h.desk.state().placed.unwrap().window.key, next.key);
}

#[test]
fn follow_skips_old_hidden_and_unrelated_windows_and_inactive_sessions() {
    let h = Harness::new();
    ready_screen(&h);
    h.desk.set_remote(true);
    let main = window(WindowKey::new(41, 1), Some("Chat.exe"), "chat");
    let other = window(WindowKey::new(41, 2), Some("Chat.exe"), "already open");
    let home = Rect::new(40.0, 55.0, 810.0, 670.0);
    h.windows.insert_window(main.clone(), home);
    h.windows.insert(other.key, home); // Hidden until after the foreground sample.
    h.desk.pull(main.clone());
    h.desk.idle();
    verify_foreground(&h, main.key);
    h.windows.insert_window(other.clone(), home);
    verify_foreground(&h, other.key);
    assert_eq!(h.desk.state().placed.unwrap().window.key, main.key);
    for (pid, id) in [(42, 3), (41, 4), (41, 5)] {
        if id == 4 {
            h.desk.show_list();
        }
        if id == 5 {
            h.desk.return_to_placed();
            h.desk.set_remote(false);
        }
        verify_foreground(&h, main.key);
        let new = window(WindowKey::new(pid, id), Some("Chat.exe"), "new");
        h.windows.insert_window(new.clone(), home);
        verify_foreground(&h, new.key);
        assert_eq!(h.desk.state().placed.unwrap().window.key, main.key);
    }
}

fn block_close_buttons(
    harness: &Harness,
) -> (
    std::sync::mpsc::Receiver<WindowKey>,
    std::sync::mpsc::Sender<Option<Rect>>,
) {
    let (started, starts) = std::sync::mpsc::channel();
    let (release, releases) = std::sync::mpsc::channel();
    let releases = Mutex::new(releases);
    harness.windows.on_close_button(move |key| {
        let _ = started.send(key);
        releases
            .lock()
            .expect("release query")
            .recv_timeout(Duration::from_secs(3))
            .unwrap_or(None)
    });
    (starts, release)
}

#[test]
fn blocked_close_button_query_does_not_hold_show_list_or_shutdown() {
    let harness = Harness::new();
    ready_screen(&harness);
    let (starts, release) = block_close_buttons(&harness);
    let key = WindowKey::new(101, 0x101);
    harness
        .windows
        .insert(key, Rect::new(100.0, 100.0, 900.0, 700.0));
    harness.desk.pull(window(key, Some("notepad.exe"), "notes"));
    assert_eq!(
        starts
            .recv_timeout(Duration::from_secs(1))
            .expect("query started"),
        key
    );

    harness.desk.show_list();
    assert!(
        harness
            .desk
            .inner
            .slot
            .call_timeout(Duration::from_millis(250), |_| {}),
        "returning to the library must not wait for UIA"
    );
    assert!(harness.desk.state().list_visible);
    let desk = harness.desk.clone();
    let (done, finished) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(desk.shutdown());
    });
    assert!(
        finished
            .recv_timeout(Duration::from_secs(1))
            .expect("shutdown advanced")
    );
    assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Off);
    release
        .send(Some(Rect::new(1.0, 2.0, 30.0, 30.0)))
        .expect("release old result");
    harness.desk.idle();
    assert!(harness.desk.state().close_button.is_none());
}

#[test]
fn blocked_close_button_query_coalesces_latest_window_and_discards_old_result() {
    let harness = Harness::new();
    ready_screen(&harness);
    let (starts, release) = block_close_buttons(&harness);
    let first = WindowKey::new(101, 0x101);
    let skipped = WindowKey::new(102, 0x102);
    let latest = WindowKey::new(103, 0x103);
    for key in [first, skipped, latest] {
        harness
            .windows
            .insert(key, Rect::new(100.0, 100.0, 900.0, 700.0));
    }
    harness
        .desk
        .pull(window(first, Some("notepad.exe"), "first"));
    assert_eq!(
        starts
            .recv_timeout(Duration::from_secs(1))
            .expect("first query"),
        first
    );
    harness
        .desk
        .pull(window(skipped, Some("notepad.exe"), "skipped"));
    harness
        .desk
        .pull(window(latest, Some("notepad.exe"), "latest"));
    assert!(
        harness
            .desk
            .inner
            .slot
            .call_timeout(Duration::from_millis(250), |_| {}),
        "new placements must not wait for the old query"
    );
    // Start jobs queued by fill follow the barrier above; drain them separately.
    assert!(
        harness
            .desk
            .inner
            .slot
            .call_timeout(Duration::from_millis(250), |_| {})
    );
    assert_eq!(harness.desk.placed_window_key(), Some(latest));
    assert!(
        starts.try_recv().is_err(),
        "one query per desk may be in flight"
    );

    release
        .send(Some(Rect::new(1.0, 2.0, 30.0, 30.0)))
        .expect("old result");
    assert_eq!(
        starts
            .recv_timeout(Duration::from_secs(1))
            .expect("latest query"),
        latest
    );
    assert!(
        harness.desk.state().close_button.is_none(),
        "old result must not be published"
    );
    let current = Rect::new(30.0, 40.0, 30.0, 30.0);
    release.send(Some(current)).expect("latest result");
    harness.desk.idle();
    let button = harness
        .desk
        .state()
        .close_button
        .expect("latest close button");
    assert_eq!(button.window_handle, latest.handle);
    assert_eq!(button.frame, current);
    assert!(
        starts.try_recv().is_err(),
        "superseded requests must not create extra workers"
    );
}

#[test]
fn blocked_close_button_query_checks_view_generation_and_live_window_frame() {
    let harness = Harness::new();
    ready_screen(&harness);
    let (starts, release) = block_close_buttons(&harness);
    let key = WindowKey::new(101, 0x101);
    harness
        .windows
        .insert(key, Rect::new(100.0, 100.0, 900.0, 700.0));
    harness.desk.pull(window(key, Some("notepad.exe"), "notes"));
    assert_eq!(
        starts
            .recv_timeout(Duration::from_secs(1))
            .expect("first query"),
        key
    );

    // 回到同一个窗口、相同矩形，也不能接纳离开资源库前的旧结果。
    harness.desk.show_list();
    harness.desk.return_to_placed();
    assert!(
        harness
            .desk
            .inner
            .slot
            .call_timeout(Duration::from_millis(250), |_| {})
    );
    assert!(
        harness
            .desk
            .inner
            .slot
            .call_timeout(Duration::from_millis(250), |_| {})
    );
    release
        .send(Some(Rect::new(1.0, 2.0, 30.0, 30.0)))
        .expect("first result");
    assert_eq!(
        starts
            .recv_timeout(Duration::from_secs(1))
            .expect("new view query"),
        key
    );
    assert!(harness.desk.state().close_button.is_none());

    // 同时防止核心状态尚未察觉的外部挪窗留下旧坐标。
    let frame = harness.windows.frame_of(key).expect("placed frame");
    harness.windows.insert(
        key,
        Rect::new(frame.x + 100.0, frame.y, frame.width, frame.height),
    );
    release
        .send(Some(Rect::new(30.0, 40.0, 30.0, 30.0)))
        .expect("moved result");
    harness.desk.idle();
    assert!(harness.desk.state().close_button.is_none());
    assert!(
        starts.try_recv().is_err(),
        "a stale result must not trigger endless retries"
    );
}

/// 触屏固定分辨率，窗口最小宽度超限时提示；保留原有字号及归位行为。
#[test]
fn touch_screen_keeps_base_resolution_when_clamped_and_restores_on_put_back() {
    let harness = Harness::new();
    let key = WindowKey::new(42, 0x100);
    let original = Rect::new(100.0, 100.0, 1500.0, 700.0);
    harness.windows.insert(key, original);
    // 应用最小宽度超过屏幕，不能通过扩屏让手机端的字越来越小。
    harness.windows.set_min_logical_width(700.0);
    ready_screen(&harness);

    harness
        .desk
        .pull(window(key, Some("Code.exe"), "README.md"));
    harness.desk.idle();

    let base = harness.desk.fit().base_width();
    assert_eq!(harness.displays.width_of(1001), Some(base));
    assert!(
        harness.displays.width_sets().is_empty(),
        "应用最小宽度不能触发换档"
    );
    assert_eq!(
        harness.desk.state().notice,
        Some(DeskNotice::WindowTooLarge {
            app: "VS Code".into()
        })
    );
    assert_eq!(harness.windows.zoom_delta_total(), 2, "按默认字号放大 2 级");
    assert!(!harness.desk.state().list_visible);
    assert!(harness.desk.state().placed.is_some());

    harness.desk.put_back();
    harness.desk.idle();

    let state = harness.desk.state();
    assert!(state.placed.is_none());
    assert!(state.list_visible);
    assert_eq!(harness.displays.width_of(1001), Some(base));
    assert_eq!(harness.windows.zoom_delta_total(), 0, "字号应缩回");
    assert_eq!(
        harness.windows.frame_of(key),
        Some(original),
        "窗口应回原位"
    );
    assert!(
        !harness.paths.phone_record_file().exists(),
        "还原记录应被清掉"
    );
}

#[test]
fn pull_relays_through_main_screen_after_window_manager_misplaces_target_move() {
    let harness = Harness::new();
    let key = WindowKey::new(42, 0x100);
    harness
        .windows
        .insert(key, Rect::new(100.0, 100.0, 800.0, 600.0));
    harness.windows.misplace_moves(1);
    ready_screen(&harness);

    harness
        .desk
        .pull(window(key, Some("Code.exe"), "README.md"));
    harness.desk.idle();

    let phone = harness
        .displays
        .bounds_of(1001)
        .expect("virtual phone bounds");
    let frame = harness.windows.frame_of(key).expect("placed window");
    assert!(
        frame.x >= phone.min_x() - 2.0
            && frame.x < phone.max_x() + 2.0
            && frame.y >= phone.min_y() - 2.0
            && frame.y < phone.max_y() + 2.0,
        "retry should place the window on the requested virtual display: {frame:?} vs {phone:?}"
    );
    assert!(harness.desk.state().placed.is_some());
    let moves = harness.windows.move_calls();
    assert_eq!(moves.len(), 3, "一次目标移动、一次主屏中转、一次目标重试");
    let main = harness.displays.main_area().expect("main area");
    assert!(DeskCore::window_origin_on_screen(moves[1].1, main));
    assert_eq!(moves[0].1, moves[2].1, "中转后重试相同的目标区域");
}

#[test]
fn pull_restores_original_when_relay_retry_still_misses_phone_screen() {
    let harness = Harness::new();
    let key = WindowKey::new(42, 0x100);
    let original = Rect::new(100.0, 100.0, 800.0, 600.0);
    harness.windows.insert(key, original);
    // 目标移动、中转和重试都留在主屏；之后允许正常恢复原始位置。
    harness.windows.misplace_moves(3);
    ready_screen(&harness);

    harness
        .desk
        .pull(window(key, Some("Code.exe"), "README.md"));
    harness.desk.idle();

    assert!(harness.desk.state().placed.is_none());
    assert!(harness.desk.state().notice.is_some());
    assert_eq!(harness.windows.frame_of(key), Some(original));
    let moves = harness.windows.move_calls();
    assert_eq!(moves.len(), 4, "三次尝试后只应再恢复原始位置");
    assert_eq!(moves[3].1, original);
    assert!(
        !harness.paths.phone_record_file().exists(),
        "恢复后清除还原记录"
    );
}

#[test]
fn app_list_and_window_navigation_reuse_the_current_display_mode() {
    let harness = Harness::new();
    let key = WindowKey::new(42, 0x100);
    harness
        .windows
        .insert(key, Rect::new(100.0, 100.0, 1500.0, 700.0));
    harness.windows.set_min_logical_width(700.0);
    ready_screen(&harness);
    harness
        .desk
        .pull(window(key, Some("Code.exe"), "README.md"));
    harness.desk.idle();
    let modes_after_placement = harness.displays.width_sets();
    assert!(modes_after_placement.is_empty(), "触屏铺窗不换分辨率");
    let moves_after_placement = harness.windows.move_calls().len();

    for _ in 0..3 {
        harness.desk.show_list();
        harness.desk.idle();
        assert!(harness.desk.state().list_visible);
        harness.desk.return_to_placed();
        harness.desk.idle();
        assert!(!harness.desk.state().list_visible);
        assert!(
            matches!(
                harness.desk.state().notice,
                Some(DeskNotice::WindowTooLarge { .. })
            ),
            "回到未挪动的大窗口仍应保留超宽提示"
        );
    }
    assert_eq!(
        harness.displays.width_sets(),
        modes_after_placement,
        "列表与当前窗口往返不得触发显示模式切换"
    );
    assert_eq!(
        harness.windows.move_calls().len(),
        moves_after_placement,
        "位置未变的当前窗口不应再次搬动"
    );
}

#[test]
fn switching_apps_keeps_the_touch_screen_at_base_resolution() {
    let harness = Harness::new();
    let wide = WindowKey::new(42, 0x100);
    let narrow = WindowKey::new(43, 0x101);
    harness
        .windows
        .insert(wide, Rect::new(100.0, 100.0, 1500.0, 700.0));
    harness
        .windows
        .insert(narrow, Rect::new(200.0, 150.0, 800.0, 600.0));
    harness.windows.set_min_logical_width(700.0);
    ready_screen(&harness);
    harness.desk.pull(window(wide, Some("Wide.exe"), "wide"));
    harness.desk.idle();
    let modes_after_wide = harness.displays.width_sets();

    harness.windows.set_min_logical_width(0.0);
    harness.desk.show_list();
    harness
        .desk
        .pull(window(narrow, Some("Narrow.exe"), "narrow"));
    harness.desk.idle();
    assert_eq!(
        harness.displays.width_of(1001),
        Some(harness.desk.fit().base_width())
    );
    assert!(modes_after_wide.is_empty(), "大窗口也不能自动扩屏");
    assert_eq!(
        harness.displays.width_sets(),
        modes_after_wide,
        "切换到较小应用不应先缩屏再扩屏"
    );
    assert_eq!(harness.desk.state().placed.unwrap().window.key, narrow);
}

/// 第二次铺同一个 App 不该重走换档阶梯（真机上一次铺垫 4.9 秒，几乎全是换档）。
#[test]
fn computer_placing_the_same_app_again_starts_at_the_learned_width() {
    let harness = Harness::new();
    harness
        .desk
        .update_wish("电脑副屏", ScreenFit::standard(), ScreenBehavior::Computer);
    let key = WindowKey::new(42, 0x100);
    harness
        .windows
        .insert(key, Rect::new(100.0, 100.0, 1500.0, 700.0));
    harness.windows.set_min_logical_width(700.0);
    ready_screen(&harness);

    harness
        .desk
        .pull(window(key, Some("Code.exe"), "README.md"));
    harness.desk.idle();
    assert_eq!(harness.displays.width_of(1001), Some(700), "先走一遍阶梯");

    // 回列表保留当前屏宽；新会话仍能使用已经学到的档位。
    harness.desk.put_back();
    harness.desk.idle();
    assert_eq!(harness.displays.width_of(1001), Some(700));

    harness
        .desk
        .pull(window(key, Some("Code.exe"), "README.md"));
    harness.desk.idle();
    assert_eq!(
        harness.displays.width_of(1001),
        Some(700),
        "第二次直接到 700"
    );
}

/// 连点同一个 App：排队期间再点不该排第二条（真机上会变成"点三下等十五秒"）。
#[test]
fn repeated_pulls_while_one_is_queued_are_dropped() {
    let harness = Harness::new();
    let key = WindowKey::new(42, 0x100);
    ready_screen(&harness);

    assert!(harness.desk.claim_pull(key), "第一次要接");
    assert!(
        !harness.desk.claim_pull(key),
        "还没跑完时的第二次点击要丢掉"
    );
    // 换个窗口不受影响（去重是按窗口的）。
    assert!(harness.desk.claim_pull(WindowKey::new(43, 0x101)));
}

/// 换了比例以后，旧比例学到的屏宽不该被套用（键里带比例）。
#[test]
fn learned_widths_are_per_screen_ratio() {
    let harness = Harness::new();
    harness
        .desk
        .update_wish("电脑副屏", ScreenFit::standard(), ScreenBehavior::Computer);
    let key = WindowKey::new(42, 0x100);
    harness
        .windows
        .insert(key, Rect::new(100.0, 100.0, 1500.0, 700.0));
    harness.windows.set_min_logical_width(700.0);
    ready_screen(&harness);

    harness
        .desk
        .pull(window(key, Some("Code.exe"), "README.md"));
    harness.desk.idle();
    assert_eq!(harness.displays.width_of(1001), Some(700));

    harness.desk.put_back();
    harness.desk.idle();
    // 换个比例：档位表跟着变，学到的 700 必须作废。
    harness.desk.set_fit(ScreenFit::new(0.75));
    harness.desk.idle();

    harness
        .desk
        .pull(window(key, Some("Code.exe"), "README.md"));
    harness.desk.idle();
    let width = harness.displays.width_of(1001).expect("屏还在");
    assert!(
        harness.desk.fit().widths().contains(&width),
        "换比例后铺出的宽度必须是新档位表里的档（{width}）"
    );
}

#[test]
fn touch_screen_ignores_learned_widths_and_an_expanded_current_mode() {
    let harness = Harness::new();
    ready_screen(&harness);
    let key = WindowKey::new(42, 0x100);
    let app = window(key, Some("notepad.exe"), "notes");
    harness
        .windows
        .insert(key, Rect::new(100.0, 100.0, 1500.0, 700.0));
    harness.windows.set_min_logical_width(700.0);
    let for_seed = app.clone();
    harness.desk.inner.slot.call(move |core| {
        let cache_key = core.width_key(&for_seed).expect("app cache key");
        let wide = *core
            .current_screen_fit()
            .widths()
            .last()
            .expect("wide mode");
        core.shared
            .books
            .learned_widths
            .lock()
            .expect("learned widths")
            .insert(cache_key, wide);
        core.shared
            .displays
            .set_width(core.display.expect("display").id, wide);
        assert_eq!(
            core.wanted_width(),
            core.current_screen_fit().base_width(),
            "重查显示器时也不能把旧的大档位作为目标"
        );
    });
    let before = harness.displays.width_sets().len();
    harness.desk.pull(app);
    harness.desk.idle();
    let base = harness.desk.fit().base_width();
    assert_eq!(harness.displays.width_of(1001), Some(base));
    assert_eq!(
        &harness.displays.width_sets()[before..],
        &[base],
        "旧版遗留的大分辨率只应归到基础档一次"
    );
    let modes = harness.displays.width_sets();
    harness.desk.show_list();
    harness.desk.return_to_placed();
    harness.desk.put_back();
    harness.desk.idle();
    assert_eq!(harness.displays.width_sets(), modes);
}

/// 转写自 C# `PhoneDeskTests.Recover_RestoresLeftoverRecordAfterSimulatedCrash`。
#[test]
fn recover_restores_leftover_record_after_simulated_crash() {
    let harness = Harness::new();
    let key = WindowKey::new(88, 0x200);
    let original = Rect::new(50.0, 60.0, 800.0, 600.0);
    // 上次崩溃时窗口还铺在手机屏上。
    harness
        .windows
        .insert(key, Rect::new(2560.0, 0.0, 1080.0, 1800.0));

    let ledger = RestoreRecordStore::<PhoneRecord>::new(harness.paths.phone_record_file());
    ledger
        .record(&PhoneRecord {
            window: key,
            app: "Windows Terminal".into(),
            label: "Terminal".into(),
            original,
            zoom: 2,
            app_id: Some("WindowsTerminal.exe".into()),
            ..PhoneRecord::default()
        })
        .expect("record");

    harness.desk.recover();
    harness.desk.idle();

    assert_eq!(harness.windows.frame_of(key), Some(original));
    assert_eq!(harness.windows.zoom_delta_total(), -2, "字号要缩回");
    assert!(ledger.pending().is_none(), "还原后记录应删除");
}

#[cfg(windows)]
#[test]
fn unreadable_restore_record_blocks_placement_and_can_retry() {
    use std::os::windows::fs::OpenOptionsExt;

    let harness = Harness::new();
    ready_screen(&harness);
    let key = WindowKey::new(88, 0x200);
    let original = Rect::new(50.0, 60.0, 800.0, 600.0);
    let filled = Rect::new(2560.0, 0.0, 1080.0, 1800.0);
    harness.windows.insert(key, filled);
    let path = harness.paths.phone_record_file();
    let ledger = RestoreRecordStore::<PhoneRecord>::new(&path);
    let record = PhoneRecord {
        window: key,
        app: "Notepad".into(),
        label: "old".into(),
        original,
        ..PhoneRecord::default()
    };
    ledger.record(&record).expect("source record");
    let saved = std::fs::read(&path).expect("original bytes");
    // Deny new readers while allowing an atomic writer to replace the file.
    let guard = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0x2 | 0x4)
        .open(&path)
        .expect("lock reads");
    assert_eq!(std::fs::read(&path).unwrap_err().raw_os_error(), Some(32));

    harness.desk.recover();
    harness.desk.idle();
    assert_eq!(harness.windows.frame_of(key), Some(filled));

    let next = WindowKey::new(123, 0x456);
    let next_frame = Rect::new(1.0, 2.0, 600.0, 500.0);
    harness.windows.insert(next, next_frame);
    harness.desk.pull(window(next, Some("notepad.exe"), "next"));
    harness.desk.idle();

    drop(guard);
    assert_eq!(
        std::fs::read(&path).expect("source after unlock"),
        saved,
        "暂时无法读取不能被当作没有记录，新窗口不能覆盖源文件"
    );
    assert!(harness.desk.state().placed.is_none());
    assert_eq!(
        harness.desk.state().notice,
        Some(DeskNotice::RecordUnwritable)
    );
    assert_eq!(harness.windows.frame_of(next), Some(next_frame));

    harness.desk.recover();
    harness.desk.idle();
    assert_eq!(harness.windows.frame_of(key), Some(original));
    assert!(ledger.pending().is_none());

    harness.desk.pull(window(next, Some("notepad.exe"), "next"));
    harness.desk.idle();
    assert_eq!(
        harness
            .desk
            .state()
            .placed
            .as_ref()
            .map(|placed| placed.window.key),
        Some(next)
    );
    assert_eq!(ledger.pending().expect("new record").window, next);
}

#[test]
fn failed_left_behind_handoff_preserves_the_source_record_and_can_retry() {
    let harness = Harness::new();
    let record = left_behind_entry(now_ms()).record;
    let ledger = RestoreRecordStore::<PhoneRecord>::new(harness.paths.phone_record_file());
    ledger.record(&record).expect("source record");
    let destination = harness.paths.left_behind_file();
    std::fs::create_dir(&destination).expect("block destination");

    harness.desk.recover();
    harness.desk.idle();

    assert_eq!(
        ledger.pending(),
        Some(record.clone()),
        "迁移失败不能删除唯一的磁盘记录"
    );
    assert_eq!(
        harness.desk.left_behind_len(),
        0,
        "未保存的迁移不能进入内存账本"
    );

    std::fs::remove_dir(&destination).expect("unblock destination");
    harness.desk.recover();
    harness.desk.idle();

    assert!(ledger.pending().is_none(), "目标写入成功后才结算源记录");
    let saved = harness
        .desk
        .inner
        .shared
        .books
        .left_behind_file
        .load_or_quarantine()
        .expect("saved");
    assert_eq!(saved.entries.len(), 1, "重试不产生重复记录");
    assert_eq!(saved.entries[0].record, record);
}

#[test]
fn handoff_replaces_an_expired_identical_target_and_survives_the_book_limit() {
    for at_capacity in [false, true] {
        let harness = Harness::new();
        let now = now_ms();
        let mut record = left_behind_entry(now).record;
        record.window = WindowKey::new(456, 0x1);
        let mut entries = vec![LeftBehindEntry::new(
            record.clone(),
            now - crate::left_behind::KEEP_MILLIS - 60_000,
        )];
        if at_capacity {
            for index in 0..crate::left_behind::LIMIT {
                let mut other = record.clone();
                other.window = WindowKey::new(index as i32 + 1, 0x2);
                // Future timestamps must not evict the record whose source is
                // about to be settled; the current handoff needs a durable slot.
                entries.push(LeftBehindEntry::new(other, now + 60_000));
            }
        }
        seed_left_behind(&harness, entries);
        let ledger = RestoreRecordStore::<PhoneRecord>::new(harness.paths.phone_record_file());
        ledger.record(&record).expect("source record");

        harness.desk.recover();
        harness.desk.idle();

        assert!(ledger.pending().is_none());
        let saved = harness
            .desk
            .inner
            .shared
            .books
            .left_behind_file
            .load_or_quarantine()
            .expect("saved");
        assert_eq!(
            saved
                .entries
                .iter()
                .filter(|entry| entry.record == record)
                .count(),
            1
        );
        assert_eq!(
            saved.entries.len(),
            if at_capacity {
                crate::left_behind::LIMIT
            } else {
                1
            }
        );
    }
}

#[test]
fn failed_left_behind_handoff_prevents_overwriting_the_pending_record() {
    let harness = Harness::new();
    ready_screen(&harness);
    let record = left_behind_entry(now_ms()).record;
    let ledger = RestoreRecordStore::<PhoneRecord>::new(harness.paths.phone_record_file());
    ledger.record(&record).expect("source record");
    std::fs::create_dir(harness.paths.left_behind_file()).expect("block destination");
    let key = WindowKey::new(123, 0x456);
    harness
        .windows
        .insert(key, Rect::new(1.0, 2.0, 600.0, 500.0));

    harness.desk.pull(window(key, Some("notepad.exe"), "next"));
    harness.desk.idle();

    assert_eq!(
        ledger.pending(),
        Some(record),
        "新窗口不能覆盖未迁移的还原记录"
    );
    assert!(harness.desk.state().placed.is_none());
}

#[test]
fn failed_left_behind_handoff_does_not_repay_app_zoom_before_retry() {
    let harness = Harness::new();
    let mut record = left_behind_entry(now_ms()).record;
    record.window = WindowKey::new(456, 0x1);
    record.app_id = Some("zed.exe".into());
    record.zoom = 2;
    let other = WindowKey::new(456, 0x2);
    harness.windows.insert_window(
        window(other, Some("zed.exe"), "other"),
        Rect::new(1.0, 2.0, 600.0, 500.0),
    );
    let ledger = RestoreRecordStore::<PhoneRecord>::new(harness.paths.phone_record_file());
    ledger.record(&record).expect("source record");
    let destination = harness.paths.left_behind_file();
    std::fs::create_dir(&destination).expect("block destination");

    harness.desk.recover();
    harness.desk.recover();
    harness.desk.idle();
    assert_eq!(
        harness.windows.zoom_delta_total(),
        0,
        "迁移失败不能重复偿还字号"
    );
    assert_eq!(ledger.pending(), Some(record));

    std::fs::remove_dir(&destination).expect("unblock destination");
    harness.desk.recover();
    harness.desk.idle();
    assert_eq!(harness.windows.zoom_delta_total(), -2);
    let saved = harness
        .desk
        .inner
        .shared
        .books
        .left_behind_file
        .load_or_quarantine()
        .expect("saved");
    assert_eq!(saved.entries.len(), 1);
    assert_eq!(saved.entries[0].record.zoom, 0);
    assert!(ledger.pending().is_none());
}

#[test]
fn partial_leftover_zoom_blocks_placement_before_shared_source_is_consumed() {
    let harness = Harness::new();
    ready_screen(&harness);
    let mut record = left_behind_entry(now_ms()).record;
    record.window = WindowKey::new(456, 0x1);
    record.app_id = Some("zed.exe".into());
    record.zoom = 2;
    let returned = WindowKey::new(456, 0x2);
    let frame = record.filled.unwrap();
    harness
        .windows
        .insert_window(window(returned, Some("zed.exe"), "returned"), frame);
    let ledger = RestoreRecordStore::<PhoneRecord>::new(harness.paths.phone_record_file());
    ledger.record(&record).unwrap();
    harness.windows.set_zoom_uncertain(true);

    harness
        .desk
        .pull(window(returned, Some("zed.exe"), "returned"));
    harness.desk.idle();

    let books = &harness.desk.inner.shared.books;
    let operation = books.zoom_operation.try_load_strict().unwrap().unwrap();
    let saved = books.left_behind_file.try_load_strict().unwrap().unwrap();
    assert_eq!(
        saved.entries.len(),
        1,
        "the same placement call cannot consume a newly pending source"
    );
    assert!(operation.matches(&saved.entries[0].record));
    assert!(
        ledger.pending().is_none(),
        "new placement cannot begin while leftover input is uncertain"
    );
    assert_eq!(harness.windows.frame_of(returned), Some(frame));
    harness.desk.confirm_manual_zoom_reset();
    harness.desk.idle();
    assert!(books.zoom_operation.try_load_strict().unwrap().is_none());
    assert_eq!(harness.windows.zoom_delta_total(), -1);
}

#[test]
fn explicit_placement_keeps_unrepaid_app_zoom_source() {
    let harness = Harness::new();
    ready_screen(&harness);
    let mut record = left_behind_entry(now_ms()).record;
    record.window = WindowKey::new(456, 0x1);
    record.app_id = Some("zed.exe".into());
    record.zoom = 2;
    let returned = WindowKey::new(456, 0x2);
    let frame = record.filled.unwrap();
    harness
        .windows
        .insert_window(window(returned, Some("zed.exe"), "returned"), frame);
    seed_left_behind(
        &harness,
        vec![LeftBehindEntry::new(record.clone(), now_ms())],
    );
    harness.apps.set_pids("zed.exe", vec![returned.pid]);
    harness.windows.set_zoom_ok(false);
    harness.desk.check_returns();
    harness.desk.idle();

    harness
        .desk
        .pull(window(returned, Some("zed.exe"), "returned"));
    harness.desk.idle();

    let saved = harness
        .desk
        .inner
        .shared
        .books
        .left_behind_file
        .try_load_strict()
        .unwrap()
        .unwrap();
    assert_eq!(
        saved.entries.len(),
        1,
        "explicit placement must retain the shared debt source"
    );
    assert_eq!(
        saved.entries[0].record, record,
        "returned_as cannot drop unrepaid app-wide debt"
    );
    assert!(harness.desk.state().placed.is_none());
    assert_eq!(harness.windows.frame_of(returned), Some(frame));
    harness.windows.set_zoom_ok(true);
    harness.desk.check_returns();
    harness.desk.idle();
    assert_eq!(
        harness.windows.zoom_delta_total(),
        -2,
        "normal return scanning retries the debt once"
    );
    harness
        .desk
        .pull(window(returned, Some("zed.exe"), "returned"));
    harness.desk.idle();
    assert_eq!(
        harness.desk.placed_window_key(),
        Some(returned),
        "placement can resume after app-wide repayment"
    );
}

#[test]
fn failed_left_behind_handoff_keeps_vanished_placement_for_retry() {
    let harness = Harness::new();
    let key = WindowKey::new(70, 0x700);
    harness
        .windows
        .insert(key, Rect::new(100.0, 100.0, 800.0, 600.0));
    ready_screen(&harness);
    harness.desk.pull(window(key, Some("notepad.exe"), "notes"));
    harness.desk.idle();
    harness.windows.remove(key);
    let destination = harness.paths.left_behind_file();
    std::fs::create_dir(&destination).expect("block destination");

    harness.desk.verify_placement();
    harness.desk.idle();
    assert!(harness.paths.phone_record_file().is_file());
    assert!(harness.desk.state().placed.is_some());
    assert_eq!(
        harness.desk.state().notice,
        Some(DeskNotice::RecordUnwritable)
    );

    std::fs::remove_dir(&destination).expect("unblock destination");
    harness.desk.verify_placement();
    harness.desk.idle();
    assert!(harness.desk.state().placed.is_none());
    assert!(!harness.paths.phone_record_file().exists());
    assert_eq!(harness.desk.left_behind_len(), 1);
}

#[cfg(windows)]
#[test]
fn deny_delete_does_not_duplicate_handoff_or_zoom() {
    use std::os::windows::fs::OpenOptionsExt;

    let harness = Harness::new();
    let mut record = left_behind_entry(now_ms()).record;
    record.window = WindowKey::new(456, 0x1);
    record.app_id = Some("zed.exe".into());
    record.zoom = 2;
    let other = WindowKey::new(456, 0x2);
    harness.windows.insert_window(
        window(other, Some("zed.exe"), "other"),
        Rect::new(1.0, 2.0, 600.0, 500.0),
    );
    let path = harness.paths.phone_record_file();
    let ledger = RestoreRecordStore::<PhoneRecord>::new(&path);
    ledger.record(&record).expect("source record");
    let guard = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0x1 | 0x2)
        .open(&path)
        .expect("deny delete");
    assert_eq!(
        std::fs::remove_file(&path).unwrap_err().raw_os_error(),
        Some(32)
    );

    harness.desk.recover();
    harness.desk.check_returns();
    harness.desk.recover();
    harness.desk.idle();

    assert_eq!(
        harness.windows.zoom_delta_total(),
        0,
        "源记录未结算时不能偿还字号"
    );
    assert_eq!(ledger.pending(), Some(record.clone()));
    let saved = harness
        .desk
        .inner
        .shared
        .books
        .left_behind_file
        .load_or_quarantine()
        .expect("saved");
    assert_eq!(saved.entries.len(), 1, "重试交接不能追加相同记录");
    assert_eq!(saved.entries[0].record, record);
    assert_eq!(
        harness.desk.state().notice,
        Some(DeskNotice::RecordUnwritable)
    );

    drop(guard);
    harness.desk.recover();
    harness.desk.check_returns();
    harness.desk.idle();
    harness.desk.recover();
    harness.desk.check_returns();
    harness.desk.idle();

    assert_eq!(harness.windows.zoom_delta_total(), -2, "解锁后只偿还一次");
    assert!(ledger.pending().is_none());
    let saved = harness
        .desk
        .inner
        .shared
        .books
        .left_behind_file
        .load_or_quarantine()
        .expect("saved");
    assert_eq!(saved.entries.len(), 1);
    assert_eq!(saved.entries[0].record.zoom, 0);
}

#[test]
fn reloaded_unsettled_handoff_blocks_automatic_consumption_until_recovered() {
    let harness = Harness::new();
    let mut record = left_behind_entry(now_ms()).record;
    record.window = WindowKey::new(456, 0x1);
    record.app_id = Some("zed.exe".into());
    record.zoom = 2;
    let other = WindowKey::new(456, 0x2);
    harness.windows.insert_window(
        window(other, Some("zed.exe"), "other"),
        Rect::new(1.0, 2.0, 600.0, 500.0),
    );
    let ledger = RestoreRecordStore::<PhoneRecord>::new(harness.paths.phone_record_file());
    ledger.record(&record).expect("source record");
    seed_left_behind(
        &harness,
        vec![LeftBehindEntry::new(record.clone(), now_ms())],
    );
    let reloaded = Desk::new(
        harness.displays.clone(),
        harness.windows.clone(),
        harness.apps.clone(),
        &harness.paths,
        DeskOptions::default(),
    );

    reloaded.check_returns();
    reloaded.idle();
    assert_eq!(
        harness.windows.zoom_delta_total(),
        0,
        "重载后也必须先完成源交接"
    );
    assert_eq!(reloaded.left_behind_len(), 1);
    assert_eq!(ledger.pending(), Some(record));

    reloaded.recover();
    reloaded.check_returns();
    reloaded.idle();
    assert_eq!(harness.windows.zoom_delta_total(), -2);
    assert!(ledger.pending().is_none());
    let saved = reloaded
        .inner
        .shared
        .books
        .left_behind_file
        .load_or_quarantine()
        .expect("saved");
    assert_eq!(saved.entries.len(), 1);
    assert_eq!(saved.entries[0].record.zoom, 0);
}

#[cfg(windows)]
#[test]
fn unreadable_source_blocks_automatic_zoom_repayment() {
    use std::os::windows::fs::OpenOptionsExt;

    let harness = Harness::new();
    let mut record = left_behind_entry(now_ms()).record;
    record.window = WindowKey::new(456, 0x1);
    record.app_id = Some("zed.exe".into());
    record.zoom = 2;
    let other = WindowKey::new(456, 0x2);
    harness.windows.insert_window(
        window(other, Some("zed.exe"), "other"),
        Rect::new(1.0, 2.0, 600.0, 500.0),
    );
    seed_left_behind(&harness, vec![LeftBehindEntry::new(record, now_ms())]);
    let path = harness.paths.phone_record_file();
    let ledger = RestoreRecordStore::<PhoneRecord>::new(&path);
    ledger
        .record(&PhoneRecord::default())
        .expect("unrelated source record");
    let guard = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0x2 | 0x4)
        .open(&path)
        .expect("deny read");
    assert_eq!(std::fs::read(&path).unwrap_err().raw_os_error(), Some(32));

    harness.desk.check_returns();
    harness.desk.idle();
    assert_eq!(harness.windows.zoom_delta_total(), 0);
    assert_eq!(
        harness.desk.state().notice,
        Some(DeskNotice::RecordUnwritable)
    );

    drop(guard);
    harness.desk.check_returns();
    harness.desk.idle();
    assert_eq!(harness.windows.zoom_delta_total(), -2);
    assert!(ledger.pending().is_some(), "无关正常记录不能阻止自动偿还");
}

#[test]
fn unrelated_pending_record_does_not_block_returned_window() {
    let harness = Harness::new();
    let mut record = left_behind_entry(now_ms()).record;
    record.window = WindowKey::new(456, 0x1);
    record.original = Rect::new(100.0, 200.0, 800.0, 600.0);
    let returned = WindowKey::new(789, 0x2);
    harness.windows.insert_window(
        window(returned, Some("Code.exe"), "returned"),
        record.filled.expect("filled"),
    );
    harness.apps.set_pids("Code.exe", vec![returned.pid]);
    seed_left_behind(
        &harness,
        vec![LeftBehindEntry::new(record.clone(), now_ms())],
    );
    let pending = PhoneRecord {
        window: WindowKey::new(11, 0x3),
        ..PhoneRecord::default()
    };
    let ledger = RestoreRecordStore::<PhoneRecord>::new(harness.paths.phone_record_file());
    ledger.record(&pending).expect("unrelated source record");

    harness.desk.check_returns();
    harness.desk.idle();

    assert_eq!(harness.desk.left_behind_len(), 0);
    assert_eq!(harness.windows.frame_of(returned), Some(record.original));
    assert_eq!(ledger.pending(), Some(pending));
}

#[test]
fn unsettled_handoff_blocks_returned_window_until_recovered() {
    let harness = Harness::new();
    let mut record = left_behind_entry(now_ms()).record;
    record.window = WindowKey::new(456, 0x1);
    record.original = Rect::new(100.0, 200.0, 800.0, 600.0);
    let filled = record.filled.expect("filled");
    let returned = WindowKey::new(789, 0x2);
    harness
        .windows
        .insert_window(window(returned, Some("Code.exe"), "returned"), filled);
    harness.apps.set_pids("Code.exe", vec![returned.pid]);
    seed_left_behind(
        &harness,
        vec![LeftBehindEntry::new(record.clone(), now_ms())],
    );
    let ledger = RestoreRecordStore::<PhoneRecord>::new(harness.paths.phone_record_file());
    ledger.record(&record).expect("unsettled source record");

    harness.desk.check_returns();
    harness.desk.idle();
    assert_eq!(harness.desk.left_behind_len(), 1);
    assert_eq!(harness.windows.frame_of(returned), Some(filled));
    assert_eq!(ledger.pending(), Some(record.clone()));

    harness.desk.recover();
    harness.desk.check_returns();
    harness.desk.idle();
    assert_eq!(harness.desk.left_behind_len(), 0);
    assert_eq!(harness.windows.frame_of(returned), Some(record.original));
    assert!(ledger.pending().is_none());
}

#[cfg(windows)]
#[test]
fn deny_delete_keeps_a_restored_live_placement_pending() {
    use std::os::windows::fs::OpenOptionsExt;

    let harness = Harness::new();
    ready_screen(&harness);
    let key = WindowKey::new(456, 0x1);
    let original = Rect::new(100.0, 200.0, 800.0, 600.0);
    harness.windows.insert(key, original);
    harness.desk.pull(window(key, Some("notepad.exe"), "notes"));
    harness.desk.idle();
    let path = harness.paths.phone_record_file();
    let ledger = RestoreRecordStore::<PhoneRecord>::new(&path);
    assert_eq!(ledger.pending().expect("pending record").zoom, 0);
    let guard = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0x1 | 0x2)
        .open(&path)
        .expect("deny delete");

    harness.desk.put_back();
    harness.desk.idle();
    assert!(
        harness.desk.state().placed.is_some(),
        "删源失败不能清掉重试状态"
    );
    assert_eq!(
        harness.desk.state().notice,
        Some(DeskNotice::RecordUnwritable)
    );
    assert!(ledger.pending().is_some());
    assert_eq!(harness.windows.frame_of(key), Some(original));

    drop(guard);
    harness.desk.put_back();
    harness.desk.idle();
    assert!(harness.desk.state().placed.is_none());
    assert!(ledger.pending().is_none());
    assert_eq!(harness.windows.zoom_delta_total(), 0);
}

#[cfg(windows)]
#[test]
fn deny_delete_does_not_repeat_live_window_zoom_repayment() {
    use std::os::windows::fs::OpenOptionsExt;

    let harness = Harness::new();
    let record = PhoneRecord {
        window: WindowKey::new(456, 0x1),
        original: Rect::new(100.0, 200.0, 800.0, 600.0),
        zoom: 2,
        ..PhoneRecord::default()
    };
    harness
        .windows
        .insert(record.window, Rect::new(1.0, 2.0, 540.0, 950.0));
    let path = harness.paths.phone_record_file();
    let ledger = RestoreRecordStore::<PhoneRecord>::new(&path);
    ledger.record(&record).expect("source record");
    let guard = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0x1 | 0x2)
        .open(&path)
        .expect("deny delete and replacement");

    harness.desk.recover();
    harness.desk.recover();
    harness.desk.idle();
    assert_eq!(
        harness.windows.zoom_delta_total(),
        0,
        "记录不可更新时不得先偿还字号"
    );
    assert_eq!(ledger.pending(), Some(record.clone()));
    assert_eq!(
        harness.desk.state().notice,
        Some(DeskNotice::RecordUnwritable)
    );

    drop(guard);
    harness.desk.recover();
    harness.desk.recover();
    harness.desk.idle();
    assert_eq!(harness.windows.zoom_delta_total(), -2);
    assert_eq!(
        harness.windows.frame_of(record.window),
        Some(record.original)
    );
    assert!(ledger.pending().is_none());
}

#[test]
fn failed_zoom_repayment_preserves_the_debt_for_retry() {
    let harness = Harness::new();
    let record = PhoneRecord {
        window: WindowKey::new(456, 0x1),
        original: Rect::new(100.0, 200.0, 800.0, 600.0),
        zoom: 2,
        ..PhoneRecord::default()
    };
    harness
        .windows
        .insert(record.window, Rect::new(1.0, 2.0, 540.0, 950.0));
    let ledger = RestoreRecordStore::<PhoneRecord>::new(harness.paths.phone_record_file());
    ledger.record(&record).expect("source record");
    harness.windows.set_zoom_ok(false);

    harness.desk.recover();
    harness.desk.idle();
    assert_eq!(harness.windows.zoom_delta_total(), 0);
    assert_eq!(ledger.pending(), Some(record.clone()));

    harness.windows.set_zoom_ok(true);
    harness.desk.recover();
    harness.desk.recover();
    harness.desk.idle();
    assert_eq!(harness.windows.zoom_delta_total(), -2);
    assert!(ledger.pending().is_none());
}

#[test]
fn zoom_intent_is_durable_before_native_input() {
    let harness = Harness::new();
    let record = PhoneRecord {
        window: WindowKey::new(456, 1),
        zoom: 2,
        original: Rect::new(100.0, 200.0, 800.0, 600.0),
        ..PhoneRecord::default()
    };
    harness.windows.insert(record.window, record.original);
    RestoreRecordStore::new(harness.paths.phone_record_file())
        .record(&record)
        .unwrap();
    let path = harness.paths.data_dir().join("zoom-operation.json");
    let observed = Arc::new(AtomicBool::new(false));
    let observed_input = observed.clone();
    harness.windows.on_zoom(move |_, _| {
        observed_input.store(std::fs::read(&path).is_ok(), Ordering::SeqCst);
    });
    harness.desk.recover();
    harness.desk.idle();
    assert!(
        observed.load(Ordering::SeqCst),
        "native input needs a durable recovery intent"
    );
}

#[test]
fn malformed_zoom_intent_blocks_recovery_without_quarantining() {
    let harness = Harness::new();
    let record = PhoneRecord {
        window: WindowKey::new(456, 1),
        zoom: 2,
        original: Rect::new(100.0, 200.0, 800.0, 600.0),
        ..PhoneRecord::default()
    };
    harness.windows.insert(record.window, record.original);
    let ledger = RestoreRecordStore::new(harness.paths.phone_record_file());
    ledger.record(&record).unwrap();
    let path = harness.paths.data_dir().join("zoom-operation.json");
    std::fs::write(&path, b"{interrupted").unwrap();
    harness.desk.recover();
    harness.desk.check_returns();
    harness.desk.idle();
    assert_eq!(harness.windows.zoom_delta_total(), 0);
    assert_eq!(ledger.pending(), Some(record));
    assert_eq!(std::fs::read(&path).unwrap(), b"{interrupted");
}

#[test]
fn partial_zoom_requires_explicit_manual_resolution_and_is_never_replayed() {
    let harness = Harness::new();
    let record = PhoneRecord {
        window: WindowKey::new(456, 1),
        app: "Editor".into(),
        zoom: 2,
        original: Rect::new(100.0, 200.0, 800.0, 600.0),
        ..PhoneRecord::default()
    };
    harness.windows.insert(record.window, record.original);
    let ledger = RestoreRecordStore::new(harness.paths.phone_record_file());
    ledger.record(&record).unwrap();
    harness.windows.set_zoom_uncertain(true);
    harness.desk.recover();
    harness.desk.idle();
    assert_eq!(harness.windows.zoom_delta_total(), -1);
    let journal = &harness.desk.inner.shared.books.zoom_operation;
    assert_eq!(
        journal.try_load_strict().unwrap().unwrap().result,
        ZoomResult::Pending
    );
    harness.windows.set_zoom_uncertain(false);
    harness.desk.dismiss_notice();
    harness.desk.recover();
    harness.desk.check_returns();
    harness.desk.idle();
    assert_eq!(harness.windows.zoom_delta_total(), -1);
    assert_eq!(
        harness.desk.state().notice,
        Some(DeskNotice::ZoomUncertain {
            app: "Editor".into()
        })
    );
    harness.desk.confirm_manual_zoom_reset();
    harness.desk.idle();
    assert!(journal.try_load_strict().unwrap().is_none());
    assert_eq!(ledger.pending().unwrap().zoom, 0);
    harness.desk.recover();
    harness.desk.idle();
    assert_eq!(
        harness.windows.zoom_delta_total(),
        -1,
        "confirmation sends no keys"
    );
    assert!(ledger.pending().is_none());
}

#[test]
fn uncertain_zoom_keeps_source_intact_during_refill() {
    let harness = Harness::new();
    let key = WindowKey::new(458, 0x458);
    harness
        .windows
        .insert(key, Rect::new(100.0, 100.0, 800.0, 600.0));
    ready_screen(&harness);
    harness
        .desk
        .pull(window(key, Some("Code.exe"), "refill.rs"));
    harness.desk.idle();
    harness.windows.set_zoom_uncertain(true);
    harness.desk.zoom(1);
    harness.desk.idle();
    let ledger = RestoreRecordStore::new(harness.paths.phone_record_file());
    let pending: PhoneRecord = ledger.pending().unwrap();
    let journal = &harness.desk.inner.shared.books.zoom_operation;
    assert_eq!(
        journal.try_load_strict().unwrap().unwrap().result,
        ZoomResult::Pending
    );

    let moved = Rect::new(100.0, 100.0, 900.0, 700.0);
    harness.windows.insert(key, moved);
    harness.windows.set_min_logical_width(700.0);
    let moves = harness.windows.move_calls().len();
    harness
        .desk
        .inner
        .slot
        .run(|core: &mut DeskCore| core.refill("主动恢复布局"));
    harness.desk.idle();

    assert_eq!(
        ledger.pending(),
        Some(pending),
        "refill cannot overwrite a pending zoom source"
    );
    assert_eq!(harness.windows.move_calls().len(), moves);
    assert_eq!(harness.windows.frame_of(key), Some(moved));
    harness.desk.confirm_manual_zoom_reset();
    harness.desk.idle();
    assert!(
        journal.try_load_strict().unwrap().is_none(),
        "the preserved source must still be confirmable"
    );
    assert_eq!(ledger.pending().unwrap().zoom, 0);
    assert_eq!(
        harness.windows.zoom_delta_total(),
        3,
        "confirmation cannot send more keys"
    );
}

#[test]
fn uncertain_zoom_keeps_source_intact_during_reshape() {
    let harness = Harness::new();
    let key = WindowKey::new(459, 0x459);
    harness
        .windows
        .insert(key, Rect::new(100.0, 100.0, 800.0, 600.0));
    ready_screen(&harness);
    harness
        .desk
        .pull(window(key, Some("Code.exe"), "reshape.rs"));
    harness.desk.idle();
    harness.windows.set_zoom_uncertain(true);
    harness.desk.zoom(1);
    harness.desk.idle();
    let ledger = RestoreRecordStore::new(harness.paths.phone_record_file());
    let pending: PhoneRecord = ledger.pending().unwrap();
    let journal = &harness.desk.inner.shared.books.zoom_operation;
    let frame = harness.windows.frame_of(key);
    let reshapes = harness.displays.reshape_calls();

    let fit = ScreenFit::new(1.2);
    harness.desk.set_fit(fit.clone());
    harness.desk.idle();

    assert_eq!(
        ledger.pending(),
        Some(pending),
        "layout changes cannot replace a pending zoom source"
    );
    assert_eq!(harness.displays.reshape_calls(), reshapes);
    assert_eq!(harness.windows.frame_of(key), frame);
    harness.windows.set_zoom_uncertain(false);
    harness.desk.confirm_manual_zoom_reset();
    harness.desk.retry_resolution();
    harness.desk.idle();
    assert!(journal.try_load_strict().unwrap().is_none());
    assert_eq!(
        harness.displays.fit_of(1001),
        Some(fit),
        "explicit Apply can resume after confirmation"
    );
    assert_eq!(
        harness.windows.zoom_delta_total(),
        3,
        "confirmation and layout retry send no keys"
    );
}

#[test]
fn crash_left_zoom_intent_preserves_source_and_refuses_mismatched_confirmation() {
    let harness = Harness::new();
    let before = PhoneRecord {
        window: WindowKey::new(456, 1),
        app: "Editor".into(),
        zoom: 2,
        ..PhoneRecord::default()
    };
    let mut after = before.clone();
    after.zoom = 0;
    let operation = ZoomOperation {
        source: ZoomSource::Screen(harness.desk.inner.shared.screen_id.clone()),
        before: before.clone(),
        after,
        target: before.window,
        result: ZoomResult::Pending,
    };
    let ledger = RestoreRecordStore::new(harness.paths.phone_record_file());
    let unrelated = PhoneRecord {
        zoom: 4,
        ..before.clone()
    };
    ledger.record(&unrelated).unwrap();
    let journal = &harness.desk.inner.shared.books.zoom_operation;
    journal.save(&operation).unwrap();
    harness.desk.confirm_manual_zoom_reset();
    harness.desk.recover();
    harness.desk.idle();
    assert_eq!(harness.windows.zoom_delta_total(), 0);
    assert_eq!(ledger.pending(), Some(unrelated));
    assert!(journal.try_load_strict().unwrap().is_some());
}

#[test]
fn shared_zoom_crash_confirmation_keeps_restore_geometry_and_other_debts() {
    let harness = Harness::new();
    let before = PhoneRecord {
        window: WindowKey::new(456, 1),
        app: "Editor".into(),
        zoom: 2,
        original: Rect::new(10.0, 20.0, 800.0, 600.0),
        filled: Some(Rect::new(0.0, 0.0, 540.0, 950.0)),
        ..PhoneRecord::default()
    };
    let other = PhoneRecord {
        window: WindowKey::new(457, 2),
        zoom: 4,
        ..before.clone()
    };
    seed_left_behind(
        &harness,
        vec![
            LeftBehindEntry::new(before.clone(), now_ms()),
            LeftBehindEntry::new(other.clone(), now_ms()),
        ],
    );
    let mut after = before.clone();
    after.zoom = 0;
    let operation = ZoomOperation {
        source: ZoomSource::Shared,
        before: before.clone(),
        after: after.clone(),
        target: WindowKey::new(456, 3),
        result: ZoomResult::Pending,
    };
    let books = &harness.desk.inner.shared.books;
    books.zoom_operation.save(&operation).unwrap();
    harness.desk.confirm_manual_zoom_reset();
    harness.desk.idle();
    let saved = books.left_behind_file.try_load_strict().unwrap().unwrap();
    assert_eq!(saved.entries[0].record, after);
    assert_eq!(saved.entries[1].record, other);
    assert!(books.zoom_operation.try_load_strict().unwrap().is_none());
    assert_eq!(harness.windows.zoom_delta_total(), 0);
}

#[cfg(windows)]
#[test]
fn manual_zoom_confirmation_retries_after_locked_journal_delete_without_more_input() {
    use std::os::windows::fs::OpenOptionsExt;
    let harness = Harness::new();
    let before = PhoneRecord {
        window: WindowKey::new(456, 1),
        zoom: 2,
        ..PhoneRecord::default()
    };
    let mut after = before.clone();
    after.zoom = 0;
    let operation = ZoomOperation {
        source: ZoomSource::Screen(harness.desk.inner.shared.screen_id.clone()),
        before: before.clone(),
        after: after.clone(),
        target: before.window,
        result: ZoomResult::Pending,
    };
    let ledger = RestoreRecordStore::new(harness.paths.phone_record_file());
    ledger.record(&before).unwrap();
    let journal = &harness.desk.inner.shared.books.zoom_operation;
    journal.save(&operation).unwrap();
    let guard = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0x1 | 0x2)
        .open(journal.path())
        .unwrap();
    harness.desk.confirm_manual_zoom_reset();
    harness.desk.recover();
    harness.desk.idle();
    assert_eq!(ledger.pending(), Some(after.clone()));
    assert!(journal.try_load_strict().unwrap().is_some());
    assert_eq!(harness.windows.zoom_delta_total(), 0);
    drop(guard);
    harness.desk.confirm_manual_zoom_reset();
    harness.desk.idle();
    assert!(journal.try_load_strict().unwrap().is_none());
    assert_eq!(ledger.pending(), Some(after));
    assert_eq!(harness.windows.zoom_delta_total(), 0);
}

#[test]
fn zoom_intent_write_failure_prevents_native_input_and_preserves_debt() {
    let harness = Harness::new();
    let before = PhoneRecord {
        window: WindowKey::new(456, 1),
        zoom: 2,
        ..PhoneRecord::default()
    };
    harness
        .windows
        .insert(before.window, Rect::new(1.0, 2.0, 800.0, 600.0));
    let ledger = RestoreRecordStore::new(harness.paths.phone_record_file());
    ledger.record(&before).unwrap();
    std::fs::create_dir(harness.desk.inner.shared.books.zoom_operation.path()).unwrap();
    harness.desk.recover();
    harness.desk.idle();
    assert_eq!(harness.windows.zoom_delta_total(), 0);
    assert_eq!(ledger.pending(), Some(before));
}

#[cfg(windows)]
#[test]
fn failed_zoom_and_locked_rollback_keep_recovery_debt() {
    use std::os::windows::fs::OpenOptionsExt;

    let harness = Harness::new();
    let record = PhoneRecord {
        window: WindowKey::new(456, 0x1),
        original: Rect::new(100.0, 200.0, 800.0, 600.0),
        zoom: 2,
        ..PhoneRecord::default()
    };
    harness
        .windows
        .insert(record.window, Rect::new(1.0, 2.0, 540.0, 950.0));
    let path = harness.paths.phone_record_file();
    let ledger = RestoreRecordStore::<PhoneRecord>::new(&path);
    ledger.record(&record).expect("source record");
    let guard = Arc::new(Mutex::new(None));
    let lock = Arc::clone(&guard);
    harness.windows.on_zoom(move |_, _| {
        let mut held = lock.lock().expect("lock slot");
        if held.is_none() {
            *held = Some(
                std::fs::OpenOptions::new()
                    .read(true)
                    .share_mode(0x1 | 0x2)
                    .open(&path)
                    .expect("lock after reservation"),
            );
        }
    });
    harness.windows.set_zoom_ok(false);

    harness.desk.recover();
    harness.desk.recover();
    harness.desk.check_returns();
    harness.desk.idle();
    assert_eq!(harness.windows.zoom_delta_total(), 0);
    assert_eq!(ledger.pending().expect("reserved source").zoom, 0);
    assert_eq!(
        harness.desk.state().notice,
        Some(DeskNotice::RecordUnwritable)
    );

    guard.lock().expect("lock slot").take();
    harness.windows.on_zoom(|_, _| {});
    harness.windows.set_zoom_ok(true);
    harness.desk.recover();
    harness.desk.recover();
    harness.desk.idle();
    assert_eq!(
        harness.windows.zoom_delta_total(),
        -2,
        "回滚落盘失败不能丢掉待偿还字号"
    );
    assert!(ledger.pending().is_none());
}

#[cfg(windows)]
#[test]
fn new_placement_flushes_failed_zoom_rollback_before_replacing_source() {
    use std::os::windows::fs::OpenOptionsExt;

    let harness = Harness::new();
    ready_screen(&harness);
    let record = PhoneRecord {
        window: WindowKey::new(456, 0x1),
        original: Rect::new(100.0, 200.0, 800.0, 600.0),
        zoom: 2,
        ..PhoneRecord::default()
    };
    harness
        .windows
        .insert(record.window, Rect::new(1.0, 2.0, 540.0, 950.0));
    let next = WindowKey::new(457, 0x2);
    harness
        .windows
        .insert(next, Rect::new(30.0, 40.0, 800.0, 600.0));
    let path = harness.paths.phone_record_file();
    let ledger = RestoreRecordStore::<PhoneRecord>::new(&path);
    ledger.record(&record).expect("source record");
    let guard = Arc::new(Mutex::new(None));
    let lock = Arc::clone(&guard);
    harness.windows.on_zoom(move |_, _| {
        let mut held = lock.lock().expect("lock slot");
        if held.is_none() {
            *held = Some(
                std::fs::OpenOptions::new()
                    .read(true)
                    .share_mode(0x1 | 0x2)
                    .open(&path)
                    .expect("lock after reservation"),
            );
        }
    });
    harness.windows.set_zoom_ok(false);
    harness.desk.recover();
    harness.desk.pull(window(next, Some("Code.exe"), "next"));
    harness.desk.idle();
    assert!(
        harness.desk.state().placed.is_none(),
        "回滚记录未写回时不能换新窗口"
    );
    assert_eq!(
        ledger.pending().expect("reserved source").window,
        record.window
    );

    guard.lock().expect("lock slot").take();
    harness.windows.on_zoom(|_, _| {});
    harness.windows.set_zoom_ok(true);
    harness.desk.check_returns();
    harness.desk.pull(window(next, Some("Code.exe"), "next"));
    harness.desk.idle();
    assert_eq!(
        harness.windows.zoom_delta_total(),
        0,
        "先偿还旧债 2 级，再放大新窗口 2 级"
    );
    assert_eq!(ledger.pending().expect("new source").window, next);
    harness.desk.put_back();
    harness.desk.recover();
    harness.desk.idle();
    assert_eq!(
        harness.windows.zoom_delta_total(),
        -2,
        "旧影子不能带进新窗口"
    );
    assert!(ledger.pending().is_none());
}

#[cfg(windows)]
#[test]
fn live_zoom_rollback_cannot_overwrite_newer_debt_after_unlock() {
    use std::os::windows::fs::OpenOptionsExt;

    for repayment in [false, true] {
        let harness = Harness::new();
        ready_screen(&harness);
        let key = WindowKey::new(456, 0x1);
        harness
            .windows
            .insert(key, Rect::new(100.0, 200.0, 800.0, 600.0));
        harness
            .desk
            .pull(window(key, Some("Code.exe"), "live debt"));
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), 2);
        let path = harness.paths.phone_record_file();
        let ledger = RestoreRecordStore::<PhoneRecord>::new(&path);
        let guard = Arc::new(Mutex::new(None));
        let lock = Arc::clone(&guard);
        harness.windows.on_zoom(move |_, _| {
            let mut held = lock.lock().expect("lock slot");
            if held.is_none() {
                *held = Some(
                    std::fs::OpenOptions::new()
                        .read(true)
                        .share_mode(0x1 | 0x2)
                        .open(&path)
                        .expect("lock after reservation"),
                );
            }
        });
        harness.windows.set_zoom_ok(false);
        if repayment {
            harness.desk.put_back();
        } else {
            harness.desk.zoom(1);
        }
        harness.desk.idle();
        assert_eq!(
            ledger.pending().expect("reserved debt").zoom,
            if repayment { 0 } else { 3 }
        );
        harness.desk.zoom(1);
        harness.desk.check_returns();
        harness.desk.put_back();
        harness.desk.idle();
        assert_eq!(
            harness.windows.zoom_delta_total(),
            2,
            "锁内不得继续改变字号"
        );
        assert_eq!(
            harness
                .desk
                .state()
                .placed
                .expect("retain live placement")
                .zoom,
            2
        );

        guard.lock().expect("lock slot").take();
        harness.windows.on_zoom(|_, _| {});
        harness.windows.set_zoom_ok(true);
        harness.desk.zoom(1);
        harness.desk.idle();
        assert_eq!(ledger.pending().expect("newer debt").zoom, 3);
        harness.desk.put_back();
        harness.desk.recover();
        harness.desk.idle();
        assert_eq!(harness.windows.zoom_delta_total(), 0);
        assert!(ledger.pending().is_none(), "成功结算后不能复活旧回滚记录");
    }
}

#[test]
fn pulling_the_placed_window_again_just_reveals_it() {
    let harness = Harness::new();
    let key = WindowKey::new(42, 0x100);
    harness
        .windows
        .insert(key, Rect::new(100.0, 100.0, 1500.0, 700.0));
    ready_screen(&harness);

    harness
        .desk
        .pull(window(key, Some("Code.exe"), "README.md"));
    harness.desk.idle();
    assert_eq!(harness.windows.zoom_delta_total(), 2);

    // 从资源库回到窗口时再"放"一次：只回到窗口，不重复调字号。
    harness
        .desk
        .pull(window(key, Some("Code.exe"), "README.md"));
    harness.desk.idle();
    assert_eq!(harness.windows.zoom_delta_total(), 2);
    assert!(harness.desk.state().placed.is_some());
    assert!(!harness.desk.state().list_visible);
}

#[test]
fn zoom_button_clamps_to_book_limits_and_ignores_unzoomable_apps() {
    let harness = Harness::new();
    let key = WindowKey::new(42, 0x100);
    harness
        .windows
        .insert(key, Rect::new(100.0, 100.0, 540.0, 700.0));
    ready_screen(&harness);
    harness
        .desk
        .pull(window(key, Some("Code.exe"), "README.md"));
    harness.desk.idle();
    assert_eq!(harness.windows.zoom_delta_total(), 2);

    // 一次按到底：2 级 → -4 级（下限），delta = -6。
    harness.desk.zoom(-10);
    harness.desk.idle();
    assert_eq!(harness.windows.zoom_delta_total(), 2 - 6);
    assert_eq!(
        harness.desk.state().placed.as_ref().map(|p| p.zoom),
        Some(zoom::MIN_STEPS)
    );

    // 已经在下限，再按不产生新的字号变化。
    harness.desk.zoom(-10);
    harness.desk.idle();
    assert_eq!(harness.windows.zoom_delta_total(), 2 - 6);
}

#[test]
fn zoom_button_does_nothing_for_apps_without_zoom_support() {
    let harness = Harness::new();
    let key = WindowKey::new(43, 0x101);
    harness
        .windows
        .insert(key, Rect::new(100.0, 100.0, 540.0, 700.0));
    ready_screen(&harness);
    harness
        .desk
        .pull(window(key, Some("notepad.exe"), "notes.txt"));
    harness.desk.idle();

    harness.desk.zoom(1);
    harness.desk.idle();
    assert_eq!(harness.windows.zoom_delta_total(), 0);
}

#[test]
fn put_back_restores_full_screen_state() {
    let harness = Harness::new();
    let key = WindowKey::new(44, 0x102);
    harness
        .windows
        .insert(key, Rect::new(100.0, 100.0, 1500.0, 900.0));
    harness.windows.mark_full_screen(key);
    ready_screen(&harness);

    harness
        .desk
        .pull(window(key, Some("Code.exe"), "README.md"));
    harness.desk.idle();
    // 上屏前要退出最大化。
    assert!(
        harness.windows.full_screen_calls().contains(&(key, false)),
        "上屏前应退出最大化，实际 {:?}",
        harness.windows.full_screen_calls()
    );

    harness.desk.put_back();
    harness.desk.idle();
    assert!(
        harness.windows.full_screen_calls().contains(&(key, true)),
        "放回时应恢复最大化，实际 {:?}",
        harness.windows.full_screen_calls()
    );
}

#[test]
fn failed_reshape_can_reapply_the_same_requested_fit() {
    let harness = Harness::new();
    ready_screen(&harness);
    let old_fit = harness.displays.fit_of(1001);
    let requested = ScreenFit::new(1.2);
    harness.displays.fail_reshapes(1);
    harness.desk.set_fit(requested.clone());
    harness.desk.idle();
    assert_eq!(harness.desk.state().notice, Some(DeskNotice::ReshapeFailed));
    assert_eq!(harness.displays.fit_of(1001), old_fit);
    assert_eq!(harness.displays.reshape_calls(), 1);

    harness.desk.dismiss_notice();
    harness.desk.retry_resolution();
    harness.desk.idle();
    assert_eq!(harness.displays.reshape_calls(), 2);
    assert_eq!(harness.desk.state().notice, Some(DeskNotice::Reshaped));
    assert_eq!(harness.displays.fit_of(1001), Some(requested));
}

#[test]
fn offline_reshape_failure_restores_window_and_rebuilds_screen() {
    let harness = Harness::new();
    ready_screen(&harness);
    let key = WindowKey::new(991, 0xa991);
    let original = Rect::new(100.0, 100.0, 800.0, 600.0);
    harness.windows.insert(key, original);
    harness
        .desk
        .pull(window(key, Some("Code.exe"), "offline reshape"));
    harness.desk.idle();

    harness.displays.bring_offline();
    let requested = ScreenFit::new(1.2);
    harness.desk.set_fit(requested.clone());
    harness.desk.idle();

    assert_eq!(harness.displays.retire_calls(), 1);
    assert_eq!(harness.displays.create_calls(), 2);
    assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Ready);
    assert_eq!(harness.displays.fit_of(1001), Some(requested));
    assert!(harness.desk.state().placed.is_none());
    assert_eq!(harness.windows.frame_of(key), Some(original));
}

#[test]
fn offline_reshape_failure_can_apply_again_after_backoff_exhaustion() {
    let harness = Harness::new();
    ready_screen(&harness);
    harness.displays.bring_offline();
    harness.displays.fail_creates(3);
    let requested = ScreenFit::new(1.2);
    harness.desk.set_fit(requested.clone());
    harness.desk.idle();
    assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Failed);
    assert!(harness.desk.state().display_id.is_none());
    assert!(harness.desk.state().screen_retry_exhausted);
    assert_eq!(harness.displays.create_calls(), 4);

    harness.desk.update_wish(
        harness.desk.screen_name(),
        requested.clone(),
        harness.desk.behavior(),
    );
    harness.desk.idle();
    assert_eq!(
        harness.displays.create_calls(),
        4,
        "reapplying the wish must not retry"
    );

    harness.desk.retry_resolution();
    harness.desk.idle();
    assert_eq!(harness.displays.create_calls(), 5);
    assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Ready);
    assert_eq!(harness.displays.fit_of(1001), Some(requested));
}

#[test]
fn set_fit_reshapes_the_existing_screen() {
    let harness = Harness::new();
    ready_screen(&harness);

    let narrow = ScreenFit::new(1.2);
    harness.desk.set_fit(narrow.clone());
    harness.desk.idle();

    assert_eq!(
        harness.displays.fit_of(1001),
        Some(narrow),
        "屏幕比例应改成新的"
    );
    assert_eq!(harness.desk.state().notice, Some(DeskNotice::Reshaped));
    assert_eq!(harness.desk.fit(), ScreenFit::new(1.2));
    assert!(
        harness.desk.state().work.is_none(),
        "改完比例要清掉进行中的动作"
    );
}

#[test]
fn dismiss_puts_the_window_back_and_turns_the_screen_off() {
    let harness = Harness::new();
    let key = WindowKey::new(45, 0x103);
    let original = Rect::new(10.0, 20.0, 900.0, 600.0);
    harness.windows.insert(key, original);
    ready_screen(&harness);
    harness
        .desk
        .pull(window(key, Some("Code.exe"), "README.md"));
    harness.desk.idle();

    harness.desk.dismiss_screen();
    harness.desk.idle();

    let state = harness.desk.state();
    assert_eq!(state.screen_phase, PhoneScreenPhase::Off);
    assert!(state.dismissed, "这次远程不再加手机屏");
    assert!(state.placed.is_none());
    assert_eq!(harness.windows.frame_of(key), Some(original));
    assert!(!harness.paths.phone_record_file().exists());
}

#[test]
fn reenter_after_dismiss_rebuilds_the_screen_in_the_same_episode() {
    let harness = Harness::new();
    ready_screen(&harness);
    assert!(harness.desk.state().display_id.is_some());

    harness.desk.dismiss_screen();
    harness.desk.idle();
    assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Off);
    assert!(harness.desk.state().dismissed);

    // 同一次远程里点「重新进入手机屏」：清 dismissed 并立刻重新建屏。
    harness.desk.reenter();
    harness.desk.idle();

    let state = harness.desk.state();
    assert!(!state.dismissed, "重新进入后要清掉标记");
    assert_eq!(state.screen_phase, PhoneScreenPhase::Ready);
    assert!(state.display_id.is_some(), "应该重新建了一块屏");
}

#[test]
fn reentry_and_retained_session_reset_observe_a_queued_dismissal() {
    for reenter in [true, false] {
        let harness = Harness::new();
        ready_screen(&harness);
        let (release, wait) = std::sync::mpsc::channel();
        harness.desk.inner.slot.run(move |_| {
            wait.recv_timeout(Duration::from_secs(3))
                .expect("release the desk lane");
        });

        harness.desk.dismiss_screen();
        if reenter {
            harness.desk.reenter_screen();
        } else {
            harness.desk.reset_retained_screen_session(true);
        }
        assert!(!harness.desk.state().dismissed, "dismiss is still queued");
        release.send(()).unwrap();
        harness.desk.idle();

        assert!(!harness.desk.state().dismissed);
        assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Ready);
        assert_eq!(harness.displays.create_calls(), 2);
    }
}

#[test]
fn retained_screen_session_reset_ignores_a_stale_watch_placement() {
    let harness = Harness::new();
    ready_screen(&harness);
    let display = harness.desk.state().display_id;
    let key = WindowKey::new(45, 0x103);
    let original = Rect::new(10.0, 20.0, 900.0, 600.0);
    harness.windows.insert(key, original);

    let shared = Arc::clone(&harness.desk.inner.shared);
    let token = CancelToken::new();
    let watch = WatchContext {
        shared: Arc::clone(&shared),
        lane: harness.desk.inner.slot.clone(),
        token: token.clone(),
    };
    shared
        .watches
        .lock()
        .unwrap()
        .insert(WatchedKey::for_close(key), token.clone());
    harness.desk.reset_retained_screen_session(true);
    watch.place_asking(window(key, Some("Code.exe"), "Save changes?"));
    harness.desk.idle();

    assert!(token.is_cancelled());
    assert_eq!(harness.desk.state().display_id, display);
    assert!(harness.desk.state().placed.is_none());
    assert_eq!(harness.windows.frame_of(key), Some(original));
}

#[test]
fn retained_screen_session_reset_cancels_waiting_for_an_open_window() {
    let harness = Harness::new();
    ready_screen(&harness);
    let display = harness.desk.state().display_id;
    let key = WindowKey::new(44, 0x104);
    let original = Rect::new(10.0, 20.0, 900.0, 600.0);
    let (entered, began) = std::sync::mpsc::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let wait = Mutex::new(wait);
    let windows = Arc::clone(&harness.windows);
    harness.apps.set_new_window_result(true);
    harness.apps.set_on_new_window(move || {
        entered.send(()).unwrap();
        wait.lock()
            .unwrap()
            .recv_timeout(Duration::from_secs(3))
            .unwrap();
        windows.insert(key, original);
    });

    harness
        .desk
        .new_window(running(key.pid, "VS Code", "Code.exe", Vec::new()));
    began.recv_timeout(Duration::from_secs(3)).unwrap();
    harness.desk.reset_retained_screen_session(true);
    release.send(()).unwrap();
    harness.desk.idle();

    assert_eq!(harness.desk.state().display_id, display);
    assert!(harness.desk.state().placed.is_none());
    assert_eq!(harness.windows.frame_of(key), Some(original));
    assert_eq!(harness.windows.zoom_delta_total(), 0);
}

#[test]
fn reenter_without_a_dismissed_screen_is_a_no_op() {
    let harness = Harness::new();
    ready_screen(&harness);
    let id = harness.desk.state().display_id;

    harness.desk.reenter();
    harness.desk.idle();

    assert_eq!(
        harness.desk.state().display_id,
        id,
        "没有 dismissed 就不该动屏"
    );
    assert_eq!(harness.desk.state().screen_phase, PhoneScreenPhase::Ready);
}

// ---- 打开 / 退出 / 关闭与 watch 分块 ----

fn app(name: &str, app_id: &str) -> AppInfo {
    AppInfo {
        app_id: app_id.into(),
        name: name.into(),
        executable_path: None,
        launch_target: None,
        arguments: None,
        working_directory: None,
    }
}

fn running(pid: i32, name: &str, app_id: &str, windows: Vec<WindowInfo>) -> RunningApp {
    RunningApp {
        app: app(name, app_id),
        pid,
        windows,
    }
}

#[test]
fn quit_puts_the_window_back_then_reports_the_app_gone() {
    let harness = Harness::new();
    let key = WindowKey::new(60, 0x200);
    let original = Rect::new(20.0, 30.0, 800.0, 600.0);
    harness.windows.insert(key, original);
    ready_screen(&harness);
    harness.desk.pull(window(key, Some("Code.exe"), "a.rs"));
    harness.desk.idle();
    assert_eq!(harness.windows.zoom_delta_total(), 2);

    let info = window(key, Some("Code.exe"), "a.rs");
    harness
        .desk
        .quit(running(60, "VS Code", "Code.exe", vec![info]));
    harness.desk.idle();

    assert_eq!(harness.windows.frame_of(key), Some(original), "先放回原位");
    assert_eq!(harness.windows.zoom_delta_total(), 0, "字号也要缩回");
    assert!(harness.desk.state().quitting.is_empty(), "退出后清掉标记");
    assert_eq!(harness.gones(), vec![DeskGone::App { pid: 60 }]);
}

#[test]
fn quit_failure_reports_unresponsive_and_keeps_the_window() {
    let harness = Harness::new();
    let key = WindowKey::new(61, 0x201);
    harness
        .windows
        .insert(key, Rect::new(20.0, 30.0, 800.0, 600.0));
    harness.apps.set_quit_result(false);
    ready_screen(&harness);

    harness
        .desk
        .quit(running(61, "VS Code", "Code.exe", vec![]));
    harness.desk.idle();

    assert_eq!(
        harness.desk.state().notice,
        Some(DeskNotice::WindowUnresponsive {
            app: "VS Code".into()
        })
    );
    assert!(harness.desk.state().quitting.is_empty());
    assert!(harness.gones().is_empty());
    assert!(harness.windows.frame_of(key).is_some());
}

#[test]
fn quit_timeout_shows_a_stalled_notice_that_can_be_dismissed() {
    let harness = Harness::new();
    ready_screen(&harness);
    // 请求退出成功，但进程一直不退。
    harness.apps.set_quit_keeps_running(true);

    harness
        .desk
        .quit(running(62, "VS Code", "Code.exe", vec![]));
    harness.desk.idle();

    assert_eq!(
        harness.desk.state().notice,
        Some(DeskNotice::QuitStalled {
            app: "VS Code".into(),
            pid: 62
        })
    );
    assert!(harness.desk.state().quitting.is_empty());
    assert!(harness.gones().is_empty(), "没退就不该报 Gone");

    harness.desk.dismiss_notice();
    harness.desk.idle();
    assert_eq!(harness.desk.state().notice, None);
}

#[test]
fn close_removes_the_window_and_reports_it_gone() {
    let harness = Harness::new();
    let key = WindowKey::new(63, 0x300);
    let info = window(key, Some("Code.exe"), "a.rs");
    harness
        .windows
        .insert_window(info.clone(), Rect::new(5.0, 6.0, 700.0, 500.0));
    ready_screen(&harness);

    harness.desk.close(info);
    harness.desk.idle();

    assert!(harness.windows.frame_of(key).is_none());
    assert_eq!(harness.gones(), vec![DeskGone::Window { key }]);
    assert!(harness.desk.state().closing.is_empty());
}

#[test]
fn close_placed_puts_the_window_back_before_closing() {
    let harness = Harness::new();
    let key = WindowKey::new(64, 0x400);
    let original = Rect::new(7.0, 8.0, 900.0, 600.0);
    harness.windows.insert(key, original);
    ready_screen(&harness);
    harness.desk.pull(window(key, Some("Code.exe"), "a.rs"));
    harness.desk.idle();

    harness.desk.close_placed(key.handle);
    harness.desk.idle();

    assert!(harness.windows.frame_of(key).is_none(), "先归位再关闭");
    assert_eq!(harness.windows.zoom_delta_total(), 0, "字号也缩回");
    assert!(harness.desk.state().list_visible);
    assert_eq!(harness.gones(), vec![DeskGone::Window { key }]);
    assert!(!harness.paths.phone_record_file().exists());
}

#[test]
fn canceling_an_asking_dialog_restores_close_button_interception() {
    let harness = Harness::new();
    let key = WindowKey::new(65, 0x401);
    let info = window(key, Some("Code.exe"), "a.rs");
    harness
        .windows
        .insert_window(info.clone(), Rect::new(7.0, 8.0, 900.0, 600.0));
    harness
        .windows
        .on_close_button(|_| Some(Rect::new(7.0, 8.0, 32.0, 32.0)));
    ready_screen(&harness);
    harness.desk.pull(info.clone());
    harness.desk.idle();

    let shared = Arc::clone(&harness.desk.inner.shared);
    let watch = WatchContext {
        shared: Arc::clone(&shared),
        lane: harness.desk.inner.slot.clone(),
        token: CancelToken::new(),
    };
    harness
        .windows
        .set_asking(Some(window(key, Some("Code.exe"), "Save changes?")));
    watch.place_asking(window(key, Some("Code.exe"), "Save changes?"));
    harness.desk.idle();

    // The dialog was canceled. The watch's reconciliation must clear the
    // temporary `asking` placement and issue a fresh close-button query.
    harness.windows.set_asking(None);
    watch.verify_placement();
    harness.desk.idle();
    let button = harness
        .desk
        .state()
        .close_button
        .expect("canceling the dialog must restore close-button interception");
    assert_eq!(button.window_handle, key.handle);
}

#[test]
fn open_waits_for_the_window_then_places_it() {
    let harness = Harness::new();
    let pid = 777;
    let key = WindowKey::new(pid, 0x500);
    harness.windows.insert_window(
        window(key, Some("notepad.exe"), "notes.txt"),
        Rect::new(10.0, 10.0, 800.0, 600.0),
    );
    harness.apps.set_open_result(Some(pid));
    ready_screen(&harness);

    harness.desk.open(app("记事本", "notepad.exe"));
    harness.desk.idle();

    let state = harness.desk.state();
    assert_eq!(
        state.placed.as_ref().map(|placed| placed.window.key),
        Some(key)
    );
    assert!(!state.list_visible);
    assert!(state.work.is_none());
}

#[test]
fn open_reuses_an_app_window_after_single_instance_handoff() {
    for launcher_alive in [false, true] {
        let harness = Harness::new();
        let existing = WindowKey::new(66, 0x510);
        let unrelated = WindowKey::new(75, 0x511);
        let frame = Rect::new(50.0, 50.0, 1200.0, 800.0);
        let existing_window = window(existing, Some("Code.exe"), "Workspace");
        harness
            .windows
            .insert_window(existing_window.clone(), frame);
        harness
            .windows
            .insert_window(window(unrelated, Some("notepad.exe"), "Notes"), frame);
        harness
            .apps
            .set_app_windows("Code.exe", vec![existing_window]);
        harness.apps.set_open_result(Some(unrelated.pid));
        harness.apps.set_running(unrelated.pid, launcher_alive);
        // A known app reaches the fallback after two seconds. With only a
        // matching window, wait for the launcher to exit and settle first.
        let elapsed_before_fallback = if launcher_alive {
            harness.apps.set_pids("Code.exe", vec![existing.pid]);
            super::EXISTING_WINDOW_GRACE
        } else {
            3.0
        };
        ready_screen(&harness);
        let started = harness.timeline.now();

        harness.desk.open(app("VS Code", "Code.exe"));
        harness.desk.idle();

        let state = harness.desk.state();
        assert_eq!(
            state.placed.as_ref().map(|placed| placed.window.key),
            Some(existing)
        );
        assert!(state.notice.is_none());
        assert_eq!(harness.windows.frame_of(unrelated), Some(frame));
        let elapsed = harness.timeline.now() - started;
        assert!(elapsed >= elapsed_before_fallback && elapsed < super::WINDOW_WAIT);
    }
}

#[test]
fn new_window_follows_the_selected_window_across_processes_without_reusing_old_windows() {
    let harness = Harness::new();
    let mut source = window(WindowKey::new(41, 0x610), Some("Code.exe"), "selected");
    source.minimized = true;
    let other = window(WindowKey::new(42, 0x611), Some("Code.exe"), "old");
    let unseen = window(
        WindowKey::new(44, 0x613),
        Some("Code.exe"),
        "since last scan",
    );
    let fresh = window(WindowKey::new(43, 0x612), Some("Code.exe"), "new");
    let frame = Rect::new(20.0, 30.0, 800.0, 600.0);
    let source_key = source.key;
    let fresh_key = fresh.key;
    harness.windows.insert(source_key, frame);
    harness.windows.insert_window(other.clone(), frame);
    harness.windows.insert_window(unseen.clone(), frame);
    harness
        .apps
        .set_app_windows("Code.exe", vec![other.clone(), unseen.clone()]);
    harness.apps.set_new_window_result(true);
    let group = running(
        other.key.pid,
        "VS Code",
        "Code.exe",
        vec![source.clone(), other.clone()],
    );
    let windows = Arc::clone(&harness.windows);
    let apps = Arc::downgrade(&harness.apps);
    source.minimized = false;
    harness.apps.set_on_new_window(move || {
        windows.insert_window(source.clone(), frame);
        windows.insert_window(fresh.clone(), frame);
        apps.upgrade().unwrap().set_app_windows(
            "Code.exe",
            vec![unseen.clone(), other.clone(), source.clone(), fresh.clone()],
        );
    });
    ready_screen(&harness);

    harness.desk.new_window(group);
    harness.desk.idle();

    let state = harness.desk.state();
    assert_eq!(
        *harness.apps.new_window_source.lock().unwrap(),
        Some(source_key)
    );
    assert_eq!(
        state.placed.map(|placed| placed.window.key),
        Some(fresh_key)
    );
    assert!(state.notice.is_none());
    assert_eq!(harness.windows.frame_of(source_key), Some(frame));
}

#[test]
fn new_window_places_the_newly_created_window() {
    let harness = Harness::new();
    let pid = 888;
    let existing = WindowKey::new(pid, 0x600);
    harness.windows.insert_window(
        window(existing, Some("Code.exe"), "old"),
        Rect::new(1.0, 2.0, 600.0, 500.0),
    );
    let fresh_key = WindowKey::new(pid, 0x601);
    let fresh = window(fresh_key, Some("Code.exe"), "new");
    let windows = Arc::clone(&harness.windows);
    harness.apps.set_new_window_result(true);
    harness.apps.set_on_new_window(move || {
        windows.insert_window(fresh.clone(), Rect::new(3.0, 4.0, 700.0, 500.0));
    });
    ready_screen(&harness);

    harness
        .desk
        .new_window(running(pid, "VS Code", "Code.exe", vec![]));
    harness.desk.idle();

    assert_eq!(
        harness
            .desk
            .state()
            .placed
            .as_ref()
            .map(|placed| placed.window.key),
        Some(fresh_key),
        "新窗口应该被放上手机屏"
    );
}

#[test]
fn transient_hiding_keeps_the_window_and_confirmed_tray_returns_it_on_reopen() {
    let harness = Harness::new();
    let key = WindowKey::new(71, 0x702);
    let info = window(key, Some("zed.exe"), "document");
    let original = Rect::new(80.0, 85.0, 800.0, 600.0);
    harness.windows.insert_window(info.clone(), original);
    harness.apps.set_pids("zed.exe", vec![key.pid]);
    ready_screen(&harness);
    harness.desk.pull(info);
    harness.desk.idle();

    harness.windows.withdrawn.lock().unwrap().insert(key);
    harness.desk.verify_placement();
    harness.desk.idle();
    assert!(!harness.desk.state().list_visible);
    harness.timeline.advance(0.5);
    harness.windows.withdrawn.lock().unwrap().remove(&key);
    harness.desk.verify_placement();
    harness.desk.idle();
    assert!(!harness.desk.state().list_visible);

    harness.windows.withdrawn.lock().unwrap().insert(key);
    harness.desk.verify_placement();
    harness.desk.idle();
    harness.timeline.advance(1.1);
    harness.desk.verify_placement();
    harness.desk.idle();
    assert!(harness.desk.state().placed.is_none());
    assert!(harness.desk.state().list_visible);
    assert_eq!(harness.desk.left_behind_len(), 1);
    harness.desk.check_returns();
    harness.desk.idle();
    assert!(
        harness.windows.zoom_delta_total() > 0,
        "隐藏窗口的字号债务还需保留"
    );

    harness.windows.withdrawn.lock().unwrap().remove(&key);
    harness
        .windows
        .insert(key, Rect::new(700.0, 700.0, 700.0, 700.0));
    harness.desk.check_returns();
    harness.desk.idle();
    assert_eq!(harness.windows.frame_of(key), Some(original));
    assert_eq!(harness.windows.zoom_delta_total(), 0);
    assert_eq!(harness.desk.left_behind_len(), 0);
}

#[test]
fn verify_placement_returns_to_the_list_when_the_window_vanished() {
    let harness = Harness::new();
    let key = WindowKey::new(70, 0x700);
    harness
        .windows
        .insert(key, Rect::new(100.0, 100.0, 800.0, 600.0));
    ready_screen(&harness);
    harness.desk.pull(window(key, Some("Code.exe"), "a.rs"));
    harness.desk.idle();

    harness.windows.remove(key);
    harness.desk.verify_placement();
    harness.desk.idle();

    let state = harness.desk.state();
    assert!(state.placed.is_none());
    assert!(state.list_visible, "回到 App 资源库");
    assert_eq!(harness.desk.left_behind_len(), 1, "记下回来的样子");
    assert!(
        !harness.paths.phone_record_file().exists(),
        "当前记录已结算"
    );
}

#[test]
fn check_returns_persists_expired_record_cleanup() {
    let harness = Harness::new();
    let entry = left_behind_entry(now_ms() - crate::left_behind::KEEP_MILLIS - 60_000);
    seed_left_behind(&harness, vec![entry]);

    harness.desk.check_returns();
    harness.desk.idle();

    assert_eq!(harness.desk.left_behind_len(), 0);
    let books = &harness.desk.inner.shared.books;
    assert!(
        books
            .left_behind_file
            .load_or_quarantine()
            .expect("saved book")
            .entries
            .is_empty()
    );
}

#[test]
fn check_returns_preserves_unexpired_records_without_rewriting_them() {
    let harness = Harness::new();
    let entry = left_behind_entry(now_ms() - crate::left_behind::KEEP_MILLIS + 60_000);
    seed_left_behind(&harness, vec![entry.clone()]);
    let path = harness.paths.left_behind_file();
    let original = std::fs::read(&path).expect("original book");

    harness.desk.check_returns();
    harness.desk.idle();

    let books = &harness.desk.inner.shared.books;
    assert_eq!(books.left_behind.lock().expect("book").entries, vec![entry]);
    assert_eq!(std::fs::read(path).expect("unchanged book"), original);
}

#[test]
fn check_returns_persists_cleanup_without_losing_live_records() {
    let harness = Harness::new();
    let expired = left_behind_entry(now_ms() - crate::left_behind::KEEP_MILLIS - 60_000);
    let live = left_behind_entry(now_ms());
    seed_left_behind(&harness, vec![expired, live.clone()]);

    harness.desk.check_returns();
    harness.desk.idle();

    let books = &harness.desk.inner.shared.books;
    assert_eq!(
        books.left_behind.lock().expect("book").entries,
        vec![live.clone()]
    );
    assert_eq!(
        books
            .left_behind_file
            .load_or_quarantine()
            .expect("saved book")
            .entries,
        vec![live]
    );
}

fn left_behind_entry(since: i64) -> LeftBehindEntry {
    LeftBehindEntry::new(
        PhoneRecord {
            app_id: Some("Code.exe".into()),
            filled: Some(Rect::new(0.0, 0.0, 540.0, 950.0)),
            ..PhoneRecord::default()
        },
        since,
    )
}

fn seed_left_behind(harness: &Harness, entries: Vec<LeftBehindEntry>) {
    let books = &harness.desk.inner.shared.books;
    let book = LeftBehindBook { entries };
    // 用紧凑 JSON 检查没有过期项时不会被无谓重写成 pretty JSON。
    std::fs::create_dir_all(&harness.dir).expect("data directory");
    std::fs::write(
        harness.paths.left_behind_file(),
        serde_json::to_string(&book).expect("json"),
    )
    .expect("seed book");
    *books.left_behind.lock().expect("book") = book;
}

#[test]
fn check_returns_consumes_a_left_behind_record_when_the_window_comes_back() {
    let harness = Harness::new();
    let key = WindowKey::new(71, 0x701);
    harness
        .windows
        .insert(key, Rect::new(100.0, 100.0, 800.0, 600.0));
    ready_screen(&harness);
    harness.desk.pull(window(key, Some("Code.exe"), "a.rs"));
    harness.desk.idle();
    let filled = harness.windows.frame_of(key).expect("filled");

    harness.windows.remove(key);
    harness.desk.verify_placement();
    harness.desk.idle();
    assert_eq!(harness.desk.left_behind_len(), 1);

    // App 带着手机屏上的尺寸回来：桌面会把它重新放上手机屏。
    harness
        .windows
        .insert_window(window(key, Some("Code.exe"), "a.rs"), filled);
    harness.apps.set_pids("Code.exe", vec![key.pid]);
    harness.desk.check_returns();
    harness.desk.idle();

    assert_eq!(harness.desk.left_behind_len(), 0, "记录应被消费");
    assert_eq!(
        harness
            .desk
            .state()
            .placed
            .as_ref()
            .map(|placed| placed.window.key),
        Some(key),
        "带着手机屏尺寸回来的窗口直接放回去"
    );
}

#[test]
fn force_quit_clears_the_watch_and_reports_failure() {
    let harness = Harness::new();
    ready_screen(&harness);
    harness.apps.set_quit_keeps_running(true);
    harness
        .desk
        .quit(running(72, "VS Code", "Code.exe", vec![]));
    harness.desk.idle();
    assert!(matches!(
        harness.desk.state().notice,
        Some(DeskNotice::QuitStalled { .. })
    ));

    harness.apps.set_force_quit_result(false);
    harness.desk.force_quit(72, "VS Code");
    harness.desk.idle();

    assert_eq!(
        harness.desk.state().notice,
        Some(DeskNotice::WindowUnresponsive {
            app: "VS Code".into()
        })
    );
}
