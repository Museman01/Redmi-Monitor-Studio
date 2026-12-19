use serde_json::{json, Value};
use std::{fs, path::Path, process::{Command, Output}};

const DAY: &str = "2028-02-29";
const BEFORE: &str = include_str!("fixtures/saved_rule_day/before.json");
const AFTER: &str = include_str!("fixtures/saved_rule_day/after.json");

fn library(fixture: &str) -> Value {
    let mut library: Value = serde_json::from_str(fixture).unwrap();
    library["applicationIncomplete"] = json!(true);
    library["activeProfileID"] = json!("p-late");
    library["session"] = json!({"ruleID":"stale","appliedTargetID":"stale","startedAt":0});
    for profile in library["profiles"].as_array_mut().unwrap() {
        profile["updatedAt"] = json!(0);
        profile["settings"] = json!({
            "pictureMode":0,"lightSensor":false,"brightness":50,"contrast":50,
            "saturation":50,"hue":50,"sharpness":50,"colorTemp":0,"localDimming":0,
            "dynamicDefinition":0,"responseTime":1,"colorSpace":0
        });
    }
    library
}

fn cli(directory: &Path, subcommand: bool) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_redmi-wire-core"));
    command.current_dir(directory).env("PATH", directory);
    if subcommand {
        command.arg("rule-day");
    }
    command
}

fn rejected(output: Output) -> String {
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(!error.is_empty());
    assert!(!error.contains("PRIVATE"), "{error}");
    assert!(!error.contains("ADB"), "{error}");
    error
}

#[test]
fn binary_matches_python_modes_without_modifying_inputs() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let before = library(BEFORE).to_string();
    let after = library(AFTER).to_string();
    fs::write(dir.join("saved A.json"), &before).unwrap();
    fs::write(dir.join("saved B.json"), &after).unwrap();
    for (extra, expected) in [
        (&[][..], include_bytes!("fixtures/saved_rule_day/plan.json").as_slice()),
        (&["--compare=saved B.json"][..], include_bytes!("fixtures/saved_rule_day/compare.json").as_slice()),
        (&["--assume-starting-profile", "p-night"][..], include_bytes!("fixtures/saved_rule_day/transition.json").as_slice()),
    ] {
        let output = cli(dir, true).args(["--file=saved A.json", "--day", DAY])
            .args(extra).output().unwrap();
        assert!(output.status.success(), "{:?}", output.stderr);
        assert!(output.stderr.is_empty());
        assert_eq!(output.stdout, expected);
    }
    assert_eq!(fs::read_to_string(dir.join("saved A.json")).unwrap(), before);
    assert_eq!(fs::read_to_string(dir.join("saved B.json")).unwrap(), after);
    assert_eq!(fs::read_dir(dir).unwrap().count(), 2);
    for subcommand in [false, true] {
        let output = cli(dir, subcommand).arg("--help").output().unwrap();
        assert!(output.status.success());
        assert!(String::from_utf8(output.stdout).unwrap().contains("rule-day"));
    }
}

#[test]
fn redacted_failures_cover_arguments_schema_and_file_limits() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let valid = library(BEFORE);
    fs::write(dir.join("valid.json"), valid.to_string()).unwrap();
    let mut malformed = valid.clone();
    malformed["session"]["startedAt"] = json!("PRIVATE_VALUE");
    fs::write(dir.join("PRIVATE.json"), malformed.to_string()).unwrap();
    fs::write(dir.join("duplicate.json"), br#"{"PRIVATE_KEY":0,"PRIVATE_KEY":1}"#).unwrap();
    fs::write(dir.join("oversized.json"), vec![b' '; 1024 * 1024 + 1]).unwrap();
    for file in [
        "PRIVATE.json", "duplicate.json", "oversized.json", "PRIVATE_missing.json",
        "https://PRIVATE.example/input", "\\\\PRIVATE\\share", ".",
    ] {
        let result = cli(dir, true).args(["--file", file, "--day", DAY]).output().unwrap();
        rejected(result);
    }
    for (day, extra) in [
        (DAY, &["--compare", "valid.json", "--assume-starting-profile", "p-night"][..]),
        (DAY, &["--assume-starting-profile", "PRIVATE_unknown"][..]),
        (DAY, &["--compare", "PRIVATE.json"][..]),
        (DAY, &["--file=PRIVATE_duplicate"][..]),
        ("20280229", &[][..]),
        ("2027-02-29", &[][..]),
    ] {
        rejected(cli(dir, true).args(["--file", "valid.json", "--day", day])
                .args(extra).output().unwrap());
    }
    assert_eq!(fs::read_dir(dir).unwrap().count(), 4);
}

#[test]
fn rejects_report_overflow_without_exposing_any_partial_report() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut input = library(BEFORE);
    input["profiles"][0]["name"] = json!("PRIVATE".repeat(45_000));
    fs::write(dir.join("overflow.json"), input.to_string()).unwrap();
    let error = rejected(cli(dir, true).args(["--file", "overflow.json", "--day", DAY])
                         .output().unwrap());
    assert!(error.contains("256 KiB"), "{error}");
}

#[cfg(unix)]
#[test]
fn rejects_a_leaf_symlink() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("valid.json"), library(BEFORE).to_string()).unwrap();
    std::os::unix::fs::symlink("valid.json", dir.join("PRIVATE_link")).unwrap();
    rejected(cli(dir, true).args(["--file", "PRIVATE_link", "--day", DAY]).output().unwrap());
}
