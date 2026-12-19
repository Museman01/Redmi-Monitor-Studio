use redmi_wire_core::preferences_policy::*;
use serde_json::{json, Value};

fn fixture() -> Value {
    json!({
        "device_id": "fixture-A",
        "generation": 5,
        "restore_on_connect": true,
        "brightness_follow_active": false,
        "profile_owns_backlight": false,
        "volume_set_may_unmute": true,
        "attached": {
            "device_id": "fixture-A",
            "generation": 5,
            "connected": true,
            "attached": true,
            "state": {
                "backlight": {"known": 10},
                "volume": {"known": 22},
                "muted": {"known": false},
            }
        },
        "saved": {"device_id": "fixture-A", "backlight": 100, "volume": 0, "muted": false}
    })
}

fn preview(fixture: Value) -> Result<RestorePreview, RestoreError> {
    RestoreFixture::from_json(&serde_json::to_vec(&fixture).unwrap())?.preview()
}

#[test]
fn allowlist_is_typed_and_defaulted_without_copying_unknown_keys() {
    let input = json!({
        APPEARANCE_KEY: "dark", CLOSE_KEY: "quitApp",
        RESTORE_KEY: false, LOGIN_DESIRED_KEY: false,
        "unrelated": ["fixture", 1],
    });
    let prefs = AppPreferences::from_values(input.as_object().unwrap());
    assert_eq!(prefs.appearance, Appearance::Dark);
    assert_eq!(prefs.close_behavior, CloseBehavior::QuitApp);
    assert!(!prefs.restore_on_connect);
    assert_eq!(prefs.autostart_desired, Some(false));
    assert_eq!(AppPreferences::from_values(&prefs.allowed_values()), prefs);
    assert_eq!(prefs.allowed_values().len(), 4);
    assert!(!prefs.allowed_values().contains_key("unrelated"));

    let invalid = json!({
        APPEARANCE_KEY: "Dark", CLOSE_KEY: "hide", RESTORE_KEY: 0, LOGIN_DESIRED_KEY: "false",
    });
    let prefs = AppPreferences::from_values(invalid.as_object().unwrap());
    assert_eq!(prefs, AppPreferences::default());
    assert!(!prefs.allowed_values().contains_key(LOGIN_DESIRED_KEY));
    assert_eq!(prefs.allowed_values().len(), 3);
}

#[test]
fn same_scope_only_and_fresh_attachment_required() {
    use RestorePreview::*;
    for (path, value, expected) in [
        ("/attached/device_id", json!("different"), Err(RestoreError::WrongDevice)),
        ("/saved/device_id", json!("different"), Err(RestoreError::WrongDevice)),
        ("/attached/generation", json!(4), Err(RestoreError::StaleSnapshot)),
        ("/attached/generation", json!(6), Err(RestoreError::StaleSnapshot)),
        ("/attached/attached", json!(false), Ok(NotAttached)),
        ("/attached/connected", json!(false), Ok(Disconnected)),
        ("/restore_on_connect", json!(false), Ok(Disabled)),
        ("/saved", Value::Null, Ok(NoSavedState)),
        ("/saved", json!({"device_id": "fixture-A"}), Ok(NoSavedState)),
    ] {
        let mut data = fixture();
        *data.pointer_mut(path).unwrap() = value;
        assert_eq!(preview(data), expected, "{path}");
    }

    let data = serde_json::to_vec(&fixture()).unwrap();
    let mut typed = RestoreFixture::from_json(&data).unwrap();
    typed.attached.generation -= 1;
    typed.restore_on_connect = false;
    assert_eq!(typed.preview(), Err(RestoreError::StaleSnapshot));
}

#[test]
fn only_known_unequal_values_can_be_targets_and_follow_takes_precedence() {
    use FieldDecision::*;
    use RestorePreview::Fields;
    let mut data = fixture();
    assert_eq!(preview(data.clone()), Ok(Fields {
        backlight: Target(100), volume: Target(0), mute: Unchanged,
    }));
    data["brightness_follow_active"] = json!(true);
    data["profile_owns_backlight"] = json!(true);
    assert_eq!(preview(data.clone()), Ok(Fields {
        backlight: FollowOwns, volume: Target(0), mute: Unchanged,
    }));
    data["brightness_follow_active"] = json!(false);
    assert_eq!(preview(data.clone()), Ok(Fields {
        backlight: ProfileOwns, volume: Target(0), mute: Unchanged,
    }));
    data["attached"]["state"] = json!({"volume": "unavailable"});
    assert_eq!(preview(data), Ok(Fields { backlight: Unknown, volume: Unavailable, mute: Unknown }));
}

#[test]
fn guard_implicit_unmute_without_blocking_independent_mute_or_backlight() {
    use FieldDecision::*;
    use RestorePreview::Fields;
    let mut data = fixture();
    data["saved"]["muted"] = json!(true);
    assert_eq!(preview(data.clone()), Ok(Fields {
        backlight: Target(100), volume: MuteSafety, mute: Target(true),
    }));
    data["volume_set_may_unmute"] = json!(false);
    assert_eq!(preview(data.clone()), Ok(Fields {
        backlight: Target(100), volume: Target(0), mute: Target(true),
    }));
    data["volume_set_may_unmute"] = json!(true);
    data["saved"]["muted"] = Value::Null;
    data["attached"]["state"]["muted"] = json!({"known": true});
    assert_eq!(preview(data.clone()), Ok(Fields {
        backlight: Target(100), volume: MuteSafety, mute: NoSavedValue,
    }));
    data["saved"]["muted"] = json!(false);
    assert_eq!(preview(data.clone()), Ok(Fields {
        backlight: Target(100), volume: Target(0), mute: Target(false),
    }));
    data["attached"]["state"]["muted"] = json!("unavailable");
    assert_eq!(preview(data), Ok(Fields {
        backlight: Target(100), volume: MuteSafety, mute: Unavailable,
    }));
}

#[test]
fn rejects_malformed_and_out_of_domain_data_entirely() {
    for (path, value) in [
        ("/device_id", json!("")),
        ("/device_id", json!(" fixture-A")),
        ("/device_id", json!("fixture\nA")),
        ("/device_id", json!("a".repeat(129))),
        ("/generation", json!(0)),
        ("/generation", json!(-1)),
        ("/generation", json!(5.0)),
        ("/generation", json!("5")),
        ("/restore_on_connect", json!("true")),
        ("/saved/backlight", json!(0)),
        ("/saved/backlight", json!(101)),
        ("/saved/volume", json!(-1)),
        ("/saved/volume", json!(101)),
        ("/saved/muted", json!(0)),
        ("/attached/state/backlight", json!({"known": 0})),
        ("/attached/state/backlight", json!(5)),
        ("/attached/state/volume", json!({"known": 101})),
        ("/attached/state/muted", json!(null)),
    ] {
        let mut data = fixture();
        *data.pointer_mut(path).unwrap() = value;
        assert_eq!(preview(data), Err(RestoreError::Malformed), "{path}");
    }
    let mut data = fixture();
    data["saved"]["extra"] = json!(0);
    assert_eq!(preview(data), Err(RestoreError::Malformed));

    let raw = fixture().to_string();
    let duplicate = raw.replacen(r#""generation":5"#, r#""generation":5,"generation":5"#, 1);
    for bytes in [b"" as &[u8], b"{}", b"[]", b"null", b"\xff", duplicate.as_bytes()] {
        assert!(matches!(RestoreFixture::from_json(bytes), Err(RestoreError::Malformed)));
    }
    let mut bytes = raw.into_bytes();
    bytes.resize(64 * 1024, b' ');
    assert!(RestoreFixture::from_json(&bytes).is_ok());
    bytes.push(b' ');
    assert!(matches!(RestoreFixture::from_json(&bytes), Err(RestoreError::Malformed)));
}

#[test]
fn fixture_and_all_nested_schema_objects_reject_positional_arrays() {
    use RestoreError::Malformed;
    let base = fixture();
    let root_tuple = json!([
        "fixture-A", 5, true, false, false, true, base["attached"], base["saved"]
    ]);
    assert_eq!(preview(root_tuple), Err(Malformed));
    for (path, tuple) in [
        ("/attached", json!(["fixture-A", 5, true, true, base["attached"]["state"]])),
        ("/attached/state", json!([{"known": 10}, {"known": 22}, {"known": false}])),
        ("/saved", json!(["fixture-A", 100, 0, false])),
    ] {
        let mut modified = base.clone();
        *modified.pointer_mut(path).unwrap() = tuple;
        assert_eq!(preview(modified), Err(Malformed), "{path}");
    }
    for (path, invalid_shape) in [
        ("/attached", json!(null)),
        ("/attached/state", json!("unavailable")),
        ("/attached/state", json!(null)),
        ("/attached/state/volume", json!(["known", 22])),
        ("/saved", json!(false)),
        ("/saved", json!("fixture-A")),
    ] {
        let mut modified = base.clone();
        *modified.pointer_mut(path).unwrap() = invalid_shape;
        assert_eq!(preview(modified), Err(Malformed), "{path}");
    }
}

#[test]
fn public_serde_trait_impls_cannot_bypass_object_shape() {
    let mut data = fixture();
    data["attached"]["state"] = json!(["unknown", "unknown", "unknown"]);
    assert!(serde_json::from_str::<RestoreFixture>(&data.to_string()).is_err());
    assert!(serde_json::from_str::<RestoreFixture>("[]").is_err());
    assert!(serde_json::from_str::<AttachedSnapshot>(
        r#"["fixture-A",5,true,true,{}]"#
    ).is_err());
    assert!(serde_json::from_str::<ObservedState>(
        r#"["unknown","unknown","unknown"]"#
    ).is_err());
    assert!(serde_json::from_str::<SavedState>(
        r#"["fixture-A",100,0,false]"#
    ).is_err());
    let fixture = serde_json::from_str::<RestoreFixture>(&fixture().to_string()).unwrap();
    assert!(fixture.preview().is_ok());
}

#[test]
fn duplicate_keys_in_every_schema_object_and_trailing_data_fail_closed() {
    let raw = fixture().to_string();
    assert!(RestoreFixture::from_json(raw.as_bytes()).is_ok());
    // Each needle is unique to the schema node under test. Escape spellings
    // test duplicates after key decoding, including a first saved value null.
    for (needle, replacement) in [
        (r#""restore_on_connect":true"#, r#""restore_on_connect":true,"restore_on_connec\u0074":false"#),
        (r#""connected":true"#, r#""connecte\u0064":true,"connected":false"#),
        (r#""backlight":{"known":10}"#, r#""backlight":{"known":10},"backligh\u0074":"unknown""#),
        (r#""volume":0"#, r#""volume":null,"volum\u0065":0"#),
        (r#""known":10"#, r#""known":10,"know\u006e":11"#),
    ] {
        assert_eq!(raw.matches(needle).count(), 1, "{needle}");
        let modified = raw.replacen(needle, replacement, 1);
        assert!(matches!(RestoreFixture::from_json(modified.as_bytes()), Err(RestoreError::Malformed)), "{needle}");
    }
    for tail in ["{}", "null", " arbitrary"] {
        let modified = format!("{raw}{tail}");
        assert!(matches!(RestoreFixture::from_json(modified.as_bytes()), Err(RestoreError::Malformed)));
    }
    // A single escaped key still denotes the schema key, not an unknown alias.
    let valid = raw.replace(r#""connected":true"#, r#""connecte\u0064":true"#);
    let decoded = RestoreFixture::from_json(valid.as_bytes()).unwrap();
    assert_eq!(decoded.preview(), preview(fixture()));
}
