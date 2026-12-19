use redmi_wire_core::agent_apk::{verify_pinned_apk, VerifyError, PINNED_SIZE_BYTES, PINNED_VERSION_CODE};
use redmi_wire_core::agent_provision_lifecycle::*;

const TARGET: FixtureTarget = FixtureTarget { device_slot: 3, host_slot: 5, endpoint_slot: 7 };
const OWNER: FixtureOwner = FixtureOwner { target: TARGET, generation: 1 };
const PREVIOUS: u32 = PINNED_VERSION_CODE - 1;

fn session(version: u32) -> FixtureSession {
    FixtureSession::Authenticated { version: Some(version) }
}

fn ready(owner: FixtureOwner) -> Readiness {
    Readiness { saved: true, owner: Some(owner), session: session(PREVIOUS), pin: FixturePin::Matched }
}

fn baseline(setting: SettingReading) -> Observation {
    Observation::Baseline { session: session(PREVIOUS), setting }
}

fn restored() -> Observation {
    Observation::RestoreReadback { session: session(PINNED_VERSION_CODE), setting: SettingReading::Off }
}

fn apply(replay: &mut FixtureLifecycle, ticket: &Attempt, observation: Observation) -> Progress {
    replay.observe(ticket, Some(OWNER), observation).unwrap()
}

fn replay_to_reconnect(replay: &mut FixtureLifecycle, setting: SettingReading) -> Attempt {
    use Observation::*;
    use Progress::Awaiting;
    let a = replay.begin_upgrade(ready(OWNER)).unwrap();
    assert_eq!(replay.phase(), Some(Phase::Baseline));
    let next = apply(replay, &a, baseline(setting));
    if setting == SettingReading::Off {
        assert_eq!(next, Awaiting(Phase::TemporaryAccess));
        assert!(replay.restore_pending(TARGET));
        assert_eq!(apply(replay, &a, TemporaryAccess(StepResult::Observed)), Awaiting(Phase::DebugConnection));
    } else {
        assert_eq!(next, Awaiting(Phase::DebugConnection));
        assert!(!replay.restore_pending(TARGET));
    }
    assert_eq!(apply(replay, &a, DebugConnection(StepResult::Observed)), Awaiting(Phase::Install));
    assert_eq!(apply(replay, &a, Install(StepResult::Observed)), Awaiting(Phase::Reconnect));
    a
}

#[test]
fn provisioning_decisions_keep_old_version_precedence_and_require_exact_fixture_pin() {
    use ProvisionBlock::*;
    use ProvisionPreview::*;
    let mut f = ProvisionFixture {
        adb_connected: false, tcp_ready: true, package_installed: true, process_running: true,
        installed_version: Some(PREVIOUS), pin: FixturePin::Rejected,
    };
    assert_eq!(preview(f), Blocked(AdbUnavailableForUpdate));
    f.adb_connected = true;
    assert_eq!(preview(f), Blocked(PinRejected));
    f.pin = FixturePin::Missing;
    assert_eq!(preview(f), Blocked(PinMissing));
    f.pin = FixturePin::Matched;
    assert_eq!(preview(f), UpdateAndStart);
    assert_eq!(preview(ProvisionFixture { package_installed: false, ..f }), InstallAndStart);
    f.installed_version = Some(PINNED_VERSION_CODE + 1);
    f.pin = FixturePin::Rejected;
    assert_eq!(preview(f), NoChange);
    f.tcp_ready = false;
    assert_eq!(preview(f), Connect);
    f.process_running = false;
    assert_eq!(preview(f), StartService);
    f.package_installed = false;
    assert_eq!(preview(f), Blocked(PinRejected));
    f.pin = FixturePin::Matched;
    assert_eq!(preview(f), InstallAndStart);
    f.adb_connected = false;
    assert_eq!(preview(f), Blocked(AdbUnavailable));
}

#[test]
fn upgrade_requires_saved_current_authenticated_version_and_pin() {
    let mut replay = FixtureLifecycle::default();
    let r = ready(OWNER);
    for input in [
        Readiness { saved: false, ..r },
        Readiness { owner: None, ..r },
        Readiness { session: FixtureSession::Disconnected, ..r },
        Readiness { session: FixtureSession::Unauthenticated, ..r },
    ] {
        assert_eq!(replay.begin_upgrade(input), Err(Assessment::NotReady));
    }
    for version in [None, Some(0), Some(PINNED_VERSION_CODE), Some(PINNED_VERSION_CODE + 1)] {
        assert_eq!(replay.assess(Readiness { session: FixtureSession::Authenticated { version }, ..r }), Assessment::NotNeeded);
    }
    assert_eq!(replay.assess(Readiness { pin: FixturePin::Missing, ..r }), Assessment::PinMissing);
    let unpinned = vec![0; PINNED_SIZE_BYTES];
    assert_eq!(verify_pinned_apk(&unpinned), Err(VerifyError::Sha256Mismatch));
    assert_eq!(replay.begin_upgrade(Readiness { pin: FixturePin::Rejected, ..r }), Err(Assessment::PinRejected));
    assert_eq!(replay.assess(r), Assessment::SnapshotRequired);
    let a = replay.begin_upgrade(r).unwrap();
    assert_eq!(replay.assess(r), Assessment::Busy);
    assert!(!replay.clear_retry_cooldown(true));
    assert_eq!(apply(&mut replay, &a, baseline(SettingReading::Unknown)), Progress::Finished {
        outcome: Outcome::Failed(Failure::BaselineUnconfirmed), restore_pending: false,
    });
}

#[test]
fn changed_generation_and_cancellation_never_discharge_or_cool_down_an_attempt() {
    for (event_owner, why) in [
        (Some(FixtureOwner { generation: OWNER.generation + 1, ..OWNER }), Abort::OwnerChanged),
        (None, Abort::OwnerChanged),
        (Some(OWNER), Abort::Cancelled),
    ] {
        let mut replay = FixtureLifecycle::default();
        let a = replay.begin_upgrade(ready(OWNER)).unwrap();
        assert_eq!(apply(&mut replay, &a, baseline(SettingReading::Off)), Progress::Awaiting(Phase::TemporaryAccess));
        let event = if why == Abort::Cancelled { Observation::Cancelled } else { restored() };
        assert_eq!(replay.observe(&a, event_owner, event), Ok(Progress::Finished {
            outcome: Outcome::Aborted(why), restore_pending: true,
        }));
        assert_eq!(replay.assess(ready(OWNER)), Assessment::RestorePending);
        assert!(replay.clear_retry_cooldown(true));
        assert_eq!(replay.begin_upgrade(ready(OWNER)), Err(Assessment::RestorePending));
        assert_eq!(replay.observe(&a, Some(OWNER), restored()), Err(ReplayError::StaleAttempt));
        let r = replay.begin_recovery(TARGET, Some(OWNER), session(PREVIOUS)).unwrap();
        assert_eq!(apply(&mut replay, &r, restored()), Progress::Finished { outcome: Outcome::Restored, restore_pending: false });
        assert_eq!(replay.assess(ready(OWNER)), Assessment::SnapshotRequired);
    }
}

#[test]
fn no_success_without_new_auth_and_version_or_required_off_readback() {
    use Progress::*;
    let mut replay = FixtureLifecycle::default();
    let a = replay_to_reconnect(&mut replay, SettingReading::On);
    assert_eq!(apply(&mut replay, &a, Observation::Reconnect(session(PINNED_VERSION_CODE + 1))),
        Finished { outcome: Outcome::Upgraded, restore_pending: false });

    for (handshake, readback, outcome, pending) in [
        (session(PINNED_VERSION_CODE), restored(), Outcome::Upgraded, false),
        (session(PINNED_VERSION_CODE), Observation::RestoreReadback {
            session: FixtureSession::Unauthenticated, setting: SettingReading::Off,
        }, Outcome::Failed(Failure::RestoreUnconfirmed), true),
        (session(PINNED_VERSION_CODE), Observation::RestoreReadback {
            session: session(PINNED_VERSION_CODE), setting: SettingReading::On,
        }, Outcome::Failed(Failure::RestoreUnconfirmed), true),
        (session(PREVIOUS), restored(), Outcome::Failed(Failure::VersionNotUpdated), false),
        (FixtureSession::Disconnected, restored(), Outcome::Failed(Failure::SessionMissing), false),
    ] {
        let mut replay = FixtureLifecycle::default();
        let a = replay_to_reconnect(&mut replay, SettingReading::Off);
        assert_eq!(apply(&mut replay, &a, Observation::Reconnect(handshake)), Awaiting(Phase::RestoreReadback));
        assert_eq!(apply(&mut replay, &a, readback), Finished { outcome, restore_pending: pending });
    }
}

#[test]
fn failed_steps_wait_for_restoration_and_retry_is_scoped_to_target_and_version() {
    use Observation::*;
    use Progress::*;
    for (advance, stop, failure) in [
        (vec![], TemporaryAccess(StepResult::Failed), Failure::TemporaryAccessFailed),
        (vec![TemporaryAccess(StepResult::Observed)], DebugConnection(StepResult::Failed), Failure::DebugConnectionFailed),
        (vec![TemporaryAccess(StepResult::Observed), DebugConnection(StepResult::Observed)], Install(StepResult::Failed), Failure::InstallFailed),
    ] {
        let mut replay = FixtureLifecycle::default();
        let a = replay.begin_upgrade(ready(OWNER)).unwrap();
        apply(&mut replay, &a, baseline(SettingReading::Off));
        for observation in advance { apply(&mut replay, &a, observation); }
        assert_eq!(apply(&mut replay, &a, stop), Awaiting(Phase::RestoreReadback));
        assert_eq!(apply(&mut replay, &a, restored()), Finished { outcome: Outcome::Failed(failure), restore_pending: false });
        assert_eq!(replay.assess(ready(OWNER)), Assessment::Cooldown);
        assert!(!replay.clear_retry_cooldown(false));
        assert_eq!(replay.assess(ready(OWNER)), Assessment::Cooldown);
        let other = FixtureOwner { target: FixtureTarget { device_slot: 89, ..TARGET }, ..OWNER };
        assert_eq!(replay.assess(ready(other)), Assessment::SnapshotRequired);
        assert_eq!(replay.assess(Readiness { session: session(PREVIOUS - 1), ..ready(OWNER) }), Assessment::SnapshotRequired);
        assert!(replay.clear_retry_cooldown(true));
        assert_eq!(replay.assess(ready(OWNER)), Assessment::SnapshotRequired);
        assert_eq!(replay.assess(Readiness { pin: FixturePin::Rejected, ..ready(OWNER) }), Assessment::PinRejected);
    }
}

#[test]
fn restore_is_bound_to_original_debt_and_new_exact_attempt_owner() {
    let mut replay = FixtureLifecycle::default();
    let a = replay.begin_upgrade(ready(OWNER)).unwrap();
    apply(&mut replay, &a, baseline(SettingReading::Off));
    apply(&mut replay, &a, Observation::Cancelled);
    let changed_host = FixtureOwner { target: FixtureTarget { host_slot: 21, ..TARGET }, generation: 2 };
    let new_endpoint = FixtureOwner { target: FixtureTarget { endpoint_slot: 22, ..TARGET }, generation: 2 };
    assert_eq!(replay.begin_recovery(TARGET, Some(changed_host), session(PREVIOUS)), Err(RecoveryGate::ReverifyOwner));
    assert_eq!(replay.begin_recovery(TARGET, Some(OWNER), FixtureSession::Disconnected), Err(RecoveryGate::ReverifyOwner));
    assert!(!replay.restore_pending(changed_host.target));
    assert!(replay.restore_pending(new_endpoint.target));
    let r = replay.begin_recovery(new_endpoint.target, Some(new_endpoint), session(PREVIOUS)).unwrap();
    assert_eq!(replay.observe(&r, Some(OWNER), restored()), Ok(Progress::Finished {
        outcome: Outcome::Aborted(Abort::OwnerChanged), restore_pending: true,
    }));
    let r = replay.begin_recovery(new_endpoint.target, Some(new_endpoint), session(PREVIOUS)).unwrap();
    assert_eq!(replay.observe(&r, Some(new_endpoint), Observation::RestoreReadback {
        setting: SettingReading::Unknown, session: session(PREVIOUS),
    }), Ok(Progress::Finished { outcome: Outcome::Failed(Failure::RestoreUnconfirmed), restore_pending: true }));
    let r = replay.begin_recovery(new_endpoint.target, Some(new_endpoint), session(PREVIOUS)).unwrap();
    assert_eq!(replay.observe(&r, Some(new_endpoint), restored()), Ok(Progress::Finished {
        outcome: Outcome::Restored, restore_pending: false,
    }));
    assert!(!replay.restore_pending(TARGET));
    assert_eq!(replay.begin_recovery(TARGET, Some(OWNER), session(PREVIOUS)), Err(RecoveryGate::NotRequired));
}

#[test]
fn off_observations_cannot_outpace_the_reducer_or_cross_replay_instances() {
    let mut first = FixtureLifecycle::default();
    let mut second = FixtureLifecycle::default();
    let a = first.begin_upgrade(ready(OWNER)).unwrap();
    let b = second.begin_upgrade(ready(OWNER)).unwrap();
    assert_eq!(second.observe(&a, Some(OWNER), baseline(SettingReading::Off)), Err(ReplayError::StaleAttempt));
    assert_eq!(second.observe(&b, Some(OWNER), restored()), Err(ReplayError::UnexpectedObservation { expected: Phase::Baseline }));
    assert!(!second.restore_pending(TARGET));
    apply(&mut second, &b, baseline(SettingReading::Off));
    assert_eq!(second.observe(&b, Some(OWNER), restored()), Err(ReplayError::UnexpectedObservation { expected: Phase::TemporaryAccess }));
    assert!(second.restore_pending(TARGET));
    assert!(!first.restore_pending(TARGET));
}

#[test]
fn restoring_one_target_does_not_clear_another_targets_pending_baseline() {
    let mut replay = FixtureLifecycle::default();
    let other = FixtureOwner {
        target: FixtureTarget { device_slot: 89, ..TARGET },
        generation: 2,
    };
    for owner in [OWNER, other] {
        let attempt = replay.begin_upgrade(ready(owner)).unwrap();
        assert_eq!(
            replay.observe(&attempt, Some(owner), baseline(SettingReading::Off)),
            Ok(Progress::Awaiting(Phase::TemporaryAccess)),
        );
        assert_eq!(
            replay.observe(&attempt, None, Observation::Cancelled),
            Ok(Progress::Finished {
                outcome: Outcome::Aborted(Abort::OwnerChanged),
                restore_pending: true,
            }),
        );
    }
    let recover = replay.begin_recovery(TARGET, Some(OWNER), session(PREVIOUS)).unwrap();
    assert_eq!(
        apply(&mut replay, &recover, restored()),
        Progress::Finished { outcome: Outcome::Restored, restore_pending: false },
    );
    assert!(!replay.restore_pending(TARGET));
    assert!(replay.restore_pending(other.target));
    assert_eq!(replay.assess(ready(other)), Assessment::RestorePending);
}
