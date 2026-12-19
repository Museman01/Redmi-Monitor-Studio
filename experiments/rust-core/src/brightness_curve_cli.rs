//! Offline review or creation of a separate local brightness curve snapshot.
use redmi_wire_core::{
    brightness_curve::{
        add_sample, calibrated_backlight, default_backlight_percent, BrightnessBucket, Curve,
        CurveStore,
    },
    local_file,
};
use serde_json::{json, Value};
use std::{
    ffi::OsString,
    fs, io,
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
};

const HELP: &str = "redmi-wire-core brightness-curve --file PATH --display ID --bucket sdr|hdr ACTION\nActions:\n  show\n  reset DESTINATION\n  add-sample DESTINATION --internal-percent PERCENT --backlight LEVEL\nUse a new local destination for a copy. No existing file or hardware is changed.";
const BAD_INPUT: &str = "Could not process the selected local curve. No existing file was changed.";
const MAX_BYTES: usize = 1024 * 1024;
const POSITIONS: [u8; 5] = [0, 25, 50, 75, 100];

enum Action {
    Show,
    Reset(PathBuf),
    AddSample {
        destination: PathBuf,
        internal_percent: f64,
        backlight: i64,
    },
}

struct Selection {
    file: PathBuf,
    display: String,
    bucket: BrightnessBucket,
}

pub fn run(mut args: impl Iterator<Item = OsString>) -> ExitCode {
    let (mut file, mut display, mut bucket) = (None::<OsString>, None::<OsString>, None::<OsString>);
    while let Some(arg) = args.next() {
        if arg == "--help" || arg == "-h" {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        if matches!(arg.to_str(), Some("show" | "reset" | "add-sample")) {
            let (Some(file), Some(display), Some(bucket)) = (file, display, bucket) else {
                return bad_usage();
            };
            let (Some(display), Some(bucket)) = (
                display.into_string().ok(),
                bucket.to_str().and_then(|b| b.parse().ok()),
            ) else {
                return bad_input();
            };
            let rest: Vec<_> = args.collect();
            if !rest.is_empty()
                && (rest[0] == "--help" || rest[0] == "-h")
            {
                println!("{HELP}");
                return ExitCode::SUCCESS;
            }
            let Some(action) = parse_action(arg.to_str().unwrap(), rest.into_iter()) else {
                return bad_usage();
            };
            let selection = Selection { file: file.into(), display, bucket };
            if let Some(output) = process(selection, action) {
                println!("{output}");
                return ExitCode::SUCCESS;
            }
            return bad_input();
        }
        let (name, value) = option_parts(&arg);
        let slot = match name {
            b"--file" => &mut file,
            b"--display" => &mut display,
            b"--bucket" => &mut bucket,
            _ => return bad_usage(),
        };
        if slot.is_some() {
            return bad_usage();
        }
        let Some(value) = value.or_else(|| {
            args.next()
                .filter(|v| v == "-" || !v.as_encoded_bytes().starts_with(b"-"))
        }) else {
            return bad_usage();
        };
        *slot = Some(value);
    }
    bad_usage()
}

fn option_parts(arg: &OsString) -> (&[u8], Option<OsString>) {
    let bytes = arg.as_encoded_bytes();
    match bytes.iter().position(|&byte| byte == b'=') {
        Some(i) => (
            &bytes[..i],
            // ASCII '=' is an encoding boundary; the value is from this OsString.
            Some(unsafe { OsString::from_encoded_bytes_unchecked(bytes[i + 1..].to_vec()) }),
        ),
        None => (bytes, None),
    }
}

fn parse_action(name: &str, mut args: impl Iterator<Item = OsString>) -> Option<Action> {
    if name == "show" {
        return args.next().is_none().then_some(Action::Show);
    }
    if name == "reset" {
        let mut dest = args.next()?;
        if dest == "--" {
            dest = args.next()?;
        } else if dest != "-" && dest.as_encoded_bytes().starts_with(b"-") {
            return None;
        }
        return args.next().is_none().then_some(Action::Reset(dest.into()));
    }
    let (mut dest, mut pct, mut backlight) = (None, None, None);
    let mut positional_only = false;
    while let Some(arg) = args.next() {
        if !positional_only {
            let (name, value) = option_parts(&arg);
            match name {
                b"--internal-percent" if pct.is_none() => {
                    pct = Some(value.or_else(|| args.next())?.to_str()?.parse().ok()?);
                    continue;
                }
                b"--backlight" if backlight.is_none() => {
                    backlight = Some(value.or_else(|| args.next())?.to_str()?.parse().ok()?);
                    continue;
                }
                b"--" if value.is_none() => {
                    positional_only = true;
                    continue;
                }
                _ if arg != "-" && name.starts_with(b"-") => return None,
                _ => (),
            }
        }
        if dest.replace(arg.into()).is_some() {
            return None;
        }
    }
    Some(Action::AddSample {
        destination: dest?,
        internal_percent: pct?,
        backlight: backlight?,
    })
}

fn process(selection: Selection, action: Action) -> Option<Value> {
    let Selection { file, display, bucket } = selection;
    let raw = local_file::read_regular(&file, 1, MAX_BYTES).ok()?;
    let store = CurveStore::decode_selected(std::str::from_utf8(&raw).ok()?).ok()?;
    let curve = store.curve(&display, bucket)?;
    let mut result = json!({"bucket": bucket.as_str(), "saved_sample_count": curve.points().len()});
    let defaults = || POSITIONS.into_iter().map(|pct| {
        Some(json!({
            "internal_percent": pct,
            "default": default_backlight_percent(f64::from(pct) / 100.0, bucket).ok()?
        }))
    }).collect::<Option<Vec<_>>>();
    let (destination, updated) = match action {
        Action::Show => {
            let mut rows = defaults()?;
            for (row, pct) in rows.iter_mut().zip(POSITIONS) {
                row["saved"] = json!(calibrated_backlight(curve, f64::from(pct) / 100.0, bucket).ok()?);
            }
            result["comparison"] = json!(rows);
            return Some(result);
        }
        Action::Reset(destination) => {
            // Reset must not interpolate the source: it can recover an unstable curve.
            result["reset_copy_saved"] = json!(true);
            result["default_curve"] = json!(defaults()?);
            (destination, Curve::default())
        }
        Action::AddSample { destination, internal_percent, backlight } => {
            if !(0.0..=100.0).contains(&internal_percent) || !(1..=100).contains(&backlight) {
                return None;
            }
            let x = internal_percent / 100.0;
            let updated = add_sample(curve, x, backlight).ok()?;
            let before = calibrated_backlight(curve, x, bucket).ok();
            let after = calibrated_backlight(&updated, x, bucket).ok()?;
            if i64::from(after) != backlight {
                return None;
            }
            result["sample_copy_saved"] = json!(true);
            result["sample"] = json!({"internal_percent": internal_percent, "before": before, "after": after});
            (destination, updated)
        }
    };
    result["new_sample_count"] = json!(updated.points().len());
    // The whole store was strictly validated, but only reserialize the selected
    // curve from its typed representation to avoid normalizing unrelated values.
    let mut snapshot: Value = serde_json::from_slice(&raw).ok()?;
    *snapshot.get_mut("displays")?.get_mut(&display)?.get_mut(bucket.as_str())? =
        serde_json::to_value(updated).ok()?;
    let mut data = serde_json::to_vec(&snapshot).ok()?;
    data.push(b'\n');
    write_new(&destination, &data).ok()?;
    Some(result)
}

fn write_new(destination: &Path, data: &[u8]) -> io::Result<()> {
    if !local_file::is_explicit_local_path(destination.as_os_str())
        || destination.file_name().is_none()
        || data.len() > MAX_BYTES
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    #[cfg(windows)]
    if destination.file_name().is_some_and(|name| name.as_encoded_bytes().contains(&b':')) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    match fs::symlink_metadata(destination) {
        Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        Err(_) => (),
    }
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut draft = tempfile::Builder::new().prefix(".gpro-curve-").tempfile_in(parent)?;
    draft.write_all(data)?;
    draft.as_file().sync_all()?;
    // Link the complete sibling without replacing an existing name even when
    // another process creates it after the check above. Drop removes the draft.
    fs::hard_link(draft.path(), destination)
}

fn bad_usage() -> ExitCode {
    eprintln!("{HELP}");
    ExitCode::from(2)
}

fn bad_input() -> ExitCode {
    eprintln!("{BAD_INPUT}");
    ExitCode::from(2)
}
