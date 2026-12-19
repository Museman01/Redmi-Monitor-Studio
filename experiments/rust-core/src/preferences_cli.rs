//! Offline display of four app preference values. No persistence or OS actions.
use redmi_wire_core::local_file::{is_explicit_local_path, read_regular};
use serde_json::Value;
use std::{
    ffi::OsString,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    process::ExitCode,
};

pub const USAGE: &str = "redmi-wire-core preferences --path PATH show";
const FAILURE: &str = "Preferences unchanged: could not load the selected preferences file; original retained";
const MAX_BYTES: usize = 64 * 1024;

/// Render only recognized values; an absent or invalid individual value uses the
/// Python default. A present input must be a bounded JSON object.
fn display(bytes: Option<&[u8]>) -> Option<String> {
    let values = match bytes {
        None => serde_json::Map::new(),
        Some(data) if data.len() <= MAX_BYTES => match serde_json::from_slice::<Value>(data).ok()? {
            Value::Object(values) => values,
            _ => return None,
        },
        Some(_) => return None,
    };
    let theme = match values.get("gpro.ui.appearance").and_then(Value::as_str) {
        Some("light") => "light",
        Some("dark") => "dark",
        _ => "system",
    };
    let close = match values.get("gpro.ui.closeBehavior").and_then(Value::as_str) {
        Some("quitApp") => "quitApp",
        _ => "closeWindow",
    };
    let restore = values
        .get("gpro.monitor.restoreOnConnect")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let autostart = match values.get("gpro.autostart.desired").and_then(Value::as_bool) {
        Some(true) => "true",
        Some(false) => "false",
        None => "null",
    };
    Some(format!(
        r#"{{"autostart_intent": {autostart}, "close_behavior": "{close}", "restore_on_connect": {restore}, "theme": "{theme}"}}"#
    ))
}

fn read_selected(path: &Path) -> Option<Option<Vec<u8>>> {
    if path.as_os_str().is_empty() || !is_explicit_local_path(path.as_os_str()) {
        return None;
    }
    // Missing at initial selection means defaults. A disappearing existing file,
    // including a failed guarded open, is an error rather than another default.
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Some(None),
        Ok(_) => read_regular(path, 1, MAX_BYTES).ok().map(Some),
        Err(_) => None,
    }
}

fn usage_error() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

pub fn run(mut args: impl Iterator<Item = OsString>) -> ExitCode {
    let mut path = None;
    let mut show = false;
    while let Some(arg) = args.next() {
        if arg == "--help" || arg == "-h" {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        if arg == "show" && !show {
            show = true;
        } else if !show && path.is_none() && arg == "--path" {
            let Some(value) = args.next().filter(|value| {
                value == "-" || !value.as_encoded_bytes().starts_with(b"-")
            }) else {
                return usage_error();
            };
            path = Some(PathBuf::from(value));
        } else if !show && path.is_none() {
            let Some(value) = arg.as_encoded_bytes().strip_prefix(b"--path=") else {
                return usage_error();
            };
            // The ASCII prefix ends at a native encoded-byte boundary.
            let value = unsafe { OsString::from_encoded_bytes_unchecked(value.to_vec()) };
            path = Some(PathBuf::from(value));
        } else {
            return usage_error();
        }
    }
    let Some(path) = path.filter(|_| show) else {
        return usage_error();
    };
    match read_selected(&path).and_then(|input| display(input.as_deref())) {
        Some(line) => {
            println!("{line}");
            ExitCode::SUCCESS
        }
        None => {
            eprintln!("{FAILURE}");
            ExitCode::from(2)
        }
    }
}
