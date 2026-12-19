use redmi_wire_core::offline_update_policy::*;

fn studio() -> UpdatePolicy {
    UpdatePolicy::new("v2.9.0", FixtureTarget::Studio).unwrap()
}

fn check(state: &mut UpdatePolicy, role: CheckRole, now: i64, result: FixtureResult<'_>) {
    let check = state.begin(role, now).unwrap();
    assert_eq!(state.status(), &Status::Checking);
    assert_eq!(state.complete(&check, result), Completion::Applied);
}

fn selected(state: &UpdatePolicy, expected: ReleaseFixture<'static>, open: bool, unignored: bool) -> Selection {
    let Status::Available { release, selection, notes_open, unignored: badge } = state.status()
    else {
        panic!("expected selected release, got {:?}", state.status());
    };
    assert_eq!((*release, *notes_open, *badge), (expected, open, unignored));
    selection.clone()
}

#[test]
fn versions_compare_numeric_parts_and_natural_ascii_suffixes() {
    fn v(raw: &str) -> Version { Version::parse(raw).unwrap() }
    assert!(v("v02.10") > v("2.9.99"));
    assert_eq!(v("V02.010.0"), v("2.10"));
    assert_eq!(v("0"), v("0.0.0"));
    assert!(v("2.10") > v("2.10.0-rc10"));
    assert!(v("2.10.0-rc10") > v("2.10-rc2"));
    assert_eq!(v("2.10.0-rc0010"), v("2.10-RC10"));
    assert_eq!(v("V02.000-RC10").display_string(), "2.0-RC10");
    assert!(v("2-a-1") < v("2-a.1"));
    assert!(v("2-a.1") < v("2-a1"));
    assert!(v("2-a99999999999999999999999999") > v("2-a8"));
    assert_eq!(v("9223372036854775807").display_string(), "9223372036854775807");
    for bad in ["", "v", "vv2", "2.", ".2", "2..1", " 2", "2\n", "٢", "2-试", "2+meta", "2-", "9223372036854775808"] {
        assert!(Version::parse(bad).is_none(), "{bad:?}");
    }
    assert!(Version::parse(&"0".repeat(128)).is_some());
    assert!(Version::parse(&"0".repeat(129)).is_none());
    assert!(matches!(UpdatePolicy::new("?", FixtureTarget::Studio), Err(Failure::InvalidVersion)));
}

#[test]
fn completion_up_to_date_differentiates_manual_no_release_from_automatic_silence() {
    for (result, reason) in [
        (FixtureResult::Release(FIXTURE_OLDER), NoUpdate::CurrentOrOlder),
        (FixtureResult::Release(FIXTURE_PRERELEASE), NoUpdate::NoStableRelease),
        (FixtureResult::Release(FIXTURE_INCOMPATIBLE), NoUpdate::Incompatible),
        (FixtureResult::NoRelease, NoUpdate::NoStableRelease),
    ] {
        let mut state = studio();
        check(&mut state, CheckRole::AutomaticScheduler, 100, result);
        assert_eq!(state.status(), &Status::Idle);
        assert_eq!(state.last_checked_at(), Some(100));
        check(&mut state, CheckRole::ManualUi, 101, result);
        assert_eq!(state.status(), &Status::UpToDate(reason));
        assert_eq!(state.last_checked_at(), Some(101));
        assert_eq!(state.failure_browser_intent(), ActionOutcome::Rejected);
    }
    let mut equal = UpdatePolicy::new("V02.010.0", FixtureTarget::Studio).unwrap();
    check(&mut equal, CheckRole::ManualUi, 1, FixtureResult::Release(FIXTURE_STABLE));
    assert_eq!(equal.status(), &Status::UpToDate(NoUpdate::CurrentOrOlder));
}

#[test]
fn automatic_clock_gates_manual_bypass_and_recovery() {
    let mut state = studio();
    assert!(state.auto_check_enabled());
    state.set_auto_check_enabled(false);
    assert_eq!(state.begin(CheckRole::AutomaticScheduler, 1), Err(Blocked::AutomaticDisabled));
    check(&mut state, CheckRole::ManualUi, 1, FixtureResult::RateLimited { until: 500 });
    assert_eq!(state.status(), &Status::Failed(Failure::RateLimited));
    assert_eq!(state.rate_limit_until(), Some(500));
    assert_eq!(state.last_checked_at(), None);
    assert_eq!(state.failure_browser_intent(), ActionOutcome::Browser(BrowserIntent::ReleasesIndex));
    state.set_auto_check_enabled(true);
    assert_eq!(state.begin(CheckRole::AutomaticScheduler, 499), Err(Blocked::RateLimited));
    let active = state.begin(CheckRole::AutomaticScheduler, 500).unwrap();
    assert_eq!(state.begin(CheckRole::ManualUi, 500), Err(Blocked::Busy));
    assert_eq!(state.failure_browser_intent(), ActionOutcome::Rejected);
    assert_eq!(state.complete(&active, FixtureResult::Unavailable), Completion::Applied);
    assert_eq!(state.status(), &Status::Idle);
    assert_eq!(state.last_checked_at(), None);
    assert_eq!(state.rate_limit_until(), Some(500));
    check(&mut state, CheckRole::ManualUi, 501, FixtureResult::NoRelease);
    assert_eq!(state.rate_limit_until(), None);
    assert_eq!(state.last_checked_at(), Some(501));
    assert_eq!(state.begin(CheckRole::AutomaticScheduler, 501 + AUTO_CHECK_INTERVAL_SECONDS - 1), Err(Blocked::CheckInterval));
    assert!(state.begin(CheckRole::AutomaticScheduler, 501 + AUTO_CHECK_INTERVAL_SECONDS).is_ok());
}

#[test]
fn automatic_check_interval_handles_signed_clock_extremes() {
    let mut high = studio();
    check(&mut high, CheckRole::ManualUi, i64::MAX, FixtureResult::NoRelease);
    assert_eq!(high.begin(CheckRole::AutomaticScheduler, i64::MAX), Err(Blocked::CheckInterval));
    assert_eq!(high.begin(CheckRole::AutomaticScheduler, i64::MIN), Err(Blocked::CheckInterval));
    let mut low = studio();
    check(&mut low, CheckRole::ManualUi, i64::MIN, FixtureResult::NoRelease);
    assert!(low.begin(CheckRole::AutomaticScheduler, i64::MAX).is_ok());
}

#[test]
fn trusted_record_match_covers_every_field_even_when_version_is_equivalent() {
    for input in [
        ReleaseFixture { id: "spoof", ..FIXTURE_STABLE },
        ReleaseFixture { version: "2.10.0", ..FIXTURE_STABLE },
        ReleaseFixture { tag: "v2.10", ..FIXTURE_STABLE },
        ReleaseFixture { title: "different title", ..FIXTURE_STABLE },
        ReleaseFixture { notes: "lookalike notes", ..FIXTURE_STABLE },
        ReleaseFixture { target: FixtureTarget::Other, ..FIXTURE_STABLE },
    ] {
        let mut state = studio();
        check(&mut state, CheckRole::ManualUi, 1, FixtureResult::RateLimited { until: 10 });
        check(&mut state, CheckRole::ManualUi, 2, FixtureResult::Release(input));
        assert_eq!(state.status(), &Status::Failed(Failure::UntrustedFixture));
        assert_eq!(state.last_checked_at(), None);
        assert_eq!(state.rate_limit_until(), Some(10));
        check(&mut state, CheckRole::AutomaticScheduler, 10, FixtureResult::Release(input));
        assert_eq!(state.status(), &Status::Idle);
        assert_eq!(state.last_checked_at(), None);
    }
}

#[test]
fn notes_later_skip_manual_override_and_new_version() {
    let mut state = studio();
    check(&mut state, CheckRole::AutomaticScheduler, 1, FixtureResult::Release(FIXTURE_STABLE));
    let selection = selected(&state, FIXTURE_STABLE, false, true);
    assert_eq!(state.notes_action(&selection, NotesAction::Skip), ActionOutcome::Rejected);
    assert_eq!(state.notes_action(&selection, NotesAction::Show), ActionOutcome::Applied);
    assert_eq!(state.notes_action(&selection, NotesAction::FullNotes), ActionOutcome::Browser(BrowserIntent::FullNotes { fixture_id: "fixture-stable" }));
    selected(&state, FIXTURE_STABLE, true, true);
    assert_eq!(state.notes_action(&selection, NotesAction::Later), ActionOutcome::Applied);
    selected(&state, FIXTURE_STABLE, false, true);
    assert!(state.ignored_version().is_none());
    assert_eq!(state.notes_action(&selection, NotesAction::Show), ActionOutcome::Applied);
    assert_eq!(state.notes_action(&selection, NotesAction::Skip), ActionOutcome::Applied);
    assert_eq!(state.status(), &Status::Idle);
    assert_eq!(state.ignored_version().unwrap(), &Version::parse("V2.10.0").unwrap());
    check(&mut state, CheckRole::AutomaticScheduler, 1 + AUTO_CHECK_INTERVAL_SECONDS, FixtureResult::Release(FIXTURE_STABLE));
    assert_eq!(state.status(), &Status::Idle);
    check(&mut state, CheckRole::ManualUi, 2 + AUTO_CHECK_INTERVAL_SECONDS, FixtureResult::Release(FIXTURE_STABLE));
    let manual = selected(&state, FIXTURE_STABLE, true, false);
    assert_eq!(state.notes_action(&manual, NotesAction::DownloadPage), ActionOutcome::Browser(BrowserIntent::DownloadPage { fixture_id: "fixture-stable" }));
    selected(&state, FIXTURE_STABLE, false, false);
    assert_eq!(state.notes_action(&manual, NotesAction::DownloadPage), ActionOutcome::Rejected);
    check(&mut state, CheckRole::AutomaticScheduler, 2 + 2 * AUTO_CHECK_INTERVAL_SECONDS, FixtureResult::Release(FIXTURE_NEXT));
    selected(&state, FIXTURE_NEXT, false, true);
}

#[test]
fn stale_cross_instance_and_duplicate_results_and_selections_do_not_mutate_state() {
    let mut a = studio();
    let mut b = studio();
    let first = a.begin(CheckRole::ManualUi, 1).unwrap();
    let foreign = b.begin(CheckRole::ManualUi, 1).unwrap();
    assert_eq!(a.complete(&foreign, FixtureResult::RateLimited { until: 99 }), Completion::Stale);
    assert_eq!(a.status(), &Status::Checking);
    assert_eq!(a.complete(&first, FixtureResult::Release(FIXTURE_STABLE)), Completion::Applied);
    let old = selected(&a, FIXTURE_STABLE, true, true);

    let second = a.begin(CheckRole::ManualUi, 2).unwrap();
    assert_eq!(a.notes_action(&old, NotesAction::DownloadPage), ActionOutcome::Rejected);
    assert_eq!(a.complete(&first, FixtureResult::RateLimited { until: 99 }), Completion::Stale);
    assert_eq!(a.status(), &Status::Checking);
    assert_eq!(a.last_checked_at(), Some(1));
    assert_eq!(a.rate_limit_until(), None);
    assert_eq!(a.complete(&second, FixtureResult::Release(FIXTURE_STABLE)), Completion::Applied);
    assert_ne!(selected(&a, FIXTURE_STABLE, true, true), old);
    assert_eq!(a.notes_action(&old, NotesAction::Skip), ActionOutcome::Rejected);
    assert_eq!(a.complete(&second, FixtureResult::Unavailable), Completion::Stale);
    assert!(a.ignored_version().is_none());
}

#[test]
fn manual_invalid_version_can_recover_without_treating_failure_as_a_check() {
    let mut state = studio();
    check(&mut state, CheckRole::ManualUi, 1, FixtureResult::InvalidVersion);
    assert_eq!(state.status(), &Status::Failed(Failure::InvalidVersion));
    assert_eq!(state.last_checked_at(), None);
    check(&mut state, CheckRole::ManualUi, 1, FixtureResult::Release(FIXTURE_STABLE));
    selected(&state, FIXTURE_STABLE, true, true);
    assert_eq!(state.last_checked_at(), Some(1));
}
