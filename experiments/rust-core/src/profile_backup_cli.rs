//! Explicit local file backup, inspection, and no-clobber restore or merge.
use redmi_wire_core::{
    local_file::{check_new_destination, is_explicit_local_path, read_regular, write_new},
    saved_profile_library::{archive::{self, MergeError, RulePriority}, MAX_BYTES},
};
use std::{ffi::{OsStr, OsString}, path::Path, process::ExitCode};

pub const USAGE: &str =
    "redmi-wire-core profile-backup backup SOURCE NEW_FILE\nredmi-wire-core profile-backup inspect ARCHIVE\nredmi-wire-core profile-backup restore ARCHIVE NEW_FILE\nredmi-wire-core profile-backup merge-profile BASE ARCHIVE PROFILE_ID NEW_FILE --priority higher|lower\nredmi-wire-core profile-backup merge-rule BASE ARCHIVE RULE_ID NEW_FILE --target-profile PROFILE_ID --priority higher|lower";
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
    match action.to_str() {
        Some("merge-profile") => return run_merge(args, MergeAction::Profile),
        Some("merge-rule") => return run_merge(args, MergeAction::Rule),
        _ => (),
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


const MERGE_PROFILE_USAGE: &str =
    "redmi-wire-core profile-backup merge-profile BASE ARCHIVE PROFILE_ID NEW_FILE --priority higher|lower";
const MERGE_RULE_USAGE: &str =
    "redmi-wire-core profile-backup merge-rule BASE ARCHIVE RULE_ID NEW_FILE --target-profile PROFILE_ID --priority higher|lower";
const NONPORTABLE_BASE: &str = "Base library has unsupported saved data. Neither input was changed.";

#[derive(Clone, Copy)]
enum MergeAction {
    Profile,
    Rule,
}

// Unicode 15.0 Decimal_Number (Nd), as used by Python 3.12's regex \d.
// Generated from unicodedata.category; see third_party/unicode-casefold/LICENSE.
const DECIMAL_RANGES: &[(u32, u32)] = &[
    (0x0030, 0x0039), (0x0660, 0x0669), (0x06f0, 0x06f9), (0x07c0, 0x07c9),
    (0x0966, 0x096f), (0x09e6, 0x09ef), (0x0a66, 0x0a6f), (0x0ae6, 0x0aef),
    (0x0b66, 0x0b6f), (0x0be6, 0x0bef), (0x0c66, 0x0c6f), (0x0ce6, 0x0cef),
    (0x0d66, 0x0d6f), (0x0de6, 0x0def), (0x0e50, 0x0e59), (0x0ed0, 0x0ed9),
    (0x0f20, 0x0f29), (0x1040, 0x1049), (0x1090, 0x1099), (0x17e0, 0x17e9),
    (0x1810, 0x1819), (0x1946, 0x194f), (0x19d0, 0x19d9), (0x1a80, 0x1a89),
    (0x1a90, 0x1a99), (0x1b50, 0x1b59), (0x1bb0, 0x1bb9), (0x1c40, 0x1c49),
    (0x1c50, 0x1c59), (0xa620, 0xa629), (0xa8d0, 0xa8d9), (0xa900, 0xa909),
    (0xa9d0, 0xa9d9), (0xa9f0, 0xa9f9), (0xaa50, 0xaa59), (0xabf0, 0xabf9),
    (0xff10, 0xff19), (0x104a0, 0x104a9), (0x10d30, 0x10d39), (0x11066, 0x1106f),
    (0x110f0, 0x110f9), (0x11136, 0x1113f), (0x111d0, 0x111d9), (0x112f0, 0x112f9),
    (0x11450, 0x11459), (0x114d0, 0x114d9), (0x11650, 0x11659), (0x116c0, 0x116c9),
    (0x11730, 0x11739), (0x118e0, 0x118e9), (0x11950, 0x11959), (0x11c50, 0x11c59),
    (0x11d50, 0x11d59), (0x11da0, 0x11da9), (0x11f50, 0x11f59), (0x16a60, 0x16a69),
    (0x16ac0, 0x16ac9), (0x16b50, 0x16b59), (0x1d7ce, 0x1d7ff), (0x1e140, 0x1e149),
    (0x1e2f0, 0x1e2f9), (0x1e4f0, 0x1e4f9), (0x1e950, 0x1e959), (0x1fbf0, 0x1fbf9),
];

fn is_decimal(c: char) -> bool {
    let cp = u32::from(c);
    let idx = DECIMAL_RANGES.partition_point(|&(_, last)| last < cp);
    DECIMAL_RANGES.get(idx).is_some_and(|&(first, _)| first <= cp)
}

fn is_negative_number(arg: &OsStr) -> bool {
    let Some(number) = arg.to_str().and_then(|value| value.strip_prefix('-')) else {
        return false;
    };
    // Python's regex $ also matches immediately before one terminal newline.
    let number = number.strip_suffix('\n').unwrap_or(number);
    let digits = match number.split_once('.') {
        Some((integer, fraction)) if integer.chars().all(is_decimal) => fraction,
        Some(_) => return false,
        None => number,
    };
    !digits.is_empty() && digits.chars().all(is_decimal)
}

fn merge_long_option(name: &str, option: &str) -> bool {
    name.starts_with("--") && name.len() > 2 && option.starts_with(name)
}

fn looks_like_merge_option(arg: &OsStr, action: MergeAction) -> bool {
    let bytes = arg.as_encoded_bytes();
    if !bytes.starts_with(b"-") || arg == "-" {
        return false;
    }
    // argparse checks recognized options (including a short help cluster and
    // long prefixes with an attached value) before its ASCII-space exception.
    let recognized = bytes.starts_with(b"-h") || arg.to_str().is_some_and(|text| {
        let name = text.split_once('=').map_or(text, |(name, _)| name);
        merge_long_option(name, "--help") || merge_long_option(name, "--priority")
            || (matches!(action, MergeAction::Rule) && merge_long_option(name, "--target-profile"))
    });
    recognized || (!is_negative_number(arg) && !bytes.contains(&b' '))
}

fn run_merge(mut args: impl Iterator<Item = OsString>, action: MergeAction) -> ExitCode {
    let usage = match action {
        MergeAction::Profile => MERGE_PROFILE_USAGE,
        MergeAction::Rule => MERGE_RULE_USAGE,
    };
    let usage_error = || {
        eprintln!("{usage}");
        ExitCode::from(2)
    };
    let show_help = || {
        println!("{usage}\nHigher puts imported rules after base rules; lower puts them before.");
        ExitCode::SUCCESS
    };
    let mut positional_only = false;
    let mut positional = Vec::with_capacity(4);
    let mut priority = None;
    let mut target = None;
    while let Some(arg) = args.next() {
        if !positional_only {
            if arg == "--" {
                positional_only = true;
                continue;
            }
            if looks_like_merge_option(&arg, action) {
                if let Some(tail) = arg.as_encoded_bytes().strip_prefix(b"-h") {
                    // In a short cluster, a repeated h followed by an explicit
                    // value is an error; otherwise the first help action exits.
                    let explicit = tail.iter().copied().find(|&b| b != b'h');
                    return if matches!(explicit, Some(b'=' | b'-')) {
                        usage_error()
                    } else {
                        show_help()
                    };
                }
                let Some(flag) = arg.to_str() else { return usage_error() };
                let (name, value) = match flag.split_once('=') {
                    Some((name, value)) => (name, Some(value)),
                    None => (flag, None),
                };
                // Mirror the Python parser's unambiguous long-option prefixes.
                if merge_long_option(name, "--help") {
                    return if value.is_none() { show_help() } else { usage_error() };
                }
                let is_priority = merge_long_option(name, "--priority");
                let is_target = matches!(action, MergeAction::Rule)
                    && merge_long_option(name, "--target-profile");
                if !is_priority && !is_target {
                    return usage_error();
                }
                let value = match value {
                    Some(v) => v.to_owned(),
                    None => {
                        let Some(v) = args.next().and_then(|v| v.into_string().ok()) else {
                            return usage_error();
                        };
                        if looks_like_merge_option(OsStr::new(&v), action) {
                            return usage_error();
                        }
                        v
                    }
                };
                if is_priority {
                    priority = match value.as_str() {
                        "higher" => Some(RulePriority::Higher),
                        "lower" => Some(RulePriority::Lower),
                        _ => return usage_error(),
                    };
                } else {
                    target = Some(value);
                }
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
    if matches!(action, MergeAction::Rule) && target.is_none() {
        return usage_error();
    }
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
    let load_archive = || read_regular(Path::new(archive), 1, MAX_BYTES).ok();
    let (verb, added_profiles, result) = match target {
        Some(target) => ("merge-rule", 0, archive::merge_rule(&base, load_archive, id, &target, priority)),
        None => ("merge-profile", 1, archive::merge_profile(&base, load_archive, id, priority)),
    };
    let (bytes, counts, added) = match result {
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
        r#"{{"action": "{verb}", "added_profiles": {added_profiles}, "added_rules": {}, "device_state_transferred": false, "imported_rule_priority": "{}", "profiles": {}, "rules": {}}}"#,
        added, priority.as_str(), counts.profiles, counts.rules
    );
    ExitCode::SUCCESS
}
