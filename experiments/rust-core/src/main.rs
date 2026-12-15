use redmi_wire_core::adb::Adb;
use std::{env, path::PathBuf, process::ExitCode, time::Duration};

fn run() -> Result<(), String> {
    let mut args = env::args_os().skip(1);
    let mut address = None;
    let mut executable = PathBuf::from("adb");
    while let Some(arg) = args.next() {
        if arg == "--help" || arg == "-h" {
            println!("redmi-wire-core ADDRESS[:PORT] [--adb PATH]\nRead-only device diagnostics.");
            return Ok(());
        } else if arg == "--adb" {
            executable = args.next().ok_or("--adb requires a path")?.into();
        } else if address.is_none() && !arg.to_string_lossy().starts_with('-') {
            address = Some(arg.into_string().map_err(|_| "invalid address encoding")?);
        } else {
            return Err("unexpected argument; use --help".into());
        }
    }
    let device = Adb::new(&address.ok_or("address required; use --help")?, executable, Duration::from_secs(10))
        .map_err(|e| e.to_string())?;
    device.connect().map_err(|e| e.to_string())?;
    println!("{}", serde_json::to_string_pretty(&device.diagnose()).map_err(|e| e.to_string())?);
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => { eprintln!("ADB: {error}"); ExitCode::FAILURE }
    }
}
