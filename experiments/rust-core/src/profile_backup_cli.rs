//! Explicit local file backup, inspection, and no-clobber restore.
use redmi_wire_core::{
    local_file::{read_regular, write_new},
    saved_profile_library::{archive, MAX_BYTES},
};
use std::{ffi::OsString, path::Path, process::ExitCode};

pub const USAGE: &str =
    "redmi-wire-core profile-backup backup SOURCE NEW_FILE\nredmi-wire-core profile-backup inspect ARCHIVE\nredmi-wire-core profile-backup restore ARCHIVE NEW_FILE";
const FAILURE: &str =
    "No destination was written. Check the source format and use a new local destination.";

fn help(arg: &OsString) -> bool {
    arg == "-h" || arg == "--help"
}

pub fn run(mut args: impl Iterator<Item = OsString>) -> ExitCode {
    let Some(action) = args.next() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    if help(&action) {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let action = match action.to_str() {
        Some("backup") => "backup",
        Some("inspect") => "inspect",
        Some("restore") => "restore",
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };

    let mut positional_only = false;
    let mut positional = Vec::with_capacity(2);
    for arg in args {
        if !positional_only {
            if help(&arg) {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            if arg == "--" {
                positional_only = true;
                continue;
            }
            if arg.as_encoded_bytes().starts_with(b"-") && arg != "-" {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
        if positional.len() == 2 || arg.is_empty() {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
        positional.push(arg);
    }
    let (source, dest) = match positional.as_slice() {
        [source, dest] if action != "inspect" => (Path::new(source), Some(Path::new(dest))),
        [source] if action == "inspect" => (Path::new(source), None),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let counts = read_regular(source, 1, MAX_BYTES).ok().and_then(|data| match dest {
        Some(dest) => {
            let (bytes, counts) = if action == "restore" {
                archive::restore(&data)
            } else {
                archive::backup(&data)
            }.ok()?;
            write_new(dest, &bytes, MAX_BYTES, ".gpro-library-").ok()?;
            Some(counts)
        }
        None => archive::inspect(&data).ok(),
    });
    let Some(counts) = counts else {
        eprintln!("{FAILURE}");
        return ExitCode::from(2);
    };
    println!(
        r#"{{"action": "{}", "device_state_transferred": false, "profiles": {}, "rules": {}}}"#,
        action,
        counts.profiles,
        counts.rules
    );
    ExitCode::SUCCESS
}
