use std::{fs, path::Path, process::{Command, Output}};

fn fixture_edid(vendor: [u8; 3], product: u16, extensions: u8) -> Vec<u8> {
    let mut data = vec![0; 128 * (usize::from(extensions) + 1)];
    data[..8].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 0]);
    let pnp = vendor.into_iter().zip([10, 5, 0]).fold(0_u16, |pnp, (letter, shift)| {
        pnp | (u16::from(letter - b'@') << shift)
    });
    data[8..10].copy_from_slice(&pnp.to_be_bytes());
    data[10..12].copy_from_slice(&product.to_le_bytes());
    data[12..16].copy_from_slice(b"S3CR");
    data[54..59].copy_from_slice(&[0, 0, 0, 0xFC, 0]);
    data[59..72].copy_from_slice(b"PRIVATE-TEXT\n");
    data[126] = extensions;
    for (i, block) in data.chunks_exact_mut(128).enumerate() {
        if i > 0 {
            block[0] = 2;
        }
        block[127] = 0_u8.wrapping_sub(block[..127].iter().copied().fold(0_u8, u8::wrapping_add));
    }
    data
}

fn cmd() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_redmi-wire-core"));
    // If the offline path were delegated to ADB, the diagnostic could not run.
    command.env("PATH", "");
    command.arg("identify-edid");
    command
}

fn run(path: &Path) -> Output {
    cmd().arg("--file").arg(path).output().unwrap()
}

fn assert_failure(output: Output) {
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(output.stdout, b"");
    assert_eq!(output.stderr, b"Could not classify the selected binary EDID.\n");
}

#[test]
fn installed_cli_has_exact_python_output_schema_and_does_not_mutate_input() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("private-edid.bin");
    for (vendor, product, identifier, qualification, model) in [
        (*b"XMI", 0x3009, "XMI3009", "reference_model_only", "\"G Pro 27U 2026\""),
        (*b"XMI", 0x27B3, "XMI27B3", "older_model_read_only", "\"G Pro 27U\""),
        (*b"XYZ", 0x3009, "XYZ3009", "unrecognized", "null"),
        (*b"XMI", 0x0000, "XMI0000", "unrecognized", "null"),
    ] {
        let raw = fixture_edid(vendor, product, 1);
        fs::write(&file, &raw).unwrap();
        let output = run(&file);
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!("{{\"edid_identifier\": \"{identifier}\", \"firmware_verified\": false, \"input\": \"saved_binary_edid\", \"live_identity_verified\": false, \"qualification\": \"{qualification}\", \"registry_model\": {model}, \"write_compatibility_verified\": false}}\n")
        );
        assert_eq!(fs::read(&file).unwrap(), raw);
    }
}

#[test]
fn invalid_input_fails_closed_without_echoing_the_path_and_maximum_size_is_accepted() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("private-edid.bin");
    let valid = fixture_edid(*b"XMI", 0x3009, 1);
    let mut bad_header = valid.clone();
    bad_header[0] = 1;
    let mut bad_base_checksum = valid.clone();
    bad_base_checksum[127] ^= 1;
    let mut bad_extension_checksum = valid.clone();
    bad_extension_checksum[255] ^= 1;
    for raw in [
        bad_header,
        bad_base_checksum,
        bad_extension_checksum,
        valid[..128].to_vec(),
        fixture_edid(*b"XM@", 0x3009, 0),
        vec![0; 127],
        vec![0; 32769],
    ] {
        fs::write(&file, &raw).unwrap();
        assert_failure(run(&file));
        assert_eq!(fs::read(&file).unwrap(), raw);
    }
    let largest = fixture_edid(*b"XMI", 0x3009, 255);
    fs::write(&file, largest).unwrap();
    assert!(run(&file).status.success());
    assert_failure(run(dir.path()));
    assert_failure(run(&dir.path().join("missing")));
}

#[cfg(unix)]
#[test]
fn rejects_leaf_symlink_and_fifo() {
    use std::{ffi::CString, os::unix::{ffi::OsStrExt, fs::symlink}};
    let dir = tempfile::tempdir().unwrap();
    let actual = dir.path().join("saved.bin");
    let link = dir.path().join("link.bin");
    fs::write(&actual, fixture_edid(*b"XMI", 0x3009, 0)).unwrap();
    symlink(&actual, &link).unwrap();
    assert_failure(run(&link));

    let fifo = dir.path().join("fifo");
    let c_path = CString::new(fifo.as_os_str().as_bytes()).unwrap();
    // The CString stays alive and points to a terminated filesystem path.
    assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
    assert_failure(run(&fifo));
}

#[test]
fn argument_errors_cannot_fall_through_to_adb() {
    assert!(cmd().arg("--help").output().unwrap().status.success());
    for args in [
        vec![],
        vec!["192.0.2.10"],
        vec!["--adb", "fake-adb"],
        vec!["--file", "https://example.invalid/private-edid.bin"],
        vec!["--file", r"\\server\share\private-edid.bin"],
        vec!["--file", r"\\?\C:\private-edid.bin"],
        vec!["--file", r"/\server\private-edid.bin"],
    ] {
        let out = cmd().args(&args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty());
        let error = String::from_utf8(out.stderr).unwrap();
        assert!(error.contains("redmi-wire-core identify-edid"));
        assert!(!error.contains("ADB:"));
        assert!(!error.contains("private-edid"));
    }

    let dir = tempfile::tempdir().unwrap();
    let valid = dir.path().join("saved.bin");
    fs::write(&valid, fixture_edid(*b"XMI", 0x3009, 0)).unwrap();
    let malformed = cmd()
        .args(["--file", "--bogus", "--file"])
        .arg(valid)
        .output()
        .unwrap();
    assert_eq!(malformed.status.code(), Some(2));
    assert!(malformed.stdout.is_empty());
    assert!(String::from_utf8_lossy(&malformed.stderr).contains("redmi-wire-core identify-edid"));
}
