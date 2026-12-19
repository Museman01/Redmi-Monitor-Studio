//! Entry point for offline comparison of two selected JSON files.
use redmi_wire_core::{compare_read, local_file};
use std::{ffi::{OsStr, OsString}, path::Path, process::ExitCode};

const HELP: &str = "redmi-wire-core compare-read --report PATH --expected PATH\nCompare a saved read report with independently recorded values.";
const FAILURE: &str = "Could not compare the selected read snapshot and expected values.";

fn option_value(arg: &OsStr, name: &str, args: &mut impl Iterator<Item = OsString>) -> Option<OsString> {
    if arg == name {
        return args.next().filter(|value| value == "-" || !value.as_encoded_bytes().starts_with(b"-"));
    }
    let raw = arg.as_encoded_bytes().strip_prefix(name.as_bytes())?.strip_prefix(b"=")?;
    // ASCII option syntax ends at an ASCII boundary in the native encoding.
    Some(unsafe { OsString::from_encoded_bytes_unchecked(raw.to_vec()) })
}

pub fn run(mut args: impl Iterator<Item = OsString>) -> ExitCode {
    let (mut report, mut expected) = (None, None);
    while let Some(arg) = args.next() {
        if arg == "--help" || arg == "-h" {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        let name = arg.as_encoded_bytes().split(|&ch| ch == b'=').next();
        let (slot, opt) = match name {
            Some(b"--report") => (&mut report, "--report"),
            Some(b"--expected") => (&mut expected, "--expected"),
            _ => return bad_usage(),
        };
        if slot.is_some() {
            return bad_usage();
        }
        let Some(path) = option_value(&arg, opt, &mut args)
            .filter(|p| local_file::is_explicit_local_path(p))
        else {
            return bad_usage();
        };
        *slot = Some(path);
    }
    let (Some(report), Some(expected)) = (report, expected) else {
        return bad_usage();
    };
    let read = |selected: &OsStr| {
        let bytes = local_file::read_regular(Path::new(selected), 1, 1024 * 1024).ok()?;
        json_text(&bytes)
    };
    let result = (|| {
        let result = compare_read::compare_saved_read_json(&read(&report)?, &read(&expected)?).ok()?;
        serde_json::to_string(&result).ok()
    })();
    if let Some(json) = result {
        println!("{json}");
        ExitCode::SUCCESS
    } else {
        eprintln!("{FAILURE}");
        ExitCode::from(2)
    }
}

fn bad_usage() -> ExitCode {
    eprintln!("{HELP}");
    ExitCode::from(2)
}

fn json_text(bytes: &[u8]) -> Option<String> {
    let utf_16 = |data: &[u8], big: bool| {
        let pairs = data.chunks_exact(2);
        if !pairs.remainder().is_empty() { return None; }
        let units: Vec<u16> = pairs.map(|b| if big {
            u16::from_be_bytes([b[0], b[1]])
        } else {
            u16::from_le_bytes([b[0], b[1]])
        }).collect();
        String::from_utf16(&units).ok()
    };
    let utf_32 = |data: &[u8], big: bool| {
        let groups = data.chunks_exact(4);
        if !groups.remainder().is_empty() { return None; }
        groups.map(|b| {
            let a = [b[0], b[1], b[2], b[3]];
            char::from_u32(if big { u32::from_be_bytes(a) } else { u32::from_le_bytes(a) })
        }).collect()
    };
    match bytes {
        [0, 0, 0xfe, 0xff, rest @ ..] => utf_32(rest, true),
        [0xff, 0xfe, 0, 0, rest @ ..] => utf_32(rest, false),
        [0xfe, 0xff, rest @ ..] => utf_16(rest, true),
        [0xff, 0xfe, rest @ ..] => utf_16(rest, false),
        [0xef, 0xbb, 0xbf, rest @ ..] => std::str::from_utf8(rest).ok().map(str::to_owned),
        [0, next, _, _, ..] if *next == 0 => utf_32(bytes, true),
        [0, _, _, _, ..] | [0, _] => utf_16(bytes, true),
        [_, 0, 0, 0, ..] => utf_32(bytes, false),
        [_, 0, _, _, ..] | [_, 0] => utf_16(bytes, false),
        _ => std::str::from_utf8(bytes).ok().map(str::to_owned),
    }
}
