//! Inspect or export saved profiles and rules, entirely offline.
use redmi_wire_core::{local_file, saved_profile_library::{self, Rule, SavedProfileLibrary, Window}};
use serde_json::{json, Value};
use std::{collections::{HashMap, HashSet}, ffi::OsString, fs, io::{self, Write}, path::Path, process::ExitCode};

const HELP: &str = "redmi-wire-core profiles --file LIB list\nredmi-wire-core profiles --file LIB rule-at HH:MM [--profile PROFILE_ID]\nredmi-wire-core profiles --file LIB export PROFILE_ID NEW_FILE\n    Inspect saved profiles and rules offline, or export supported settings to a new local file.";

enum Command {
    Help,
    List { library: OsString },
    RuleAt { library: OsString, minute: u16, profile: Option<String> },
    Export { library: OsString, id: String, destination: OsString },
}

fn parse(mut args: impl Iterator<Item = OsString>) -> Option<Command> {
    fn help(arg: &OsString) -> bool {
        arg == "--help" || arg == "-h"
    }

    let flag = args.next()?;
    if help(&flag) {
        return Some(Command::Help);
    }
    let library = if flag == "--file" {
        args.next().filter(|v| !v.as_encoded_bytes().starts_with(b"-"))?
    } else {
        let raw = flag.as_encoded_bytes().strip_prefix(b"--file=")?;
        // ASCII '=' marks an encoding boundary in this OS string.
        unsafe { OsString::from_encoded_bytes_unchecked(raw.to_vec()) }
    };
    let action = args.next()?;
    if help(&action) {
        return Some(Command::Help);
    }
    if library.is_empty() { return None; }
    if action == "list" {
        return match args.next() {
            None => Some(Command::List { library }),
            Some(arg) if help(&arg) => Some(Command::Help),
            _ => None,
        };
    }
    if action == "rule-at" {
        let mut minute = None;
        let mut profile = None;
        let mut literal = false;
        while let Some(arg) = args.next() {
            let arg = arg.into_string().ok()?;
            if !literal {
                if arg == "--help" || arg == "-h" { return Some(Command::Help); }
                if arg == "--" { literal = true; continue; }
                if let Some(value) = arg.strip_prefix("--profile=") {
                    profile = Some(value.to_owned());
                    continue;
                }
                if arg == "--profile" {
                    let value = args.next()?.into_string().ok()?;
                    if value.starts_with('-') && value != "-" { return None; }
                    profile = Some(value);
                    continue;
                }
                if arg.starts_with("--") { return None; }
            }
            if minute.is_some() { return None; }
            minute = Some(parse_minute(&arg)?);
        }
        return Some(Command::RuleAt { library, minute: minute?, profile });
    }
    if action != "export" {
        return None;
    }
    let mut id = args.next()?;
    if help(&id) {
        return Some(Command::Help);
    }
    let positional_only = id == "--";
    if positional_only {
        id = args.next()?;
    }
    let mut destination = args.next()?;
    if !positional_only {
        if help(&destination) {
            return Some(Command::Help);
        }
        if id.as_encoded_bytes().starts_with(b"-") && id != "-" {
            return None;
        }
        if destination == "--" {
            destination = args.next()?;
        } else if destination.as_encoded_bytes().starts_with(b"-") && destination != "-" {
            return None;
        }
    }
    if args.next().is_some() || library.is_empty() || destination.is_empty() {
        return None;
    }
    Some(Command::Export { library, id: id.into_string().ok()?, destination })
}

fn export(library: &Path, id: &str, destination: &Path) -> Option<()> {
    let max = saved_profile_library::MAX_BYTES;
    let data = local_file::read_regular(library, 1, max).ok()?;
    let selected = saved_profile_library::export_settings(&data, id).ok()?;
    local_file::write_new(destination, &selected, max, ".gpro-profile-").ok()
}

pub fn run(args: impl Iterator<Item = OsString>) -> ExitCode {
    match parse(args) {
        Some(Command::Help) => {
            println!("{HELP}");
            ExitCode::SUCCESS
        }
        Some(Command::List { library }) => inspect(Path::new(&library), false, list),
        Some(Command::RuleAt { library, minute, profile }) => inspect(
            Path::new(&library), profile.is_some(), |lib| rule_at(lib, minute, profile.as_deref()),
        ),
        Some(Command::Export { library, id, destination }) => {
            if export(Path::new(&library), &id, Path::new(&destination)).is_some() {
                println!(r#"{{"exported": true}}"#);
                ExitCode::SUCCESS
            } else {
                eprintln!("Could not export. Use a valid local library, exactly one matching profile ID, and a new local destination. No existing file was changed.");
                ExitCode::from(2)
            }
        }
        None => {
            eprintln!("{HELP}");
            ExitCode::from(2)
        }
    }
}

fn parse_minute(raw: &str) -> Option<u16> {
    let mut parts = raw.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
        .split(':').filter(|p| !p.is_empty());
    let number = |part: &str| if part.len() <= 20 { part.parse::<i64>().ok() } else { None };
    let h = number(parts.next()?)?;
    let m = number(parts.next()?)?;
    (parts.next().is_none() && (0..24).contains(&h) && (0..60).contains(&m))
        .then(|| (h * 60 + m) as u16)
}

fn inspect(path: &Path, require_existing: bool, view: impl FnOnce(&SavedProfileLibrary) -> Option<String>) -> ExitCode {
    let result = (|| {
        if !local_file::is_explicit_local_path(path.as_os_str()) { return None; }
        // Match empty defaults only for a path already absent at the first check.
        let doc = match fs::symlink_metadata(path) {
            Err(err) if !require_existing && err.kind() == io::ErrorKind::NotFound =>
                saved_profile_library::decode(br#"{"profiles":[],"rules":[],"applicationIncomplete":false}"#).ok()?,
            Ok(_) => saved_profile_library::decode(
                &local_file::read_regular(path, 1, saved_profile_library::MAX_BYTES).ok()?,
            ).ok()?,
            Err(_) => return None,
        };
        view(&doc)
    })();
    if let Some(output) = result {
        if writeln!(io::stdout().lock(), "{output}").is_ok() { return ExitCode::SUCCESS; }
    }
    eprintln!("Could not inspect saved profiles or rules. Check the selected local file and inputs. No files were changed.");
    ExitCode::from(2)
}

fn time(minute: u16) -> String { format!("{:02}:{:02}", minute / 60, minute % 60) }

fn contains(w: Window, minute: u16) -> bool {
    if w.start_minute > w.end_minute {
        minute >= w.start_minute || minute < w.end_minute
    } else {
        w.start_minute <= minute && minute < w.end_minute
    }
}

fn overlaps(a: Window, b: Window) -> bool {
    contains(a, b.start_minute) || contains(b, a.start_minute)
}

fn list(lib: &SavedProfileLibrary) -> Option<String> {
    const LIMIT: usize = 8 * 1024 * 1024;
    let profiles: Vec<Value> = lib.profiles.iter().map(|p| json!({
        "id": p.id, "name": p.name, "updated_at": p.updated_at,
    })).collect();
    let names: HashMap<&str, &str> = lib.profiles.iter()
        .map(|p| (p.id.as_str(), p.name.as_str())).collect();
    let mut rows: Vec<_> = lib.rules.iter().enumerate().collect();
    rows.sort_unstable_by_key(|(index, r)| (r.window.start_minute, r.window.end_minute, *index));
    let enabled: Vec<_> = lib.rules.iter().filter(|r| r.enabled).map(|r| {
        serde_json::to_string(&r.id).ok().map(|encoded| (r, encoded.len() + 1))
    }).collect::<Option<_>>()?;
    let mut output = format!("{{\"profiles\":{},\"rules\":[", serde_json::to_string(&profiles).ok()?);
    for (display_index, (index, r)) in rows.into_iter().enumerate() {
        let mut matching = Vec::new();
        let mut used = output.len();
        if r.enabled {
            for &(other, size) in &enabled {
                if other.id != r.id && overlaps(r.window, other.window) {
                    used += size;
                    if used > LIMIT { return None; }
                    matching.push(other.id.as_str());
                }
            }
        }
        if display_index != 0 { output.push(','); }
        output.push_str(&serde_json::to_string(&json!({
            "id": r.id, "profile_id": r.profile_id,
            "profile_name": names.get(r.profile_id.as_str()),
            "start": time(r.window.start_minute), "end": time(r.window.end_minute),
            "overnight": r.window.start_minute > r.window.end_minute,
            "enabled": r.enabled, "priority": index + 1, "overlaps": matching,
        })).ok()?);
        if output.len() + 4 > LIMIT { return None; }
    }
    output.push_str("]}");
    (output.len() + 2 <= LIMIT).then_some(output)
}

fn rule_at(lib: &SavedProfileLibrary, minute: u16, profile: Option<&str>) -> Option<String> {
    let winner = lib.rules.iter().rev().find(|r| r.enabled && contains(r.window, minute));
    let rule_id = winner.map(|r| r.id.as_str());
    let winner_profile = winner.map(|r| r.profile_id.as_str());
    let Some(id) = profile else {
        return serde_json::to_string(&json!({
            "matched": winner.is_some(), "rule_id": rule_id, "profile_id": winner_profile,
        })).ok();
    };
    let exactly_one = |id: &str| lib.profiles.iter().filter(|p| p.id == id).take(2).count() == 1;
    if !exactly_one(id) || winner_profile.is_some_and(|p| !exactly_one(p)) { return None; }
    let mut unique = HashSet::new();
    if !lib.rules.iter().all(|r| unique.insert(r.id.as_str())) { return None; }
    let rows: Vec<Value> = lib.rules.iter().enumerate().filter(|(_, r)| r.profile_id == id)
        .map(|(idx, r): (usize, &Rule)| {
            let status = if !r.enabled { "disabled" }
                else if !contains(r.window, minute) { "outside_window" }
                else if rule_id == Some(r.id.as_str()) { "winner" }
                else { "shadowed_by_later_rule" };
            json!({"rule_id": r.id, "priority": idx + 1, "status": status})
        }).collect();
    let json = serde_json::to_string(&json!({
        "dry_run": true, "time": time(minute), "selected_profile_wins": winner_profile == Some(id),
        "winning_rule_id": rule_id, "winning_profile_id": winner_profile,
        "selected_profile_rules": rows,
    })).ok()?;
    // Match the Python explanation's ASCII JSON budget including separators.
    use std::fmt::Write as _;
    let (mut in_string, mut escaped) = (false, false);
    let mut output = String::new();
    for c in json.chars() {
        if c.is_ascii() && c != '\u{7f}' {
            output.push(c);
            if !in_string && (c == ':' || c == ',') { output.push(' '); }
            if escaped { escaped = false; }
            else if in_string && c == '\\' { escaped = true; }
            else if c == '"' { in_string = !in_string; }
        } else {
            for u in c.encode_utf16(&mut [0; 2]) { write!(output, "\\u{u:04x}").ok()?; }
        }
        if output.len() + 2 > 64 * 1024 { return None; }
    }
    Some(output)
}
