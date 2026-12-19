//! CLI adapter for explicitly selected saved libraries. No runtime or persistence.
use redmi_wire_core::{
    local_file,
    saved_profile_library::{self, SavedProfileLibrary},
    saved_rule_day::{self, DayError, Profile, Rule, SavedSchedule},
};
use std::{ffi::OsString, path::Path, process::ExitCode};

const HELP: &str = "redmi-wire-core rule-day --file PATH --day YYYY-MM-DD [--compare PATH | --assume-starting-profile ID]\nRead-only nominal wall-clock preview of saved profile schedules.";
const INVALID: &str = "Could not read a valid local profile library or preview the requested day. No changes made.";
const TOO_LARGE: &str = "Dry-run report exceeds 256 KiB. No output written.";

#[derive(Default)]
struct Options {
    file: Option<OsString>,
    day: Option<OsString>,
    compare: Option<OsString>,
    starting_profile: Option<OsString>,
}

fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Option<Options>, ()> {
    let mut options = Options::default();
    while let Some(arg) = args.next() {
        if arg == "--help" || arg == "-h" {
            return Ok(None);
        }
        let raw = arg.as_encoded_bytes();
        let (flag, inline) = raw.iter().position(|&b| b == b'=')
            .map_or((raw, None), |index| (&raw[..index], Some(&raw[index + 1..])));
        let slot = match flag {
            b"--file" => &mut options.file,
            b"--day" => &mut options.day,
            b"--compare" => &mut options.compare,
            b"--assume-starting-profile" => &mut options.starting_profile,
            _ => return Err(()),
        };
        if slot.is_some() {
            return Err(());
        }
        let value = match inline {
            // Splitting on ASCII preserves the native encoding of the suffix.
            Some(raw) => unsafe { OsString::from_encoded_bytes_unchecked(raw.to_vec()) },
            None => args.next().filter(|value| {
                value == "-" || !value.as_encoded_bytes().starts_with(b"-")
            }).ok_or(())?,
        };
        *slot = Some(value);
    }
    if options.file.is_none() || options.day.is_none()
        || (options.compare.is_some() && options.starting_profile.is_some())
    {
        return Err(());
    }
    Ok(Some(options))
}

struct Projection<'a> {
    profiles: Vec<Profile<'a>>,
    rules: Vec<Rule<'a>>,
}

impl<'a> Projection<'a> {
    fn new(library: &'a SavedProfileLibrary) -> Self {
        let profiles = library.profiles.iter()
            .map(|p| Profile { id: &p.id, name: &p.name })
            .collect();
        let rules = library.rules.iter().map(|r| Rule {
            id: &r.id,
            profile_id: &r.profile_id,
            start_minute: r.window.start_minute,
            end_minute: r.window.end_minute,
            enabled: r.enabled,
        }).collect();
        Self { profiles, rules }
    }

    fn schedule(&self) -> SavedSchedule<'_> {
        SavedSchedule { profiles: &self.profiles, rules: &self.rules }
    }
}

fn load(path: &Path) -> Result<SavedProfileLibrary, &'static str> {
    let raw = local_file::read_regular(path, 1, saved_profile_library::MAX_BYTES)
        .map_err(|_| INVALID)?;
    saved_profile_library::decode(&raw).map_err(|_| INVALID)
}

fn preview(options: Options) -> Result<String, &'static str> {
    let Options { file, day, compare, starting_profile } = options;
    let day = day.as_deref().and_then(|day| day.to_str()).ok_or(INVALID)?;
    let starting_profile = starting_profile.as_deref()
        .map(|id| id.to_str().ok_or(INVALID)).transpose()?;
    let library = load(Path::new(file.as_deref().ok_or(INVALID)?))?;
    let before = Projection::new(&library);
    let result = if let Some(compare) = compare {
        let other = load(Path::new(&compare))?;
        let after = Projection::new(&other);
        saved_rule_day::compare_day(before.schedule(), after.schedule(), day)
    } else {
        saved_rule_day::evaluate_day(before.schedule(), day, starting_profile)
    };
    result.map_err(|error| match error {
        DayError::ReportTooLarge => TOO_LARGE,
        _ => INVALID,
    })
}

pub fn run(args: impl Iterator<Item = OsString>) -> ExitCode {
    match parse(args) {
        Ok(None) => {
            println!("{HELP}");
            ExitCode::SUCCESS
        }
        Ok(Some(options)) => match preview(options) {
            Ok(report) => {
                println!("{report}");
                ExitCode::SUCCESS
            }
            Err(message) => {
                eprintln!("{message}");
                ExitCode::from(2)
            }
        },
        Err(()) => {
            eprintln!("{HELP}");
            ExitCode::from(2)
        }
    }
}
