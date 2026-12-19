use redmi_wire_core::agent_apk::PINNED_SIZE_BYTES;
use std::{fs, process::Command};

fn cmd() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_redmi-wire-core"));
    c.env("PATH", "").arg("verify-agent-apk");
    c
}
#[test]
fn synthetic_apks_reject_without_changing_the_original() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("private-name.apk");
    for size in [PINNED_SIZE_BYTES - 1, PINNED_SIZE_BYTES, PINNED_SIZE_BYTES + 1] {
        let b = vec![7; size];
        fs::write(&path, &b).unwrap();
        let r = cmd().arg("--file").arg(&path).output().unwrap();
        assert_eq!(r.status.code(), Some(2));
        assert!(r.stdout.is_empty());
        assert_eq!(String::from_utf8_lossy(&r.stderr).trim(),
            "The selected file is not a stable regular file matching the Agent v2.0 size and SHA-256 pin.");
        assert_eq!(fs::read(&path).unwrap(), b);
    }
}
#[test]
fn missing_source_or_override_cannot_fall_through_to_adb() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("private-name.apk");
    let r = cmd().arg("--file").arg(&path).output().unwrap();
    assert_eq!(r.status.code(), Some(2));
    assert!(r.stdout.is_empty());
    assert_eq!(String::from_utf8_lossy(&r.stderr).trim(), "Could not read the selected local Agent APK.");
    let r = cmd().arg("--file").arg(&path).args(["--sha256", "guess"]).output().unwrap();
    assert_eq!(r.status.code(), Some(2));
    assert!(r.stdout.is_empty());
    assert!(String::from_utf8_lossy(&r.stderr).contains("redmi-wire-core verify-agent-apk"));
    assert!(!String::from_utf8_lossy(&r.stderr).contains("ADB:"));
}
