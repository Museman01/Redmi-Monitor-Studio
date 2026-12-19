//! Explicit local file backup, inspection, and no-clobber restore or profile merge.
use redmi_wire_core::{
    local_file::{check_new_destination, is_explicit_local_path, read_regular, write_new},
    saved_profile_library::{archive::{self, MergeError, RulePriority}, MAX_BYTES},
};
use std::{ffi::OsString, path::Path, process::ExitCode};

pub const USAGE: &str =
    "redmi-wire-core profile-backup backup SOURCE NEW_FILE\nredmi-wire-core profile-backup inspect ARCHIVE\nredmi-wire-core profile-backup restore ARCHIVE NEW_FILE\nredmi-wire-core profile-backup merge-profile BASE ARCHIVE PROFILE_ID NEW_FILE --priority higher|lower";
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
    if action == "merge-profile" {
        return run_merge_profile(args);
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


const MERGE_USAGE: &str =
    "redmi-wire-core profile-backup merge-profile BASE ARCHIVE PROFILE_ID NEW_FILE --priority higher|lower";
const NONPORTABLE_BASE: &str = "Base library has unsupported saved data. Neither input was changed.";

fn run_merge_profile(mut args: impl Iterator<Item = OsString>) -> ExitCode {
    let usage_error = || {
        eprintln!("{MERGE_USAGE}");
        ExitCode::from(2)
    };
    let mut positional_only = false;
    let mut positional = Vec::with_capacity(4);
    let mut priority = None;
    while let Some(arg) = args.next() {
        if !positional_only {
            if help(&arg) {
                println!("{MERGE_USAGE}\nHigher puts imported rules after base rules; lower puts them before.");
                return ExitCode::SUCCESS;
            }
            if arg == "--" {
                positional_only = true;
                continue;
            }
            if arg.as_encoded_bytes().starts_with(b"-") && arg != "-" {
                let Some(flag) = arg.to_str() else { return usage_error() };
                let (name, value) = match flag.split_once('=') {
                    Some((name, value)) => (name, Some(value)),
                    None => (flag, None),
                };
                // Mirror the Python parser's unambiguous long-option prefixes.
                if name.len() <= 2 || !"--priority".starts_with(name) {
                    return usage_error();
                }
                let next;
                let raw_priority = match value {
                    Some(v) => v,
                    None => {
                        next = args.next();
                        let Some(v) = next.as_ref().and_then(|v| v.to_str()) else {
                            return usage_error();
                        };
                        v
                    }
                };
                priority = match raw_priority {
                    "higher" => Some(RulePriority::Higher),
                    "lower" => Some(RulePriority::Lower),
                    _ => return usage_error(),
                };
                continue;
            }
        }
        if positional.len() == 4 {
            return usage_error();
        }
        positional.push(arg);
    }
    let ([base, archive, id, dest], Some(priority)) = (positional.as_slice(), priority) else {
        return usage_error();
    };
    if [base, archive, dest].iter().any(|p| !is_explicit_local_path(p)) {
        return usage_error();
    }
    let Some(id) = id.to_str() else { return usage_error() };
    let failure = || {
        eprintln!("{FAILURE}");
        ExitCode::from(2)
    };
    let dest = Path::new(dest);
    if check_new_destination(dest).is_err() {
        return failure();
    }
    let Ok(base) = read_regular(Path::new(base), 1, MAX_BYTES) else { return failure() };
    let (bytes, counts, added) = match archive::merge_profile(
        &base,
        || read_regular(Path::new(archive), 1, MAX_BYTES).ok(),
        id,
        priority,
    ) {
        Ok(result) => result,
        Err(MergeError::NonportableBase) => {
            eprintln!("{NONPORTABLE_BASE}");
            return ExitCode::from(2);
        }
        Err(MergeError::Invalid(_)) => return failure(),
    };
    if write_new(dest, &bytes, MAX_BYTES, ".gpro-library-").is_err() {
        return failure();
    }
    println!(
        r#"{{"action": "merge-profile", "added_profiles": 1, "added_rules": {}, "device_state_transferred": false, "imported_rule_priority": "{}", "profiles": {}, "rules": {}}}"#,
        added, priority.as_str(), counts.profiles, counts.rules
    );
    ExitCode::SUCCESS
}
