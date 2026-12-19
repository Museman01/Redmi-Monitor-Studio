//! Offline comparison of already saved profiles, without generating commands.
use redmi_wire_core::{local_file, picture::DynamicRange, saved_profile_library, saved_profile_plan, Source};
use std::{ffi::{OsStr, OsString}, path::Path, process::ExitCode};

const HELP: &str = "redmi-wire-core profile-plan --file PATH --profile ID --source dp|hdmi1|hdmi2|usb-c --signal sdr|hdr [--from-profile ID] [--include-backlight]";
const INVALID: &str = "Could not read or plan the selected saved profile; no changes made.";

#[derive(Default)]
struct Options {
    file: Option<OsString>,
    profile: Option<OsString>,
    from: Option<OsString>,
    source: Option<OsString>,
    signal: Option<OsString>,
    include_backlight: bool,
}

fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Option<Options>, ()> {
    let mut o = Options::default();
    while let Some(arg) = args.next() {
        if arg == "--help" || arg == "-h" { return Ok(None); }
        if arg == "--include-backlight" {
            o.include_backlight = true;
            continue;
        }
        let raw = arg.as_encoded_bytes();
        let (flag, inline) = raw.iter().position(|&b| b == b'=')
            .map_or((raw, None), |i| (&raw[..i], Some(&raw[i+1..])));
        let slot = match flag {
            b"--file" => &mut o.file,
            b"--profile" => &mut o.profile,
            b"--from-profile" => &mut o.from,
            b"--source" => &mut o.source,
            b"--signal" => &mut o.signal,
            _ => return Err(()),
        };
        if slot.is_some() { return Err(()); }
        let v = if let Some(raw) = inline {
            // ASCII equals marks a valid encoding boundary in this OS string.
            Some(unsafe { OsString::from_encoded_bytes_unchecked(raw.to_vec()) })
        } else {
            args.next().filter(|v| v == "-" || !v.as_encoded_bytes().starts_with(b"-"))
        };
        *slot = Some(v.ok_or(())?);
    }
    if o.file.as_deref().is_none_or(|v| !local_file::is_explicit_local_path(v))
        || o.profile.is_none() || o.source.is_none() || o.signal.is_none() {
        return Err(());
    }
    Ok(Some(o))
}

fn explain(o: Options) -> Option<String> {
    let input = match o.source.as_deref()?.to_str()? {
        "dp" => Source::Dp, "hdmi1" => Source::Hdmi1, "hdmi2" => Source::Hdmi2,
        "usb-c" => Source::UsbC, _ => return None,
    };
    let signal = match o.signal.as_deref()?.to_str()? {
        "sdr" => DynamicRange::Sdr, "hdr" => DynamicRange::Hdr, _ => return None,
    };
    let raw = local_file::read_regular(Path::new(&o.file?), 1, saved_profile_library::MAX_BYTES).ok()?;
    let lib = saved_profile_library::decode(&raw).ok()?;
    let id = o.profile.as_deref()?.to_str()?;
    let from = match o.from.as_deref() {
        Some(v) => Some(OsStr::to_str(v)?), None => None,
    };
    let report = saved_profile_plan::explain_saved(&lib, id, from, input, signal, o.include_backlight).ok()?;
    serde_json::to_string(&report).ok()
}

pub fn run(args: impl Iterator<Item = OsString>) -> ExitCode {
    match parse(args) {
        Ok(None) => { println!("{HELP}"); ExitCode::SUCCESS }
        Err(()) => { eprintln!("{HELP}"); ExitCode::from(2) }
        Ok(Some(o)) => match explain(o) {
            Some(json) => { println!("{json}"); ExitCode::SUCCESS }
            None => { eprintln!("{INVALID}"); ExitCode::from(2) }
        }
    }
}
