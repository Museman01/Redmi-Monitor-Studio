use redmi_wire_core::{
    agent_audio::{parse_basic, BasicAudio},
    offline_overview::*,
    shell_state::{ActiveSource, Connection, Fact},
    Source,
};

fn stamp(generation: u64, revision: u64) -> Stamp {
    Stamp { generation, revision }
}

fn connected() -> OfflineOverview {
    let mut model = OfflineOverview::default();
    model.observe_connection(stamp(1, 1), ConnectionFacts {
        state: Connection::Connected, attached: Fact::Known(false), saved_monitor: Fact::Known(true),
    }).unwrap();
    model
}

fn hdmi() -> Read<SourceSample> {
    Read::Observed(SourceSample { desktop: Some(false), external: Some(Source::Hdmi1) })
}

fn fixture() -> OverviewFixture {
    OverviewFixture {
        before: hdmi(),
        after: hdmi(),
        picture: Read::Observed(Picture { backlight_mirror: None, mode: Some(7), contrast: Some(0), color_temperature: Some(3),
            gamut: Some(1), local_dimming: Some(2), sharpness: Some(63),
            dynamic_definition: Some(1), response_time: Some(3) }),
        signal_hdr: Read::Observed(false),
        capabilities: Capabilities { settings: Fact::Known(true), video_signal: Fact::Known(true) },
        device_state: Read::Observed(parse_basic(
            br#"{"volume":0,"max":50,"muted":false,"backlight":71,"xiaomi_backlight":62}"#
        ).unwrap()),
    }
}

fn report(model: &OfflineOverview) -> &OverviewReport {
    let Snapshot::Current { report, .. } = model.view().snapshot else { panic!("expected current report"); };
    report
}

fn publish(model: &mut OfflineOverview, stamp: Stamp, batch: OverviewFixture) {
    let ticket = model.begin_refresh(stamp, Scope::Overview).unwrap();
    model.publish_overview(ticket, batch).unwrap();
}

#[test]
fn initial_and_connection_card_states_are_separate_from_data() {
    let mut model = OfflineOverview::default();
    assert_eq!(model.view().connection, ConnectionStatus::Unknown);
    assert_eq!(model.view().snapshot, Snapshot::Offline);
    assert_eq!(model.view().cards[0], Card::Connection);
    model.observe_connection(stamp(1, 1), ConnectionFacts { state: Connection::Connecting,
        attached: Fact::Known(true), ..Default::default() }).unwrap();
    assert_eq!(model.view().connection, ConnectionStatus::Connecting);
    assert_eq!(model.begin_refresh(stamp(1, 2), Scope::Overview).unwrap_err(), Rejected::NotConnected);
    model.observe_connection(stamp(1, 2), ConnectionFacts { state: Connection::Connected,
        ..Default::default() }).unwrap();
    assert_eq!(model.view().connection, ConnectionStatus::ConnectedAttachmentUnknown);
    assert_eq!(model.view().snapshot, Snapshot::Waiting);
    assert_eq!(model.view().cards, &[Card::BrightnessVolume, Card::DisplayMode, Card::ColorSettings,
        Card::ImageEnhancement, Card::InputSource, Card::Automation, Card::Version]);
}

#[test]
fn one_fixture_populates_cards_with_provenance_and_preserves_false_and_zero() {
    let mut model = connected();
    assert_eq!(model.view().connection, ConnectionStatus::ConnectedDetached);
    publish(&mut model, stamp(1, 2), fixture());
    let report = report(&model);
    assert_eq!(report.input_source.active, Reading::Observed { value: ActiveSource::Input(Source::Hdmi1),
        evidence: Evidence::FixtureSourcePair });
    assert_eq!(report.brightness_volume.volume.value(), Some(0));
    assert_eq!(report.brightness_volume.volume_max.value(), Some(50));
    assert_eq!(report.brightness_volume.muted.value(), Some(false));
    assert_eq!(report.brightness_volume.contrast.value(), Some(0));
    assert_eq!(report.brightness_volume.backlight.value(), Some(71));
    assert_eq!(report.brightness_volume.mirror_status.value(), Some(MirrorStatus::Mismatch));
    assert_eq!(report.display_mode.mode.value(), Some(7));
    assert_eq!(report.display_mode.hdr, Reading::Observed { value: false, evidence: Evidence::FixtureSignal });
    assert_eq!(report.color_settings.temperature.value(), Some(3));
    assert_eq!(report.image_enhancement.response_time.value(), Some(3));
}

#[test]
fn partial_refresh_does_not_carry_failed_or_missing_fields() {
    let mut model = connected();
    publish(&mut model, stamp(1, 2), fixture());
    publish(&mut model, stamp(1, 3), OverviewFixture { device_state: Read::Failed,
        signal_hdr: Read::Failed, picture: Read::Observed(Picture { mode: Some(7), ..Default::default() }),
        ..fixture() });
    let report = report(&model);
    assert_eq!(report.brightness_volume.volume, Reading::ReadFailed);
    assert_eq!(report.brightness_volume.mirror_status, Reading::ReadFailed);
    assert_eq!(report.brightness_volume.contrast, Reading::Unknown);
    assert_eq!(report.display_mode.signal_hdr, Reading::ReadFailed);
    assert_eq!(report.display_mode.hdr, Reading::Observed { value: true, evidence: Evidence::FixtureModeInference });
}

#[test]
fn unsupported_is_not_missing_or_failed_and_keeps_independent_data() {
    let mut model = connected();
    publish(&mut model, stamp(1, 2), OverviewFixture {
        capabilities: Capabilities { settings: Fact::Known(false), video_signal: Fact::Known(false) },
        ..fixture()
    });
    let report = report(&model);
    assert_eq!(report.display_mode.mode, Reading::Unsupported);
    assert_eq!(report.display_mode.hdr, Reading::Unsupported);
    assert_eq!(report.brightness_volume.backlight.value(), Some(71));
}

#[test]
fn desktop_wins_over_port_mirror_but_unconfirmed_desktop_is_not_external_proof() {
    let mut model = connected();
    let desktop = |source| Read::Observed(SourceSample { desktop: Some(true), external: Some(source) });
    publish(&mut model, stamp(1, 2), OverviewFixture {
        before: desktop(Source::Hdmi1), after: desktop(Source::UsbC), ..fixture()
    });
    assert_eq!(report(&model).input_source.active.value(), Some(ActiveSource::Desktop));
    assert_eq!(report(&model).input_source.last_external, Reading::Unknown);
    let hint = Read::Observed(SourceSample { desktop: None, external: Some(Source::Dp) });
    publish(&mut model, stamp(1, 3), OverviewFixture { before: hint, after: hint, ..fixture() });
    assert_eq!(report(&model).input_source.last_external.value(), Some(Source::Dp));
    assert_eq!(report(&model).input_source.active, Reading::SourceUnconfirmed);
    assert_eq!(report(&model).display_mode.mode, Reading::SourceUnconfirmed);
}

#[test]
fn source_drift_does_not_publish_picture_or_signal_or_suppress_independent_audio() {
    let mut model = connected();
    publish(&mut model, stamp(1, 2), OverviewFixture {
        after: Read::Observed(SourceSample { desktop: Some(false), external: Some(Source::Dp) }),
        ..fixture()
    });
    let report = report(&model);
    assert_eq!(report.input_source.active, Reading::SourceUnconfirmed);
    assert_eq!(report.display_mode.hdr, Reading::SourceUnconfirmed);
    assert_eq!(report.color_settings.gamut, Reading::SourceUnconfirmed);
    assert_eq!(report.brightness_volume.muted.value(), Some(false));
}

#[test]
fn stale_and_foreign_results_cannot_publish_or_relabel_another_scope() {
    let mut model = connected();
    publish(&mut model, stamp(1, 2), fixture());
    let old = model.begin_refresh(stamp(1, 3), Scope::Overview).unwrap();
    assert_eq!(model.view().snapshot, Snapshot::Stale { last_overview: stamp(1, 2) });
    let foreign = connected().begin_refresh(stamp(1, 4), Scope::Picture).unwrap();
    let wrong_scope = model.begin_refresh(stamp(1, 4), Scope::Picture).unwrap();
    assert_eq!(model.publish_overview(foreign, fixture()), Err(Rejected::ForeignTicket));
    assert_eq!(model.publish_overview(wrong_scope, fixture()), Err(Rejected::WrongScope));
    assert_eq!(model.publish_overview(old, fixture()), Err(Rejected::Obsolete));
    assert_eq!(model.view().snapshot, Snapshot::Stale { last_overview: stamp(1, 2) });
    assert_eq!(model.begin_refresh(stamp(1, 4), Scope::Overview).unwrap_err(), Rejected::Obsolete);
    publish(&mut model, stamp(1, 5), fixture());
    assert!(matches!(model.view().snapshot, Snapshot::Current { stamp: Stamp { revision: 5, .. }, .. }));
}

#[test]
fn disconnect_and_target_changes_clear_last_report_and_reject_inflight_results() {
    let mut model = connected();
    publish(&mut model, stamp(1, 2), fixture());
    let old = model.begin_refresh(stamp(1, 3), Scope::Overview).unwrap();
    model.observe_connection(stamp(1, 4), ConnectionFacts { state: Connection::Disconnected,
        ..Default::default() }).unwrap();
    assert_eq!(model.view().snapshot, Snapshot::Offline);
    assert_eq!(model.publish_overview(old, fixture()), Err(Rejected::Obsolete));
    let facts = ConnectionFacts { state: Connection::Connected, attached: Fact::Known(true),
        ..Default::default() };
    assert_eq!(model.observe_connection(stamp(1, 5), facts), Err(Rejected::Obsolete));
    model.observe_connection(stamp(2, 1), facts).unwrap();
    assert_eq!(model.view().connection, ConnectionStatus::ConnectedAttached);
    assert_eq!(model.view().snapshot, Snapshot::Waiting);
    assert_eq!(model.observe_connection(stamp(1, 999), facts), Err(Rejected::Obsolete));
    assert_eq!(model.begin_refresh(stamp(3, 1), Scope::Overview).unwrap_err(), Rejected::Obsolete);
    let old = model.begin_refresh(stamp(2, 2), Scope::Overview).unwrap();
    model.observe_connection(stamp(3, 1), facts).unwrap();
    assert_eq!(model.publish_overview(old, fixture()), Err(Rejected::Obsolete));
    assert_eq!(model.view().snapshot, Snapshot::Waiting);
}

#[test]
fn invalid_scalar_and_mirror_missing_are_not_defaulted() {
    let mut model = connected();
    publish(&mut model, stamp(1, 2), OverviewFixture {
        device_state: Read::Observed(BasicAudio { backlight: Some(0), state_backlight: None,
            xiaomi_backlight: Some(55), volume_max: Some(10), volume: Some(20), muted: None }),
        picture: Read::Observed(Picture { sharpness: Some(101), response_time: Some(0), ..Default::default() }),
        ..fixture()
    });
    let report = report(&model);
    assert_eq!(report.brightness_volume.backlight, Reading::Unknown);
    assert_eq!(report.brightness_volume.xiaomi_backlight.value(), Some(55));
    assert_eq!(report.brightness_volume.mirror_status, Reading::Unknown);
    assert_eq!(report.brightness_volume.volume_max, Reading::Unknown);
    assert_eq!(report.image_enhancement.sharpness, Reading::Unknown);
    assert_eq!(report.image_enhancement.response_time, Reading::Unknown);
}

fn mirror_only(after: Read<SourceSample>, mirror: u8) -> OverviewFixture {
    OverviewFixture {
        before: Read::Observed(SourceSample { desktop: None, external: Some(Source::Hdmi1) }),
        after,
        picture: Read::Observed(Picture { backlight_mirror: Some(mirror), mode: Some(7), ..Default::default() }),
        device_state: Read::Failed,
        ..fixture()
    }
}

#[test]
fn python_overview_settings_fallback_is_a_hint_not_agent_state() {
    let mut model = connected();
    let stable = Read::Observed(SourceSample { desktop: None, external: Some(Source::Hdmi1) });
    publish(&mut model, stamp(1, 2), mirror_only(stable, 42));
    let current = report(&model);
    let backlight = &current.brightness_volume;
    assert_eq!(backlight.backlight, Reading::Hint { value: 42, evidence: Evidence::FixtureBacklightMirror });
    assert_eq!(backlight.backlight.display_value(), Some(42));
    assert_eq!(backlight.backlight.value(), None);
    assert_eq!(backlight.state_backlight, Reading::ReadFailed);
    assert_eq!(backlight.xiaomi_backlight, Reading::ReadFailed);
    assert_eq!(backlight.mirror_status, Reading::ReadFailed);
    assert_eq!(current.input_source.last_external.value(), Some(Source::Hdmi1));
    assert_eq!(current.input_source.active.value(), None);
    assert_eq!(current.display_mode.mode, Reading::SourceUnconfirmed);
    assert_eq!(current.display_mode.signal_hdr, Reading::SourceUnconfirmed);

    publish(&mut model, stamp(1, 3), OverviewFixture {
        device_state: fixture().device_state, ..mirror_only(stable, 42)
    });
    let backlight = &report(&model).brightness_volume;
    assert_eq!(backlight.backlight.value(), Some(71));
    assert_eq!(backlight.settings_backlight.display_value(), Some(42));
    assert_eq!(backlight.state_backlight.value(), Some(71));
    assert_eq!(backlight.mirror_status.value(), Some(MirrorStatus::Mismatch));
}

#[test]
fn backlight_fallback_is_bounded_current_and_scope_local() {
    let mut model = connected();
    let stable = Read::Observed(SourceSample { desktop: None, external: Some(Source::Hdmi1) });
    let shifted = Read::Observed(SourceSample { desktop: None, external: Some(Source::Hdmi2) });
    for (revision, batch) in [
        (2, mirror_only(shifted, 42)),
        (3, mirror_only(stable, 0)),
        (4, mirror_only(stable, 101)),
        (5, OverviewFixture { capabilities: Capabilities { settings: Fact::Known(false), ..Default::default() },
            ..mirror_only(stable, 42) }),
    ] {
        publish(&mut model, stamp(1, revision), batch);
        assert_eq!(report(&model).brightness_volume.backlight.display_value(), None);
    }
    let old = model.begin_refresh(stamp(1, 6), Scope::Overview).unwrap();
    let wrong = model.begin_refresh(stamp(1, 7), Scope::Audio).unwrap();
    assert_eq!(model.publish_overview(old, mirror_only(stable, 42)), Err(Rejected::Obsolete));
    assert_eq!(model.publish_overview(wrong, mirror_only(stable, 42)), Err(Rejected::WrongScope));
    assert!(matches!(model.view().snapshot, Snapshot::Stale { .. }));
    publish(&mut model, stamp(1, 8), OverviewFixture::default());
    assert_eq!(report(&model).brightness_volume.backlight.display_value(), None);
}
