use redmi_wire_core::media_key_policy::*;

fn scope() -> Context {
    Context {
        options: Options {
            brightness: true,
            volume: true,
            builtin_follow_owns_brightness: false,
        },
        capture_available: true,
        can_control: true,
        attached_target: Some(41),
        pointer_display: RouteMatch::Target,
        sound_output: RouteMatch::Target,
    }
}
fn hardware(code: i64) -> Event {
    Event::HardwareKeyDown { code }
}
fn packed(kind: u32, state: u32) -> Event {
    Event::SystemDefined {
        subtype: 8,
        data1: kind << 16 | state << 8,
    }
}
fn begin() -> Reducer {
    let mut r = Reducer::default();
    r.set_context(scope());
    r
}
fn snap() -> Snapshot {
    Snapshot {
        backlight: Some(50),
        volume: Some(50),
        muted: Some(true),
    }
}
fn volume(percent: u8, unmute: bool) -> Action {
    Action::Volume { percent, unmute }
}
fn backlight(percent: u8) -> Action {
    Action::Backlight {
        percent,
        ramp_ms: BACKLIGHT_RAMP_MS,
        user_initiated: true,
    }
}
fn audio(volume: u8, muted: bool) -> ResultSample {
    ResultSample::Audio { volume, muted }
}
fn ready(decision: Decision) -> Ticket {
    match decision {
        Decision::Ready(ticket) => ticket,
        other => panic!("not ready: {other:?}"),
    }
}

#[test]
fn only_authorized_media_encodings_route_and_duplicate_press_id_is_not_replayed() {
    for (code, kind, key) in [
        (72, 0, Key::Louder),
        (73, 1, Key::Quieter),
        (74, 7, Key::Mute),
        (144, 2, Key::Brighter),
        (145, 3, Key::Dimmer),
    ] {
        assert_eq!(hardware(code).key(), Some(key));
        assert_eq!(packed(kind, 0xA).key(), Some(key));
        assert_eq!(packed(kind, 0xB).key(), None);
    }
    let mut r = begin();
    for event in [
        Event::SystemDefined {
            subtype: 7,
            data1: 0x0A00,
        },
        packed(16, 0xA),
        hardware(122),
        Event::HardwareKeyUp,
        Event::CustomShortcut,
        Event::TrayAction,
        Event::Other,
    ] {
        assert_eq!(r.press(1, event, false, 0, snap()), Decision::PassThrough);
    }
    assert_eq!(
        r.press(1, hardware(72), false, 0, snap()),
        Decision::Queued(volume(56, true))
    );
    assert_eq!(
        r.press(1, packed(0, 0xA), false, 0, snap()),
        Decision::Suppressed
    );
    let ticket = r.advance(40)[1].unwrap();
    assert_eq!(ticket.action(), volume(56, true));
    assert_eq!(ticket.target(), 41);
    assert_eq!(r.advance(41), [None, None]);
}

#[test]
fn both_lanes_need_capture_control_and_explicit_attachment() {
    assert!(!Options::default().permission_banner(false));
    assert!(scope().options.permission_banner(false));
    assert!(!scope().options.permission_banner(true));
    assert!(!Options {
        brightness: true,
        volume: false,
        builtin_follow_owns_brightness: true
    }
    .permission_banner(false));
    let mut r = begin();
    for ctx in [
        Context {
            capture_available: false,
            ..scope()
        },
        Context {
            can_control: false,
            ..scope()
        },
        Context {
            attached_target: None,
            ..scope()
        },
        Context {
            attached_target: Some(0),
            ..scope()
        },
        Context {
            options: Options::default(),
            ..scope()
        },
    ] {
        r.set_context(ctx);
        for code in [72, 73, 74, 144, 145] {
            assert_eq!(
                r.press(1, hardware(code), false, 0, snap()),
                Decision::PassThrough
            );
        }
    }
}

#[test]
fn sound_route_and_pointer_are_independent_and_follow_leaves_builtin_to_system() {
    let mut r = begin();
    for output in [RouteMatch::Unknown, RouteMatch::Other] {
        r.set_context(Context {
            sound_output: output,
            ..scope()
        });
        assert_eq!(
            r.press(1, hardware(74), false, 0, snap()),
            Decision::PassThrough
        );
    }
    assert_eq!(
        r.press(1, hardware(144), false, 0, snap()),
        Decision::Queued(backlight(56))
    );
    r.set_context(Context {
        pointer_display: RouteMatch::Other,
        ..scope()
    });
    assert_eq!(
        r.press(2, hardware(144), false, 0, snap()),
        Decision::PassThrough
    );
    assert_eq!(
        r.press(2, hardware(72), false, 0, snap()),
        Decision::Queued(volume(56, true))
    );
    r.set_context(Context {
        options: Options {
            builtin_follow_owns_brightness: true,
            ..scope().options
        },
        ..scope()
    });
    assert_eq!(
        r.press(3, hardware(144), false, 0, snap()),
        Decision::PassThrough
    );
    let [brightness, audio] = r.advance(40);
    assert!(brightness.is_none());
    assert_eq!(audio.unwrap().action(), volume(56, true));
    assert_eq!(builtin_brightness_sample(true, Some(0.6)), Some(0.6));
    for level in [f64::NAN, f64::INFINITY, -0.01, 1.01] {
        assert_eq!(builtin_brightness_sample(true, Some(level)), None);
    }
    assert_eq!(builtin_brightness_sample(false, Some(0.6)), None);
    assert_eq!(builtin_brightness_sample(true, None), None);
}

#[test]
fn route_matching_has_no_wildcard_for_unknown_and_display_id_takes_precedence() {
    let aliases = &["  MI Monitor ", "Redmi G Pro"];
    assert_eq!(
        output_name_match(Some("Mi Monitor (eqMac)"), aliases),
        RouteMatch::Target
    );
    assert_eq!(
        output_name_match(Some("Laptop Speakers"), aliases),
        RouteMatch::Other
    );
    assert_eq!(output_name_match(None, aliases), RouteMatch::Unknown);
    assert_eq!(
        output_name_match(Some("Laptop Speakers"), &[" "]),
        RouteMatch::Unknown
    );
    assert_eq!(
        pointer_match(Some(false), Some(2), Some(3), Some("Mi Monitor"), aliases),
        RouteMatch::Other
    );
    assert_eq!(
        pointer_match(Some(false), Some(2), Some(2), None, &[]),
        RouteMatch::Target
    );
    assert_eq!(
        pointer_match(Some(false), None, Some(2), Some("Mi Monitor"), aliases),
        RouteMatch::Target
    );
    assert_eq!(
        pointer_match(Some(true), Some(2), Some(2), Some("Mi Monitor"), aliases),
        RouteMatch::Other
    );
    assert_eq!(
        pointer_match(None, Some(2), Some(2), Some("Mi Monitor"), aliases),
        RouteMatch::Unknown
    );
}

#[test]
fn repeats_coalesce_in_independent_windows_and_preserve_the_unmute_baseline() {
    let mut r = begin();
    assert_eq!(
        r.press(1, hardware(72), false, 0, snap()),
        Decision::Queued(volume(56, true))
    );
    assert_eq!(
        r.press(2, hardware(144), false, 2, snap()),
        Decision::Queued(backlight(56))
    );
    assert_eq!(
        r.press(3, hardware(72), true, 10, snap()),
        Decision::Queued(volume(63, true))
    );
    assert_eq!(
        r.press(4, hardware(72), true, 21, snap()),
        Decision::Queued(volume(69, true))
    );
    assert_eq!(r.advance(41), [None, None]);
    let [b, v] = r.advance(42);
    assert!(v.is_none());
    let hud = r.settle(b.unwrap(), ResultSample::Backlight(56)).unwrap();
    assert_eq!(
        (hud.title, hud.symbol, hud.level_percent),
        ("背光", "sun.max.fill", 56)
    );
    assert_eq!((hud.visible_ms, hud.fade_ms), (1800, 250));
    assert_eq!(r.advance(60), [None, None]);
    let a = r.advance(61)[1].unwrap();
    assert_eq!(a.action(), volume(69, true));
    let hud = r.settle(a, audio(69, false)).unwrap();
    assert_eq!(
        (hud.symbol, hud.level_percent, hud.value_text.as_str()),
        ("speaker.wave.3.fill", 69, "69%")
    );
    assert!(r.settle(a, audio(69, false)).is_none());
}

#[test]
fn mute_cancels_pending_volume_ignores_auto_repeat_and_uses_readback_for_hud() {
    let mut r = begin();
    r.press(1, hardware(72), false, 0, snap());
    let a = ready(r.press(2, hardware(74), false, 5, snap()));
    assert_eq!(a.action(), Action::Mute { muted: true });
    assert_eq!(
        r.press(3, hardware(74), true, 10, snap()),
        Decision::Suppressed
    );
    let hud = r.settle(a, audio(50, true)).unwrap();
    assert_eq!(
        (hud.symbol, hud.level_percent, hud.value_text.as_str()),
        ("speaker.slash.fill", 0, "静音")
    );
    assert_eq!(r.advance(45), [None, None]);
    let b = ready(r.press(4, hardware(74), false, 46, snap()));
    assert_eq!(b.action(), Action::Mute { muted: false });
    let hud = r.settle(b, audio(33, false)).unwrap();
    assert_eq!((hud.symbol, hud.level_percent), ("speaker.wave.1.fill", 33));
}

#[test]
fn intent_requirements_are_rechecked_and_hud_never_fakes_success() {
    let mut r = begin();
    r.press(1, hardware(72), false, 0, snap());
    r.set_context(Context {
        sound_output: RouteMatch::Other,
        ..scope()
    });
    r.set_context(scope());
    assert_eq!(r.advance(40), [None, None]);
    r.press(2, hardware(72), false, 40, snap());
    let old = r.advance(80)[1].unwrap();
    r.press(3, hardware(72), true, 80, snap());
    assert!(r.settle(old, audio(56, false)).is_none());
    let new = r.advance(120)[1].unwrap();
    assert!(r.settle(new, audio(63, true)).is_none());
    assert!(r.settle(new, audio(63, false)).is_none());
    r.press(4, hardware(144), false, 120, snap());
    let b = r.advance(160)[0].unwrap();
    r.set_context(Context {
        attached_target: Some(42),
        ..scope()
    });
    assert!(r.settle(b, ResultSample::Backlight(56)).is_none());
    r.set_context(scope());
    assert!(r.settle(b, ResultSample::Backlight(56)).is_none());
    let a = ready(r.press(5, hardware(74), false, 160, snap()));
    assert!(r.settle(a, ResultSample::Failed).is_none());
    assert!(r.settle(a, audio(50, false)).is_none());
    assert_eq!(
        r.press(6, hardware(72), false, 159, snap()),
        Decision::PassThrough
    );
}

#[test]
fn notch_math_handles_boundaries_off_grid_and_missing_snapshots() {
    for (code, current, action) in [
        (145, 1, backlight(1)),
        (144, 999, backlight(100)),
        (145, 100, backlight(94)),
        (73, 0, volume(0, false)),
        (72, -1, volume(6, false)),
        (72, 6, volume(13, false)),
        (72, 43, volume(50, false)),
        (73, 43, volume(38, false)),
    ] {
        let mut r = begin();
        let observed = Snapshot {
            backlight: Some(current),
            volume: Some(current),
            muted: Some(false),
        };
        assert_eq!(
            r.press(1, hardware(code), false, 0, observed),
            Decision::Queued(action)
        );
    }
    let mut r = begin();
    assert_eq!(
        r.press(1, hardware(72), false, 0, Snapshot::default()),
        Decision::Queued(volume(56, false))
    );
}

#[test]
fn retired_reducers_cannot_consume_an_identical_current_ticket() {
    let old = {
        let mut retired = begin();
        ready(retired.press(1, hardware(74), false, 0, snap()))
    };
    let mut active = begin();
    let first = ready(active.press(1, hardware(74), false, 0, snap()));
    assert_eq!(old.target(), first.target());
    assert_eq!(old.action(), first.action());
    assert!(active.settle(old, audio(50, false)).is_none());
    assert!(active.settle(first, audio(50, false)).is_some());
    assert!(active.settle(first, audio(50, false)).is_none());
}
