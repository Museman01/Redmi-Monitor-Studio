use std::{fs, process::Command};
use serde_json::{json, Value};

fn cmd() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_redmi-wire-core"));
    cmd.env("PATH", "").arg("brightness-curve");
    cmd
}

#[test]
fn shows_default_and_saved_at_five_points_without_editing_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("curves.json");
    let original = br#"{"displays":{"selected":{"sdr":[{"internalBrightness":0.5,"backlight":40}]},"untouched":{"hdr":[]}}}"#;
    fs::write(&file, original).unwrap();
    let out = cmd().arg("--file").arg(&file)
        .args(["--display", "selected", "--bucket", "sdr", "show"]).output().unwrap();
    assert!(out.status.success(), "{:?}", out.stderr);
    assert!(out.stderr.is_empty());
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result, json!({
        "bucket":"sdr", "saved_sample_count":1, "comparison":[
            {"internal_percent":0,"default":5,"saved":5},
            {"internal_percent":25,"default":18,"saved":18},
            {"internal_percent":50,"default":42,"saved":40},
            {"internal_percent":75,"default":72,"saved":72},
            {"internal_percent":100,"default":100,"saved":100}
        ]
    }));
    assert_eq!(fs::read(&file).unwrap(), original);
}

#[test]
fn invalid_store_fails_without_disclosing_path_display_or_data() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("private-name.json");
    let invalid = [
        r#"{"displays":{"identifier":{"hdr":[],"hdr":[]}}}"#,
        r#"{"displays":{"identifier":{"hdr":[{"internalBrightness":0,"backlight":12,"extra":3}]}}}"#,
        r#"{"displays":{"identifier":{"hdr":[],"unexpected":[]}}}"#,
        r#"{"displays":{"identifier":{"hdr":[]}},"outside":0}"#,
    ];
    for source in invalid {
        fs::write(&file, source).unwrap();
        let out = cmd().arg("--file").arg(&file)
            .args(["--display", "identifier", "--bucket", "hdr", "show"]).output().unwrap();
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
        assert_eq!(String::from_utf8_lossy(&out.stderr).trim(),
                   "Could not process the selected local curve. No existing file was changed.");
        assert_eq!(fs::read_to_string(&file).unwrap(), source);
    }
}
