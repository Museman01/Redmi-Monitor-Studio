//! Offline checking of an explicitly selected file; no install or signing action.
use redmi_wire_core::{agent_apk, local_file};
use std::{ffi::OsString, io, path::Path, process::ExitCode};

const HELP: &str = "redmi-wire-core verify-agent-apk --file PATH\nCheck an existing local file against the embedded Agent v2.0 release pin.";
const MISMATCH: &str = "The selected file is not a stable regular file matching the Agent v2.0 size and SHA-256 pin.";
const UNREADABLE: &str = "Could not read the selected local Agent APK.";

pub fn run(mut args: impl Iterator<Item = OsString>) -> ExitCode {
    let Some(opt) = args.next() else { return failure(HELP) };
    if opt == "--help" || opt == "-h" {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    let file = if opt == "--file" {
        args.next().filter(|v| v == "-" || !v.as_encoded_bytes().starts_with(b"-"))
    } else {
        opt.as_encoded_bytes().strip_prefix(b"--file=").map(|v| {
            // The ASCII prefix ends at a valid native encoding boundary.
            unsafe { OsString::from_encoded_bytes_unchecked(v.to_vec()) }
        })
    };
    let Some(file) = file.filter(|v| local_file::is_explicit_local_path(v)) else {
        return failure(HELP);
    };
    if args.next().is_some() { return failure(HELP); }
    let size = agent_apk::PINNED_SIZE_BYTES;
    let bytes = match local_file::read_regular(Path::new(&file), size, size) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::InvalidInput => return failure(MISMATCH),
        Err(_) => return failure(UNREADABLE),
    };
    if agent_apk::verify_pinned_apk(&bytes).is_err() { return failure(MISMATCH); }
    let sha256: String = agent_apk::PINNED_SHA256.iter().map(|b| format!("{b:02x}")).collect();
    println!("{}", serde_json::json!({
        "matched_embedded_release_pin":true, "signature_verified":false,
        "pinned_repository":agent_apk::PINNED_REPOSITORY, "pinned_tag":agent_apk::PINNED_TAG,
        "pinned_version_code":agent_apk::PINNED_VERSION_CODE, "size_bytes":size, "sha256":sha256
    }));
    ExitCode::SUCCESS
}

fn failure(message: &str) -> ExitCode {
    eprintln!("{message}");
    ExitCode::from(2)
}
