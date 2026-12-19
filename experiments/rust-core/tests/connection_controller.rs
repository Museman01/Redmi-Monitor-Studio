use redmi_wire_core::agent_identity::{AgentDeviceId, DeviceScope, Endpoint};
use redmi_wire_core::connection_controller::{
    fixture_candidates, Attempt, Authorization, AuthorizationError, Blocked, Controller,
    EventError, EvidenceFailure, Observation, OrdinaryFailure, Origin, Phase, SessionId, ATTEMPT_TIMEOUT_MS,
    RETRY_DELAYS_MS,
};

fn scope(host: &str, port: u16, id: char) -> DeviceScope {
    DeviceScope {
        endpoint: Endpoint::new(host, port).unwrap(),
        device_id: AgentDeviceId::new(&id.to_string().repeat(32)).unwrap(),
    }
}
fn a() -> DeviceScope {
    scope("192.0.2.2", 39876, 'a')
}
fn b() -> DeviceScope {
    scope("192.0.2.10", 39876, 'b')
}
fn controller() -> Controller {
    let mut controller = Controller::default();
    controller
        .replace_authorization(1, Authorization::Provisioned(vec![a(), b()]))
        .unwrap();
    controller
}
fn select(controller: &mut Controller, scope: DeviceScope, now: u64) -> Attempt {
    controller.select(scope, Origin::Manual, now).unwrap().unwrap()
}
fn ready(controller: &mut Controller, attempt: &Attempt, now: u64) -> SessionId {
    controller
        .complete(attempt.id, Observation::Ready(attempt.scope.clone()), now)
        .unwrap();
    match controller.phase() {
        Phase::Ready { session } => session,
        wrong => panic!("expected ready, got {wrong:?}"),
    }
}

#[test]
fn no_startup_restore_and_explicit_origin_is_preserved() {
    let mut controller = controller();
    assert_eq!(controller.tick(17), Ok(None));
    assert_eq!(controller.phase(), Phase::Idle);
    assert!(controller.selection().is_none());
    let attempt = controller.select(a(), Origin::Saved, 30).unwrap().unwrap();
    assert_eq!(attempt.origin, Origin::Saved);
    assert_eq!(attempt.retry, 0);
    assert_eq!(attempt.expires_at_ms, 30 + ATTEMPT_TIMEOUT_MS);
    ready(&mut controller, &attempt, 31);
    assert_eq!(controller.selection(), Some((&a(), Origin::Saved)));
}

#[test]
fn authorization_requires_current_exact_binding_and_no_fallback() {
    let mut controller = Controller::default();
    assert_eq!(controller.select(a(), Origin::Saved, 0), Ok(None));
    assert_eq!(controller.phase(), Phase::Blocked(Blocked::MissingAuthorization));
    controller.replace_authorization(1, Authorization::Stale).unwrap();
    assert_eq!(controller.select(a(), Origin::Saved, 0), Ok(None));
    assert_eq!(controller.phase(), Phase::Blocked(Blocked::StaleAuthorization));
    controller
        .replace_authorization(2, Authorization::Provisioned(vec![a(), a()]))
        .unwrap();
    assert_eq!(controller.select(a(), Origin::Saved, 0), Ok(None));
    assert_eq!(controller.phase(), Phase::Blocked(Blocked::InvalidAuthorization));
    controller.replace_authorization(3, Authorization::Provisioned(vec![a()])).unwrap();
    assert_eq!(controller.select(b(), Origin::Saved, 0), Ok(None));
    assert_eq!(controller.phase(), Phase::Blocked(Blocked::OutsideProvisionedScope));
    let wrong_port = scope("192.0.2.2", 39877, 'a');
    assert_eq!(controller.select(wrong_port, Origin::Manual, 0), Ok(None));
    assert_eq!(controller.phase(), Phase::Blocked(Blocked::OutsideProvisionedScope));
    assert_eq!(controller.tick(200_000), Ok(None));
}

#[test]
fn exact_attempt_and_session_cannot_cross_instances_or_selections() {
    let (mut left, mut right) = (controller(), controller());
    let (first, foreign) = (select(&mut left, a(), 10), select(&mut right, a(), 10));
    assert_eq!(
        left.complete(foreign.id, Observation::Ready(a()), 50_000),
        Err(EventError::StaleEvent)
    );
    let retired_session = ready(&mut left, &first, 11);
    let other_session = ready(&mut right, &foreign, 11);
    assert_eq!(
        left.interrupt(other_session, OrdinaryFailure::ConnectionLost, 50_000),
        Err(EventError::StaleEvent)
    );
    let second = select(&mut left, b(), 12);
    assert_eq!(
        left.complete(first.id, Observation::Ready(a()), 50_000),
        Err(EventError::StaleEvent)
    );
    let active = ready(&mut left, &second, 13);
    assert_eq!(
        left.interrupt(retired_session, OrdinaryFailure::ConnectionLost, 50_000),
        Err(EventError::StaleEvent)
    );
    assert_eq!(left.phase(), Phase::Ready { session: active });
    assert_eq!(
        left.complete(second.id, Observation::Ready(b()), 14),
        Err(EventError::StaleEvent)
    );
}

#[test]
fn cancel_and_new_authorization_retire_in_flight_and_waiting_work() {
    let mut controller = controller();
    let first = select(&mut controller, a(), 10);
    controller.cancel();
    assert_eq!(controller.complete(first.id, Observation::Ready(a()), 11), Err(EventError::StaleEvent));
    assert_eq!(controller.tick(12), Ok(None));
    assert_eq!(controller.phase(), Phase::Cancelled);

    let second = select(&mut controller, a(), 13);
    controller
        .complete(second.id, Observation::Failure(OrdinaryFailure::Unreachable), 14)
        .unwrap();
    controller.cancel();
    assert_eq!(controller.tick(8_000), Ok(None));
    assert_eq!(controller.phase(), Phase::Cancelled);

    let third = select(&mut controller, a(), 8_001);
    assert_eq!(
        controller.replace_authorization(1, Authorization::Invalid),
        Err(AuthorizationError::NonIncreasingRevision)
    );
    controller.replace_authorization(2, Authorization::Provisioned(vec![a()])).unwrap();
    assert_eq!(controller.phase(), Phase::Blocked(Blocked::StaleAuthorization));
    assert_eq!(controller.complete(third.id, Observation::Ready(a()), 8_002), Err(EventError::StaleEvent));
    assert_eq!(controller.tick(20_000), Ok(None));
    let fourth = select(&mut controller, a(), 20_001);
    let session = ready(&mut controller, &fourth, 20_002);
    controller.replace_authorization(3, Authorization::Missing).unwrap();
    assert_eq!(controller.phase(), Phase::Blocked(Blocked::MissingAuthorization));
    assert_eq!(
        controller.interrupt(session, OrdinaryFailure::ConnectionLost, 20_003),
        Err(EventError::StaleEvent)
    );
}

#[test]
fn endpoint_and_authorization_observation_failures_never_retry() {
    for (observation, blocked) in [
        (Observation::Ready(b()), Blocked::EndpointMismatch),
        (Observation::Ready(scope("192.0.2.2", 39876, 'c')), Blocked::EndpointMismatch),
        (Observation::Rejected(EvidenceFailure::StaleEndpoint), Blocked::StaleEndpointEvidence),
        (Observation::Rejected(EvidenceFailure::InvalidEndpoint), Blocked::InvalidEndpointEvidence),
        (Observation::Rejected(EvidenceFailure::StaleAuthorization), Blocked::StaleAuthorization),
        (Observation::Rejected(EvidenceFailure::InvalidAuthorization), Blocked::InvalidAuthorization),
    ] {
        let mut controller = controller();
        let attempt = select(&mut controller, a(), 0);
        controller.complete(attempt.id, observation, 1).unwrap();
        assert_eq!(controller.phase(), Phase::Blocked(blocked));
        assert_eq!(controller.tick(40_000), Ok(None));
        if matches!(blocked, Blocked::StaleAuthorization | Blocked::InvalidAuthorization) {
            assert_eq!(controller.select(a(), Origin::Manual, 40_001), Ok(None));
            assert_eq!(controller.phase(), Phase::Blocked(blocked));
        }
    }
}

#[test]
fn retry_delays_and_shared_budget_are_bounded_even_across_flapping() {
    let mut controller = controller();
    let original = controller.select(a(), Origin::Saved, 0).unwrap().unwrap();
    let mut session = ready(&mut controller, &original, 1);
    let mut now = 2;
    for (index, delay) in RETRY_DELAYS_MS.into_iter().enumerate() {
        controller.interrupt(session, OrdinaryFailure::ConnectionLost, now).unwrap();
        assert_eq!(controller.phase(), Phase::Waiting {
            until_ms: now + delay,
            retry: index + 1,
            reason: OrdinaryFailure::ConnectionLost,
        });
        assert_eq!(controller.tick(now + delay - 1), Ok(None));
        let attempt = controller.tick(now + delay).unwrap().unwrap();
        assert_eq!((attempt.retry, attempt.scope.clone(), attempt.origin), (index + 1, a(), Origin::Saved));
        assert_eq!(controller.tick(now + delay), Ok(None));
        assert_eq!(
            controller.interrupt(session, OrdinaryFailure::ConnectionLost, now + delay),
            Err(EventError::StaleEvent)
        );
        session = ready(&mut controller, &attempt, now + delay + 1);
        now += delay + 2;
    }
    controller.interrupt(session, OrdinaryFailure::ConnectionLost, now).unwrap();
    assert_eq!(controller.phase(), Phase::Exhausted(OrdinaryFailure::ConnectionLost));
    assert_eq!(controller.tick(now + 80_000), Ok(None));
    assert_eq!(select(&mut controller, a(), now + 80_000).retry, 0);
}

#[test]
fn timeout_boundary_late_ticks_and_clock_regression() {
    let mut controller = controller();
    let first = select(&mut controller, a(), 20);
    assert_eq!(
        controller.complete(first.id, Observation::Ready(a()), 19),
        Err(EventError::ClockReversed)
    );
    assert_eq!(
        controller.complete(first.id, Observation::Ready(a()), first.expires_at_ms),
        Err(EventError::StaleEvent)
    );
    assert_eq!(controller.phase(), Phase::Waiting {
        until_ms: first.expires_at_ms + RETRY_DELAYS_MS[0],
        retry: 1,
        reason: OrdinaryFailure::Timeout,
    });
    let retry = controller.tick(100_000).unwrap().unwrap();
    assert_eq!(retry.expires_at_ms, 100_000 + ATTEMPT_TIMEOUT_MS);
    assert_eq!(controller.tick(300_000), Ok(None));
    assert_eq!(
        controller.complete(retry.id, Observation::Ready(a()), 300_000),
        Err(EventError::StaleEvent)
    );
    assert_eq!(controller.tick(300_000).unwrap().unwrap().retry, 2);
    assert_eq!(controller.tick(299_999), Err(EventError::ClockReversed));
    assert_eq!(controller.select(a(), Origin::Manual, u64::MAX), Ok(None));
    assert_eq!(controller.phase(), Phase::ClockExhausted);
}

#[test]
fn fixture_discovery_is_canonical_deduplicated_order_independent_and_inert() {
    let saved = Endpoint::new("192.0.2.10", 31).unwrap();
    let mut rows = [
        ("REdmi.Example.", 80),
        ("192.0.2.10", 32),
        ("192.0.2.10", 31),
        ("192.0.2.2", 31),
        ("redmi.example", 80),
        ("2001:0db8::1", 90),
        ("2001:db8::1", 90),
        ("[2001:db8::1]", 90),
        ("192.0.2.1", 0),
        ("https://redmi.example", 80),
    ];
    let ordered = fixture_candidates(rows, Some(&saved));
    assert_eq!(
        ordered.iter().map(|entry| (entry.host(), entry.port())).collect::<Vec<_>>(),
        vec![
            ("192.0.2.10".into(), 31),
            ("192.0.2.2".into(), 31),
            ("192.0.2.10".into(), 32),
            ("2001:db8::1".into(), 90),
            ("redmi.example".into(), 80),
        ]
    );
    rows.reverse();
    assert_eq!(fixture_candidates(rows, Some(&saved)), ordered);
    assert_eq!(fixture_candidates([], Some(&saved)), vec![]);
    let mut unprovisioned = Controller::default();
    assert_eq!(
        unprovisioned.select(DeviceScope {
            endpoint: ordered[0].clone(),
            device_id: a().device_id,
        }, Origin::Saved, 0),
        Ok(None)
    );
}

#[test]
fn session_evidence_is_terminal_and_never_applies_after_retirement() {
    let mut controller = controller();
    let old = select(&mut controller, a(), 1);
    let old_session = ready(&mut controller, &old, 2);
    let active = select(&mut controller, a(), 3);
    let session = ready(&mut controller, &active, 4);
    assert_eq!(
        controller.reject_session(old_session, EvidenceFailure::InvalidAuthorization, 100_000),
        Err(EventError::StaleEvent)
    );
    controller.reject_session(session, EvidenceFailure::StaleEndpoint, 5).unwrap();
    assert_eq!(controller.phase(), Phase::Blocked(Blocked::StaleEndpointEvidence));
    assert_eq!(controller.tick(100_000), Ok(None));
    let fresh = select(&mut controller, b(), 100_001);
    let fresh_session = ready(&mut controller, &fresh, 100_002);
    controller.reject_session(fresh_session, EvidenceFailure::InvalidAuthorization, 100_003).unwrap();
    assert_eq!(controller.phase(), Phase::Blocked(Blocked::InvalidAuthorization));
    assert_eq!(controller.select(a(), Origin::Saved, 100_004), Ok(None));
}

#[test]
fn current_negative_evidence_cannot_be_downgraded_to_timeout() {
    for (reported, blocked) in [
        (EvidenceFailure::StaleAuthorization, Blocked::StaleAuthorization),
        (EvidenceFailure::InvalidAuthorization, Blocked::InvalidAuthorization),
        (EvidenceFailure::StaleEndpoint, Blocked::StaleEndpointEvidence),
        (EvidenceFailure::InvalidEndpoint, Blocked::InvalidEndpointEvidence),
    ] {
        for (poll_first, delay) in [(false, 0), (false, 8000), (true, 0), (true, 8000)] {
            let mut controller = controller();
            let attempt = select(&mut controller, a(), 1);
            let now = attempt.expires_at_ms + delay;
            if poll_first {
                assert_eq!(controller.tick(now), Ok(None));
                assert!(matches!(controller.phase(), Phase::Waiting { .. }));
            }
            assert_eq!(controller.complete(attempt.id, Observation::Rejected(reported), now), Ok(()));
            assert_eq!(controller.phase(), Phase::Blocked(blocked));
            assert_eq!(controller.tick(now + 40_000), Ok(None));
        }
    }
}

#[test]
fn timeout_veto_requires_the_exact_attempt_and_expires_when_retry_starts() {
    let (mut left, mut right) = (controller(), controller());
    let (local, foreign) = (select(&mut left, a(), 0), select(&mut right, a(), 0));
    left.tick(local.expires_at_ms).unwrap();
    let rejected = Observation::Rejected(EvidenceFailure::InvalidAuthorization);
    assert_eq!(left.complete(foreign.id, rejected.clone(), 900_000), Err(EventError::StaleEvent));
    assert_eq!(left.complete(local.id, Observation::Ready(a()), 900_000), Err(EventError::StaleEvent));
    assert_eq!(
        left.complete(local.id, Observation::Failure(OrdinaryFailure::Unreachable), 900_000),
        Err(EventError::StaleEvent)
    );
    let retry_started_at = local.expires_at_ms + RETRY_DELAYS_MS[0];
    let retry = left.tick(retry_started_at).unwrap().unwrap();
    assert_eq!(left.complete(local.id, rejected, 900_000), Err(EventError::StaleEvent));
    ready(&mut left, &retry, retry_started_at + 1);
}

#[test]
fn after_timeout_matching_endpoint_mismatch_vetoes_retry_but_cancel_retires_veto() {
    let mut controller = controller();
    let first = select(&mut controller, a(), 0);
    controller.tick(first.expires_at_ms).unwrap();
    assert_eq!(controller.complete(first.id, Observation::Ready(b()), first.expires_at_ms), Ok(()));
    assert_eq!(controller.phase(), Phase::Blocked(Blocked::EndpointMismatch));

    let next = select(&mut controller, a(), first.expires_at_ms);
    controller.tick(next.expires_at_ms).unwrap();
    controller.cancel();
    assert_eq!(
        controller.complete(
            next.id,
            Observation::Rejected(EvidenceFailure::InvalidAuthorization),
            next.expires_at_ms + 100_000,
        ),
        Err(EventError::StaleEvent)
    );
    assert_eq!(controller.phase(), Phase::Cancelled);
    select(&mut controller, a(), next.expires_at_ms);
}
