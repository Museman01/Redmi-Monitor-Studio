//! Exercise only the portable reducer with synthetic adapter events.
use redmi_wire_core::{shell_state::*, Source};

fn connected() -> AppSnapshot {
    AppSnapshot {
        source_generation: Some(1),
        connection: Connection::Connected,
        attached: Fact::Known(false),
        saved_monitor: Fact::Known(true),
        monitor_control: Fact::Known(true),
        backlight: Fact::Known(55),
        follow_available: Fact::Known(true),
        follow: Fact::Known(false),
        volume: Fact::Known(36),
        muted: Fact::Known(false),
        source: Fact::Known(ActiveSource::Input(Source::Hdmi1)),
        source_switch_available: Fact::Known(true),
        switching_source: Fact::Known(false),
        checking_updates: Fact::Known(false),
        ..AppSnapshot::default()
    }
}

#[test]
fn navigation_pinned_order_and_connection_fallback() {
    let mut state = ShellState::new(LaunchMode::Manual, ShellPreferences::default());
    assert_eq!(state.main_view().selection, Some(Page::Overview));
    assert_eq!(
        state.main_view().sidebar.map(|(page, allowed)| (page.id(), page.section(), allowed)),
        [
            ("overview", Section::Control, true), ("picture", Section::Control, false),
            ("audio", Section::Control, false), ("game", Section::Control, false),
            ("light", Section::Control, false), ("automation", Section::Automation, true),
            ("settings", Section::Settings, true),
        ],
    );
    for page in Page::ALL {
        state.reduce(Event::Observe(connected()));
        state.reduce(Event::Navigate(Some(page)));
        assert_eq!(state.main_view().selection, Some(page));
        let effects = state.reduce(Event::Observe(AppSnapshot {
            connection: Connection::Disconnected,
            ..AppSnapshot::default()
        }));
        if page.requires_connection() {
            assert_eq!(effects, [Intent::PageAppeared(Page::Overview)]);
            state.reduce(Event::Navigate(Some(page)));
            assert_eq!(state.main_view().selection, Some(Page::Overview));
        } else {
            assert!(effects.is_empty());
            assert_eq!(state.main_view().selection, Some(page));
        }
    }
    state.reduce(Event::Navigate(None));
    assert_eq!(state.main_view().selection, None);
}

#[test]
fn login_background_open_settings_close_and_explicit_quit() {
    assert_eq!(LaunchMode::resolve(["app", LOGIN_ARGUMENT], false), LaunchMode::Login);
    assert_eq!(LaunchMode::resolve(["app", "--GPRO-launched-as-login-item"], false), LaunchMode::Manual);
    assert_eq!(LaunchMode::resolve([], true), LaunchMode::Login);
    assert_eq!(CloseBehavior::from_saved(None), CloseBehavior::Background);
    assert_eq!(CloseBehavior::from_saved(Some("other")), CloseBehavior::Background);
    assert_eq!(CloseBehavior::from_saved(Some("quitApp")), CloseBehavior::Quit);

    let mut state = ShellState::new(LaunchMode::Login, ShellPreferences::default());
    assert_eq!(state.main_view().window, Window::Hidden);
    assert!(state.reduce(Event::OpenTray).is_empty());
    assert!(state.tray_view().open);
    assert_eq!(state.reduce(Event::OpenSettings), [Intent::FocusMain, Intent::PageAppeared(Page::Settings)]);
    assert!(!state.tray_view().open);
    assert_eq!(state.reduce(Event::CloseMain), [Intent::HideMain]);
    assert_eq!(state.main_view().window, Window::Hidden);
    assert_eq!(state.reduce(Event::OpenMain), [Intent::FocusMain, Intent::PageAppeared(Page::Settings)]);
    assert_eq!(state.reduce(Event::OpenMain), [Intent::FocusMain]);
    assert_eq!(state.reduce(Event::Quit), [Intent::Quit]);
    assert_eq!(state.main_view().window, Window::Quitting);
    assert!(state.reduce(Event::OpenMain).is_empty());
    assert!(state.reduce(Event::CloseMain).is_empty());

    let mut state = ShellState::new(LaunchMode::Manual, ShellPreferences {
        close_behavior: CloseBehavior::Quit,
        autostart_desired: None,
    });
    assert_eq!(state.reduce(Event::CloseMain), [Intent::Quit]);
}

#[test]
fn preference_is_not_registration_and_silent_reconcile_runs_once() {
    let mut state = ShellState::new(LaunchMode::Manual, ShellPreferences::default());
    assert!(state.reduce(Event::ReconcileStartup).is_empty());
    state.reduce(Event::ObserveStartup(StartupObservation::Enabled));
    let enabled = ShellPreferences { autostart_desired: Some(true), ..ShellPreferences::default() };
    assert_eq!(state.reduce(Event::ReconcileStartup), [Intent::SavePreferences(enabled)]);
    assert_eq!(state.reduce(Event::SetStartupPreference(false)), [
        Intent::SavePreferences(ShellPreferences { autostart_desired: Some(false), ..ShellPreferences::default() }),
        Intent::SetStartup { enabled: false, user_initiated: true },
    ]);
    assert_eq!(state.main_view().startup_observed, StartupObservation::Enabled);
    assert_eq!(state.main_view().preferences.autostart_desired, Some(false));
    state.reduce(Event::ObserveStartup(StartupObservation::Failed));
    assert_eq!(state.main_view().startup_observed, StartupObservation::Failed);
    let mut state = ShellState::new(LaunchMode::Login, enabled);
    state.reduce(Event::ObserveStartup(StartupObservation::NotFound));
    assert_eq!(state.reduce(Event::ReconcileStartup), [Intent::SetStartup { enabled: true, user_initiated: false }]);
    assert!(state.reduce(Event::ReconcileStartup).is_empty());
    state.reduce(Event::ObserveStartup(StartupObservation::NeedsApproval));
    assert!(state.reduce(Event::ReconcileStartup).is_empty());
}

#[test]
fn main_and_panel_share_observations_not_intent_values() {
    let mut state = ShellState::new(LaunchMode::Manual, ShellPreferences::default());
    let mut snapshot = connected();
    assert!(state.reduce(Event::OpenTray).is_empty());
    assert_eq!(state.reduce(Event::Observe(snapshot)), [Intent::RefreshTrayOverviewAndVolume]);
    let initial = state.main_view().quick.unwrap();
    assert_eq!(state.tray_view().body, TrayBody::Connected(initial));
    assert_eq!(state.main_view().attached, Fact::Known(false));
    assert_eq!(initial.builtin_brightness, None);
    assert_eq!(initial.backlight.value, Fact::Known(55));
    assert_eq!(initial.muted.value, Fact::Known(false));
    assert_eq!(state.tray_view().reconnect_in_menu, Some(Availability::Enabled));
    assert_eq!(state.reduce(Event::Control(QuickAction::Volume(20))), [Intent::RequestControl(QuickAction::Volume(20))]);
    assert_eq!(state.reduce(Event::ToggleMute), [Intent::RequestControl(QuickAction::Mute(true))]);
    assert_eq!(state.main_view().quick, Some(initial));
    assert!(state.reduce(Event::Control(QuickAction::Backlight(0))).is_empty());
    assert!(state.reduce(Event::Control(QuickAction::Volume(101))).is_empty());
    snapshot.source_revision = 1;
    snapshot.volume = Fact::Known(20);
    snapshot.builtin_available = Fact::Known(true);
    snapshot.builtin_brightness = Fact::Known(0);
    state.reduce(Event::Observe(snapshot));
    assert_eq!(state.tray_view().body, TrayBody::Connected(state.main_view().quick.unwrap()));
    assert_eq!(state.main_view().quick.unwrap().volume.value, Fact::Known(20));
    assert_eq!(state.main_view().quick.unwrap().builtin_brightness.unwrap().value, Fact::Known(0));
    state.reduce(Event::DismissTray);
    assert!(!state.tray_view().open);
    assert_eq!(state.reduce(Event::OpenTray), [Intent::RefreshTrayOverviewAndVolume]);
}

#[test]
fn unknown_and_unsupported_are_not_false_or_zero() {
    let mut state = ShellState::new(LaunchMode::Manual, ShellPreferences::default());
    assert!(state.main_view().quick.is_none());
    assert_eq!(state.tray_view().body, TrayBody::ConnectionPrompt(ConnectionAction::Checking));
    let mut snapshot = connected();
    snapshot.backlight = Fact::Known(0); // invalid for the external control
    snapshot.muted = Fact::Unknown;
    snapshot.follow = Fact::Known(false); // stale alongside unknown capability
    snapshot.follow_available = Fact::Unknown;
    snapshot.volume = Fact::Unavailable;
    snapshot.builtin_available = Fact::Known(true);
    snapshot.checking_updates = Fact::Known(true);
    state.reduce(Event::Observe(snapshot));
    let quick = state.main_view().quick.unwrap();
    assert_eq!(quick.backlight.value, Fact::Unknown);
    assert_eq!(quick.muted.value, Fact::Unknown);
    assert_eq!(quick.follow, Control { value: Fact::Unknown, availability: Availability::Unknown });
    assert_eq!(quick.volume, Control { value: Fact::Unavailable, availability: Availability::Disabled });
    assert_eq!(quick.builtin_brightness.unwrap().value, Fact::Unknown);
    assert!(state.reduce(Event::ToggleMute).is_empty());
    assert!(state.reduce(Event::Control(QuickAction::Follow(false))).is_empty());
    assert!(state.reduce(Event::CheckUpdates).is_empty());
    snapshot.source_revision = 1;
    snapshot.connection = Connection::Connecting;
    state.reduce(Event::Observe(snapshot));
    assert_eq!(state.tray_view().body, TrayBody::ConnectionPrompt(ConnectionAction::Connecting));
    assert!(state.reduce(Event::Reconnect).is_empty());
    assert!(state.main_view().quick.is_none());
    snapshot.connection = Connection::Disconnected;
    state.reduce(Event::Observe(snapshot));
    assert_eq!(state.tray_view().body, TrayBody::ConnectionPrompt(ConnectionAction::Reconnect));
    snapshot.saved_monitor = Fact::Known(false);
    state.reduce(Event::Observe(snapshot));
    assert_eq!(state.tray_view().body, TrayBody::ConnectionPrompt(ConnectionAction::OpenSettings));
}

#[test]
fn source_uses_confirmed_selection_during_switch_and_shows_desktop() {
    let mut state = ShellState::new(LaunchMode::Manual, ShellPreferences::default());
    let mut snapshot = connected();
    state.reduce(Event::Observe(snapshot));
    assert_eq!(TRAY_SOURCES.map(|s| s as u8), [23, 24, 29, 30]);
    assert!(state.reduce(Event::Control(QuickAction::Source(Source::Hdmi1))).is_empty());
    assert_eq!(state.reduce(Event::Control(QuickAction::Source(Source::UsbC))), [Intent::RequestSource { request: SourceRequest { generation: 1, serial: 1 }, source: Source::UsbC }]);
    snapshot.source_revision = 1;
    snapshot.switching_source = Fact::Known(true);
    snapshot.source = Fact::Known(ActiveSource::Input(Source::UsbC));
    state.reduce(Event::Observe(snapshot));
    let source = state.main_view().quick.unwrap().source;
    assert_eq!(source.value, Fact::Known(ActiveSource::Input(Source::Hdmi1)));
    assert_eq!(source.availability, Availability::Disabled);
    assert!(state.reduce(Event::Control(QuickAction::Source(Source::Dp))).is_empty());
    snapshot.source = Fact::Known(ActiveSource::Desktop);
    state.reduce(Event::FinishSource { request: SourceRequest { generation: 1, serial: 1 }, revision: 2, observed: snapshot.source });
    snapshot.switching_source = Fact::Known(false);
    state.reduce(Event::Observe(snapshot));
    assert_eq!(state.main_view().quick.unwrap().source.value, Fact::Known(ActiveSource::Desktop));
    snapshot.source_revision = 3;
    snapshot.source = Fact::Unknown;
    state.reduce(Event::Observe(snapshot));
    assert_eq!(state.main_view().quick.unwrap().source.value, Fact::Unknown);
}

fn frame(x: f64, y: f64, width: f64, height: f64) -> Frame {
    Frame { x, y, width, height }
}

#[test]
fn frame_restore_matches_oracle_negative_origin_threshold_and_unplugged() {
    let left = frame(-1000.0, 0.0, 1000.0, 800.0);
    let right = frame(0.0, 0.0, 1200.0, 800.0);
    assert_eq!(restore_frame(Some(frame(-700.0, 100.0, 800.0, 600.0)), &[right, left], None, 52.0),
        Some(frame(-800.0, 100.0, 800.0, 600.0)));
    let exact = frame(-120.0, 0.0, 120.0, 80.0);
    assert_eq!(restore_frame(Some(exact), &[right, left], None, 52.0), Some(exact));
    let launch = frame(100.0, 50.0, 1000.0, 700.0);
    assert_eq!(restore_frame(Some(frame(4000.0, 2000.0, 600.0, 300.0)), &[launch], None, 52.0),
        Some(frame(300.0, 250.0, 600.0, 300.0)));
    assert_eq!(restore_frame(Some(frame(f64::NAN, 10.0, 600.0, 500.0)), &[launch], None, 40.0),
        Some(frame(150.0, 82.5, 900.0, 635.0)));
    assert_eq!(restore_frame(None, &[], None, 52.0), None);
}

#[test]
fn source_requests_latch_until_correlated_completion_and_never_cross_targets() {
    let mut state = ShellState::new(LaunchMode::Manual, ShellPreferences::default());
    let a = connected();
    state.reduce(Event::Observe(a));
    let request_a = SourceRequest { generation: 1, serial: 1 };
    let request_b = SourceRequest { generation: 2, serial: 2 };
    let attempt = Event::Control(QuickAction::Source(Source::Dp));
    assert_eq!(state.reduce(attempt), [Intent::RequestSource { request: request_a, source: Source::Dp }]);
    assert!(state.reduce(attempt).is_empty());
    state.reduce(Event::Observe(a)); // generic idle does not acknowledge the request
    state.reduce(Event::Observe(AppSnapshot { source_revision: 1, switching_source: Fact::Unknown, source: Fact::Known(ActiveSource::Input(Source::Dp)), ..a }));
    assert_eq!(state.main_view().quick.unwrap().source.value, a.source);
    assert!(state.reduce(attempt).is_empty());
    assert_eq!(state.main_view().quick.unwrap().switching_source, Fact::Known(true));

    let mut b = AppSnapshot {
        source_generation: Some(2),
        source: Fact::Unknown,
        switching_source: Fact::Known(true),
        ..a
    };
    state.reduce(Event::Observe(b));
    assert_eq!(state.main_view().quick.unwrap().source.value, Fact::Unknown);
    state.reduce(Event::Observe(a));
    state.reduce(Event::FinishSource { request: request_a, revision: 2, observed: a.source });
    assert_eq!(state.main_view().quick.unwrap().source.value, Fact::Unknown);

    b.source_revision = 1;
    b.switching_source = Fact::Known(false);
    state.reduce(Event::Observe(b));
    assert_eq!(state.reduce(attempt), [Intent::RequestSource { request: request_b, source: Source::Dp }]);
    state.reduce(Event::FinishSource { request: request_a, revision: 2, observed: a.source });
    assert!(state.reduce(attempt).is_empty());
    state.reduce(Event::FinishSource { request: request_b, revision: 2, observed: Fact::Unknown });
    assert!(!state.reduce(attempt).is_empty());

    state.reduce(Event::Observe(AppSnapshot { source_generation: None, ..b }));
    assert_eq!(state.main_view().quick.unwrap().source.value, Fact::Unknown);
    assert!(state.reduce(attempt).is_empty());
    state.reduce(Event::Observe(b)); // retired generation must not resurrect the control
    assert!(state.reduce(attempt).is_empty());
}

#[test]
fn explicit_startup_intent_supersedes_stale_launch_reconciliation() {
    let mut state = ShellState::new(LaunchMode::Manual, ShellPreferences::default());
    state.reduce(Event::ObserveStartup(StartupObservation::NotRegistered));
    assert!(state.reduce(Event::SetStartupPreference(true)).contains(
        &Intent::SetStartup { enabled: true, user_initiated: true }));
    assert!(state.reduce(Event::ReconcileStartup).is_empty());
    assert_eq!(state.main_view().startup_observed, StartupObservation::NotRegistered);
}

#[test]
fn connecting_generation_is_preserved_through_connected_and_settlement_is_a_revision_barrier() {
    for prior_target in [false, true] {
        let mut state = ShellState::new(LaunchMode::Manual, ShellPreferences::default());
        if prior_target {
            state.reduce(Event::Observe(connected()));
        }
        let a = AppSnapshot { source_generation: Some(2), ..connected() };
        state.reduce(Event::Observe(AppSnapshot { connection: Connection::Connecting, ..a }));
        state.reduce(Event::Observe(a));
        assert_eq!(state.main_view().quick.unwrap().source.value, a.source);
        let attempt = Event::Control(QuickAction::Source(Source::Dp));
        let request = SourceRequest { generation: 2, serial: 1 };
        assert_eq!(state.reduce(attempt), [Intent::RequestSource { request, source: Source::Dp }]);
        let observed = Fact::Known(ActiveSource::Input(Source::Dp));
        state.reduce(Event::FinishSource { request, revision: 3, observed });
        state.reduce(Event::Observe(AppSnapshot { source_revision: 2, ..a }));
        state.reduce(Event::Observe(AppSnapshot { source_revision: 3, ..a }));
        assert_eq!(state.main_view().quick.unwrap().source.value, observed);
        assert!(state.reduce(attempt).is_empty());
        state.reduce(Event::Observe(AppSnapshot { source_revision: 4, ..a }));
        assert_eq!(state.main_view().quick.unwrap().source.value, a.source);
    }
}

#[test]
fn late_completion_releases_only_its_own_request_without_overwriting_fresher_data() {
    for newer_idle in [true, false] {
        let mut state = ShellState::new(LaunchMode::Manual, ShellPreferences::default());
        let a = connected();
        state.reduce(Event::Observe(a));
        let attempt = Event::Control(QuickAction::Source(Source::Dp));
        let request = SourceRequest { generation: 1, serial: 1 };
        assert_eq!(state.reduce(attempt), [Intent::RequestSource { request, source: Source::Dp }]);
        let latest = Fact::Known(ActiveSource::Input(Source::UsbC));
        let newer = AppSnapshot {
            source_revision: 2, source: latest, switching_source: Fact::Known(!newer_idle), ..a
        };
        state.reduce(Event::Observe(newer));
        let stale = Fact::Known(ActiveSource::Input(Source::Dp));
        state.reduce(Event::FinishSource { request: SourceRequest { generation: 1, serial: 9 }, revision: 3, observed: stale });
        state.reduce(Event::FinishSource { request, revision: 0, observed: stale });
        assert!(state.reduce(attempt).is_empty());
        assert_eq!(state.main_view().quick.unwrap().source.value, a.source);
        state.reduce(Event::FinishSource { request, revision: 1, observed: stale });
        if newer_idle {
            assert_eq!(state.main_view().quick.unwrap().source.value, latest);
        } else {
            assert_eq!(state.main_view().quick.unwrap().source.value, Fact::Unknown);
            assert!(state.reduce(attempt).is_empty());
        }
        state.reduce(Event::Observe(AppSnapshot { source_revision: 3, switching_source: Fact::Known(false), ..newer }));
        assert_eq!(state.main_view().quick.unwrap().source.value, latest);
        let request2 = SourceRequest { generation: 1, serial: 2 };
        assert_eq!(state.reduce(attempt), [Intent::RequestSource { request: request2, source: Source::Dp }]);
        state.reduce(Event::FinishSource { request, revision: 4, observed: stale });
        assert!(state.reduce(attempt).is_empty());
    }
}
