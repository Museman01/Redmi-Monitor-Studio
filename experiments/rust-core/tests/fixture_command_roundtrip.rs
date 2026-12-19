#![cfg(feature = "fixture-command-roundtrip")]

use redmi_wire_core::{
    agent_control_request::PrepareError,
    fixture_command_roundtrip::{run, Outcome, Scenario},
    offline_control::{Intent, Progress},
};

#[test]
fn preparation_ack_and_confirmation_are_separate_steps() {
    let ack_only = run(Scenario::AckOnly).unwrap();
    let confirmed = run(Scenario::Confirmed).unwrap();
    assert_eq!(ack_only.prepared, confirmed.prepared);
    assert_eq!(
        confirmed.prepared.as_deref().unwrap(),
        b"{\"t\":\"req\",\"id\":7,\"cmd\":\"backlight.set\",\"p\":{\"value\":48}}\n",
    );
    for report in [&ack_only, &confirmed] {
        assert_eq!(report.baseline, 26);
        assert_eq!(report.requested, 48);
        assert_eq!(report.observed_after_ack, Some(26));
    }
    assert_eq!(ack_only.outcome, Outcome::Ack(Progress::AwaitingObservation));
    assert_eq!(ack_only.final_observed, Some(26));
    assert_eq!(confirmed.outcome, Outcome::Readback(Progress::Confirmed(Intent::Backlight(48))));
    assert_eq!(confirmed.final_observed, Some(48));
}

#[test]
fn unchanged_and_mismatched_reads_never_publish_the_requested_value() {
    let unchanged = run(Scenario::UnchangedReadback).unwrap();
    assert_eq!(unchanged.outcome, Outcome::Readback(Progress::Unverified));
    // D11 invalidates the projection on an unverified result; it doesn't
    // infer a write or retain an apparently fresh value.
    assert_eq!(unchanged.final_observed, None);
    let mismatch = run(Scenario::MismatchedValue).unwrap();
    assert_eq!(mismatch.outcome, Outcome::Readback(Progress::Mismatch(Intent::Backlight(39))));
    assert_eq!(mismatch.final_observed, Some(39));
}

#[test]
fn wrong_or_rejected_acks_never_enter_readback() {
    for (scenario, outcome) in [
        (Scenario::WrongAckId, Outcome::WrongAckId),
        (Scenario::RejectedAck, Outcome::Ack(Progress::Rejected)),
    ] {
        let report = run(scenario).unwrap();
        assert!(report.prepared.is_some());
        assert_eq!(report.observed_after_ack, None);
        assert_eq!(report.outcome, outcome);
        assert_eq!(report.final_observed, Some(26));
    }
}

#[test]
fn matching_value_in_a_stale_or_foreign_capture_is_ignored() {
    for (scenario, observed) in [
        (Scenario::PreAckReadback, Some(26)),
        (Scenario::ForeignReadback, Some(26)),
        (Scenario::StaleGeneration, None),
    ] {
        let report = run(scenario).unwrap();
        assert_eq!(report.observed_after_ack, Some(26));
        assert_eq!(report.outcome, Outcome::Readback(Progress::Ignored));
        assert_eq!(report.final_observed, observed);
    }
}

#[test]
fn wrong_scope_and_unknown_capability_stop_before_ack() {
    for (scenario, error) in [
        (Scenario::WrongRequestScope, PrepareError::ScopeMismatch),
        (Scenario::UnknownCapability, PrepareError::OperationNotNegotiated),
    ] {
        let report = run(scenario).unwrap();
        assert_eq!(report.outcome, Outcome::PreparationBlocked(error));
        assert_eq!(report.prepared, None);
        assert_eq!(report.observed_after_ack, None);
        assert_eq!(report.final_observed, None);
    }
}

#[test]
fn volume_ack_echo_does_not_confirm_and_independent_state_drives_outcomes() {
    use redmi_wire_core::fixture_command_roundtrip::volume;
    for (scenario, outcome, final_value) in [
        (Scenario::AckOnly, Outcome::Ack(Progress::AwaitingObservation), Some(26)),
        (Scenario::Confirmed, Outcome::Readback(Progress::Confirmed(Intent::Volume(48))), Some(48)),
        (Scenario::MismatchedValue, Outcome::Readback(Progress::Mismatch(Intent::Volume(39))), Some(39)),
        (Scenario::UnchangedReadback, Outcome::Readback(Progress::Unverified), None),
        (Scenario::ForeignReadback, Outcome::Readback(Progress::Unverified), None),
    ] {
        let report = volume::run(scenario).unwrap();
        assert_eq!(report.baseline, 26);
        assert_eq!(report.requested, 48);
        assert_eq!(report.observed_after_ack, Some(26));
        assert_eq!(report.final_observed, final_value);
        assert_eq!(report.outcome, outcome);
        assert_eq!(report.prepared.as_deref().unwrap(),
            b"{\"t\":\"req\",\"id\":7,\"cmd\":\"volume.set\",\"p\":{\"value\":48,\"unmute\":true}}\n");
    }
}

#[test]
fn volume_wrong_or_rejected_ack_never_enters_readback() {
    use redmi_wire_core::fixture_command_roundtrip::volume;
    for (scenario, outcome) in [
        (Scenario::WrongAckId, Outcome::WrongAckId),
        (Scenario::RejectedAck, Outcome::Ack(Progress::Rejected)),
    ] {
        let report = volume::run(scenario).unwrap();
        assert_eq!(report.observed_after_ack, None);
        assert_eq!(report.final_observed, Some(26));
        assert_eq!(report.outcome, outcome);
    }
}
