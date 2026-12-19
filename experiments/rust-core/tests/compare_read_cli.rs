use std::{fs, process::Command};
const SNAPSHOT: &str = r#"{"format_version":1,"scope":"light","observed_at_utc":"2026-12-19T01:23:45Z","comparison":"unknown","fields":[{"field":"light_illumination","observed":7,"expected":null,"comparison":"unknown"}]}"#;

fn cli() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_redmi-wire-core"));
    cmd.env("PATH", "").arg("compare-read");
    cmd
}

#[test]
fn compares_files_without_modifying_them_or_claiming_physical_acceptance() {
    let dir = tempfile::tempdir().unwrap();
    let report = dir.path().join("snapshot.json");
    let expected = dir.path().join("manual.json");
    let mut report_bytes = vec![0xff, 0xfe];
    report_bytes.extend(SNAPSHOT.encode_utf16().flat_map(u16::to_le_bytes));
    let expected_bytes = br#"{"light_illumination":8}"#;
    fs::write(&report, &report_bytes).unwrap();
    fs::write(&expected, expected_bytes).unwrap();
    let out = cli().arg("--expected").arg(&expected).arg("--report").arg(&report).output().unwrap();
    assert!(out.status.success(), "{:?}", out.stderr);
    assert!(out.stderr.is_empty());
    let data: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(data, serde_json::json!({
        "scope":"light", "observed_at_utc":"2026-12-19T01:23:45Z",
        "comparison":"mismatch", "fields":[{"field":"light_illumination", "observed":7, "expected":8, "comparison":"mismatch"}],
        "physical_acceptance_verified":false, "provenance":"saved_file_and_operator_values_not_independently_verified"
    }));
    assert_eq!(fs::read(&report).unwrap(), report_bytes);
    assert_eq!(fs::read(&expected).unwrap(), expected_bytes);
}

#[test]
fn rejects_ambiguous_or_oversized_input_without_leaking_paths() {
    let dir = tempfile::tempdir().unwrap();
    let report = dir.path().join("snapshot.json");
    let expected = dir.path().join("private-path.json");
    fs::write(&report, SNAPSHOT).unwrap();
    for data in [br#"{"light_illumination":7,"light_illumination":8}"#.to_vec(), vec![b' '; 1024 * 1024 + 1]] {
        fs::write(&expected, data).unwrap();
        let out = cli().arg("--report").arg(&report).arg("--expected").arg(&expected).output().unwrap();
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
        assert_eq!(String::from_utf8(out.stderr).unwrap().trim(), "Could not compare the selected read snapshot and expected values.");
    }
    let out = cli().args(["--report", "--expected", "--report"]).arg(&report).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(!String::from_utf8_lossy(&out.stderr).contains("ADB:"));
}
