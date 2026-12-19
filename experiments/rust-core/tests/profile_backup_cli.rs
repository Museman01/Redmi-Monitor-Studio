use serde_json::{json, Value};
use std::{fs, path::Path, process::{Command, Output}};

const FORMAT: &str = "redmi-monitor-studio.profile-library";

fn settings() -> Value {
    json!({
        "pictureMode":0,"lightSensor":true,"backlight":null,"brightness":0,"contrast":30,
        "saturation":40,"hue":50,"sharpness":100,"colorTemp":0,"localDimming":0,
        "dynamicDefinition":3,"responseTime":1,"colorSpace":7,
        "rgbGains":{"red":123,"green":456,"blue":789,"secret":"rgb_secret"},
        "hdrToneMapping":null,"unapproved":"settings_secret"
    })
}

fn source() -> Value {
    json!({
        "profiles":[
            {"id":"p2","name":"  夜 🌖\u{001c}","updatedAt":-0.0,"settings":settings(),"extension":"row_secret"},
            {"id":"p1","name":"Day","updatedAt":1,"settings":settings()}
        ],
        "rules":[
            {"id":"r2","profileID":"p2","enabled":false,"window":{"startMinute":1439,"endMinute":0,"extra":"window_secret"}},
            {"id":"r1","profileID":"p1","enabled":true,"window":{"startMinute":0,"endMinute":1439},"extra":"rule_secret"}
        ],
        "applicationIncomplete":true,
        "activeProfileID":"p1",
        "activeDeviceIdentity":"device_secret",
        "baseline":{"capturedAt":1,"deviceIdentity":"baseline_secret","settings":settings()},
        "session":{"ruleID":"r1","appliedTargetID":"p1","previousProfileID":null,"startedAt":0},
        "extra":"library_secret"
    })
}

fn cli() -> Command {
    let mut run = Command::new(env!("CARGO_BIN_EXE_redmi-wire-core"));
    run.arg("profile-backup");
    run
}

fn backup(source: &Path, dest: &Path) -> Output {
    cli().arg("backup").arg(source).arg(dest).output().unwrap()
}

fn inspect(source: &Path) -> Output {
    cli().arg("inspect").arg(source).output().unwrap()
}

fn restore(source: &Path, dest: &Path) -> Output {
    cli().arg("restore").arg(source).arg(dest).output().unwrap()
}

fn report(action: &str) -> Value {
    json!({"action":action,"profiles":2,"rules":2,"device_state_transferred":false})
}

#[test]
fn backup_inspect_and_restore_preserve_portable_order_and_omit_device_state() {
    let dir = tempfile::tempdir().unwrap();
    let source_path = dir.path().join("source.json");
    let archive_path = dir.path().join("archive.json");
    let source = source();
    let source_bytes = serde_json::to_vec(&source).unwrap();
    fs::write(&source_path, &source_bytes).unwrap();

    let result = backup(&source_path, &archive_path);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    assert_eq!(serde_json::from_slice::<Value>(&result.stdout).unwrap(), report("backup"));
    let archived = fs::read(&archive_path).unwrap();
    assert_eq!(archived.last(), Some(&b'\n'));
    assert!(!String::from_utf8_lossy(&archived).contains("secret"));

    let mut expected = source;
    let lib = expected.as_object_mut().unwrap();
    lib.retain(|key, _| ["profiles", "rules", "applicationIncomplete"].contains(&key.as_str()));
    lib.insert("applicationIncomplete".into(), json!(false));
    let profiles = lib.get_mut("profiles").unwrap().as_array_mut().unwrap();
    profiles[0]["name"] = json!("夜 🌖");
    profiles[0].as_object_mut().unwrap().remove("extension");
    for p in profiles {
        p["settings"].as_object_mut().unwrap().remove("unapproved");
        p["settings"]["rgbGains"].as_object_mut().unwrap().remove("secret");
    }
    let rules = lib.get_mut("rules").unwrap().as_array_mut().unwrap();
    rules[0]["window"].as_object_mut().unwrap().remove("extra");
    rules[1].as_object_mut().unwrap().remove("extra");
    assert_eq!(
        serde_json::from_slice::<Value>(&archived).unwrap(),
        json!({"format":FORMAT,"version":1,"library":expected})
    );
    let result = inspect(&archive_path);
    assert!(result.status.success());
    assert_eq!(serde_json::from_slice::<Value>(&result.stdout).unwrap(), report("inspect"));
    assert_eq!(fs::read(&source_path).unwrap(), source_bytes);
    assert_eq!(fs::read(&archive_path).unwrap(), archived);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);

    let restored_path = dir.path().join("new-profiles.json");
    let result = restore(&archive_path, &restored_path);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    assert_eq!(result.stdout, b"{\"action\": \"restore\", \"device_state_transferred\": false, \"profiles\": 2, \"rules\": 2}\n");
    let restored = fs::read(&restored_path).unwrap();
    assert_eq!(restored.last(), Some(&b'\n'));
    assert!(!String::from_utf8_lossy(&restored).contains("secret"));
    assert_eq!(serde_json::from_slice::<Value>(&restored).unwrap(), expected);
    assert_eq!(fs::read(&source_path).unwrap(), source_bytes);
    assert_eq!(fs::read(&archive_path).unwrap(), archived);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);

    let rebuilt = dir.path().join("rebuilt.json");
    assert!(backup(&restored_path, &rebuilt).status.success());
    assert_eq!(fs::read(&rebuilt).unwrap(), archived);
}

#[test]
fn backup_rejects_nonportable_ids_names_targets_and_invalid_runtime_fields() {
    let dir = tempfile::tempdir().unwrap();
    let source_path = dir.path().join("source.json");
    let dest = dir.path().join("archive.json");
    for (field, replacement) in [
        ("/profiles/0/id", json!("\u{1f}p2")),
        ("/profiles/1/id", json!("p2")),
        ("/profiles/1/name", json!("夜 🌖")),
        ("/rules/0/id", json!("r2\u{1c}")),
        ("/rules/1/id", json!("r2")),
        ("/rules/0/profileID", json!("unknown")),
        ("/baseline/settings", json!({})),
        ("/session/startedAt", json!(false)),
    ] {
        let mut data = source();
        *data.pointer_mut(field).unwrap() = replacement;
        fs::write(&source_path, serde_json::to_vec(&data).unwrap()).unwrap();
        let result = backup(&source_path, &dest);
        assert_eq!(result.status.code(), Some(2), "{field}");
        assert!(result.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&result.stderr).contains("secret"));
        assert!(!dest.exists());
    }
    for (a, b) in [("Straße", "STRASSE"), ("\u{fb03}", "ffi"), ("Σ", "ς"), ("ꭰ", "Ꭰ")] {
        let mut data = source();
        data["profiles"][0]["name"] = json!(a);
        data["profiles"][1]["name"] = json!(b);
        fs::write(&source_path, serde_json::to_vec(&data).unwrap()).unwrap();
        assert_eq!(backup(&source_path, &dest).status.code(), Some(2), "{a} {b}");
        assert!(!dest.exists());
    }
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn inspect_and_restore_require_the_exact_portable_shape_and_integer_version() {
    let dir = tempfile::tempdir().unwrap();
    let source_path = dir.path().join("source.json");
    let archive_path = dir.path().join("archive.json");
    fs::write(&source_path, serde_json::to_vec(&source()).unwrap()).unwrap();
    assert!(backup(&source_path, &archive_path).status.success());
    let destination = dir.path().join("restored.json");
    let good = serde_json::from_slice::<Value>(&fs::read(&archive_path).unwrap()).unwrap();

    for (parent, key, value) in [
        ("", "version", json!(1.0)),
        ("", "version", json!(true)),
        ("", "version", json!(2)),
        ("", "format", json!("wrong")),
        ("", "unknown", json!(null)),
        ("/library", "applicationIncomplete", json!(true)),
        ("/library", "activeDeviceIdentity", json!(null)),
        ("/library/profiles/0", "name", json!("  夜 🌖")),
        ("/library/profiles/0", "unknown", json!(null)),
        ("/library/profiles/0/settings", "unknown", json!(null)),
        ("/library/profiles/0/settings/rgbGains", "unknown", json!(null)),
        ("/library/profiles/1", "name", json!("夜 🌖")),
        ("/library/profiles/1", "id", json!("p2")),
        ("/library/rules/0", "unknown", json!(null)),
        ("/library/rules/0", "profileID", json!("missing")),
        ("/library/rules/1", "id", json!(" r1")),
        ("/library/rules/0/window", "unknown", json!(null)),
    ] {
        let mut data = good.clone();
        data.pointer_mut(parent).unwrap()[key] = value;
        fs::write(&archive_path, serde_json::to_vec(&data).unwrap()).unwrap();
        let input = fs::read(&archive_path).unwrap();
        for result in [inspect(&archive_path), restore(&archive_path, &destination)] {
            assert_eq!(result.status.code(), Some(2), "{parent} {key}");
            assert!(result.stdout.is_empty());
            assert_eq!(result.stderr, b"No destination was written. Check the source format and use a new local destination.\n");
        }
        assert!(!destination.exists());
        assert_eq!(fs::read(&archive_path).unwrap(), input);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}

#[test]
fn bounded_decoding_preserves_big_integers_and_drops_unknown_float_overflow() {
    let dir = tempfile::tempdir().unwrap();
    let source_path = dir.path().join("source.json");
    let archive_path = dir.path().join("archive.json");
    let digits = "9".repeat(4000);
    let data = serde_json::to_string(&source()).unwrap()
        .replace(r#""red":123"#, &format!(r#""red":{digits}"#))
        .replace(r#""library_secret""#, "1e999");
    let utf16: Vec<_> = [0xff, 0xfe].into_iter()
        .chain(data.encode_utf16().flat_map(u16::to_le_bytes)).collect();
    fs::write(&source_path, utf16).unwrap();
    assert!(backup(&source_path, &archive_path).status.success());
    let archive = fs::read_to_string(&archive_path).unwrap();
    assert!(archive.contains(&digits));
    assert!(!archive.contains("1e999"));
    assert!(inspect(&archive_path).status.success());

    let restored = dir.path().join("restored.json");
    assert!(restore(&archive_path, &restored).status.success());
    assert!(fs::read_to_string(&restored).unwrap().contains(&digits));
    fs::remove_file(&restored).unwrap();
    for malformed in [
        archive.replace(r#""version": 1"#, r#""version": 1, "\u0076ersion": 1"#),
        archive.replace(&digits, &"8".repeat(4301)),
        archive.replace(r#""updatedAt": 1"#, r#""updatedAt": 1e999"#),
        " ".repeat(1024 * 1024 + 1),
    ] {
        fs::write(&archive_path, malformed).unwrap();
        assert_eq!(restore(&archive_path, &restored).status.code(), Some(2));
        assert!(!restored.exists());
    }

    fs::remove_file(&archive_path).unwrap();
    let duplicate = data.replace(r#""red":"#, r#""red":0,"\u0072ed":"#);
    let deeply_nested = data.replace("1e999", &format!("{}0{}", "[".repeat(140), "]".repeat(140)));
    let long_integer = data.replace(&digits, &"8".repeat(4301));
    let overflow_date = data.replace(r#""updatedAt":1"#, r#""updatedAt":1e999"#);
    for input in [duplicate, deeply_nested, long_integer, overflow_date, data.replace("1e999", "Infinity"), " ".repeat(1024 * 1024 + 1)] {
        fs::write(&source_path, input).unwrap();
        assert_eq!(backup(&source_path, &archive_path).status.code(), Some(2));
        assert!(!archive_path.exists());
    }
}

#[test]
fn refuses_existing_destinations_and_unapproved_subcommands() {
    let dir = tempfile::tempdir().unwrap();
    let source_path = dir.path().join("source.json");
    let archive_path = dir.path().join("archive.json");
    let original = serde_json::to_vec(&source()).unwrap();
    fs::write(&source_path, &original).unwrap();
    fs::write(&archive_path, b"existing").unwrap();
    assert_eq!(backup(&source_path, &archive_path).status.code(), Some(2));
    assert_eq!(backup(&source_path, &source_path).status.code(), Some(2));
    assert_eq!(fs::read(&source_path).unwrap(), original);
    assert_eq!(fs::read(&archive_path).unwrap(), b"existing");
    for verb in ["verify", "r", "Restore", "import-config", "merge-profile", "merge-rule"] {
        assert_eq!(cli().arg(verb).arg(&source_path).arg(&archive_path).output().unwrap().status.code(), Some(2));
    }
    for path in ["https://example.invalid/input", r"\\server\share\input"] {
        assert_eq!(backup(Path::new(path), &archive_path).status.code(), Some(2));
    }
    let valid = dir.path().join("valid-archive.json");
    assert!(backup(&source_path, &valid).status.success());
    let archived = fs::read(&valid).unwrap();
    let alias = dir.path().join("archive-hard-link.json");
    fs::hard_link(&valid, &alias).unwrap();
    for dest in [&source_path, &archive_path, &valid, &alias, dir.path()] {
        assert_eq!(restore(&valid, dest).status.code(), Some(2));
    }
    let restored = dir.path().join("restored.json");
    assert_eq!(restore(&source_path, &restored).status.code(), Some(2));
    assert!(!restored.exists());
    assert_eq!(fs::read(&valid).unwrap(), archived);
    assert_eq!(fs::read(&alias).unwrap(), archived);
    assert_eq!(fs::read(&source_path).unwrap(), original);
    assert_eq!(fs::read(&archive_path).unwrap(), b"existing");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 4);
}

#[cfg(unix)]
#[test]
fn refuses_leaf_symlinks_and_fifo_without_writing() {
    use std::{ffi::CString, os::unix::{ffi::OsStrExt, fs::symlink}};
    let dir = tempfile::tempdir().unwrap();
    let source_path = dir.path().join("source.json");
    let symlink_path = dir.path().join("link.json");
    let dangling = dir.path().join("dangling.json");
    let archive_path = dir.path().join("archive.json");
    let fifo = dir.path().join("fifo");
    fs::write(&source_path, serde_json::to_vec(&source()).unwrap()).unwrap();
    let valid = dir.path().join("valid-archive.json");
    assert!(backup(&source_path, &valid).status.success());
    symlink(&valid, &symlink_path).unwrap();
    symlink(&archive_path, &dangling).unwrap();
    let raw = CString::new(fifo.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(raw.as_ptr(), 0o600) }, 0);
    for input in [&symlink_path, &dangling, &fifo] {
        assert_eq!(backup(input, &archive_path).status.code(), Some(2));
        assert_eq!(inspect(input).status.code(), Some(2));
        assert_eq!(restore(input, &archive_path).status.code(), Some(2));
    }
    for dest in [&symlink_path, &dangling, &fifo] {
        assert_eq!(backup(&source_path, dest).status.code(), Some(2));
        assert_eq!(restore(&valid, dest).status.code(), Some(2));
    }
    assert!(!archive_path.exists());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 5);
}

#[test]
fn output_is_bounded_even_when_input_fits() {
    let dir = tempfile::tempdir().unwrap();
    let source_path = dir.path().join("source.json");
    let archive_path = dir.path().join("archive.json");
    let rules = (0..11200).map(|i| json!({
        "id": format!("r{i}"),
        "profileID": "p",
        "enabled": true,
        "window": {"startMinute": 0, "endMinute": 1}
    })).collect::<Vec<_>>();
    let data = json!({
        "applicationIncomplete":false,
        "profiles":[{"id":"p","name":"D","updatedAt":0,"settings":settings()}],
        "rules":rules,
    });
    let raw = serde_json::to_vec(&data).unwrap();
    assert!(raw.len() < 1024 * 1024);
    fs::write(&source_path, &raw).unwrap();
    assert_eq!(backup(&source_path, &archive_path).status.code(), Some(2));
    assert!(!archive_path.exists());
    assert_eq!(fs::read(&source_path).unwrap(), raw);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);

    let mut portable = data;
    portable["profiles"][0]["settings"].as_object_mut().unwrap().remove("unapproved");
    portable["profiles"][0]["settings"]["rgbGains"].as_object_mut().unwrap().remove("secret");
    let compact = serde_json::to_vec(&json!({"format":FORMAT,"version":1,"library":portable})).unwrap();
    assert!(compact.len() < 1024 * 1024);
    fs::write(&archive_path, &compact).unwrap();
    let restored_path = dir.path().join("restored.json");
    assert!(inspect(&archive_path).status.success());
    assert_eq!(restore(&archive_path, &restored_path).status.code(), Some(2));
    assert!(!restored_path.exists());
    assert_eq!(fs::read(&archive_path).unwrap(), compact);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn simultaneous_backups_only_publish_one_complete_archive() {
    let dir = tempfile::tempdir().unwrap();
    let source_path = dir.path().join("-source.json");
    let archive_path = dir.path().join("-archive.json");
    fs::write(&source_path, serde_json::to_vec(&source()).unwrap()).unwrap();
    let mut cmd = cli();
    cmd.current_dir(dir.path()).args(["backup", "--", "-source.json", "-archive.json"])
        .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    let mut a = cmd.spawn().unwrap();
    let mut b = cmd.spawn().unwrap();
    let mut codes = [a.wait().unwrap().code(), b.wait().unwrap().code()];
    codes.sort_unstable();
    assert_eq!(codes, [Some(0), Some(2)]);
    assert!(inspect(&archive_path).status.success());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn simultaneous_restores_only_publish_one_complete_library() {
    let dir = tempfile::tempdir().unwrap();
    let archive_path = dir.path().join("-archive.json");
    let output_path = dir.path().join("-restored.json");
    let library = json!({"applicationIncomplete":false,"profiles":[],"rules":[]});
    let original = serde_json::to_vec(&json!({"format":FORMAT,"version":1,"library":library})).unwrap();
    fs::write(&archive_path, &original).unwrap();
    let mut cmd = cli();
    cmd.current_dir(dir.path()).args(["restore", "--", "-archive.json", "-restored.json"]);
    cmd.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    let mut a = cmd.spawn().unwrap();
    let mut b = cmd.spawn().unwrap();
    let mut codes = [a.wait().unwrap().code(), b.wait().unwrap().code()];
    codes.sort_unstable();
    assert_eq!(codes, [Some(0), Some(2)]);
    assert_eq!(fs::read(&output_path).unwrap(), b"{\"applicationIncomplete\": false, \"profiles\": [], \"rules\": []}\n");
    assert_eq!(fs::read(&archive_path).unwrap(), original);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

const MERGE_FAILURE: &[u8] =
    b"No destination was written. Check the source format and use a new local destination.\n";
const MERGE_NONPORTABLE: &[u8] =
    b"Base library has unsupported saved data. Neither input was changed.\n";

fn merge(base: &Path, archive: &Path, id: &str, dest: &Path, priority: &str) -> Output {
    cli().arg("merge-profile").arg(base).arg(archive).arg(id).arg(dest)
        .args(["--priority", priority]).output().unwrap()
}

fn merge_fixture() -> (Value, Value) {
    let mut settings = settings();
    settings.as_object_mut().unwrap().remove("unapproved");
    settings["rgbGains"].as_object_mut().unwrap().remove("secret");
    settings["freesync"] = json!(true);
    let profile = |id, name| json!({"id":id,"name":name,"settings":settings,"updatedAt":-0.0});
    let rule = |id, target, enabled, start, end| {
        json!({"id":id,"profileID":target,"enabled":enabled,"window":{"startMinute":start,"endMinute":end}})
    };
    let base = json!({
        "applicationIncomplete":true,
        "activeProfileID":"b", "activeDeviceIdentity":"fixture-only",
        "baseline":{"capturedAt":1,"deviceIdentity":"fixture-only","settings":settings},
        "session":{"ruleID":"b1","appliedTargetID":"b","previousProfileID":null,"startedAt":0},
        "profiles":[profile("b", "Straße")],
        "rules":[rule("b1", "b", true, 0, 1439),rule("b2", "b", false, 12, 16)]
    });
    let archive = json!({
        "format":FORMAT, "version":1,
        "library":{"applicationIncomplete":false,
            "profiles":[profile("skip", "Unselected"),profile("n", "夜 🌖"),profile("norule", "No rules")],
            "rules":[rule("n2", "n", true, 1439, 0),rule("skip0", "skip", true, 5, 6),
                     rule("n1", "n", false, 7, 9)]
        }
    });
    (base, archive)
}

#[test]
fn merge_profile_copies_only_exact_selection_and_places_rules_on_selected_side() {
    let dir = tempfile::tempdir().unwrap();
    let base_path = dir.path().join("base.json");
    let archive_path = dir.path().join("archive.json");
    let (base, archive) = merge_fixture();
    let base_raw = serde_json::to_vec_pretty(&base).unwrap();
    let archive_raw = serde_json::to_vec(&archive).unwrap();
    fs::write(&base_path, &base_raw).unwrap();
    fs::write(&archive_path, &archive_raw).unwrap();
    for (id, priority, added_rules, expected_ids) in [
        ("n", "higher", 2, vec!["b1", "b2", "n2", "n1"]),
        ("n", "lower", 2, vec!["n2", "n1", "b1", "b2"]),
        ("norule", "higher", 0, vec!["b1", "b2"]),
    ] {
        let dest = dir.path().join(format!("{id}-{priority}.json"));
        let result = merge(&base_path, &archive_path, id, &dest, priority);
        assert!(result.status.success(), "{:?}", result);
        assert!(result.stderr.is_empty());
        let expected_stdout = format!(
            "{{\"action\": \"merge-profile\", \"added_profiles\": 1, \"added_rules\": {added_rules}, \"device_state_transferred\": false, \"imported_rule_priority\": \"{priority}\", \"profiles\": 2, \"rules\": {}}}\n",
            expected_ids.len()
        );
        assert_eq!(result.stdout, expected_stdout.as_bytes());
        let raw = fs::read(&dest).unwrap();
        assert_eq!(raw.last(), Some(&b'\n'));
        let library = &archive["library"];
        let selected = library["profiles"].as_array().unwrap().iter().find(|p| p["id"] == id).unwrap();
        let expected_rules: Vec<_> = expected_ids.iter().map(|id| {
            base["rules"].as_array().unwrap().iter().chain(library["rules"].as_array().unwrap())
                .find(|rule| rule["id"] == *id).unwrap()
        }).collect();
        assert_eq!(serde_json::from_slice::<Value>(&raw).unwrap(),
            json!({"applicationIncomplete":false,"profiles":[&base["profiles"][0],selected],"rules":expected_rules}));
        let retry = merge(&base_path, &archive_path, id, &dest, priority);
        assert_eq!(retry.status.code(), Some(2));
        assert_eq!(retry.stderr, MERGE_FAILURE);
        assert_eq!(fs::read(dest).unwrap(), raw);
        assert_eq!(fs::read(&base_path).unwrap(), base_raw);
        assert_eq!(fs::read(&archive_path).unwrap(), archive_raw);
    }
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 5);
}

#[test]
fn merge_profile_rejects_lossy_base_separately_from_invalid_or_colliding_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let base_path = dir.path().join("base.json");
    let archive_path = dir.path().join("archive.json");
    let dest = dir.path().join("dest.json");
    let (base, archive) = merge_fixture();
    let assert_rejected = |base: &Value, archive: &Value, id, stderr| {
        let base_raw = serde_json::to_vec(base).unwrap();
        let archive_raw = serde_json::to_vec(archive).unwrap();
        fs::write(&base_path, &base_raw).unwrap();
        fs::write(&archive_path, &archive_raw).unwrap();
        let result = merge(&base_path, &archive_path, id, &dest, "higher");
        assert_eq!(result.status.code(), Some(2));
        assert!(result.stdout.is_empty());
        assert_eq!(result.stderr, stderr);
        assert_eq!(fs::read(&base_path).unwrap(), base_raw);
        assert_eq!(fs::read(&archive_path).unwrap(), archive_raw);
        assert!(!dest.exists());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    };
    for (parent, key, val) in [
        ("", "future", json!(null)),
        ("/profiles/0", "future", json!("not echoed")),
        ("/profiles/0", "name", json!(" Straße ")),
        ("/profiles/0/settings", "future", json!(true)),
        ("/profiles/0/settings/rgbGains", "future", json!(true)),
        ("/rules/0", "future", json!(true)),
        ("/rules/0/window", "future", json!(true)),
    ] {
        let mut bad = base.clone();
        bad.pointer_mut(parent).unwrap()[key] = val;
        assert_rejected(&bad, &archive, "n", MERGE_NONPORTABLE);
    }
    for (parent, key, val) in [
        ("/baseline", "capturedAt", json!(false)),
        ("/session", "startedAt", json!(null)),
        ("/profiles/0", "id", json!(" b ")),
        ("/rules/0", "profileID", json!("missing")),
        ("/rules/1", "id", json!("b1")),
    ] {
        let mut bad = base.clone();
        bad.pointer_mut(parent).unwrap()[key] = val;
        assert_rejected(&bad, &archive, "n", MERGE_FAILURE);
    }
    for (parent, key, val) in [
        ("/library/profiles/1", "name", json!("STRASSE")),
        ("/library/rules/2", "id", json!("b1")),
        ("/library/profiles/0/settings", "future", json!(null)),
        ("/library", "activeProfileID", json!(null)),
        ("", "version", json!(1.0)),
    ] {
        let mut bad = archive.clone();
        bad.pointer_mut(parent).unwrap()[key] = val;
        assert_rejected(&base, &bad, "n", MERGE_FAILURE);
    }
    let mut bad = archive.clone();
    bad["library"]["profiles"][1]["id"] = json!("b");
    bad["library"]["rules"][0]["profileID"] = json!("b");
    bad["library"]["rules"][2]["profileID"] = json!("b");
    assert_rejected(&base, &bad, "b", MERGE_FAILURE);
    assert_rejected(&base, &archive, "N", MERGE_FAILURE);

    let mut huge_base = base.clone();
    huge_base["profiles"][0]["name"] = json!("b".repeat(550_000));
    let mut huge_archive = archive.clone();
    huge_archive["library"]["profiles"][1]["name"] = json!("n".repeat(550_000));
    assert_rejected(&huge_base, &huge_archive, "n", MERGE_FAILURE);
}

#[test]
fn simultaneous_merges_only_publish_one_complete_library_and_keep_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let (base, mut archive) = merge_fixture();
    archive["library"]["profiles"][1]["id"] = json!("-n");
    archive["library"]["rules"][0]["profileID"] = json!("-n");
    archive["library"]["rules"][2]["profileID"] = json!("-n");
    let base_raw = serde_json::to_vec(&base).unwrap();
    let archive_raw = serde_json::to_vec(&archive).unwrap();
    let base_path = dir.path().join("-base.json");
    let archive_path = dir.path().join("-archive.json");
    fs::write(&base_path, &base_raw).unwrap();
    fs::write(&archive_path, &archive_raw).unwrap();
    let mut cmd = cli();
    cmd.current_dir(dir.path())
        .args(["merge-profile", "--priority=lower", "--", "-base.json", "-archive.json", "-n", "-out.json"])
        .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    let mut a = cmd.spawn().unwrap();
    let mut b = cmd.spawn().unwrap();
    let mut codes = [a.wait().unwrap().code(), b.wait().unwrap().code()];
    codes.sort_unstable();
    assert_eq!(codes, [Some(0), Some(2)]);
    let dest = dir.path().join("-out.json");
    let raw = fs::read(&dest).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&raw).unwrap()["rules"][0]["id"], "n2");
    for existing in [&base_path, &archive_path] {
        assert_eq!(merge(&base_path, &archive_path, "n", existing, "higher").stderr, MERGE_FAILURE);
    }
    assert_eq!(fs::read(base_path).unwrap(), base_raw);
    assert_eq!(fs::read(archive_path).unwrap(), archive_raw);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
}

fn merge_rule(base: &Path, archive: &Path, id: &str, dest: &Path, target: &str, priority: &str) -> Output {
    cli().arg("merge-rule").arg(base).arg(archive).arg(id).arg(dest)
        .arg(format!("--target-profile={target}")).args(["--priority", priority])
        .output().unwrap()
}

#[test]
fn merge_rule_remaps_only_one_rule_and_keeps_base_profiles_exactly() {
    let dir = tempfile::tempdir().unwrap();
    let base_path = dir.path().join("base.json");
    let archive_path = dir.path().join("archive.json");
    let (mut base, mut archive) = merge_fixture();
    // Archived identities/settings must not enter the output even if the
    // archived source profile shares a case-folded name with a base profile.
    base["profiles"][0]["id"] = json!("-b");
    base["rules"][0]["profileID"] = json!("-b");
    base["rules"][1]["profileID"] = json!("-b");
    archive["library"]["profiles"][1]["name"] = json!("STRASSE");
    archive["library"]["profiles"][1]["settings"]["brightness"] = json!(66);
    let base_raw = serde_json::to_vec_pretty(&base).unwrap();
    let archive_raw = serde_json::to_vec(&archive).unwrap();
    fs::write(&base_path, &base_raw).unwrap();
    fs::write(&archive_path, &archive_raw).unwrap();
    for (id, priority, index, insert_at) in [("n1", "higher", 2, 2), ("n2", "lower", 0, 0)] {
        let dest = dir.path().join(format!("{id}-{priority}.json"));
        let result = merge_rule(&base_path, &archive_path, id, &dest, "-b", priority);
        assert!(result.status.success(), "{:?}", result);
        assert!(result.stderr.is_empty());
        let stdout = format!(
            "{{\"action\": \"merge-rule\", \"added_profiles\": 0, \"added_rules\": 1, \"device_state_transferred\": false, \"imported_rule_priority\": \"{priority}\", \"profiles\": 1, \"rules\": 3}}\n"
        );
        assert_eq!(result.stdout, stdout.as_bytes());
        let raw = fs::read(&dest).unwrap();
        assert_eq!(raw.last(), Some(&b'\n'));
        let mut added = archive["library"]["rules"][index].clone();
        added["profileID"] = json!("-b");
        let mut expected_rules = base["rules"].as_array().unwrap().clone();
        expected_rules.insert(insert_at, added);
        assert_eq!(serde_json::from_slice::<Value>(&raw).unwrap(),
            json!({"applicationIncomplete":false,"profiles":base["profiles"],"rules":expected_rules}));
        // Test uniqueness through an explicit second merge into the produced
        // library; the copied rule's ID may not be reused or renamed.
        let second = dir.path().join("not-created.json");
        assert_eq!(merge_rule(&dest, &archive_path, id, &second, "-b", priority).stderr, MERGE_FAILURE);
        assert!(!second.exists());
        let retry = merge_rule(&base_path, &archive_path, id, &dest, "-b", priority);
        assert_eq!(retry.status.code(), Some(2));
        assert_eq!(retry.stderr, MERGE_FAILURE);
        assert_eq!(fs::read(dest).unwrap(), raw);
        assert_eq!(fs::read(&base_path).unwrap(), base_raw);
        assert_eq!(fs::read(&archive_path).unwrap(), archive_raw);
    }
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 4);
}

#[test]
fn merge_rule_requires_exact_target_and_rejects_collision_and_lossy_data() {
    let dir = tempfile::tempdir().unwrap();
    let base_path = dir.path().join("base.json");
    let archive_path = dir.path().join("archive.json");
    let dest = dir.path().join("dest.json");
    let (base, archive) = merge_fixture();
    let reject = |base: &Value, archive: &Value, id, target, stderr| {
        let base_raw = serde_json::to_vec(base).unwrap();
        let archive_raw = serde_json::to_vec(archive).unwrap();
        fs::write(&base_path, &base_raw).unwrap();
        fs::write(&archive_path, &archive_raw).unwrap();
        let result = merge_rule(&base_path, &archive_path, id, &dest, target, "higher");
        assert_eq!(result.status.code(), Some(2));
        assert!(result.stdout.is_empty());
        assert_eq!(result.stderr, stderr);
        assert_eq!(fs::read(&base_path).unwrap(), base_raw);
        assert_eq!(fs::read(&archive_path).unwrap(), archive_raw);
        assert!(!dest.exists());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    };
    for (id, target) in [("N1", "b"), ("n1 ", "b"), ("n1", "n"), ("n1", "B"),
                         ("n1", "Straße"), ("n1", " b"), ("n1", "")] {
        reject(&base, &archive, id, target, MERGE_FAILURE);
    }
    let mut bad = archive.clone();
    bad["library"]["rules"][0]["id"] = json!("b1");
    reject(&base, &bad, "b1", "b", MERGE_FAILURE);
    let mut bad = archive.clone();
    bad["library"]["rules"][1]["profileID"] = json!("missing");
    reject(&base, &bad, "n1", "b", MERGE_FAILURE);
    let mut bad = archive.clone();
    bad["library"]["profiles"][0]["settings"]["unexpected"] = json!(null);
    reject(&base, &bad, "n1", "b", MERGE_FAILURE);
    let mut nonportable = base.clone();
    nonportable["rules"][0]["window"]["extension"] = json!(true);
    reject(&nonportable, &archive, "n1", "b", MERGE_NONPORTABLE);

    for args in [vec!["--priority", "higher"], vec!["--target-profile", "b"],
                 vec!["--target-profile", "b", "--priority", "middle"]] {
        let result = cli().arg("merge-rule").arg(&base_path).arg(&archive_path).arg("n1")
            .arg(&dest).args(args).output().unwrap();
        assert_eq!(result.status.code(), Some(2));
        assert!(result.stdout.is_empty());
        assert!(!dest.exists());
    }
}

#[test]
fn simultaneous_rule_merges_publish_once_without_touching_either_input() {
    let dir = tempfile::tempdir().unwrap();
    let (base, mut archive) = merge_fixture();
    archive["library"]["rules"][0]["id"] = json!("-rule");
    let base_raw = serde_json::to_vec(&base).unwrap();
    let archive_raw = serde_json::to_vec(&archive).unwrap();
    let base_path = dir.path().join("-base.json");
    let archive_path = dir.path().join("-archive.json");
    fs::write(&base_path, &base_raw).unwrap();
    fs::write(&archive_path, &archive_raw).unwrap();
    let mut cmd = cli();
    cmd.current_dir(dir.path())
        .args(["merge-rule", "--priority=lower", "--target-profile", "b", "--",
               "-base.json", "-archive.json", "-rule", "-out.json"])
        .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    let mut a = cmd.spawn().unwrap();
    let mut b = cmd.spawn().unwrap();
    let mut codes = [a.wait().unwrap().code(), b.wait().unwrap().code()];
    codes.sort_unstable();
    assert_eq!(codes, [Some(0), Some(2)]);
    let dest = dir.path().join("-out.json");
    let raw = fs::read(&dest).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&raw).unwrap()["rules"][0]["profileID"], "b");
    for existing in [&base_path, &archive_path] {
        assert_eq!(merge_rule(&base_path, &archive_path, "n1", existing, "b", "higher").stderr, MERGE_FAILURE);
    }
    assert_eq!(fs::read(base_path).unwrap(), base_raw);
    assert_eq!(fs::read(archive_path).unwrap(), archive_raw);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
}

#[test]
fn merge_rule_accepts_argparse_negative_decimal_ids_without_option_escaping() {
    let dir = tempfile::tempdir().unwrap();
    for (case, (rule_id, target_id)) in [
        ("-3", "-2"), ("-.3", "-2.5"), ("-٣.𝟜", "-.٢"),
        ("-\u{11f53}", "-\u{1e4f4}"),
    ].into_iter().enumerate() {
        let (mut base, mut archive) = merge_fixture();
        base["profiles"][0]["id"] = json!(target_id);
        for rule in base["rules"].as_array_mut().unwrap() {
            rule["profileID"] = json!(target_id);
        }
        archive["library"]["rules"][0]["id"] = json!(rule_id);
        let base_raw = serde_json::to_vec(&base).unwrap();
        let archive_raw = serde_json::to_vec(&archive).unwrap();
        fs::write(dir.path().join("-12"), &base_raw).unwrap();
        fs::write(dir.path().join("archive"), &archive_raw).unwrap();
        let dest = format!("-{case}.5");
        let result = cli().current_dir(dir.path()).args([
            "merge-rule", "-12", "archive", rule_id, &dest,
            "--target-profile", target_id, "--priority", "lower",
        ]).output().unwrap();
        assert!(result.status.success(), "{rule_id:?}/{target_id:?}: {result:?}");
        let merged = serde_json::from_slice::<Value>(&fs::read(dir.path().join(&dest)).unwrap()).unwrap();
        assert_eq!(merged["rules"][0]["id"], rule_id);
        assert_eq!(merged["rules"][0]["profileID"], target_id);
        assert_eq!(fs::read(dir.path().join("-12")).unwrap(), base_raw);
        assert_eq!(fs::read(dir.path().join("archive")).unwrap(), archive_raw);
    }
}

#[test]
fn merge_rule_options_still_require_escaping_non_decimal_dash_ids() {
    let dir = tempfile::tempdir().unwrap();
    let (base, archive) = merge_fixture();
    for (case, (rule_id, target_id)) in [
        ("-3.", "-2."), ("-3e2", "-2e2"), ("-Ⅲ", "-Ⅳ"), ("-³", "-²"),
        ("--x", "--y"), ("-.", "-.x"), ("-3.2.1", "-2.1.0")
    ].into_iter().enumerate() {
        let mut base = base.clone();
        let mut archive = archive.clone();
        base["profiles"][0]["id"] = json!(target_id);
        for rule in base["rules"].as_array_mut().unwrap() {
            rule["profileID"] = json!(target_id);
        }
        archive["library"]["rules"][0]["id"] = json!(rule_id);
        fs::write(dir.path().join("base"), serde_json::to_vec(&base).unwrap()).unwrap();
        fs::write(dir.path().join("archive"), serde_json::to_vec(&archive).unwrap()).unwrap();
        let target_equals = format!("--target-profile={target_id}");
        let dest = format!("output-{case}");
        for args in [
            vec!["merge-rule", "base", "archive", rule_id, &dest, &target_equals, "--priority", "higher"],
            vec!["merge-rule", "--target-profile", target_id, "--priority", "higher", "--", "base", "archive", rule_id, &dest],
        ] {
            let result = cli().current_dir(dir.path()).args(args).output().unwrap();
            assert_eq!(result.status.code(), Some(2), "{rule_id:?}/{target_id:?}: {result:?}");
            assert!(result.stderr.starts_with(b"redmi-wire-core profile-backup merge-rule"));
            assert!(!dir.path().join(&dest).exists());
        }
        let result = cli().current_dir(dir.path()).args([
            "merge-rule", &target_equals, "--priority=higher", "--", "base", "archive", rule_id, &dest,
        ]).output().unwrap();
        assert!(result.status.success(), "{result:?}");
        let merged = serde_json::from_slice::<Value>(&fs::read(dir.path().join(dest)).unwrap()).unwrap();
        assert_eq!(merged["rules"][2]["profileID"], target_id);
    }
}

#[test]
fn merge_rule_argparse_treats_dash_ids_with_ascii_spaces_as_values() {
    let dir = tempfile::tempdir().unwrap();
    for (case, id) in ["-night rule", "--not an option", "--priority x",
                       "--other=珊瑚 夜间", "-珊瑚 夜间"].into_iter().enumerate() {
        let (mut base, mut archive) = merge_fixture();
        base["profiles"][0]["id"] = json!(id);
        for rule in base["rules"].as_array_mut().unwrap() {
            rule["profileID"] = json!(id);
        }
        archive["library"]["rules"][0]["id"] = json!(id);
        let base_raw = serde_json::to_vec(&base).unwrap();
        let archive_raw = serde_json::to_vec(&archive).unwrap();
        fs::write(dir.path().join("base"), &base_raw).unwrap();
        fs::write(dir.path().join("archive"), &archive_raw).unwrap();
        let dest = format!("output-{case}");
        let result = cli().current_dir(dir.path()).args([
            "merge-rule", "base", "archive", id, &dest, "--target-profile", id, "--priority=higher",
        ]).output().unwrap();
        assert!(result.status.success(), "{id:?}: {result:?}");
        let merged = serde_json::from_slice::<Value>(&fs::read(dir.path().join(dest)).unwrap()).unwrap();
        assert_eq!(merged["rules"][2]["id"], id);
        assert_eq!(merged["rules"][2]["profileID"], id);
        assert_eq!(fs::read(dir.path().join("base")).unwrap(), base_raw);
        assert_eq!(fs::read(dir.path().join("archive")).unwrap(), archive_raw);
    }
}

#[test]
fn merge_rule_recognized_options_precede_the_ascii_space_exception() {
    let dir = tempfile::tempdir().unwrap();
    for (case, (id, positional_help)) in [
        ("-h starts", true), ("-hh starts", true), ("-h=starts here", false),
        ("--help=starts here", false), ("--priority=night mode", false),
        ("--prio=night mode", false), ("--target-profile=night mode", false),
        ("-not\u{a0}space", false), ("-not\tspace", false),
    ].into_iter().enumerate() {
        let (mut base, mut archive) = merge_fixture();
        base["profiles"][0]["id"] = json!(id);
        for rule in base["rules"].as_array_mut().unwrap() {
            rule["profileID"] = json!(id);
        }
        archive["library"]["rules"][0]["id"] = json!(id);
        fs::write(dir.path().join("base"), serde_json::to_vec(&base).unwrap()).unwrap();
        fs::write(dir.path().join("archive"), serde_json::to_vec(&archive).unwrap()).unwrap();
        let dest = format!("output-{case}");
        let target_equals = format!("--target-profile={id}");
        let positional = cli().current_dir(dir.path()).args([
            "merge-rule", &target_equals, "--priority=higher", "base", "archive", id, &dest,
        ]).output().unwrap();
        assert_eq!(positional.status.code(), Some(if positional_help { 0 } else { 2 }), "{id:?}: {positional:?}");
        if positional_help {
            assert!(positional.stdout.starts_with(b"redmi-wire-core profile-backup merge-rule"));
        }
        assert!(!dir.path().join(&dest).exists());
        let separate = cli().current_dir(dir.path()).args([
            "merge-rule", "--target-profile", id, "--priority=higher", "--", "base", "archive", id, &dest,
        ]).output().unwrap();
        assert_eq!(separate.status.code(), Some(2), "{id:?}: {separate:?}");
        assert!(!dir.path().join(&dest).exists());
        let escaped = cli().current_dir(dir.path()).args([
            "merge-rule", &target_equals, "--priority=higher", "--", "base", "archive", id, &dest,
        ]).output().unwrap();
        assert!(escaped.status.success(), "{id:?}: {escaped:?}");
        let merged = serde_json::from_slice::<Value>(&fs::read(dir.path().join(dest)).unwrap()).unwrap();
        assert_eq!(merged["rules"][2]["id"], id);
        assert_eq!(merged["rules"][2]["profileID"], id);
    }
}
