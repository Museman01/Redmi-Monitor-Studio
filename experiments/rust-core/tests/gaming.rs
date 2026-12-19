use redmi_wire_core::gaming::{catalog, project, ChoiceGate, Context, Control, CrosshairStyle, Field, Observation, PendingCrosshair, Snapshot, ToggleCapability, View, ORDER};
use redmi_wire_core::picture::Capability;
use redmi_wire_core::shell_state::Fact;

const CONTEXT: Context = Context { generation: 4, source_epoch: 8 };
fn cap(min: i32, max: i32, step: u32, writable: bool) -> Fact<Capability> {
    Fact::Known(Capability { min, max, step, writable })
}
fn snapshot() -> Snapshot {
    Snapshot {
        context: Some(CONTEXT),
        monitor_control: Fact::Known(true),
        link_vrr: Fact::Known(false),
        ..Default::default()
    }
}
fn row(view: &View, field: Field) -> &Control {
    view.controls.iter().find(|row| row.field == field).unwrap()
}
fn choices(row: &Control) -> Vec<i32> {
    row.options.iter().map(|o| o.value).collect()
}

#[test]
fn exact_firmware_option_domains_and_order() {
    use Field::*;
    let entries: [(Field, &[i32]); 10] = [
        (Preset, &[10, 64, 65, 66, 67, 68]),
        (Crosshair, &[0, 1, 2, 3, 4, 5]),
        (DynamicCrosshair, &[0, 1]),
        (Scope, &[0, 1, 3, 5, 7, 10]),
        (ScopeNight, &[0, 1]),
        (Mode320, &[0, 1]),
        (FreeSync, &[0, 1]),
        (FpsCounter, &[0, 1, 2]),
        (Stopwatch, &[0, 1]),
        (Timer, &[0, 60, 300, 1800, 3600]),
    ];
    for ((field, expected), ordered) in entries.into_iter().zip(ORDER) {
        assert_eq!(field, ordered);
        assert_eq!(catalog(field, Some(false)).unwrap().iter().map(|o| o.value).collect::<Vec<_>>(), expected);
    }
    assert_eq!(catalog(Preset, Some(true)).unwrap().iter().map(|o| o.value).collect::<Vec<_>>(), [16, 25, 26, 27, 28, 29]);
    assert!(catalog(Preset, None).is_none());
}

#[test]
fn negotiated_alignment_and_readback_are_independent() {
    let mut s = snapshot();
    use Field::*;
    s.capabilities.insert(Scope, cap(1, 10, 2, true));
    s.capabilities.insert(Timer, cap(1, 599, 1, false));
    s.capabilities.insert(FpsCounter, Fact::Unavailable);
    s.capabilities.insert(DynamicCrosshair, cap(0, 2, 0, true));
    s.capabilities.insert(Stopwatch, cap(i32::MIN, i32::MAX, u32::MAX, true));
    s.values.insert(Scope, Fact::Known(2));
    s.values.insert(Timer, Fact::Known(0));
    s.values.insert(FpsCounter, Fact::Known(1));
    let view = project(&s);
    assert_eq!(choices(row(&view, Scope)), [1, 3, 5, 7]);
    assert_eq!(row(&view, Scope).readback, Observation::Unrecognized(2));
    assert_eq!(choices(row(&view, Timer)), [60, 300]);
    assert_eq!(row(&view, Timer).gate, ChoiceGate::ReadOnly);
    assert_eq!(row(&view, Timer).readback, Observation::OutsideDomain(0));
    assert_eq!(row(&view, FpsCounter).readback, Observation::Unsupported);
    assert_eq!(row(&view, DynamicCrosshair).gate, ChoiceGate::NoCompatibleOptions);
    assert_eq!(row(&view, Stopwatch).gate, ChoiceGate::NoCompatibleOptions);
    assert_eq!(row(&view, ScopeNight).gate, ChoiceGate::UnknownSupport);
}

#[test]
fn preset_signal_domain_and_mode_precedence() {
    use Field::*;
    let mut s = snapshot();
    s.capabilities.insert(Preset, cap(10, 68, 1, true));
    s.capabilities.insert(Scope, cap(0, 10, 1, true));
    let view = project(&s);
    assert_eq!(view.game_mode, Fact::Unknown);
    assert_eq!(row(&view, Preset).gate, ChoiceGate::DomainUnavailable);

    s.picture_mode = Fact::Known(4);
    s.signal_hdr = Fact::Known(true);
    s.values.insert(Preset, Fact::Known(64));
    s.preset_scenario = Fact::Known(25);
    let view = project(&s);
    assert_eq!(view.game_mode, Fact::Known(true));
    assert_eq!(view.hdr_domain, Fact::Known(true));
    assert_eq!(choices(row(&view, Preset)), [16,25,26,27,28,29]);
    assert_eq!(view.active_preset, Observation::OutsideDomain(64));

    s.picture_mode = Fact::Known(2);
    let view = project(&s);
    assert_eq!(view.game_mode, Fact::Known(false));
    assert_eq!(view.active_preset, Observation::Unavailable);
    assert_eq!(row(&view, Preset).gate, ChoiceGate::Eligible);
    assert_eq!(row(&view, Scope).gate, ChoiceGate::Eligible);

    s.picture_mode = Fact::Unknown;
    s.values.insert(Preset, Fact::Known(24));
    let view = project(&s);
    assert_eq!(view.game_mode, Fact::Known(true));
    assert_eq!(view.active_preset, Observation::Known(catalog(Preset, Some(true)).unwrap()[1]));
    s.preset_scenario = Fact::Unknown;
    let view = project(&s);
    assert_eq!(view.game_mode, Fact::Unknown);
    assert_eq!(row(&view, Preset).readback, Observation::Unrecognized(24));

    s.picture_mode = Fact::Known(15);
    s.signal_hdr = Fact::Unavailable;
    assert_eq!(project(&s).hdr_domain, Fact::Known(true));
    s.picture_mode = Fact::Known(19);
    assert_eq!(project(&s).game_mode, Fact::Known(true));
    s.picture_mode = Fact::Known(999);
    assert_eq!(project(&s).game_mode, Fact::Unknown);
}

#[test]
fn pending_style_is_local_and_never_replaces_readback() {
    use Field::*;
    let mut s = snapshot();
    s.capabilities.insert(Crosshair, cap(0, 5, 1, true));
    s.values.insert(Crosshair, Fact::Known(0));
    let styles = [
        CrosshairStyle::Off, CrosshairStyle::WhiteRingDot, CrosshairStyle::WhiteDot,
        CrosshairStyle::WhiteCrossDot, CrosshairStyle::GreenChevron, CrosshairStyle::GreenHollowCross,
    ];
    for (index, style) in styles.into_iter().enumerate() {
        s.pending_crosshair = Some(PendingCrosshair { context: CONTEXT, index: index as i32 });
        let view = project(&s);
        assert_eq!(view.crosshair_readback_style, Some(CrosshairStyle::Off));
        assert_eq!(view.crosshair_pending_style, Some(style));
    }
    s.values.insert(Crosshair, Fact::Known(5));
    let view = project(&s);
    assert_eq!(view.crosshair_readback_style, view.crosshair_pending_style);
    assert!(view.crosshair_pending_style.is_some());  // Same value is not confirmation.
    s.pending_crosshair = Some(PendingCrosshair { context: CONTEXT, index: 6 });
    assert_eq!(project(&s).crosshair_pending_style, None);
    s.pending_crosshair = Some(PendingCrosshair { context: CONTEXT, index: 4 });
    s.capabilities.insert(Crosshair, cap(0, 5, 5, true));
    assert_eq!(project(&s).crosshair_pending_style, None);

    s.capabilities.insert(Crosshair, cap(0, 5, 1, true));
    for context in [Context {generation: 5, ..CONTEXT}, Context {source_epoch: 9, ..CONTEXT}] {
        s.context = Some(context);
        assert_eq!(project(&s).crosshair_pending_style, None);
    }
    s.context = Some(CONTEXT);
    s.preset_exclusive = true;
    assert_eq!(row(&project(&s), Crosshair).gate, ChoiceGate::PresetExclusive);
    assert_eq!(project(&s).crosshair_pending_style, None);
    s.context = None;
    assert_eq!(row(&project(&s), Crosshair).gate, ChoiceGate::NoContext);
    assert_eq!(project(&s).crosshair_readback_style, None);
}

#[test]
fn competitive_link_never_implies_support_changes_or_partial_toggle() {
    use Field::*;
    let mut s = snapshot();
    s.link_vrr = Fact::Known(true);
    s.mode_320.support = Fact::Known(ToggleCapability {
        can_select_off: true, can_select_on: true, writable: true,
    });
    s.freesync.support = Fact::Known(ToggleCapability {
        can_select_off: false, can_select_on: true, writable: true,
    });
    // HDMI raw EDID 1 and FreeSync raw 3 must never become boolean facts.
    s.values.insert(Mode320, Fact::Known(1));
    s.values.insert(FreeSync, Fact::Known(3));
    assert_eq!(row(&project(&s), Mode320).readback, Observation::Unknown);
    assert_eq!(row(&project(&s), FreeSync).readback, Observation::Unknown);
    s.mode_320.readback = Fact::Known(false);
    let view = project(&s);
    assert_eq!(row(&view, Mode320).gate, ChoiceGate::LinkedPeerUnavailable);
    assert_eq!(row(&view, FreeSync).gate, ChoiceGate::NeedsCompetitiveReadback);
    s.freesync.readback = Fact::Known(true);
    let view = project(&s);
    assert_eq!(choices(row(&view, Mode320)), [1]);
    assert_eq!(row(&view, Mode320).gate, ChoiceGate::Eligible);
    assert!(matches!(row(&view, Mode320).readback, Observation::Known(o) if o.value == 0));
    assert_eq!(view.link_vrr, Fact::Known(true));

    s.link_vrr = Fact::Unknown;
    assert_eq!(row(&project(&s), Mode320).gate, ChoiceGate::LinkPreferenceUnknown);
    s.link_vrr = Fact::Unavailable;
    assert_eq!(row(&project(&s), Mode320).gate, ChoiceGate::LinkPreferenceUnavailable);
    s.link_vrr = Fact::Known(false);
    assert_eq!(choices(row(&project(&s), Mode320)), [0, 1]);
    s.monitor_control = Fact::Unknown;
    assert_eq!(row(&project(&s), Mode320).gate, ChoiceGate::ControlUnknown);
    s.monitor_control = Fact::Known(false);
    assert_eq!(row(&project(&s), Mode320).gate, ChoiceGate::ControlUnavailable);
}

#[test]
fn scenario_only_warning_uses_explicit_upstream_mtk_mapping() {
    let mut s = snapshot();
    let mapped = (0..=35).chain([55, 59, 61]).chain(64..=73).chain([75, 76]);
    for raw in mapped {
        s.preset_scenario = Fact::Known(raw);
        let expected = matches!(raw, 10 | 13 | 16 | 25..=29 | 64..=68);
        assert_eq!(project(&s).game_mode, Fact::Known(expected), "scenario {raw}");
    }
    for raw in [-1, 44, 63, 74, 77] {
        s.preset_scenario = Fact::Known(raw);
        assert_eq!(project(&s).game_mode, Fact::Unknown, "scenario {raw}");
    }
}
