use redmi_wire_core::offline_control::{
    Ack, ContextKey, Coordinator, GateError, Intent, Progress, Receipt, Scope, Start, Surface,
};
use Intent::{Backlight, Volume};

fn fixture() -> (Coordinator, Scope) {
    let mut c = Coordinator::new(ContextKey { target: 42, context: 7 });
    let scope = c.scope();
    c.synthesize(&scope, Backlight(30), true).unwrap();
    c.synthesize(&scope, Volume(10), true).unwrap();
    let sample = c.capture(&scope).unwrap();
    assert!(c.refresh(sample));
    (c, scope)
}

fn attempt(c: &mut Coordinator, scope: &Scope, origin: Surface, expected: Intent) -> Receipt {
    let Start::Attempt { source, intent, receipt } = c.start_next(scope).unwrap() else {
        panic!("expected a synthetic attempt");
    };
    assert_eq!((source, intent), (origin, expected));
    receipt
}

#[test]
fn shared_queue_keeps_latest_per_field_and_serializes_across_surfaces() {
    let (mut c, scope) = fixture();
    c.enqueue(&scope, Surface::Picture, Backlight(40)).unwrap();
    c.enqueue(&scope, Surface::Audio, Volume(45)).unwrap();
    c.enqueue(&scope, Surface::Overview, Backlight(50)).unwrap();
    assert_eq!(c.view().backlight.queued, Some(Backlight(50)));
    let first = attempt(&mut c, &scope, Surface::Overview, Backlight(50));
    c.enqueue(&scope, Surface::Picture, Backlight(55)).unwrap();
    assert_eq!(c.view().backlight.active, Some(Backlight(50)));
    assert_eq!(c.view().backlight.observed, Some(30));
    assert_eq!(c.start_next(&scope), Ok(Start::Busy));
    assert_eq!(c.acknowledge(&first, Ack::Accepted), Progress::AwaitingObservation);
    assert_eq!(c.view().backlight.observed, Some(30));
    c.synthesize(&scope, Backlight(50), true).unwrap();
    let read = c.capture(&scope).unwrap();
    assert_eq!(c.reconcile(&first, read), Progress::Confirmed(Backlight(50)));
    assert_eq!(c.view().backlight.queued, Some(Backlight(55)));
    let second = attempt(&mut c, &scope, Surface::Audio, Volume(45));
    assert_eq!(c.cancel(&first), Progress::Ignored);
    assert_eq!(c.acknowledge(&second, Ack::Accepted), Progress::AwaitingObservation);
    c.synthesize(&scope, Volume(44), true).unwrap();
    let read = c.capture(&scope).unwrap();
    assert_eq!(c.reconcile(&second, read), Progress::Mismatch(Volume(44)));
    assert_eq!(c.view().volume.observed, Some(44));
    let third = attempt(&mut c, &scope, Surface::Picture, Backlight(55));
    assert_eq!(c.acknowledge(&third, Ack::Rejected), Progress::Rejected);
    assert_eq!(c.view().backlight.observed, Some(50));
    assert_eq!(c.start_next(&scope), Ok(Start::Idle));
}

#[test]
fn accepted_is_not_confirmation_and_another_field_revision_is_not_readback() {
    let (mut c, scope) = fixture();
    c.enqueue(&scope, Surface::Audio, Volume(50)).unwrap();
    let receipt = attempt(&mut c, &scope, Surface::Audio, Volume(50));
    let pre_ack = c.capture(&scope).unwrap();
    assert_eq!(c.acknowledge(&receipt, Ack::Accepted), Progress::AwaitingObservation);
    assert_eq!(c.acknowledge(&receipt, Ack::Rejected), Progress::Ignored);
    assert_eq!(c.reconcile(&receipt, pre_ack), Progress::Ignored);
    assert_eq!(c.start_next(&scope), Ok(Start::Busy));
    c.synthesize(&scope, Backlight(50), true).unwrap();
    let read = c.capture(&scope).unwrap();
    assert_eq!(c.reconcile(&receipt, read), Progress::Unverified);
    assert_eq!(c.view().volume.observed, None);
    c.synthesize(&scope, Volume(50), true).unwrap();
    let delayed = c.capture(&scope).unwrap();
    assert_eq!(c.reconcile(&receipt, delayed), Progress::Ignored);
    let refresh = c.capture(&scope).unwrap();
    assert!(c.refresh(refresh));
    assert_eq!(c.view().volume.observed, Some(50));
    assert_eq!(c.start_next(&scope), Ok(Start::Idle));
}

#[test]
fn old_refresh_cannot_replace_pending_or_newer_observed_values() {
    let (mut c, scope) = fixture();
    let old = c.capture(&scope).unwrap();
    c.enqueue(&scope, Surface::Picture, Backlight(70)).unwrap();
    let during_pending = c.capture(&scope).unwrap();
    let receipt = attempt(&mut c, &scope, Surface::Picture, Backlight(70));
    assert_eq!(c.acknowledge(&receipt, Ack::Accepted), Progress::AwaitingObservation);
    c.synthesize(&scope, Backlight(71), true).unwrap();
    c.synthesize(&scope, Volume(21), true).unwrap();
    let current = c.capture(&scope).unwrap();
    let read = c.capture(&scope).unwrap();
    assert!(c.refresh(current)); // unrelated volume can still update
    assert_eq!(c.view().backlight.observed, Some(30));
    assert_eq!(c.reconcile(&receipt, read), Progress::Mismatch(Backlight(71)));
    assert!(!c.refresh(during_pending));
    assert!(!c.refresh(old));
    assert_eq!(c.view().backlight.observed, Some(71));
    assert_eq!(c.view().volume.observed, Some(21));
    assert_eq!(c.start_next(&scope), Ok(Start::Idle));
}

#[test]
fn foreign_and_previous_generation_events_cannot_cancel_current_attempt() {
    let (mut c, scope) = fixture();
    let (mut other, foreign_scope) = fixture();
    assert_eq!(scope.key(), foreign_scope.key());
    assert_ne!(scope, foreign_scope);
    c.enqueue(&scope, Surface::Overview, Volume(11)).unwrap();
    other.enqueue(&foreign_scope, Surface::Overview, Volume(11)).unwrap();
    let previous = attempt(&mut c, &scope, Surface::Overview, Volume(11));
    let foreign = attempt(&mut other, &foreign_scope, Surface::Overview, Volume(11));
    let old_sample = c.capture(&scope).unwrap();
    let replacement = c.reset(scope.key());
    assert_eq!(c.start_next(&scope), Err(GateError::StaleScope));
    assert!(!c.refresh(old_sample));
    assert_eq!(c.view().volume.observed, None);
    c.synthesize(&replacement, Volume(10), true).unwrap();
    c.enqueue(&replacement, Surface::Overview, Volume(11)).unwrap();
    let current = attempt(&mut c, &replacement, Surface::Overview, Volume(11));
    assert_eq!(c.acknowledge(&previous, Ack::Accepted), Progress::Ignored);
    assert_eq!(c.cancel(&previous), Progress::Ignored);
    assert_eq!(c.cancel(&foreign), Progress::Ignored);
    assert_eq!(c.acknowledge(&foreign, Ack::Accepted), Progress::Ignored);
    assert_eq!(c.acknowledge(&current, Ack::Accepted), Progress::AwaitingObservation);
    let foreign_sample = other.capture(&foreign_scope).unwrap();
    assert_eq!(c.reconcile(&current, foreign_sample), Progress::Ignored);
    assert_eq!(c.start_next(&replacement), Ok(Start::Busy));
    assert_eq!(c.cancel(&current), Progress::Cancelled);
    assert_eq!(c.start_next(&replacement), Ok(Start::Idle));
}

#[test]
fn exclusive_gate_drops_pending_work_and_does_not_replay_on_exit() {
    let (mut c, scope) = fixture();
    c.enqueue(&scope, Surface::Picture, Backlight(70)).unwrap();
    c.enqueue(&scope, Surface::Audio, Volume(40)).unwrap();
    let receipt = attempt(&mut c, &scope, Surface::Picture, Backlight(70));
    let exclusive = c.set_exclusive(&scope, true).unwrap();
    assert_eq!(c.start_next(&exclusive), Err(GateError::Exclusive));
    assert_eq!(
        c.enqueue(&exclusive, Surface::Overview, Backlight(70)),
        Err(GateError::Exclusive)
    );
    assert!(matches!(c.capture(&exclusive), Err(GateError::Exclusive)));
    assert_eq!(c.cancel(&receipt), Progress::Ignored);
    let resumed = c.set_exclusive(&exclusive, false).unwrap();
    assert_eq!(c.start_next(&resumed), Ok(Start::Idle));
    assert_eq!(c.view().backlight.observed, None);
    let read = c.capture(&resumed).unwrap();
    assert!(c.refresh(read));
    assert_eq!(c.view().backlight.observed, Some(30));
    assert_eq!(c.start_next(&resumed), Ok(Start::Idle));
}

#[test]
fn bounds_missing_baseline_noop_and_indeterminate_do_not_retry() {
    let (mut c, scope) = fixture();
    for intent in [Backlight(0), Backlight(101), Volume(101)] {
        assert_eq!(c.enqueue(&scope, Surface::Overview, intent), Err(GateError::InvalidValue));
    }
    c.enqueue(&scope, Surface::Audio, Volume(10)).unwrap();
    assert_eq!(c.start_next(&scope), Ok(Start::AlreadyObserved(Volume(10))));
    c.synthesize(&scope, Backlight(30), false).unwrap();
    c.enqueue(&scope, Surface::Picture, Backlight(1)).unwrap();
    assert_eq!(c.start_next(&scope), Ok(Start::MissingBaseline(Backlight(1))));
    c.synthesize(&scope, Backlight(90), true).unwrap();
    c.enqueue(&scope, Surface::Picture, Backlight(100)).unwrap();
    let receipt = attempt(&mut c, &scope, Surface::Picture, Backlight(100));
    assert_eq!(c.acknowledge(&receipt, Ack::Indeterminate), Progress::Indeterminate);
    assert_eq!(c.view().backlight.observed, None);
    assert_eq!(c.start_next(&scope), Ok(Start::Idle));
    c.enqueue(&scope, Surface::Audio, Volume(0)).unwrap();
    let receipt = attempt(&mut c, &scope, Surface::Audio, Volume(0));
    assert_eq!(c.acknowledge(&receipt, Ack::Accepted), Progress::AwaitingObservation);
    c.synthesize(&scope, Volume(0), false).unwrap();
    let read = c.capture(&scope).unwrap();
    assert_eq!(c.reconcile(&receipt, read), Progress::Unverified);
    assert_eq!(c.start_next(&scope), Ok(Start::Idle));
}
