use redmi_wire_core::shortcuts::{
    plan_action, Action::*, Binding, BindingId, Chord, CommandIntent::*, ControlContext, Error,
    RegistrationStatus, ShortcutModel, PREFERENCE_KEY,
};

const ONE: &str = "00000000-0000-0000-0000-00000000000a";
const TWO: &str = "00000000-0000-0000-0000-00000000000b";

fn fixture() -> ShortcutModel {
    let mut model = ShortcutModel::default();
    model.add(Binding {
        id: BindingId::parse(ONE).unwrap(),
        action: AmbientLightToggle,
        chord: Some(Chord::parse("Win + Alt", "r").unwrap()),
    }).unwrap();
    model.add(Binding {
        id: BindingId::parse(TWO).unwrap(),
        action: LocalDimmingCycle,
        chord: Some(Chord::parse("无", "F01").unwrap()),
    }).unwrap();
    model
}

fn ready() -> ControlContext {
    ControlContext {
        can_control: true,
        colorful_led_supported: true,
        local_dimming_supported: true,
        ..Default::default()
    }
}

#[test]
fn codable_round_trip_canonicalizes_aliases_ids_and_order() {
    assert_eq!(PREFERENCE_KEY, "gpro.input.shortcuts");
    let input = format!(r#"[{{"id":"{ONE}","action":"localDimmingToggle","modifier":"Alt + Shift + Win + Ctrl","key":"a"}},{{"id":"{TWO}","action":"ambientLightCycle","modifier":"Win","key":"无"}}]"#);
    let model = ShortcutModel::from_saved_json(&input).unwrap();
    let saved = model.saved_json().unwrap();
    assert_eq!(saved, r#"[{"id":"00000000-0000-0000-0000-00000000000A","action":"localDimmingToggle","modifier":"Cmd + Ctrl + Option + Shift","key":"A"},{"id":"00000000-0000-0000-0000-00000000000B","action":"ambientLightCycle","modifier":"无","key":"无"}]"#);
    let mut restored = ShortcutModel::from_saved_json(&saved).unwrap();
    assert_eq!(restored.saved(), model.saved());
    let candidates = restored.begin_registration();
    assert_eq!(candidates.len(), 1);
    restored.finish_registration(&candidates[0].token, true).unwrap();
    assert_eq!(restored.saved_json().unwrap(), saved);
}

#[test]
fn fixed_catalog_and_invalid_saved_rows_fail_closed() {
    for key in ["+", "-", "PageUp", "PageDown", "↑", "↓", "←", "→", "2", "z"] {
        assert!(Chord::parse("Shift", key).is_ok(), "{key}");
        assert_eq!(Chord::parse("无", key), Err(Error::InvalidChord), "{key}");
    }
    for key in ["F01", "F+1", "F1"] {
        assert_eq!(Chord::parse("无", key).unwrap().key(), "F1");
    }
    for key in ["f1", "F0", "F13", "F++1", "é", "Enter"] {
        assert_eq!(Chord::parse("Ctrl", key), Err(Error::InvalidChord), "{key}");
    }
    for modifier in ["NoCtrl", "Cmd + Win", "Ctrl ++ Shift", "Super", ""] {
        assert_eq!(Chord::parse(modifier, "F12"), Err(Error::InvalidChord), "{modifier}");
    }
    let saved = fixture().saved_json().unwrap();
    for (bad, err) in [
        (saved.replace("localDimmingCycle", "runShell"), Error::MalformedSave),
        (saved.replace("localDimmingCycle", "inputSource"), Error::MalformedSave),
        (saved.replace("00000000000B", "00000000000a"), Error::DuplicateId),
        (saved.replace("00000000000B", "00000000000G"), Error::InvalidId),
        (saved.replace("F1", "F13"), Error::InvalidChord),
        ("null".into(), Error::MalformedSave),
        (saved.replace(r#""modifier":"无","key":"F1""#, r#""modifier":"Alt + Win","key":"r""#),
         Error::Conflict(BindingId::parse(ONE).unwrap())),
    ] {
        assert_eq!(ShortcutModel::from_saved_json(&bad).err(), Some(err));
    }
}

#[test]
fn capture_requires_focus_and_conflicts_are_atomic() {
    let mut model = fixture();
    let one = BindingId::parse(ONE).unwrap();
    let two = BindingId::parse(TWO).unwrap();
    let original = model.saved_json().unwrap();
    assert!(matches!(model.begin_capture(two), Err(Error::WrongState)));
    model.set_editor_focused(true);
    let token = model.begin_capture(two).unwrap();
    assert!(matches!(model.begin_capture(one), Err(Error::WrongState)));
    assert_eq!(model.record(&token, "Option + Cmd", "R"), Err(Error::Conflict(one)));
    assert_eq!(model.record(&token, "无", "X"), Err(Error::InvalidChord));
    assert_eq!(model.saved_json().unwrap(), original);
    model.set_editor_focused(false);
    assert_eq!(model.record(&token, "Ctrl", "3"), Err(Error::StaleCapture));
    model.set_editor_focused(true);
    let new = model.begin_capture(two).unwrap();
    assert_eq!(model.cancel_capture(&token), Err(Error::StaleCapture));
    model.record(&new, "Shift", "PageUp").unwrap();
    assert_eq!(model.record(&new, "Ctrl", "3"), Err(Error::StaleCapture));
    model.set_action(two, AmbientLightCycle).unwrap();
    let new = model.begin_capture(two).unwrap();
    model.clear(two).unwrap();
    assert_eq!(model.cancel_capture(&new), Err(Error::StaleCapture));
    assert_eq!(model.saved()[1].chord, None);
    assert_eq!(model.saved()[1].action, AmbientLightCycle);
    model.remove(two).unwrap();
    assert_eq!(model.clear(two), Err(Error::MissingBinding));
}

#[test]
fn registration_is_scoped_by_batch_model_and_candidate() {
    let mut model = fixture();
    let original = model.begin_registration();
    let current = model.begin_registration();
    let copy = fixture().begin_registration();
    let token = &current[0].token;
    assert_eq!(model.finish_registration(&original[0].token, true), Err(Error::StaleRegistration));
    assert_eq!(model.finish_registration(&copy[0].token, true), Err(Error::StaleRegistration));
    assert_eq!(model.plan_activation(token, ready()), Err(Error::WrongState));
    model.finish_registration(token, true).unwrap();
    assert_eq!(model.finish_registration(token, false), Err(Error::WrongState));
    assert_eq!(model.registration_status(&current[1].token), Ok(RegistrationStatus::Pending));
    model.finish_registration(&current[1].token, false).unwrap();
    assert_eq!(model.registration_status(&current[1].token), Ok(RegistrationStatus::Unavailable));
    assert_eq!(model.plan_activation(&current[1].token, ready()), Err(Error::WrongState));
    assert_eq!(model.plan_activation(token, ready()).unwrap().intent(), AmbientLightMode(0));

    let one = BindingId::parse(ONE).unwrap();
    model.set_editor_focused(true);
    let capture = model.begin_capture(one).unwrap();
    assert_eq!(model.plan_activation(token, ready()), Err(Error::WrongState));
    model.set_editor_focused(false);
    assert_eq!(model.cancel_capture(&capture), Err(Error::StaleCapture));
    assert!(model.plan_activation(token, ready()).is_ok());
    model.set_action(one, LocalDimmingToggle).unwrap();
    assert_eq!(model.plan_activation(token, ready()), Err(Error::StaleRegistration));
    let updated = model.begin_registration();
    model.finish_registration(&updated[0].token, true).unwrap();
    assert_eq!(model.plan_activation(&updated[0].token, ready()).unwrap().intent(), LocalDimming(3));
    model.invalidate_registration();
    assert_eq!(model.registration_status(&updated[0].token), Err(Error::StaleRegistration));
}

#[test]
fn command_intents_match_numeric_cycles_and_hud_is_result_contingent() {
    assert_eq!(plan_action(LocalDimmingToggle, ready()).unwrap().intent(), LocalDimming(3));
    let limits = ControlContext { dimming: Some(7), ..ready() };
    assert_eq!(plan_action(LocalDimmingToggle, limits).unwrap().intent(), LocalDimming(0));
    for level in 0..4 {
        let decision = plan_action(LocalDimmingCycle, ControlContext { dimming: Some(level), ..ready() }).unwrap();
        assert_eq!(decision.intent(), LocalDimming(((level + 1) % 4) as u8));
    }
    for mode in 0..5 {
        let decision = plan_action(AmbientLightCycle, ControlContext { light_mode: Some(mode), ..ready() }).unwrap();
        assert_eq!(decision.intent(), AmbientLightMode(((mode + 1) % 5) as u8));
    }
    let context = ControlContext { light_mode: Some(1), confirmed_light: Some(1), last_non_off: Some(3), ..ready() };
    let decision = plan_action(AmbientLightCycle, context).unwrap();
    assert_eq!(decision.memory_after_result(false), 1);
    assert_eq!(decision.memory_after_result(true), 2);
    assert_eq!(decision.hud_after_result(false), None);
    assert_eq!(decision.hud_after_result(true), Some(("氛围灯", "纯色")));
    let off = plan_action(AmbientLightToggle, context).unwrap();
    assert_eq!(off.intent(), AmbientLightMode(4));
    assert_eq!(off.memory_after_result(true), 1);
    for confirmed in [None, Some(4), Some(8)] {
        let on = plan_action(AmbientLightToggle,
            ControlContext { light_mode: Some(4), confirmed_light: confirmed, ..context }).unwrap();
        assert_eq!(on.intent(), AmbientLightMode(3));
    }
}

#[test]
fn no_intent_for_wrong_control_state_or_mode() {
    for (context, err) in [
        (ControlContext::default(), Error::ControlUnavailable),
        (ControlContext { preset_busy: true, ..ready() }, Error::PresetBusy),
        (ControlContext { colorful_led_supported: false, ..ready() }, Error::UnsupportedControl),
        (ControlContext { light_mode: Some(i32::MAX), ..ready() }, Error::InvalidLightMode),
        (ControlContext { light_mode: Some(-2), ..ready() }, Error::InvalidLightMode),
    ] {
        assert_eq!(plan_action(AmbientLightCycle, context), Err(err));
    }
    assert_eq!(plan_action(LocalDimmingToggle,
        ControlContext { local_dimming_supported: false, ..ready() }), Err(Error::UnsupportedControl));
}
