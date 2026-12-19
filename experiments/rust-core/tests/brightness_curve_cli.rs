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

const COPY_SOURCE: &str = r#"{"displays":{"selected":{"sdr":[{"internalBrightness":0.5,"backlight":60}],"hdr":[{"internalBrightness":0.2,"backlight":80},{"internalBrightness":0.5,"backlight":90},{"internalBrightness":0.8,"backlight":95}]},"untouched":{"sdr":[{"internalBrightness":1,"backlight":100}],"hdr":[]},"empty":{}}}"#;

fn with_source(file: &std::path::Path, bucket: &str) -> Command {
    let mut command = cmd();
    command.arg("--file").arg(file).args(["--display", "selected", "--bucket", bucket]);
    command
}

fn successful_report(out: std::process::Output) -> Value {
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(out.stderr.is_empty());
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn copy_commands_update_only_the_requested_bucket() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("curves.json");
    let reset = dir.path().join("reset.json");
    let updated = dir.path().join("updated.json");
    fs::write(&file, COPY_SOURCE).unwrap();

    let report = successful_report(with_source(&file, "sdr").arg("reset").arg(&reset).output().unwrap());
    assert_eq!(report, json!({
        "bucket": "sdr", "saved_sample_count": 1, "reset_copy_saved": true, "new_sample_count": 0,
        "default_curve": [
            {"internal_percent": 0, "default": 5}, {"internal_percent": 25, "default": 18},
            {"internal_percent": 50, "default": 42}, {"internal_percent": 75, "default": 72},
            {"internal_percent": 100, "default": 100}
        ]
    }));
    let mut expected: Value = serde_json::from_str(COPY_SOURCE).unwrap();
    expected["displays"]["selected"]["sdr"] = json!([]);
    assert_eq!(serde_json::from_slice::<Value>(&fs::read(&reset).unwrap()).unwrap(), expected);

    let report = successful_report(with_source(&file, "hdr").arg("add-sample").arg(&updated)
        .args(["--backlight=50", "--internal-percent", "51"]).output().unwrap());
    assert_eq!(report, json!({
        "bucket": "hdr", "saved_sample_count": 3, "sample_copy_saved": true, "new_sample_count": 3,
        "sample": {"internal_percent": 51.0, "before": 90, "after": 50}
    }));
    let mut expected: Value = serde_json::from_str(COPY_SOURCE).unwrap();
    expected["displays"]["selected"]["hdr"] = json!([
        {"internalBrightness": 0.2, "backlight": 50},
        {"internalBrightness": 0.51, "backlight": 50},
        {"internalBrightness": 0.8, "backlight": 95}
    ]);
    assert_eq!(serde_json::from_slice::<Value>(&fs::read(&updated).unwrap()).unwrap(), expected);
    assert_eq!(fs::read_to_string(&file).unwrap(), COPY_SOURCE);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
}

#[test]
fn copies_can_recover_an_unstable_existing_curve() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("curves.json");
    let reset = dir.path().join("reset.json");
    let updated = dir.path().join("updated.json");
    let raw = r#"{"displays":{"selected":{"sdr":[{"internalBrightness":0,"backlight":5},{"internalBrightness":5e-324,"backlight":6}]}}}"#;
    fs::write(&file, raw).unwrap();
    assert_eq!(with_source(&file, "sdr").arg("show").output().unwrap().status.code(), Some(2));
    let report = successful_report(with_source(&file, "sdr").arg("reset").arg(reset).output().unwrap());
    assert_eq!(report["new_sample_count"], 0);
    let report = successful_report(with_source(&file, "sdr").arg("add-sample").arg(updated)
        .args(["--internal-percent", "0", "--backlight", "10"]).output().unwrap());
    assert_eq!(report["sample"], json!({"internal_percent": 0.0, "before": null, "after": 10}));
    assert_eq!(fs::read_to_string(&file).unwrap(), raw);
}

#[test]
fn refuses_bad_paths_and_samples_without_writing() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("curves.json");
    let existing = dir.path().join("existing.json");
    let fresh = dir.path().join("fresh.json");
    fs::write(&file, COPY_SOURCE).unwrap();
    fs::write(&existing, "sentinel").unwrap();
    for destination in [&file, &existing, dir.path(), std::path::Path::new("https://offline.invalid/file")] {
        let out = with_source(&file, "sdr").arg("reset").arg(destination).output().unwrap();
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
    }
    for (position, value) in [("NaN", "50"), ("inf", "50"), ("-0.1", "50"), ("101", "50"),
        ("50", "0"), ("50", "101"), ("50", "5.0")] {
        let out = with_source(&file, "sdr").arg("add-sample").arg(&fresh)
            .args(["--internal-percent", position, "--backlight", value]).output().unwrap();
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
        assert!(!fresh.exists());
    }
    assert_eq!(fs::read_to_string(&file).unwrap(), COPY_SOURCE);
    assert_eq!(fs::read_to_string(&existing).unwrap(), "sentinel");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[cfg(unix)]
#[test]
fn refuses_live_and_dangling_destination_symlinks() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("source.json");
    fs::write(&file, COPY_SOURCE).unwrap();
    for target in [&file, &dir.path().join("missing.json")] {
        let link = dir.path().join("symlink.json");
        std::os::unix::fs::symlink(target, &link).unwrap();
        let out = with_source(&file, "sdr").arg("reset").arg(&link).output().unwrap();
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
        assert_eq!(fs::read_link(&link).unwrap(), *target);
        fs::remove_file(link).unwrap();
    }
    assert!(!dir.path().join("missing.json").exists());
    assert_eq!(fs::read_to_string(&file).unwrap(), COPY_SOURCE);
}

#[test]
fn simultaneous_writers_publish_only_one_complete_copy() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("curves.json");
    let destination = dir.path().join("destination.json");
    fs::write(&file, COPY_SOURCE).unwrap();
    let processes: Vec<_> = (50..58).map(|backlight| with_source(&file, "sdr")
        .arg("add-sample").arg(&destination)
        .args(["--internal-percent", "50", "--backlight"]).arg(backlight.to_string())
        .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped())
        .spawn().unwrap()).collect();
    let mut winners = Vec::new();
    for child in processes {
        let out = child.wait_with_output().unwrap();
        if out.status.success() {
            winners.push(successful_report(out));
        } else {
            assert_eq!(out.status.code(), Some(2));
            assert!(out.stdout.is_empty());
        }
    }
    assert_eq!(winners.len(), 1);
    let mut expected: Value = serde_json::from_str(COPY_SOURCE).unwrap();
    expected["displays"]["selected"]["sdr"] =
        json!([{"internalBrightness": 0.5, "backlight": winners[0]["sample"]["after"]}]);
    assert_eq!(serde_json::from_slice::<Value>(&fs::read(&destination).unwrap()).unwrap(), expected);
    assert_eq!(fs::read_to_string(&file).unwrap(), COPY_SOURCE);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn rejects_an_oversized_copy_before_creating_a_destination() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("curves.json");
    let target = dir.path().join("new.json");
    let (prefix, suffix) = (r#"{"displays":{"selected":{"sdr":[]},""#, r#"":{}}}"#);
    let raw = format!(
        "{prefix}{}{suffix}",
        "x".repeat(1024 * 1024 - prefix.len() - suffix.len())
    );
    fs::write(&file, &raw).unwrap();
    successful_report(with_source(&file, "sdr").arg("show").output().unwrap());
    let failed = with_source(&file, "sdr")
        .arg("add-sample").arg(&target)
        .args(["--internal-percent", "20", "--backlight", "35"]).output().unwrap();
    assert_eq!(failed.status.code(), Some(2));
    assert!(failed.stdout.is_empty());
    assert!(!target.exists());
    assert_eq!(fs::read_to_string(&file).unwrap(), raw);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}
