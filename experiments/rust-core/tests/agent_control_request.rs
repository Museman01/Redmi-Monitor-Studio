use redmi_wire_core::{
    agent_control_request::{
        prepare_fixture_request, FixtureContext, FixtureScope, Intent, NegotiatedOperations,
        prepare_fixture_source_request, select_fixture_source, PrepareError, SelectSourceError, UseClass,
    },
    agent_identity::AgentDeviceId,
    source_switch::{Ack, Model, Observation, Picker, Planner, Policy, Selection, Session, Unavailable},
    Source,
};

fn fixture(id: &AgentDeviceId) -> FixtureContext<'_> {
    FixtureContext {
        use_class: UseClass::SyntheticFixture,
        scope: FixtureScope {
            device_id: id,
            edid: "XMI3009",
            firmware: "1.0.1.33",
            instance: 2.try_into().unwrap(),
            generation: 1.try_into().unwrap(),
            source: Source::Dp,
            signal_hdr: Some(false),
        },
        connected: true,
        identity_verified: true,
        reported_profile_verified: true,
        protocol_version: 3,
        preset_exclusive: false,
        operations: NegotiatedOperations {
            volume: true,
            mute: true,
            backlight: true,
            source_switch: true,
        },
        baseline_muted: Some(true),
    }
}

#[test]
fn pinned_fixture_vectors_and_compact_request_envelope() {
    let id = AgentDeviceId::new(&"a".repeat(32)).unwrap();
    let f = fixture(&id);
    for (intent, expected) in [
        (
            Intent::Volume(27),
            r#"{"t":"req","id":1,"cmd":"volume.set","p":{"value":27,"unmute":true}}"#,
        ),
        (
            Intent::Mute(true),
            r#"{"t":"req","id":1,"cmd":"volume.mute","p":{"muted":true}}"#,
        ),
        (
            Intent::Backlight(48),
            r#"{"t":"req","id":1,"cmd":"backlight.set","p":{"value":48}}"#,
        ),
        (
            Intent::Mute(false),
            r#"{"t":"req","id":1,"cmd":"volume.mute","p":{"muted":false}}"#,
        ),
    ] {
        assert_eq!(
            prepare_fixture_request(&f.scope, &f, 1, intent).unwrap(),
            format!("{expected}\n").into_bytes()
        );
    }
}

#[test]
fn exact_scope_and_use_classification() {
    let a = AgentDeviceId::new(&"a".repeat(32)).unwrap();
    let b = AgentDeviceId::new(&"b".repeat(32)).unwrap();
    let f = fixture(&a);
    for scope in [
        FixtureScope { device_id: &b, ..f.scope },
        FixtureScope { edid: "XMI27B3", ..f.scope },
        FixtureScope { firmware: "1.0.1.34", ..f.scope },
        FixtureScope { instance: 3.try_into().unwrap(), ..f.scope },
        FixtureScope { generation: 2.try_into().unwrap(), ..f.scope },
        FixtureScope { source: Source::Hdmi1, ..f.scope },
        FixtureScope { signal_hdr: Some(true), ..f.scope },
    ] {
        assert_eq!(
            prepare_fixture_request(&scope, &f, 1, Intent::Mute(true)),
            Err(PrepareError::ScopeMismatch)
        );
    }

    for use_class in [UseClass::default(), UseClass::ReadOnly, UseClass::Live] {
        let denied = FixtureContext { use_class, ..f };
        assert_eq!(
            prepare_fixture_request(&f.scope, &denied, 1, Intent::Mute(true)),
            Err(PrepareError::NonFixtureUse)
        );
    }
    for denied in [
        FixtureContext { connected: false, ..f },
        FixtureContext { identity_verified: false, ..f },
        FixtureContext { reported_profile_verified: false, ..f },
        FixtureContext {
            scope: FixtureScope { edid: "XMI27B3", ..f.scope },
            ..f
        },
        FixtureContext {
            scope: FixtureScope { firmware: "1.0.1.34", ..f.scope },
            ..f
        },
    ] {
        assert_eq!(
            prepare_fixture_request(&denied.scope, &denied, 1, Intent::Mute(true)),
            Err(PrepareError::IneligibleFixture)
        );
    }
}

#[test]
fn negotiation_signal_and_exclusivity_fail_closed() {
    let id = AgentDeviceId::new(&"a".repeat(32)).unwrap();
    let f = fixture(&id);
    for (intent, operations) in [
        (Intent::Backlight(5), NegotiatedOperations { backlight: false, ..f.operations }),
        (Intent::Volume(5), NegotiatedOperations { volume: false, ..f.operations }),
        (Intent::Mute(true), NegotiatedOperations { mute: false, ..f.operations }),
        (Intent::Mute(true), NegotiatedOperations::default()),
    ] {
        let denied = FixtureContext { operations, ..f };
        assert_eq!(
            prepare_fixture_request(&f.scope, &denied, 1, intent),
            Err(PrepareError::OperationNotNegotiated)
        );
    }
    for (denied, error) in [
        (FixtureContext { protocol_version: 2, ..f }, PrepareError::UnsupportedProtocol),
        (FixtureContext { protocol_version: 4, ..f }, PrepareError::UnsupportedProtocol),
        (FixtureContext { preset_exclusive: true, ..f }, PrepareError::Exclusive),
    ] {
        assert_eq!(
            prepare_fixture_request(&f.scope, &denied, 1, Intent::Mute(true)),
            Err(error)
        );
    }
    let unknown = FixtureContext { scope: FixtureScope { signal_hdr: None, ..f.scope }, ..f };
    assert_eq!(
        prepare_fixture_request(&unknown.scope, &unknown, 1, Intent::Backlight(5)),
        Err(PrepareError::UnknownSignal)
    );
    assert!(prepare_fixture_request(&unknown.scope, &unknown, 1, Intent::Mute(true)).is_ok());
}

#[test]
fn validates_domains_and_derives_unmute_without_defaulting() {
    let id = AgentDeviceId::new(&"a".repeat(32)).unwrap();
    let f = fixture(&id);

    for intent in [
        Intent::Backlight(0), Intent::Backlight(101), Intent::Backlight(i64::MIN),
        Intent::Volume(-1), Intent::Volume(101), Intent::Volume(i64::MAX),
    ] {
        assert_eq!(
            prepare_fixture_request(&f.scope, &f, 1, intent),
            Err(PrepareError::InvalidValue)
        );
    }
    for invalid_id in [i64::MIN, -1, 0, i64::MAX] {
        assert_eq!(
            prepare_fixture_request(&f.scope, &f, invalid_id, Intent::Mute(true)),
            Err(PrepareError::InvalidRequestId)
        );
    }
    let unmuted = FixtureContext { baseline_muted: Some(false), ..f };
    for intent in [Intent::Volume(0), Intent::Volume(100), Intent::Backlight(1), Intent::Backlight(100)] {
        let wire = prepare_fixture_request(&f.scope, &unmuted, i64::MAX - 1, intent).unwrap();
        assert!(wire.len() <= 89);
        assert!(wire.ends_with(b"\n"));
        assert_eq!(wire.iter().filter(|&&b| b == b'\n').count(), 1);
        if matches!(intent, Intent::Volume(_)) {
            let frame: serde_json::Value = serde_json::from_slice(&wire).unwrap();
            assert_eq!(frame["p"]["unmute"], false);
        }
    }
    let missing = FixtureContext { baseline_muted: None, ..f };
    assert_eq!(
        prepare_fixture_request(&f.scope, &missing, 1, Intent::Volume(10)),
        Err(PrepareError::MissingMuteBaseline)
    );
}

const SOURCE_POLICY: Policy = Policy {
    model: Model::Xmi3009,
    reference_revision_verified: true,
    read_only: false,
    source_switch: Some(true),
};

fn baseline(scope: FixtureScope<'_>) -> Observation {
    Observation {
        session: Session { id: scope.instance.get(), generation: scope.generation.get() },
        revision: 1,
        last_source_raw: Some(scope.source as i32),
        desktop: Some(false),
    }
}

fn source_planner(scope: FixtureScope<'_>, policy: Policy) -> Planner {
    let observation = baseline(scope);
    let mut planner = Planner::default();
    assert!(planner.attach(observation.session, policy));
    assert!(planner.observe(observation));
    planner
}

#[test]
fn d07_source_vectors_use_the_scoped_picker_without_confirming_anything() {
    let device = AgentDeviceId::new(&"a".repeat(32)).unwrap();
    for (from, target, wire_value) in [
        (Source::Dp, Source::Hdmi1, 23),
        (Source::Dp, Source::Hdmi2, 24),
        (Source::Hdmi1, Source::Dp, 29),
        (Source::Hdmi2, Source::UsbC, 30),
    ] {
        for picker in [Picker::Menu, Picker::Page] {
            let mut f = fixture(&device);
            f.scope.source = from;
            f.scope.signal_hdr = None; // Source is not a picture-domain setting.
            let mut planner = source_planner(f.scope, SOURCE_POLICY);
            let ticket = select_fixture_source(&f.scope, &f, &mut planner, picker, target).unwrap();
            let request_id = ticket.request_id();
            let frame = prepare_fixture_source_request(&f.scope, &f, &planner, 42, ticket).unwrap();
            let expected = format!("{{\"t\":\"req\",\"id\":42,\"cmd\":\"source.switch\",\"p\":{{\"input\":{wire_value}}}}}\n");
            assert_eq!(frame, expected.as_bytes());
            assert_eq!(planner.view(picker).requested, Some(target));
            assert_eq!(planner.view(picker).completion, None);
            assert!(planner.acknowledge(request_id, Ack::Accepted, 1).is_some());
            assert_eq!(planner.view(picker).completion, None);
        }
    }
}

#[test]
fn d07_model_policy_and_picker_denials_do_not_create_tickets() {
    let device = AgentDeviceId::new(&"a".repeat(32)).unwrap();
    let f = fixture(&device);
    let mut planner = source_planner(f.scope, SOURCE_POLICY);
    assert!(matches!(
        select_fixture_source(&f.scope, &f, &mut planner, Picker::Menu, Source::Dp),
        Err(SelectSourceError::Picker(Selection::AlreadySelected))
    ));
    assert_eq!(planner.view(Picker::Menu).requested, None);

    // The D07 page explicitly forwards a same-source action; the menu suppresses it.
    let ticket = select_fixture_source(&f.scope, &f, &mut planner, Picker::Page, Source::Dp).unwrap();
    assert!(matches!(
        select_fixture_source(&f.scope, &f, &mut planner, Picker::Page, Source::Hdmi1),
        Err(SelectSourceError::Picker(Selection::Pending))
    ));
    assert!(prepare_fixture_source_request(&f.scope, &f, &planner, 1, ticket).is_ok());
    assert!(Source::try_from(25).is_err()); // Unknown input cannot enter the typed selection.

    for (policy, reason) in [
        (Policy { reference_revision_verified: false, ..SOURCE_POLICY }, Unavailable::UnqualifiedRevision),
        (Policy { read_only: true, ..SOURCE_POLICY }, Unavailable::ReadOnly),
        (Policy { source_switch: None, ..SOURCE_POLICY }, Unavailable::CapabilityUnknown),
        (Policy { source_switch: Some(false), ..SOURCE_POLICY }, Unavailable::CapabilityUnsupported),
    ] {
        let mut planner = source_planner(f.scope, policy);
        assert!(matches!(
            select_fixture_source(&f.scope, &f, &mut planner, Picker::Menu, Source::UsbC),
            Err(SelectSourceError::Picker(Selection::Unavailable(actual))) if actual == reason
        ));
        assert_eq!(planner.view(Picker::Menu).requested, None);
    }
    let mut older = f;
    older.scope.edid = "XMI27B3";
    let mut planner = source_planner(older.scope, Policy { model: Model::Xmi27b3, ..SOURCE_POLICY });
    assert_eq!(planner.view(Picker::Page).ports, &[Source::Hdmi1, Source::Hdmi2, Source::Dp]);
    for target in [Source::Hdmi1, Source::Hdmi2, Source::Dp, Source::UsbC] {
        assert!(matches!(
            select_fixture_source(&older.scope, &older, &mut planner, Picker::Page, target),
            Err(SelectSourceError::Fixture(PrepareError::IneligibleFixture))
        ));
    }
    // Do not promote a 2025/unknown planner by passing a 2026 request scope.
    for model in [Model::Xmi27b3, Model::Unknown, Model::Unavailable] {
        let mut planner = source_planner(f.scope, Policy { model, ..SOURCE_POLICY });
        assert!(matches!(
            select_fixture_source(&f.scope, &f, &mut planner, Picker::Page, Source::Hdmi2),
            Err(SelectSourceError::Fixture(PrepareError::SourceBaselineMismatch))
        ));
    }
}

#[test]
fn d07_source_requires_observed_direction_and_matching_session() {
    let device = AgentDeviceId::new(&"a".repeat(32)).unwrap();
    let f = fixture(&device);
    for observation in [
        None,
        Some(Observation { desktop: None, ..baseline(f.scope) }),
        Some(Observation { desktop: Some(true), ..baseline(f.scope) }),
        Some(Observation { last_source_raw: None, ..baseline(f.scope) }),
        Some(Observation { last_source_raw: Some(255), ..baseline(f.scope) }),
        Some(Observation { last_source_raw: Some(23), ..baseline(f.scope) }),
    ] {
        let mut planner = Planner::default();
        assert!(planner.attach(baseline(f.scope).session, SOURCE_POLICY));
        if let Some(observation) = observation { assert!(planner.observe(observation)); }
        assert!(matches!(
            select_fixture_source(&f.scope, &f, &mut planner, Picker::Page, Source::UsbC),
            Err(SelectSourceError::Fixture(PrepareError::SourceBaselineMismatch))
        ));
        assert_eq!(planner.view(Picker::Page).requested, None);
    }
    for different in [
        FixtureScope { generation: 2.try_into().unwrap(), ..f.scope },
        FixtureScope { instance: 3.try_into().unwrap(), ..f.scope },
    ] {
        let owner = FixtureContext { scope: different, ..f };
        let mut planner = source_planner(f.scope, SOURCE_POLICY);
        assert!(matches!(
            select_fixture_source(&owner.scope, &owner, &mut planner, Picker::Page, Source::UsbC),
            Err(SelectSourceError::Fixture(PrepareError::SourceBaselineMismatch))
        ));
    }
}

#[test]
fn d07_rechecks_every_fixture_gate_and_bound_scope_when_preparing() {
    let device = AgentDeviceId::new(&"a".repeat(32)).unwrap();
    let other_device = AgentDeviceId::new(&"b".repeat(32)).unwrap();
    let f = fixture(&device);
    use PrepareError::*;
    for (different, error) in [
        (FixtureContext { use_class: UseClass::Disabled, ..f }, NonFixtureUse),
        (FixtureContext { use_class: UseClass::Live, ..f }, NonFixtureUse),
        (FixtureContext { use_class: UseClass::ReadOnly, ..f }, NonFixtureUse),
        (FixtureContext { connected: false, ..f }, IneligibleFixture),
        (FixtureContext { identity_verified: false, ..f }, IneligibleFixture),
        (FixtureContext { reported_profile_verified: false, ..f }, IneligibleFixture),
        (FixtureContext { protocol_version: 2, ..f }, UnsupportedProtocol),
        (FixtureContext { preset_exclusive: true, ..f }, Exclusive),
        (FixtureContext { operations: NegotiatedOperations { source_switch: false, ..f.operations }, ..f }, OperationNotNegotiated),
        (FixtureContext { scope: FixtureScope { firmware: "1.0.1.34", ..f.scope }, ..f }, IneligibleFixture),
    ] {
        let mut planner = source_planner(f.scope, SOURCE_POLICY);
        assert!(matches!(
            select_fixture_source(&different.scope, &different, &mut planner, Picker::Page, Source::UsbC),
            Err(SelectSourceError::Fixture(actual)) if actual == error
        ));
        let ticket = select_fixture_source(&f.scope, &f, &mut planner, Picker::Page, Source::UsbC).unwrap();
        assert_eq!(
            prepare_fixture_source_request(&different.scope, &different, &planner, 1, ticket),
            Err(error)
        );
    }
    for altered in [
        FixtureScope { device_id: &other_device, ..f.scope },
        FixtureScope { instance: 3.try_into().unwrap(), ..f.scope },
        FixtureScope { generation: 2.try_into().unwrap(), ..f.scope },
        FixtureScope { source: Source::Hdmi2, ..f.scope },
        FixtureScope { signal_hdr: Some(true), ..f.scope },
    ] {
        let different = FixtureContext { scope: altered, ..f };
        let mut planner = source_planner(f.scope, SOURCE_POLICY);
        let ticket = select_fixture_source(&f.scope, &f, &mut planner, Picker::Page, Source::UsbC).unwrap();
        assert_eq!(
            prepare_fixture_source_request(&different.scope, &different, &planner, 1, ticket),
            Err(ScopeMismatch)
        );
    }
    for id in [i64::MIN, -1, 0, i64::MAX] {
        let mut planner = source_planner(f.scope, SOURCE_POLICY);
        let ticket = select_fixture_source(&f.scope, &f, &mut planner, Picker::Page, Source::UsbC).unwrap();
        assert_eq!(prepare_fixture_source_request(&f.scope, &f, &planner, id, ticket), Err(InvalidRequestId));
    }
}

#[test]
fn d07_other_planner_or_any_retired_selection_cannot_prepare() {
    let device = AgentDeviceId::new(&"a".repeat(32)).unwrap();
    let f = fixture(&device);
    for invalidate in 0..9 {
        let mut planner = source_planner(f.scope, SOURCE_POLICY);
        let ticket = select_fixture_source(&f.scope, &f, &mut planner, Picker::Menu, Source::Hdmi1).unwrap();
        let id = ticket.request_id();
        let obs = baseline(f.scope);
        match invalidate {
            0 => {
                let mut other = source_planner(f.scope, SOURCE_POLICY);
                let _other_ticket = select_fixture_source(&f.scope, &f, &mut other, Picker::Menu, Source::Hdmi1).unwrap();
                planner = other;
            }
            1 => { assert!(planner.disconnect(obs.session)); }
            2 => { assert!(planner.attach(Session { generation: 2, ..obs.session }, SOURCE_POLICY)); }
            3 => { assert!(planner.expire(id)); }
            4 => { assert!(planner.acknowledge(id, Ack::Accepted, 1).is_some()); }
            5 => { assert!(planner.acknowledge(id, Ack::Rejected, 1).is_none()); }
            6 => { assert!(planner.acknowledge(id, Ack::Unknown, 1).is_none()); }
            7 => { assert!(planner.observe(Observation { revision: 2, ..obs })); }
            8 => {
                assert!(planner.expire(id));
                let _new_ticket = select_fixture_source(&f.scope, &f, &mut planner, Picker::Menu, Source::Hdmi1).unwrap();
            }
            _ => unreachable!(),
        }
        assert_eq!(
            prepare_fixture_source_request(&f.scope, &f, &planner, 1, ticket),
            Err(PrepareError::StaleSourceSelection)
        );
    }
}
