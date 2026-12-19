use std::{fs, path::Path, process::{Command, Output}};

const DEFAULTS: &str = "{\"autostart_intent\": null, \"close_behavior\": \"closeWindow\", \"restore_on_connect\": true, \"theme\": \"system\"}\n";

fn command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_redmi-wire-core"));
    command.arg("preferences");
    command
}

fn show(path: &Path) -> Output {
    command().arg("--path").arg(path).arg("show").output().unwrap()
}

fn assert_success(output: Output, expected: &str) {
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, expected.as_bytes());
    assert!(output.stderr.is_empty());
}

fn assert_rejected(output: Output) {
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty());
    let diagnostic = std::str::from_utf8(&output.stderr).unwrap();
    assert!(!diagnostic.contains("PRIVATE_SENTINEL"), "{output:?}");
    assert!(!diagnostic.contains("ADB"), "{output:?}");
}

#[test]
fn show_projects_only_four_fields_without_changing_file() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("PRIVATE_SENTINEL.json");
    let data = br#"{
        "gpro.ui.appearance": "dark",
        "gpro.ui.closeBehavior": "quitApp",
        "gpro.monitor.restoreOnConnect": false,
        "gpro.autostart.desired": true,
        "unrelated": {"ignored": "PRIVATE_SENTINEL"}
    }"#;
    fs::write(&path, data).unwrap();
    let before = fs::metadata(&path).unwrap().modified().unwrap();
    assert_success(show(&path), "{\"autostart_intent\": true, \"close_behavior\": \"quitApp\", \"restore_on_connect\": false, \"theme\": \"dark\"}\n");
    assert_eq!(fs::read(&path).unwrap(), data);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
    assert_eq!(tmp.path().read_dir().unwrap().count(), 1);
}

#[test]
fn show_uses_defaults_for_missing_and_wrong_type_values() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("missing.json");
    assert_success(show(&path), DEFAULTS);
    assert_eq!(tmp.path().read_dir().unwrap().count(), 0);
    for data in [
        "{}",
        r#"{"gpro.ui.appearance":"Dark","gpro.ui.closeBehavior":[], "gpro.monitor.restoreOnConnect":0, "gpro.autostart.desired":"false"}"#,
        r#"{"gpro.ui.appearance":null,"gpro.ui.closeBehavior":42, "gpro.monitor.restoreOnConnect":null, "gpro.autostart.desired":null}"#,
    ] {
        fs::write(&path, data).unwrap();
        assert_success(show(&path), DEFAULTS);
    }
    fs::write(&path, r#"{"gpro.ui.appearance":"light","gpro.autostart.desired":false}"#).unwrap();
    let equals = format!("--path={}", path.display());
    assert_success(
        command().args([&equals, "show"]).output().unwrap(),
        "{\"autostart_intent\": false, \"close_behavior\": \"closeWindow\", \"restore_on_connect\": true, \"theme\": \"light\"}\n",
    );
}

#[test]
fn malformed_non_object_nonfinite_and_size_fail_closed() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("PRIVATE_SENTINEL.json");
    for bytes in [
        &b""[..], b"[]", b"null", b"42",
        b"{\"PRIVATE_SENTINEL\":NaN}", b"{\"nested\":[Infinity]}",
        b"{\"nested\":1e999}", b"{} trailing PRIVATE_SENTINEL", b"\"\xff\"",
    ] {
        fs::write(&path, bytes).unwrap();
        assert_rejected(show(&path));
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    let mut bytes = vec![b' '; 64 * 1024];
    bytes[..2].copy_from_slice(b"{}");
    fs::write(&path, &bytes).unwrap();
    assert_success(show(&path), DEFAULTS);
    bytes.push(b' ');
    fs::write(&path, &bytes).unwrap();
    assert_rejected(show(&path));
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[test]
fn only_show_and_explicit_paths_are_accepted() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("PRIVATE_SENTINEL");
    let output = command().arg("--path").arg(&path).args(["set", "--theme", "dark"]).output().unwrap();
    assert_rejected(output);
    assert!(!path.exists());
    for args in [
        vec!["show"],
        vec!["--path=", "show"],
        vec!["--path", "https://PRIVATE_SENTINEL/secret", "show"],
        vec!["--path", r"\\PRIVATE_SENTINEL\secret", "show"],
        vec!["--path", "PRIVATE_SENTINEL", "show", "unexpected"],
        vec!["--path", "PRIVATE_SENTINEL", "--path", "another", "show"],
    ] {
        assert_rejected(command().args(args).output().unwrap());
    }
    assert_rejected(show(tmp.path()));
    let help = command().arg("--help").output().unwrap();
    assert!(help.status.success());
    assert_eq!(help.stdout, b"redmi-wire-core preferences --path PATH show\n");
}

#[cfg(unix)]
#[test]
fn refuses_symlinks_and_fifos() {
    use std::{ffi::CString, os::unix::{ffi::OsStrExt, fs::symlink}};
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("fixture.json");
    fs::write(&path, b"{}").unwrap();
    for (name, target) in [
        ("link", path),
        ("dangling", tmp.path().join("missing.json")),
    ] {
        let link = tmp.path().join(name);
        symlink(target, &link).unwrap();
        assert_rejected(show(&link));
    }
    let fifo = tmp.path().join("pipe");
    let c_path = CString::new(fifo.as_os_str().as_bytes()).unwrap();
    // NUL-terminated path to a new FIFO inside the disposable test directory.
    assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
    assert_rejected(show(&fifo));
}
