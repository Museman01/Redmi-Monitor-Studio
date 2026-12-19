use std::{fs, process::Command};
use serde_json::{json, Value};

fn command() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_redmi-wire-core"));
    cmd.env("PATH", "").arg("profile-plan");
    cmd
}

#[test]
fn compares_local_settings_without_writing_or_exposing_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("private-input.json");
    let base = json!({"pictureMode":0,"lightSensor":false,"backlight":25,"brightness":12,
        "contrast":20,"saturation":30,"hue":40,"sharpness":50,"colorTemp":1,
        "localDimming":1,"dynamicDefinition":1,"responseTime":2,"colorSpace":0});
    let mut target = base.clone();
    target["brightness"] = json!(22);
    let data = serde_json::to_vec(&json!({"profiles":[
        {"id":"a","name":"private-label","updatedAt":0,"settings":base},
        {"id":"b","name":"private-label","updatedAt":0,"settings":target}],
        "rules":[],"applicationIncomplete":false})).unwrap();
    fs::write(&p, &data).unwrap();
    let r = command().arg("--file").arg(&p).args(["--profile", "b", "--from-profile", "a",
        "--source", "dp", "--signal", "sdr"]).output().unwrap();
    assert!(r.status.success(), "{:?}", r.stderr);
    let out = String::from_utf8(r.stdout).unwrap();
    assert!(!out.contains("private-"));
    let report: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(report["simulation_only"], true);
    assert_eq!(report["hardware_verified"], false);
    assert_eq!(report["comparison_basis"], "saved_values_only_not_a_write_filter");
    assert!(report["field_comparisons"].as_array().unwrap().contains(&json!({
        "field":"brightness","status":"changed","saved_baseline":12,"saved_target":22
    })));
    assert_eq!(fs::read(&p).unwrap(), data);
}

#[test]
fn duplicate_schema_or_invalid_options_do_not_fall_through_to_a_device() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("private-input.json");
    let data = br#"{"profiles":[],"profiles":[],"rules":[],"applicationIncomplete":false}"#;
    fs::write(&p, data).unwrap();
    for args in [
        vec!["--profile", "private-id", "--source", "dp", "--signal", "sdr"],
        vec!["--adb", "private-id"]
    ] {
        let out = command().arg("--file").arg(&p).args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
        let s = String::from_utf8(out.stderr).unwrap();
        assert!(!s.contains("private-") && !s.contains("ADB:"));
    }
    assert_eq!(fs::read(&p).unwrap(), data);
}
