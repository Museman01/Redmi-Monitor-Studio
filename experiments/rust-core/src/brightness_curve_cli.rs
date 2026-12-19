//! Offline display of a saved brightness curve. Never changes files or hardware.
use redmi_wire_core::{
    brightness_curve::{calibrated_backlight, default_backlight_percent, BrightnessBucket, CurveStore},
    local_file,
};
use std::{ffi::OsString, path::Path, process::ExitCode};

const HELP: &str = "redmi-wire-core brightness-curve --file PATH --display ID --bucket sdr|hdr show\nShow a saved curve next to the default without changing files or hardware.";
const BAD_INPUT: &str = "Could not process the selected local curve. No existing file was changed.";

pub fn run(mut args: impl Iterator<Item = OsString>) -> ExitCode {
    let (mut file, mut display, mut bucket) = (None, None, None);
    while let Some(arg) = args.next() {
        if arg == "--help" || arg == "-h" {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        if arg == "show" && args.next().is_none() {
            let (Some(file), Some(display), Some(bucket)) = (file, display, bucket) else {
                return bad_usage();
            };
            if let Some(output) = compare(file, display, bucket) {
                println!("{output}");
                return ExitCode::SUCCESS;
            }
            eprintln!("{BAD_INPUT}");
            return ExitCode::from(2);
        }
        let name = arg.as_encoded_bytes().split(|&ch| ch == b'=').next();
        let slot = match name {
            Some(b"--file") => &mut file,
            Some(b"--display") => &mut display,
            Some(b"--bucket") => &mut bucket,
            _ => return bad_usage(),
        };
        if slot.is_some() {
            return bad_usage();
        }
        let Some(value) = arg.as_encoded_bytes().iter().position(|&ch| ch == b'=')
            .map(|i| {
                // An ASCII equals sign ends the option name on an encoding boundary.
                unsafe { OsString::from_encoded_bytes_unchecked(arg.as_encoded_bytes()[i + 1..].to_vec()) }
            })
            .or_else(|| args.next().filter(|v| v == "-" || !v.as_encoded_bytes().starts_with(b"-")))
        else {
            return bad_usage();
        };
        *slot = Some(value);
    }
    bad_usage()
}

fn compare(file: OsString, display: OsString, bucket: OsString) -> Option<serde_json::Value> {
    let bucket: BrightnessBucket = bucket.to_str()?.parse().ok()?;
    let display = display.to_str()?;
    let raw = local_file::read_regular(Path::new(&file), 1, 1024 * 1024).ok()?;
    let store = CurveStore::decode_selected(std::str::from_utf8(&raw).ok()?).ok()?;
    let curve = store.curve(display, bucket)?;
    let rows = [0, 25, 50, 75, 100].into_iter().map(|pct| {
        let x = f64::from(pct) / 100.0;
        Some(serde_json::json!({
            "internal_percent": pct,
            "default": default_backlight_percent(x, bucket).ok()?,
            "saved": calibrated_backlight(curve, x, bucket).ok()?
        }))
    }).collect::<Option<Vec<_>>>()?;
    Some(serde_json::json!({
        "bucket": bucket.as_str(), "saved_sample_count": curve.points().len(), "comparison": rows
    }))
}

fn bad_usage() -> ExitCode {
    eprintln!("{HELP}");
    ExitCode::from(2)
}
