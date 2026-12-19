//! Export the approved settings of one saved profile, entirely offline.
use redmi_wire_core::{local_file, saved_profile_library};
use std::{ffi::OsString, path::Path, process::ExitCode};

const HELP: &str = "redmi-wire-core profiles --file LIB export PROFILE_ID NEW_FILE\n    Exports only the selected profile's supported settings to a new local file.";

enum Command {
    Help,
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
