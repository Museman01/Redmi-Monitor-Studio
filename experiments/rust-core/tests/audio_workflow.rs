use redmi_wire_core::audio_workflow::*;
use std::num::NonZeroU64;

fn scope(target: u64, generation: u64) -> Scope {
    Scope {
        target: NonZeroU64::new(target).unwrap(),
        generation: NonZeroU64::new(generation).unwrap(),
    }
}

fn context() -> Context {
    Context {
        session: Some(scope(1, 2)),
        sound_support: SoundSupport::Advertised,
        // Manual page editing does not depend on media key routing.
        host_route: HostRoute::Other,
        ..Context::default()
    }
}

const MUTED: &[u8] = br#"{"volume":8,"muted":true}"#;
const SOUND: &[u8] = br#"{
    "activeModeId":100,"outputDevice":8,"dapSurround":0,"dapDialogueEnhance":8,
    "dapBassEnhance":11,"eqLevels":[1,-2,11,4,-5]
}"#;
const UNLISTED: &[u8] = br#"{
    "activeModeId":999999999999999999999999,"outputDevice":7,"dapSurround":0,
    "dapDialogueEnhance":8,"dapBassEnhance":10,"eqLevels":[1,2,0,4,-5]
}"#;
const BODIES: Bodies<'static> = Bodies { basic: Some(MUTED), sound: Some(SOUND) };

#[test]
fn project_keeps_route_observations_and_availability_distinct() {
    let connected = context();
    let page = project(connected, BODIES);
    assert_eq!(page.basic_gate, Gate::Available);
    assert_eq!(page.advanced_gate, Gate::Available);
    assert_eq!(page.host_route, HostRoute::Other);
    assert_eq!(page.monitor_output, Reading::Known(Choice::Listed(MonitorOutput::HdmiEarc)));
    assert_eq!(page.mode, Reading::Known(Choice::Listed(SoundMode::Custom)));
    assert_eq!(page.volume, Reading::Known(8));
    assert_eq!(page.muted, Reading::Known(true));
    assert_eq!(page.dap, [Reading::Known(0), Reading::Known(8), Reading::Unknown]);
    assert_eq!(page.eq, [Reading::Known(1), Reading::Known(-2), Reading::Unknown,
                          Reading::Known(4), Reading::Known(-5)]);

    let unsupported = project(Context { sound_support: SoundSupport::Unsupported, ..connected }, BODIES);
    assert_eq!(unsupported.advanced_gate, Gate::Unsupported);
    assert_eq!(unsupported.mode, Reading::Unsupported);
    assert!(unsupported.eq.iter().all(|v| *v == Reading::Unsupported));
    assert_eq!(unsupported.volume, Reading::Known(8));
    let unknown = project(Context { sound_support: SoundSupport::Unknown, ..connected }, BODIES);
    assert_eq!(unknown.advanced_gate, Gate::CapabilityUnknown);
    assert_eq!(unknown.monitor_output, Reading::Unknown);

    let disconnected = project(Context { session: None, ..connected }, BODIES);
    assert_eq!(disconnected.basic_gate, Gate::NoSession);
    assert_eq!(disconnected.volume, Reading::Unknown);
    assert_eq!(disconnected.mode, Reading::Unknown);
    assert_eq!(project(connected, Bodies::default()).mode, Reading::Unknown);

    let unlisted = project(connected, Bodies { basic: None, sound: Some(UNLISTED) });
    let Reading::Known(Choice::Unlisted(mode)) = unlisted.mode else { panic!("lost vendor ID") };
    let Reading::Known(Choice::Unlisted(output)) = unlisted.monitor_output else { panic!("lost vendor ID") };
    assert_eq!(mode.as_str(), "999999999999999999999999");
    assert_eq!(output.as_str(), "7");
}

#[test]
fn allowed_options_bounds_and_page_gates() {
    assert_eq!(SoundMode::ALL.iter().map(|m| m.id()).collect::<Vec<_>>(), [0, 1, 2, 3, 4, 100]);
    assert_eq!(MonitorOutput::ALL.iter().map(|m| m.id()).collect::<Vec<_>>(), [0, 5, 8]);
    assert_eq!(SoundMode::from_id(7), None);
    assert_eq!(MonitorOutput::from_id(7), None);
    assert_eq!(EQ_HZ, [120, 500, 1500, 4500, 10000]);
    let mut flow = Workflow::default();
    let c = context();
    assert_eq!(
        flow.begin(c, BODIES, Edit::Eq(&[])).unwrap_err(),
        PlanError::EmptyEqEdit
    );
    for (edit, expected) in [
        (Edit::Volume(i64::MAX), Intent::Volume { value: 100, unmute: true }),
        (Edit::Volume(i64::MIN), Intent::Volume { value: 0, unmute: true }),
        (Edit::Mute(false), Intent::Mute(false)),
        (Edit::Mode(SoundMode::Cinema), Intent::Mode(SoundMode::Cinema)),
        (Edit::Output(MonitorOutput::Speakers), Intent::Output(MonitorOutput::Speakers)),
        (Edit::Dap(Effect::Dialogue, 90), Intent::Dap(Effect::Dialogue, 10)),
        (Edit::Dap(Effect::Bass, -1), Intent::Dap(Effect::Bass, 0)),
        (Edit::Eq(&[(Band::Hz120, -20), (Band::Hz10000, 3), (Band::Hz120, 6)]),
            Intent::Eq([6, -2, 0, 4, 3])),
        (Edit::ResetEq, Intent::Eq([0; 5])),
    ] {
        assert_eq!(flow.begin(c, BODIES, edit).unwrap().intent(), expected);
    }
    assert_eq!(
        flow.begin(c, Bodies::default(), Edit::Volume(10)).unwrap().intent(),
        Intent::Volume { value: 10, unmute: false }
    );
    for (scoped, gate) in [
        (Context { session: None, ..c }, Gate::NoSession),
        (Context { preset_exclusive: true, ..c }, Gate::PresetExclusive),
        (Context { sound_support: SoundSupport::Unknown, ..c }, Gate::CapabilityUnknown),
        (Context { sound_support: SoundSupport::Unsupported, ..c }, Gate::Unsupported),
    ] {
        assert_eq!(
            flow.begin(scoped, BODIES, Edit::ResetEq).unwrap_err(),
            PlanError::Blocked(gate)
        );
    }
    assert!(flow.begin(Context { sound_support: SoundSupport::Unsupported, ..c }, BODIES, Edit::Mute(true)).is_ok());
}

#[test]
fn ack_raw_mirror_wrong_body_and_partial_do_not_confirm_volume() {
    let c = context();
    let mut flow = Workflow::default();
    let pending = flow.begin(c, BODIES, Edit::Volume(22)).unwrap();
    let t = pending.ticket();
    const MATCH: &[u8] = br#"{"volume":22,"muted":false}"#;
    assert_eq!(flow.compare(c, t, Evidence::StateCapture(MATCH)), Comparison::AwaitingAcceptance);
    assert_eq!(flow.compare(c, t, Evidence::AcceptedAck), Comparison::AwaitingIndependentCapture);
    assert_eq!(flow.compare(c, t, Evidence::RawActionMirror(MATCH)), Comparison::AwaitingIndependentCapture);
    assert_eq!(flow.compare(c, t, Evidence::SoundCapture(MATCH)), Comparison::WrongCaptureKind);
    assert_eq!(flow.compare(c, t, Evidence::StateCapture(b"{")), Comparison::NoRelevantValues);
    assert_eq!(flow.compare(c, t, Evidence::StateCapture(br#"{"volume":22}"#)), Comparison::Partial);
    assert_eq!(flow.compare(c, t, Evidence::StateCapture(br#"{"muted":false}"#)), Comparison::Partial);
    assert_eq!(project(c, BODIES).volume, Reading::Known(8));
    assert_eq!(flow.compare(c, t, Evidence::StateCapture(MATCH)), Comparison::Matched);
    assert_eq!(flow.compare(c, t, Evidence::StateCapture(MATCH)), Comparison::StaleOrUnknownTicket);
}

#[test]
fn each_advanced_edit_checks_only_its_intended_fields() {
    let c = context();
    let mut flow = Workflow::default();
    for (edit, capture, expected) in [
        (Edit::Mode(SoundMode::Custom), SOUND, Comparison::Matched),
        (Edit::Mode(SoundMode::Custom), UNLISTED, Comparison::Mismatch),
        (Edit::Output(MonitorOutput::HdmiEarc), SOUND, Comparison::Matched),
        (Edit::Output(MonitorOutput::HdmiEarc), UNLISTED, Comparison::Mismatch),
        (Edit::Dap(Effect::Dialogue, 8), SOUND, Comparison::Matched),
        (Edit::Dap(Effect::Bass, 10), SOUND, Comparison::NoRelevantValues),
        (Edit::Eq(&[(Band::Hz120, 1)]), SOUND, Comparison::Partial),
        (Edit::Eq(&[(Band::Hz500, 2)]), SOUND, Comparison::Mismatch),
        (Edit::Eq(&[(Band::Hz500, 2)]), UNLISTED, Comparison::Matched),
    ] {
        let p = flow.begin(c, BODIES, edit).unwrap();
        assert_eq!(flow.compare(c, p.ticket(), Evidence::AcceptedAck), Comparison::AwaitingIndependentCapture);
        assert_eq!(flow.compare(c, p.ticket(), Evidence::SoundCapture(capture)), expected);
    }
    let p = flow.begin(c, BODIES, Edit::Mute(false)).unwrap();
    flow.compare(c, p.ticket(), Evidence::AcceptedAck);
    assert_eq!(flow.compare(c, p.ticket(), Evidence::StateCapture(br#"{"volume":8,"muted":true}"#)), Comparison::Mismatch);
    let p = flow.begin(c, Bodies::default(), Edit::Volume(0)).unwrap();
    flow.compare(c, p.ticket(), Evidence::AcceptedAck);
    assert_eq!(flow.compare(c, p.ticket(), Evidence::StateCapture(br#"{"volume":0}"#)), Comparison::Matched);
}

#[test]
fn ticket_binding_rejects_foreign_scope_supersession_and_retirement() {
    let c = context();
    let mut flow = Workflow::default();
    let mut foreign = Workflow::default();
    let a = flow.begin(c, BODIES, Edit::Mute(true)).unwrap();
    let b = foreign.begin(c, BODIES, Edit::Mute(true)).unwrap();
    assert_eq!(a.ticket().revision(), b.ticket().revision());
    assert_eq!(flow.compare(c, b.ticket(), Evidence::AcceptedAck), Comparison::StaleOrUnknownTicket);
    flow.compare(c, a.ticket(), Evidence::AcceptedAck);
    let next = flow.begin(c, BODIES, Edit::Mute(true)).unwrap();
    assert_eq!(flow.compare(c, a.ticket(), Evidence::StateCapture(MUTED)), Comparison::StaleOrUnknownTicket);
    assert_eq!(flow.compare(c, next.ticket(), Evidence::StateCapture(MUTED)), Comparison::AwaitingAcceptance);

    for changed in [
        Context { session: Some(scope(7, 2)), ..c },
        Context { session: Some(scope(1, 3)), ..c },
        Context { session: None, ..c },
        Context { preset_exclusive: true, ..c },
        Context { sound_support: SoundSupport::Unknown, ..c },
        Context { sound_support: SoundSupport::Unsupported, ..c },
    ] {
        let p = flow.begin(c, BODIES, Edit::Mode(SoundMode::Custom)).unwrap();
        flow.compare(c, p.ticket(), Evidence::AcceptedAck);
        assert_eq!(flow.compare(changed, p.ticket(), Evidence::SoundCapture(SOUND)), Comparison::Retired);
        assert_eq!(flow.compare(c, p.ticket(), Evidence::SoundCapture(SOUND)), Comparison::StaleOrUnknownTicket);
    }

    let p = flow.begin(c, BODIES, Edit::Mute(true)).unwrap();
    let changed_route = Context { host_route: HostRoute::Unknown, ..c };
    assert!(!flow.reconcile(changed_route));
    flow.compare(changed_route, p.ticket(), Evidence::AcceptedAck);
    assert_eq!(flow.compare(changed_route, p.ticket(), Evidence::StateCapture(MUTED)), Comparison::Matched);
}
