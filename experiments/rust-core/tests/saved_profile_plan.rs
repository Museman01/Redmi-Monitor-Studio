use redmi_wire_core::{
    picture::DynamicRange::{Hdr, Sdr},
    saved_profile_library::{decode, SavedProfileLibrary},
    saved_profile_plan::{explain, explain_saved, PlanError},
    Source,
};
use serde_json::{json, Value};

fn docs() -> Value {
    let baseline = json!({
        "pictureMode": 0, "lightSensor": false, "backlight": 1, "brightness": 78,
        "contrast": 20, "saturation": 30, "hue": 40, "sharpness": 50,
        "colorTemp": 1, "localDimming": 1, "dynamicDefinition": 1,
        "responseTime": 2, "colorSpace": 0, "freesync": false,
        "rgbGains": {"red": 1024, "green": 1024, "blue": 1024, "note": "baseline metadata"},
        "unrecognized": "baseline extension"
    });
    let mut target = baseline.clone();
    for (key, value) in json!({
        "pictureMode": 12, "lightSensor": true, "backlight": 2, "brightness": 0,
        "colorTemp": 3, "hdrToneMapping": 2, "gammaOffset": -4, "hdmiRgbRange": 0,
        "rgbGains": {"red": 524, "green": 1024, "blue": 1524, "note": "target metadata"}
    }).as_object().unwrap() {
        target[key] = value.clone();
    }
    json!({
        "profiles": [
            {"id": "left", "name": "baseline fixture", "updatedAt": 0, "settings": baseline},
            {"id": "right", "name": "target fixture", "updatedAt": 0, "settings": target}
        ],
        "rules": [],
        "applicationIncomplete": false
    })
}
fn library(raw: &Value) -> SavedProfileLibrary {
    decode(&serde_json::to_vec(raw).unwrap()).unwrap()
}

#[test]
fn compares_only_ordered_applicable_saved_values() {
    let doc = library(&docs());
    let report = explain_saved(&doc, "right", Some("left"), Source::Hdmi1, Hdr, false).unwrap();
    let data = serde_json::to_value(report).unwrap();
    assert_eq!(data["simulation_only"], true);
    assert_eq!(data["hardware_verified"], false);
    assert_eq!(data["assumed_source"], "hdmi1");
    assert_eq!(data["assumed_signal"], "hdr");
    assert_eq!(data["saved_mode_signal_family"], "hdr");
    assert_eq!(data["baseline_saved_mode_signal_family"], "sdr");
    assert_eq!(data["profile_matches_assumed_signal"], true);
    assert_eq!(data["comparison_basis"], "saved_values_only_not_a_write_filter");
    assert_eq!(data["ordered_fields"], json!([
        "freesync", "pictureMode", "lightSensor", "brightness", "contrast", "saturation", "hue",
        "sharpness", "colorTemp", "rgbGains", "gammaOffset", "hdmiRgbRange", "localDimming",
        "hdrToneMapping", "dynamicDefinition", "responseTime", "colorSpace"
    ]));
    assert_eq!(data["skipped_fields"], json!(["backlight"]));
    let rows = data["field_comparisons"].as_array().unwrap();
    assert_eq!(
        rows.iter().map(|row| row["field"].clone()).collect::<Vec<_>>(),
        *data["ordered_fields"].as_array().unwrap()
    );
    let row = |field| rows.iter().find(|row| row["field"] == field).unwrap();
    assert_eq!(row("brightness"), &json!({
        "field":"brightness", "status":"changed", "saved_baseline":78, "saved_target":0
    }));
    assert_eq!(row("freesync"), &json!({
        "field":"freesync", "status":"unchanged", "saved_baseline":false, "saved_target":false
    }));
    assert_eq!(row("rgbGains"), &json!({
        "field":"rgbGains", "status":"baseline_not_applicable_or_unset",
        "saved_target":{"red":524, "green":1024, "blue":1524}
    }));
    assert_eq!(row("hdrToneMapping")["saved_target"], 2);
    assert_eq!(row("gammaOffset")["saved_target"], -4);
    for private in ["metadata", "fixture", "extension"] {
        assert!(!data.to_string().contains(private));
    }
}

#[test]
fn backlight_opt_in_kind_and_signal_mismatch() {
    let doc = library(&docs());
    let report = explain_saved(&doc, "right", Some("left"), Source::Dp, Hdr, true).unwrap();
    assert_eq!(report.ordered_fields[3], "backlight");
    assert!(report.skipped_fields.is_empty());
    let with_backlight = serde_json::to_value(report).unwrap();
    assert_eq!(with_backlight["field_comparisons"][3], json!({
        "field":"backlight", "status":"changed", "saved_baseline":1, "saved_target":2
    }));

    let report = explain_saved(&doc, "right", Some("left"), Source::UsbC, Sdr, true).unwrap();
    assert_eq!(report.assumed_source, "usb-c");
    assert!(!report.profile_matches_assumed_signal);
    assert!(report.ordered_fields.is_empty());
    assert!(report.skipped_fields.is_empty());
    assert!(report.comparison.unwrap().field_comparisons.is_empty());

    let report = explain_saved(&doc, "left", None, Source::Hdmi2, Sdr, false).unwrap();
    assert!(report.profile_matches_assumed_signal);
    assert_eq!(report.skipped_fields, ["backlight", "rgbGains", "hdrToneMapping"]);
    let data = serde_json::to_value(report).unwrap();
    for key in ["comparison_basis", "baseline_saved_mode_signal_family", "field_comparisons"] {
        assert!(!data.as_object().unwrap().contains_key(key));
    }
}

#[test]
fn explicit_optional_values_and_duplicate_selection() {
    let mut raw = docs();
    raw["profiles"][0]["settings"]["backlight"] = Value::Null;
    raw["profiles"][0]["settings"]["freesync"] = Value::Null;
    let mut doc = library(&raw);
    let report = explain_saved(&doc, "left", None, Source::Dp, Sdr, true).unwrap();
    assert_eq!(report.skipped_fields, ["freesync", "backlight", "rgbGains", "hdrToneMapping"]);

    doc.profiles.push(doc.profiles[0].clone());
    assert_eq!(explain_saved(&doc, "left", None, Source::Dp, Hdr, false),
               Err(PlanError::SelectExactlyOneTarget));
    assert_eq!(explain_saved(&doc, "right", Some("left"), Source::Dp, Sdr, false),
               Err(PlanError::SelectExactlyOneBaseline));
    assert_eq!(explain_saved(&doc, "right", Some("missing"), Source::Dp, Sdr, false),
               Err(PlanError::SelectExactlyOneBaseline));
    assert!(explain_saved(&doc, "right", None, Source::Dp, Hdr, false).is_ok());
}

#[test]
fn rejects_invalid_direct_memory_even_when_fields_would_not_be_reported() {
    let doc = library(&docs());
    let valid = &doc.profiles[0].settings;
    let mut invalid = valid.clone();
    invalid.backlight = Some(0);
    assert_eq!(explain(&invalid, None, Source::Dp, Hdr, false),
               Err(PlanError::InvalidField("backlight")));

    invalid = valid.clone();
    invalid.picture_mode = 25;
    assert_eq!(explain(valid, Some(&invalid), Source::Dp, Hdr, false),
               Err(PlanError::UnmappedPictureMode));

    invalid = valid.clone();
    invalid.picture_mode = 7;
    assert_eq!(explain(&invalid, None, Source::Dp, Sdr, false),
               Err(PlanError::InvalidField("hdrToneMapping")));

    invalid = valid.clone();
    invalid.color_temp = 3;
    invalid.rgb_gains = None;
    assert_eq!(explain(&invalid, None, Source::Dp, Sdr, false),
               Err(PlanError::InvalidField("rgbGains")));
}

#[test]
fn compares_raw_mode_not_an_aliased_device_value() {
    let mut raw = docs();
    raw["profiles"][0]["settings"]["pictureMode"] = json!(8);
    raw["profiles"][1]["settings"]["pictureMode"] = json!(7);
    let doc = library(&raw);
    let report = explain_saved(&doc, "right", Some("left"), Source::Dp, Hdr, false).unwrap();
    let rows = serde_json::to_value(report.comparison.unwrap().field_comparisons).unwrap();
    assert_eq!(rows[1], json!({
        "field":"pictureMode", "status":"changed", "saved_baseline":8, "saved_target":7
    }));
}
