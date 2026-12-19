use redmi_wire_core::agent_audio::{inspect_audio, parse_basic, parse_sound_effect, BodyError};
use serde_json::{json, Value};

#[test]
fn pinned_python_audio_refresh_matches() {
    // Generated without sockets by the pinned Python refresher and the pinned
    // AgentClient.read_sound_effect method with a synthetic request result.
    let fixtures: Vec<Value> = serde_json::from_str(include_str!("fixtures/agent_audio_oracle.json")).unwrap();
    for row in fixtures {
        let body = |key: &str| {
            (!row[key].is_null()).then(|| serde_json::to_vec(&row[key]).unwrap())
        };
        let state = body("state");
        let sound = body("sound");
        let rust = inspect_audio(
            Some(&row["caps"]),
            state.as_deref(),
            sound.as_deref(),
        );
        assert_eq!(json!(rust.page_values()), row["page_values"], "fixture {}", row["name"]);
        let sound_status = match row["name"].as_str().unwrap() {
            "legacy_complete" | "integer_cap_complete" | "non_object_caps_legacy"
            | "basic_missing_sound_complete" | "open_ids" => "complete",
            "explicit_cap_missing" | "float_cap_not_advertised" | "false_cap_not_advertised"
                => "not_advertised",
            "incomplete" => "incomplete",
            _ => "unavailable",
        };
        assert_eq!(
            json!(rust),
            json!({"values": row["values"], "unavailable": row["unavailable"],
                   "sound_effect_status": sound_status}),
            "fixture {}", row["name"]
        );
    }
}

#[test]
fn unsupported_sound_cannot_publish_and_malformed_basic_does_not_hide_status() {
    let caps = json!({"soundEffect": false});
    let report = json!(inspect_audio(Some(&caps), Some(b"[]"), Some(b"invalid json")));
    assert_eq!(report, json!({
        "values": {},
        "unavailable": ["device_state", "sound_effect_not_advertised"],
        "sound_effect_status": "not_advertised"
    }));
}

#[test]
fn strict_input_is_shared_but_not_the_ble_response_envelope() {
    assert_eq!(parse_basic(b"[]"), Err(BodyError::ExpectedObject));
    for bad in [
        br#"{"muted":true,"muted":false}"#.as_slice(),
        br#"{"extra":{"v":1,"v":2}}"#,
        br#"{"extra":NaN}"#,
        br#"{"volume":100}null"#,
        b"{\"a\":\"\xff\"}",
    ] {
        assert_eq!(parse_basic(bad), Err(BodyError::Json));
        assert_eq!(parse_sound_effect(bad), Err(BodyError::Json));
    }
    let valid_padding = format!("{{\"note\":\"{}\"}}", "x".repeat(1024 * 1024 - 11));
    assert!(parse_basic(valid_padding.as_bytes()).is_ok());
    let too_large = valid_padding + " ";
    assert_eq!(parse_basic(too_large.as_bytes()), Err(BodyError::TooLong));
}

#[test]
fn pinned_python_raw_integer_and_decimal_tokens_match_losslessly() {
    let fixtures: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/agent_audio_raw_oracle.json")).unwrap();
    let caps = json!({"soundEffect": true});
    for row in fixtures {
        let name = row["name"].as_str().unwrap();
        let report = inspect_audio(
            Some(&caps),
            Some(row["state"].as_str().unwrap().as_bytes()),
            Some(row["sound"].as_str().unwrap().as_bytes()),
        );
        // Compare exact serialized integers, not a float-coercing Value.
        assert_eq!(
            serde_json::to_string(&report.values).unwrap(),
            row["values_json"].as_str().unwrap(),
            "refresh fixture {name}"
        );
        assert_eq!(
            serde_json::to_string(&report.page_values()).unwrap(),
            row["page_values_json"].as_str().unwrap(),
            "page fixture {name}"
        );
        assert_eq!(json!(report.unavailable), row["unavailable"], "{name}");
        let status = match name {
            "decimal_negative_zero" | "exponent_integer_looking" => "unavailable",
            "oversized_dap_and_eq_remain_partial" => "incomplete",
            _ => "complete",
        };
        assert_eq!(json!(report.sound_effect_status), status, "{name}");
        assert_eq!(
            serde_json::to_string(&report).unwrap(),
            format!(
                r#"{{"values":{},"unavailable":{},"sound_effect_status":"{status}"}}"#,
                row["values_json"].as_str().unwrap(),
                row["unavailable"],
            ),
            "complete serialized report {name}"
        );
    }
}

#[test]
fn lexical_validation_does_not_hide_bad_tokens_or_nested_duplicate_keys() {
    for bad in [
        br#"{"volume":01}"#.as_slice(),
        br#"{"volume":-01}"#,
        br#"{"volume":1-2}"#,
        br#"{"volume":1e+}"#,
        br#"{"volume":1.}"#,
        br#"{"volume":1e9 2}"#,
        br#"{"volume":+1}"#,
        br#"[{"ext":1,"ext":2}]"#,
        br#"{"ext":[{"0":1e999,"\u0030":18446744073709551616}]}"#,
        br#"{"ext":{"foo-1":"quoted\"1e9","foo-1":-9223372036854775809}}"#,
    ] {
        assert_eq!(parse_basic(bad), Err(BodyError::Json), "{bad:?}");
        assert_eq!(parse_sound_effect(bad), Err(BodyError::Json), "{bad:?}");
    }
}
