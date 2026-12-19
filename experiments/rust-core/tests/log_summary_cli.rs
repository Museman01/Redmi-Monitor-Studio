use serde_json::{json, Value};
use std::{fs, path::Path, process::{Command, Output}};

const TAIL_LIMIT: usize = 2 * 1024 * 1024;
const INFO: &[u8] = b"[2026-12-20 99:23:11.001] [INFO] [] PRIVATE_MESSAGE\n";
const WARN: &[u8] = b"[2026-12-20 00:00:00.000] [WARN] [PRIVATE_TAG] \xff\r\n";
const ERROR: &[u8] = b"[2026-12-20 00:00:00.000] [ERROR] [] \n";

fn command() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_redmi-wire-core"));
    cmd.arg("log-summary");
    cmd
}

fn run(path: &Path) -> Output {
    command().arg("--file").arg(path).output().unwrap()
}

fn expected(levels: [u64; 3], legacy: u64, unclassified: u64, partial: bool, tail: bool) -> Value {
    json!({
        "levels": { "ERROR": levels[0], "INFO": levels[1], "WARN": levels[2] },
        "legacy_lines": legacy, "unclassified_lines": unclassified,
        "partial_tail_omitted": partial, "tail_only": tail,
    })
}

fn summary(output: Output) -> Value {
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty());
    serde_json::from_slice(&output.stdout).unwrap()
}

fn rejected(output: Output) {
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty());
    assert_eq!(output.stderr, b"Could not summarize the selected local runtime log.\n");
}

#[test]
fn reports_only_counts_and_changes_nothing() {
    let directory = tempfile::Builder::new().prefix("PRIVATE_PATH").tempdir().unwrap();
    let path = directory.path().join("runtime.log");
    let original = [INFO, WARN, ERROR, b"[12:34:56] PRIVATE_LEGACY\n\n", b"PRIVATE_INCOMPLETE"].concat();
    fs::write(&path, &original).unwrap();
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    let output = run(&path);
    for denied in ["PRIVATE", "2026", "runtime.log"] {
        assert!(!String::from_utf8_lossy(&output.stdout).contains(denied));
    }
    assert_eq!(summary(output), expected([1, 1, 1], 1, 1, true, false));
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
    assert_eq!(directory.path().read_dir().unwrap().count(), 1);
}

#[test]
fn handles_byte_patterns_and_chunk_splits_without_decoding() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("runtime.1.log");
    let mut bytes = vec![b'x'; 8191];
    bytes.push(b'\n');
    let start = bytes.len();
    let head = b"[2026-12-20 00:00:00.000] [INFO] [";
    bytes.extend(head);
    bytes.resize(start + 8191, b'x');
    bytes.extend(b"] \n"); // delimiter crosses the chunk boundary.
    bytes.extend(b"[2026-12-20 00:00:00.000] [WARN] [missing]\n");
    bytes.extend(b"[2026-12-20 00:00:00.000] [ERROR] [tag]\tmessage\n");
    bytes.extend(b"[12:34:56]\tlegacy\n");
    bytes.extend(b"[12:34:56] \xff\n");
    bytes.extend(b"[2026-12-20 00:00:00.000] [ERROR] [\x00] \n");
    let split = ((bytes.len() / 8192) + 1) * 8192 - 7;
    bytes.resize(split - 1, b'x');
    bytes.push(b'\n');
    bytes.extend(WARN); // timestamp and level header cross a chunk boundary.
    fs::write(&path, bytes).unwrap();
    assert_eq!(summary(run(&path)), expected([1, 1, 1], 1, 5, false, false));
}

#[test]
fn applies_inclusive_two_mib_limit_and_discards_first_tail_record() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("runtime.log");
    let mut payload = INFO.to_vec();
    payload.resize(TAIL_LIMIT, b'x');
    fs::write(&path, &payload).unwrap();
    assert_eq!(summary(run(&path)), expected([0, 1, 0], 0, 0, true, false));

    let mut payload = [b"x", INFO].concat();
    payload.extend(WARN);
    payload.resize(TAIL_LIMIT + 1, b'x');
    fs::write(&path, &payload).unwrap();
    // The tail begins exactly at a complete INFO record; Python still discards it.
    assert_eq!(summary(run(&path)), expected([0, 0, 1], 0, 0, true, true));

    payload.fill(b'x');
    fs::write(&path, &payload).unwrap();
    assert_eq!(summary(run(&path)), expected([0, 0, 0], 0, 0, true, true));
    *payload.last_mut().unwrap() = b'\n';
    fs::write(&path, &payload).unwrap();
    assert_eq!(summary(run(&path)), expected([0, 0, 0], 0, 0, false, true));
}

#[test]
fn requires_an_explicit_local_runtime_log() {
    let tmp = tempfile::tempdir().unwrap();
    let allowed = tmp.path().join("runtime.log");
    rejected(run(&allowed));
    let rejected_name = tmp.path().join("other.log");
    fs::write(&rejected_name, INFO).unwrap();
    rejected(run(&rejected_name));
    fs::create_dir(&allowed).unwrap();
    rejected(run(&allowed));
    fs::remove_dir(&allowed).unwrap();
    fs::write(&allowed, b"").unwrap();
    assert_eq!(summary(run(&allowed)), expected([0, 0, 0], 0, 0, false, false));
    let equals = format!("--file={}", allowed.display());
    assert_eq!(
        summary(command().arg("--file").arg(&rejected_name).arg(&equals).output().unwrap()),
        expected([0, 0, 0], 0, 0, false, false)
    );

    for args in [
        vec![],
        vec!["--file"],
        vec!["--file="],
        vec!["--file", "https://PRIVATE/runtime.log"],
        vec![r"--file=\\PRIVATE\runtime.log"],
        vec!["--file", "runtime.log", "PRIVATE"],
        vec!["--unknown", "PRIVATE"],
    ] {
        rejected(command().args(args).output().unwrap());
    }
    let help = command().arg("--help").output().unwrap();
    assert!(help.status.success());
    assert!(help.stdout.starts_with(b"redmi-wire-core log-summary --file PATH"));
}

#[cfg(unix)]
#[test]
fn refuses_leaf_symlinks_and_special_files() {
    use std::{ffi::CString, os::unix::{ffi::OsStrExt, fs::symlink}};
    let tmp = tempfile::tempdir().unwrap();
    let referent = tmp.path().join("fixture");
    fs::write(&referent, INFO).unwrap();
    let link = tmp.path().join("runtime.log");
    symlink(&referent, &link).unwrap();
    rejected(run(&link));
    fs::remove_file(&referent).unwrap();
    rejected(run(&link));

    let fifo = tmp.path().join("runtime.1.log");
    let c_path = CString::new(fifo.as_os_str().as_bytes()).unwrap();
    // NUL-terminated path to a new FIFO inside the disposable fixture directory.
    assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
    rejected(run(&fifo));
}

#[test]
fn bounded_reader_enforces_complete_consumption_and_snapshot() {
    use redmi_wire_core::local_file::with_regular_tail;
    use std::io::{Seek, SeekFrom, Write};

    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("runtime.log");
    // The synthetic sparse prefix is larger than the selected suffix.
    let mut file = fs::File::create(&path).unwrap();
    file.seek(SeekFrom::Start(16 * 1024 * 1024)).unwrap();
    file.write_all(b"tail").unwrap();
    drop(file);

    let result = with_regular_tail(&path, 4, |tail_only, input| {
        let mut bytes = [0; 4];
        input.read_exact(&mut bytes)?;
        assert_eq!(input.read(&mut [0; 1])?, 0);
        assert!(tail_only);
        Ok(bytes)
    }).unwrap();
    assert_eq!(result, *b"tail");
    assert!(with_regular_tail(&path, 4, |_, _| Ok(())).is_err());

    let result = with_regular_tail(&path, 4, |_, input| {
        input.read_exact(&mut [0; 4])?;
        fs::OpenOptions::new().append(true).open(&path)?.write_all(b"synthetic edit")?;
        Ok(())
    });
    assert!(result.is_err());
}
