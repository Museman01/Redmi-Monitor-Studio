use redmi_wire_core::{
    agent_control_request::{
        prepare_fixture_request, FixtureContext, FixtureScope, Intent, NegotiatedOperations,
        PrepareError, UseClass,
    },
    agent_identity::AgentDeviceId,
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
