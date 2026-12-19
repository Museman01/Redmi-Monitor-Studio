use redmi_wire_core::agent_read::{Capability, FixtureSession};
use redmi_wire_core::ambient_light::*;
use serde_json::json;

const GATE: Gate = Gate { monitor_control_allowed: true, preset_busy: false, colorful_led: true };
const BASE: Settings =
    Settings { mode: Some(0), illumination: Some(9), color_temp: Some(1), color_value: Some(3) };
const KEY: RequestKey = RequestKey { session: 1, revision: 1 };

#[test]
fn hello_capability_options_and_page_projection() {
    let device = "a".repeat(32);
    let mut report = json!({"v":3,"deviceId":device,"nonce":"0".repeat(64)});
    for (caps, supported) in [
        (None, true),
        (Some(json!({})), true),
        (Some(json!({"colorfulLed":false})), false),
        (Some(json!({"colorfulLed":1})), true),
        (Some(json!({"colorfulLed":true})), true),
        (Some(json!({"colorfulLed":"1"})), false),
    ] {
        if let Some(caps) = caps { report["caps"] = caps; }
        let mut session =
            FixtureSession::from_hello(1, &device, format!("{report}\n").as_bytes(), vec![]).unwrap();
        let gate = Gate { colorful_led: session.capability(Capability::ColorfulLed), ..GATE };
        assert_eq!(gate.enabled_fields(BASE.mode).contains(&Field::Mode), supported);
        assert_eq!(session.remaining_steps(), 0);
        session.close();
        assert!(!session.capability(Capability::ColorfulLed));
    }
    assert_eq!(MODE_OPTIONS, [(4,"关闭"),(0,"照明"),(2,"纯色"),(1,"屏幕同色"),(3,"七彩梦境")]);
    assert_eq!(COLOR_TEMP_OPTIONS, [(0,"2700K"),(1,"4000K"),(2,"6500K")]);
    assert_eq!(COLOR_OPTIONS, [(0,"冰蓝"),(1,"流金"),(2,"天青"),(3,"草地"),(4,"日落")]);
    let preview = BASE.preview();
    assert_eq!(preview.mode_label, "照明");
    assert_eq!(preview.illumination_ui, Some(10));
    assert_eq!(preview.color_temp_label, Some("4000K"));
    assert_eq!(preview.color_label, None);
    let preview = Settings { mode: Some(2), ..BASE }.preview();
    assert_eq!(preview.color_temp_label, None);
    assert_eq!(preview.color_label, Some("草地"));
    assert_eq!(Settings::default().preview().mode_label, "未知模式");
    assert_eq!(Settings { mode: Some(23), ..BASE }.preview().mode_label, "模式 23");
}

#[test]
fn dependent_gates_ranges_and_payloads() {
    use Field::*;
    assert_eq!(GATE.enabled_fields(Some(0)), &[Mode, Illumination, ColorTemp]);
    assert_eq!(GATE.enabled_fields(Some(2)), &[Mode, Illumination, ColorValue]);
    for mode in [None, Some(1), Some(3), Some(4), Some(-1)] {
        assert_eq!(GATE.enabled_fields(mode), &[Mode]);
        assert_eq!(Plan::new(GATE, BASE, mode, Illumination, 1), Err(PlanError::Disabled));
    }
    for gate in [
        Gate { monitor_control_allowed:false, ..GATE },
        Gate { preset_busy:true, ..GATE },
        Gate { colorful_led:false, ..GATE },
    ] {
        assert!(gate.enabled_fields(Some(0)).is_empty());
        assert_eq!(Trial::begin(KEY, gate, BASE, BASE.mode, Mode, 2), Err(PlanError::Disabled));
    }
    assert_eq!(Plan::new(GATE, BASE, None, Mode, 5), Err(PlanError::UnknownMode));
    for (id, name) in ["lighting", "ambient", "solid", "cycle", "off"].into_iter().enumerate() {
        let plan = Plan::new(GATE, Settings::default(), None, Mode, id as i32).unwrap();
        assert_eq!(serde_json::to_value(plan.intent()).unwrap(),
                   json!({"mode":name,"illumination":9,"colorTemp":1,"colorValue":0}));
    }
    for (mode, input, raw) in [(0, 0, 0), (0, 10, 9), (2, 15, 14), (2, i32::MAX, 14)] {
        let plan = Plan::new(GATE, BASE, Some(mode), Illumination, input).unwrap();
        assert_eq!(plan.raw_value(), raw);
        assert_eq!(plan.intent().illumination, raw);
        assert_eq!(plan.debounce_ms(), 60);
    }
    let temp = Plan::new(GATE, BASE, Some(0), ColorTemp, 9).unwrap();
    assert_eq!(serde_json::to_value(temp.intent()).unwrap(),
               json!({"mode":"lighting","illumination":9,"colorTemp":2}));
    let color = Plan::new(GATE, BASE, Some(2), ColorValue, -5).unwrap();
    assert_eq!(serde_json::to_value(color.intent()).unwrap(),
               json!({"mode":"solid","illumination":9,"colorValue":0}));
    let invalid = Settings { illumination: Some(15), ..BASE };
    assert_eq!(Plan::new(GATE, invalid, Some(0), ColorTemp, 1), Err(PlanError::InvalidBaseline));
}

#[test]
fn python_mode_switch_golden_active_only() {
    // Output of pinned: python -m redmi_monitor.gpro_light_preview --case mode-switch --json
    let mut baseline = BASE;
    for (i, field, target, expected, confirmed, setting) in [
        (1, Field::Mode, 2, Settings {mode:Some(2),illumination:Some(9),color_value:Some(3),..Settings::default()}, Settings {mode:Some(2),..BASE}, "atmosphere_light_switcher_pm2"),
        (2, Field::ColorValue, 4, Settings {mode:Some(2),illumination:Some(9),color_value:Some(4),..Settings::default()}, Settings {mode:Some(2),color_value:Some(4),..BASE}, "atmosphere_light_color_value"),
        (3, Field::Mode, 0, Settings {mode:Some(0),illumination:Some(9),color_temp:Some(1),..Settings::default()}, Settings {color_value:Some(4),..BASE}, "atmosphere_light_switcher_pm2"),
        (4, Field::ColorTemp, 2, Settings {mode:Some(0),illumination:Some(9),color_temp:Some(2),..Settings::default()}, Settings {color_temp:Some(2),color_value:Some(4),..BASE}, "atmosphere_light_color_temp"),
    ] {
        let key = RequestKey { revision:i, ..KEY };
        let mut trial = Trial::begin(key, GATE, baseline, baseline.mode, field, target).unwrap();
        trial.acknowledge(key, key, true, GATE, baseline.mode);
        assert_eq!(trial.evidence(), Evidence::AcknowledgedOnly);
        assert_eq!(trial.mirror_proposal(), Some((setting,target.to_string())));
        assert_eq!(trial.independently_confirmed(), None);
        assert_eq!(trial.plan().expected(), expected);
        trial.observe_independent(key, IndependentCapture::from_trusted_fixture(key, expected));
        assert_eq!(trial.evidence(), Evidence::VerifiedOffline);
        assert_eq!(trial.independently_confirmed(), Some(confirmed));
        baseline = confirmed;
    }
}

#[test]
fn readback_partial_echo_wrong_target_stale_rejection_and_suspension() {
    use Evidence::*;
    let fresh = || Trial::begin(KEY, GATE, BASE, BASE.mode, Field::Mode, 2).unwrap();
    let mut trial = fresh();
    let expected = trial.plan().expected();
    trial.observe_independent(KEY, IndependentCapture::from_trusted_fixture(KEY, expected));
    assert_eq!(trial.evidence(), Pending);
    trial.acknowledge(KEY, KEY, true, GATE, BASE.mode);
    let echo = json!({"atmosphere_light_switcher_pm2":" 2 ", "atmosphere_light_illumination":9,
                      "atmosphere_light_color_temp":true, "atmosphere_light_color_value":"3"});
    trial.observe_mirror(KEY, MirrorReadback::decode(KEY, echo.as_object().unwrap()));
    assert_eq!(trial.evidence(), AcknowledgedOnly);
    trial.observe_independent(KEY, IndependentCapture::from_trusted_fixture(KEY, Settings { color_value:None, ..expected }));
    assert_eq!(trial.evidence(), Unavailable);
    trial.observe_independent(KEY, IndependentCapture::from_trusted_fixture(KEY, Settings { color_value:Some(4), ..expected }));
    assert_eq!(trial.evidence(), Mismatch);
    assert_eq!(trial.independently_confirmed(), None);
    trial.observe_independent(KEY, IndependentCapture::from_trusted_fixture(KEY, expected));
    assert_eq!(trial.evidence(), VerifiedOffline);
    for other in [RequestKey { session:2, ..KEY }, RequestKey { revision:2, ..KEY }] {
        let mut stale = trial.clone();
        stale.observe_independent(KEY, IndependentCapture::from_trusted_fixture(other, expected));
        assert_eq!(stale.evidence(), Stale);
        assert_eq!(stale.independently_confirmed(), None);
        assert_eq!(stale.mirror_proposal(), None);
    }
    let mut rejected = fresh();
    rejected.acknowledge(KEY, KEY, false, GATE, BASE.mode);
    rejected.observe_independent(KEY, IndependentCapture::from_trusted_fixture(KEY, expected));
    assert_eq!(rejected.evidence(), Rejected);
    assert_eq!(rejected.mirror_proposal(), None);
    for (gate, mode) in [(GATE, Some(2)), (Gate { preset_busy:true, ..GATE }, BASE.mode)] {
        let mut suspended = Trial::begin(KEY, GATE, BASE, BASE.mode, Field::Illumination, 3).unwrap();
        suspended.acknowledge(KEY, KEY, true, gate, mode);
        assert_eq!(suspended.evidence(), Suspended);
        assert_eq!(suspended.mirror_proposal(), None);
        assert_eq!(suspended.acknowledged(), None);
    }
    let mut off = Trial::begin(KEY, GATE, BASE, BASE.mode, Field::Mode, 4).unwrap();
    off.acknowledge(KEY, KEY, true, GATE, BASE.mode);
    off.observe_independent(KEY, IndependentCapture::from_trusted_fixture(KEY, Settings {mode:Some(4), ..Settings::default()}));
    assert_eq!(off.evidence(), VerifiedOffline);
}

#[test]
fn nominal_echo_and_capture_do_not_relabel_or_rebind() {
    let revision = RequestKey { revision: 2, ..KEY };
    let fresh = || {
        let mut trial = Trial::begin(revision, GATE, BASE, BASE.mode, Field::Mode, 2).unwrap();
        trial.acknowledge(revision, revision, true, GATE, BASE.mode);
        trial
    };
    let exact = json!({"atmosphere_light_switcher_pm2":"2", "atmosphere_light_illumination":9,
                       "atmosphere_light_color_value":"3"});
    let matched = MirrorReadback::decode(revision, exact.as_object().unwrap());
    let mut trial = fresh();
    let capture = IndependentCapture::from_trusted_fixture(revision, trial.plan().expected());
    trial.observe_mirror(revision, matched);
    assert_eq!(trial.evidence(), Evidence::AcknowledgedOnly);
    assert_eq!(trial.independently_confirmed(), None);
    for foreign in [KEY, RequestKey { session: 2, ..revision }] {
        let mut trial = fresh();
        trial.observe_mirror(revision, MirrorReadback::decode(foreign, exact.as_object().unwrap()));
        trial.observe_independent(revision, capture);
        assert_eq!(trial.evidence(), Evidence::Stale);
        assert_eq!(trial.independently_confirmed(), None);
        assert_eq!(trial.mirror_proposal(), None);
        assert!(trial.acknowledged().is_some()); // forensic, not current
        let mut trial = fresh();
        trial.observe_independent(foreign, capture);
        assert_eq!(trial.evidence(), Evidence::Stale);
        assert_eq!(trial.independently_confirmed(), None);
    }
}
