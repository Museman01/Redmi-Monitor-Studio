use redmi_wire_core::{source_switch::*, Source};

const SESSION: Session = Session { id: 42, generation: 1 };
const POLICY: Policy = Policy {
    model: Model::Xmi3009,
    reference_revision_verified: true,
    read_only: false,
    source_switch: Some(true),
};

fn attached() -> Planner {
    let mut planner = Planner::default();
    assert!(planner.attach(SESSION, POLICY));
    planner
}

fn evidence(revision: u64, raw: Option<i32>, desktop: Option<bool>) -> Observation {
    Observation { session: SESSION, revision, last_source_raw: raw, desktop }
}

fn plan(planner: &mut Planner, picker: Picker, target: Source) -> SwitchIntent {
    let Selection::Planned(intent) = planner.select(picker, target) else {
        panic!("fixture expected a planned intent");
    };
    intent
}

fn readback(planner: &mut Planner, read: ReadbackIntent, observation: Observation) -> bool {
    planner.readback(read, read.capture(observation))
}

#[test]
fn policy_is_not_inferred_from_port_catalog_or_adjacent_models() {
    assert!(Model::Unknown.ports().is_empty());
    assert!(Model::Unavailable.ports().is_empty());
    assert_eq!(Model::Xmi27b3.ports(), &[Source::Hdmi1, Source::Hdmi2, Source::Dp]);
    assert_eq!(Model::Xmi3009.ports(), &[Source::Hdmi1, Source::Hdmi2, Source::Dp, Source::UsbC]);
    for (policy, reason) in [
        (Policy { model: Model::Unknown, ..POLICY }, Unavailable::UnknownModel),
        (Policy { model: Model::Unavailable, ..POLICY }, Unavailable::ModelUnavailable),
        (Policy { model: Model::Xmi27b3, ..POLICY }, Unavailable::UnqualifiedRevision),
        (Policy { reference_revision_verified: false, ..POLICY }, Unavailable::UnqualifiedRevision),
        (Policy { read_only: true, ..POLICY }, Unavailable::ReadOnly),
        (Policy { source_switch: None, ..POLICY }, Unavailable::CapabilityUnknown),
        (Policy { source_switch: Some(false), ..POLICY }, Unavailable::CapabilityUnsupported),
    ] {
        let mut planner = Planner::default();
        assert_eq!(planner.view(Picker::Page).availability, Err(Unavailable::Disconnected));
        assert!(planner.attach(SESSION, policy));
        assert!(!planner.view(Picker::Page).interactive);
        assert_eq!(planner.select(Picker::Page, Source::Hdmi1), Selection::Unavailable(reason));
        assert_eq!(planner.view(Picker::Page).requested, None);
    }
}

#[test]
fn menu_suppresses_same_source_but_page_forwards_and_desktop_clears_highlight() {
    let mut planner = attached();
    planner.observe(evidence(1, Some(29), Some(false)));
    assert_eq!(planner.select(Picker::Menu, Source::Dp), Selection::AlreadySelected);
    let _ = plan(&mut planner, Picker::Page, Source::Dp);
    assert_eq!(planner.select(Picker::Menu, Source::Dp), Selection::Pending);

    let mut planner = attached();
    planner.observe(evidence(1, Some(29), Some(true)));
    assert_eq!(planner.view(Picker::Menu).current, Current::Desktop);
    assert_eq!(planner.view(Picker::Page).last_source_raw, Some(29));
    assert_eq!(planner.view(Picker::Menu).highlighted, None);
    assert_eq!(planner.view(Picker::Page).highlighted, None);
    let _ = plan(&mut planner, Picker::Menu, Source::Dp);
}

#[test]
fn command_values_and_independent_confirmations_for_all_reference_ports() {
    assert_eq!(SwitchIntent::COMMAND, "source.switch");
    assert_eq!(SwitchIntent::INPUT_KEY, "input");
    assert_eq!(SwitchIntent::TIMEOUT_MS, 4_000);
    assert_eq!(ReadbackIntent::DELAY_MS, 800);
    for (target, raw) in [(Source::Hdmi1, 23), (Source::Hdmi2, 24), (Source::Dp, 29), (Source::UsbC, 30)] {
        let mut planner = attached();
        planner.observe(evidence(0, Some(29), Some(false)));
        let intent = plan(&mut planner, Picker::Page, target);
        assert_eq!(i32::from(intent.input_value()), raw);
        let read = planner.acknowledge(intent.id, Ack::Accepted, 1).unwrap();
        assert_eq!(planner.view(Picker::Page).current, Current::Unknown);
        assert_eq!(planner.view(Picker::Page).requested, Some(target));
        assert_eq!(planner.view(Picker::Page).completion, None);
        assert!(readback(&mut planner, read, evidence(10, Some(raw), Some(false))));
        let view = planner.view(Picker::Page);
        assert_eq!(view.current, Current::External(target));
        assert_eq!(view.requested, None);
        assert_eq!(view.completion.unwrap().outcome, Outcome::Confirmed);
    }
}

#[test]
fn overlapping_intent_rejected_and_only_menu_freezes_its_highlight() {
    let mut planner = attached();
    planner.observe(evidence(1, Some(29), Some(false)));
    let intent = plan(&mut planner, Picker::Menu, Source::Hdmi1);
    assert_eq!(planner.select(Picker::Page, Source::Hdmi2), Selection::Pending);
    assert!(!planner.view(Picker::Menu).interactive);
    assert!(planner.observe(evidence(2, Some(23), Some(false))));
    assert_eq!(planner.view(Picker::Menu).highlighted, Some(Source::Dp));
    assert_eq!(planner.view(Picker::Page).highlighted, Some(Source::Hdmi1));
    assert_eq!(planner.view(Picker::Menu).current, Current::Unknown);
    let read = planner.acknowledge(intent.id, Ack::Accepted, 1).unwrap();
    assert_eq!(read.after_revision(), 2);
    assert_eq!(planner.acknowledge(intent.id, Ack::Accepted, 3), None);
    assert!(!readback(&mut planner, read, evidence(2, Some(23), Some(false))));
    assert_eq!(planner.view(Picker::Menu).requested, Some(Source::Hdmi1));
    assert!(readback(&mut planner, read, evidence(3, Some(23), Some(false))));
    assert_eq!(planner.view(Picker::Menu).highlighted, Some(Source::Hdmi1));
}

#[test]
fn wrong_source_desktop_unknown_missing_and_unknown_id_do_not_confirm() {
    for (raw, desktop, expected) in [
        (Some(24), Some(false), Outcome::Mismatch(Current::External(Source::Hdmi2))),
        (Some(23), Some(true), Outcome::Mismatch(Current::Desktop)),
        (Some(23), None, Outcome::Unconfirmed),
        (None, Some(false), Outcome::Unconfirmed),
        (Some(0), Some(false), Outcome::Unconfirmed),
        (Some(279), Some(false), Outcome::Unconfirmed),
    ] {
        let mut planner = attached();
        let intent = plan(&mut planner, Picker::Page, Source::Hdmi1);
        let read = planner.acknowledge(intent.id, Ack::Accepted, 9).unwrap();
        assert!(readback(&mut planner, read, evidence(10, raw, desktop)));
        let view = planner.view(Picker::Page);
        assert_eq!(view.completion, Some(Completion { session: SESSION, target: Source::Hdmi1, outcome: expected }));
        assert_eq!(view.last_source_raw, raw);
    }
    let mut planner = Planner::default();
    assert!(planner.attach(SESSION, Policy { model: Model::Xmi27b3, ..POLICY }));
    assert!(planner.observe(evidence(1, Some(30), Some(false))));
    assert_eq!(planner.view(Picker::Page).current, Current::Unknown);
    assert_eq!(planner.view(Picker::Page).highlighted, None);
}

#[test]
fn ack_only_rejected_timed_out_or_stale_request_never_confirms() {
    for (ack, outcome) in [
        (Ack::Accepted, Outcome::Unconfirmed),
        (Ack::Rejected, Outcome::Rejected),
        (Ack::Unknown, Outcome::Unconfirmed),
    ] {
        let mut planner = attached();
        let old = plan(&mut planner, Picker::Page, Source::Hdmi1);
        let descriptor = planner.acknowledge(old.id, ack, 1);
        assert_eq!(descriptor.is_some(), ack == Ack::Accepted);
        if descriptor.is_some() {
            assert!(planner.expire(old.id));
        }
        assert_eq!(planner.view(Picker::Page).completion.unwrap().outcome, outcome);
        let next = plan(&mut planner, Picker::Page, Source::Hdmi1);
        assert_ne!(old.id, next.id);
        assert_eq!(planner.acknowledge(old.id, Ack::Accepted, 1), None);
        assert!(!planner.expire(old.id));
        if let Some(read) = descriptor {
            assert!(!readback(&mut planner, read, evidence(10, Some(23), Some(false))));
        }
        assert_eq!(planner.view(Picker::Page).requested, Some(Source::Hdmi1));
    }
}

#[test]
fn neither_wrong_session_nor_reconnect_can_confirm_or_replay() {
    let mut planner = attached();
    let intent = plan(&mut planner, Picker::Page, Source::Hdmi1);
    let read = planner.acknowledge(intent.id, Ack::Accepted, 1).unwrap();
    assert!(!readback(&mut planner, read, Observation {
        session: Session { id: 43, ..SESSION }, ..evidence(10, Some(23), Some(false))
    }));
    let new = Session { generation: 2, ..SESSION };
    assert!(!readback(&mut planner, read, Observation {
        session: new, ..evidence(10, Some(23), Some(false))
    }));
    assert!(planner.disconnect(SESSION));
    assert_eq!(planner.view(Picker::Menu).completion, Some(Completion {
        session: SESSION, target: Source::Hdmi1, outcome: Outcome::SessionLost,
    }));
    assert!(!planner.attach(SESSION, POLICY));
    assert!(planner.attach(new, POLICY));
    assert!(!planner.disconnect(SESSION));
    let view = planner.view(Picker::Menu);
    assert_eq!(view.requested, None);
    assert_eq!(view.current, Current::Unknown);
    assert_eq!(view.completion, None);
    assert_eq!(planner.acknowledge(intent.id, Ack::Accepted, 20), None);
    let new_read = Observation { session: new, ..evidence(11, Some(23), Some(false)) };
    assert!(!readback(&mut planner, read, new_read));
    assert!(planner.observe(new_read));
    assert_eq!(planner.view(Picker::Page).current, Current::External(Source::Hdmi1));
    assert_eq!(planner.view(Picker::Page).completion, None);
    assert_eq!(planner.select(Picker::Menu, Source::Hdmi1), Selection::AlreadySelected);
}

#[test]
fn reattach_without_disconnect_also_cancels_pending() {
    let mut planner = attached();
    let old = plan(&mut planner, Picker::Page, Source::UsbC);
    let other = Session { id: 99, generation: 2 };
    assert!(planner.attach(other, POLICY));
    assert_eq!(planner.view(Picker::Page).completion, None);
    assert_eq!(planner.view(Picker::Page).requested, None);
    assert!(planner.acknowledge(old.id, Ack::Accepted, 0).is_none());
    let fresh = plan(&mut planner, Picker::Page, Source::UsbC);
    let read = planner.acknowledge(fresh.id, Ack::Accepted, 4).unwrap();
    assert!(!readback(&mut planner, read, Observation {
        session: other, ..evidence(4, Some(30), Some(false))
    }));
    assert!(readback(&mut planner, read, Observation {
        session: other, ..evidence(5, Some(30), Some(false))
    }));
}

#[test]
fn sibling_planners_with_confusable_session_sequences_and_port_cannot_cross() {
    let mut a = attached();
    let mut b = attached();
    let a_req = plan(&mut a, Picker::Page, Source::Hdmi1);
    let b_req = plan(&mut b, Picker::Page, Source::Hdmi1);
    assert_ne!(a_req.id, b_req.id);
    assert_eq!(b.acknowledge(a_req.id, Ack::Accepted, 1), None);
    assert_eq!(b.acknowledge(a_req.id, Ack::Rejected, 1), None);
    assert!(!b.expire(a_req.id));
    let a_read = a.acknowledge(a_req.id, Ack::Accepted, 1).unwrap();
    let b_read = b.acknowledge(b_req.id, Ack::Accepted, 1).unwrap();
    let observation = evidence(2, Some(23), Some(false));
    let a_sample = a_read.capture(observation);
    let b_sample = b_read.capture(observation);
    assert!(!b.readback(a_read, a_sample));
    assert!(!b.readback(b_read, a_sample));
    assert!(!b.readback(a_read, b_sample));
    assert_eq!(b.view(Picker::Page).requested, Some(Source::Hdmi1));
    assert!(b.readback(b_read, b_sample));
    assert!(!b.readback(b_read, b_sample));
    assert!(a.readback(a_read, a_sample));
}

#[test]
fn old_port_sample_cannot_be_relabelled_by_crossing_a_newer_outer_token() {
    let mut planner = attached();
    let old = plan(&mut planner, Picker::Page, Source::Hdmi1);
    assert_eq!(old.target(), Source::Hdmi1);
    let old_read = planner.acknowledge(old.id, Ack::Accepted, 1).unwrap();
    assert!(planner.expire(old.id));
    let next = plan(&mut planner, Picker::Menu, Source::Hdmi2);
    assert_eq!(next.target(), Source::Hdmi2);
    let next_read = planner.acknowledge(next.id, Ack::Accepted, 1).unwrap();
    // Even an observation of the new target does not vouch for the new
    // request if it was captured for the old request.
    let observation = evidence(3, Some(24), Some(false));
    let old_capture = old_read.capture(observation);
    let new_capture = next_read.capture(observation);
    assert!(!planner.readback(next_read, old_capture));
    assert!(!planner.readback(old_read, new_capture));
    assert_eq!(planner.view(Picker::Menu).requested, Some(Source::Hdmi2));
    assert!(planner.readback(next_read, new_capture));
    assert_eq!(planner.view(Picker::Menu).completion.unwrap().outcome, Outcome::Confirmed);
}

#[test]
fn a_prior_success_is_not_presented_on_another_session() {
    let mut planner = attached();
    let req = plan(&mut planner, Picker::Page, Source::Hdmi1);
    let read = planner.acknowledge(req.id, Ack::Accepted, 1).unwrap();
    assert!(readback(&mut planner, read, evidence(2, Some(23), Some(false))));
    assert_eq!(planner.view(Picker::Page).completion, Some(Completion {
        session: SESSION, target: Source::Hdmi1, outcome: Outcome::Confirmed,
    }));
    assert!(planner.attach(Session { id: 99, generation: 2 }, POLICY));
    let view = planner.view(Picker::Page);
    assert_eq!(view.current, Current::Unknown);
    assert_eq!(view.requested, None);
    assert_eq!(view.last_source_raw, None);
    assert_eq!(view.completion, None);
}
