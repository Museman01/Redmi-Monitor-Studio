use redmi_wire_core::adb::Adb;
use redmi_wire_core::{edid, local_file};
mod agent_apk_cli;
mod brightness_curve_cli;
mod compare_read_cli;
mod fixture_session_cli;
mod log_summary_cli;
mod preferences_cli;
mod profile_backup_cli;
mod profile_plan_cli;
mod profiles_cli;
mod rule_day_cli;
use std::{env, ffi::OsString, path::PathBuf, process::ExitCode, time::Duration};

fn identify_edid(mut args: impl Iterator<Item = OsString>) -> ExitCode {
    const HELP: &str = "redmi-wire-core identify-edid --file PATH\nClassify one explicitly selected saved binary EDID without accessing a monitor.";
    let mut file = None;
    while let Some(arg) = args.next() {
        if arg == "--help" || arg == "-h" {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        if arg == "--file" && file.is_none() {
            let Some(value) = args
                .next()
                .filter(|value| value == "-" || !value.as_encoded_bytes().starts_with(b"-"))
            else {
                eprintln!("{HELP}");
                return ExitCode::from(2);
            };
            file = Some(value);
        } else if let Some(value) = arg.as_encoded_bytes().strip_prefix(b"--file=") {
            // Strip an ASCII prefix at an ASCII boundary, preserving native path encoding.
            if file.is_none() {
                file = Some(unsafe { OsString::from_encoded_bytes_unchecked(value.to_vec()) });
            } else {
                eprintln!("{HELP}");
                return ExitCode::from(2);
            }
        } else {
            eprintln!("{HELP}");
            return ExitCode::from(2);
        }
    }
    let Some(file) = file.filter(|p| local_file::is_explicit_local_path(p)) else {
        eprintln!("{HELP}");
        return ExitCode::from(2);
    };
    match edid::read_saved(std::path::Path::new(&file))
        .ok()
        .and_then(|raw| edid::classify(&raw).ok())
    {
        Some(result) => {
            println!("{}", result.to_json());
            ExitCode::SUCCESS
        }
        None => {
            eprintln!("{}", edid::CLASSIFICATION_FAILURE);
            ExitCode::from(2)
        }
    }
}


const AGENT_CONFIG_USAGE: &str = "redmi-wire-core check-agent-config --file PATH\nValidate an explicitly selected Agent deployment locally. No connection, credentials or device access.";

fn check_agent_config(mut args: impl Iterator<Item = OsString>) -> ExitCode {
    let first = args.next();
    if first.as_ref().is_some_and(|v| v == "--help" || v == "-h") && args.next().is_none() {
        println!("{AGENT_CONFIG_USAGE}");
        return ExitCode::SUCCESS;
    }
    let Some(path) = args.next().filter(|p| {
        !p.is_empty() && !p.as_encoded_bytes().starts_with(b"-") && local_file::is_explicit_local_path(p)
    }) else {
        eprintln!("{AGENT_CONFIG_USAGE}");
        return ExitCode::from(2);
    };
    if !first.is_some_and(|v| v == "--file") || args.next().is_some() {
        eprintln!("{AGENT_CONFIG_USAGE}");
        return ExitCode::from(2);
    }
    #[cfg(not(feature = "agent-verified-tls"))]
    {
        let _ = path;
        eprintln!("Agent config checking requires a build with agent-verified-tls.");
        ExitCode::from(2)
    }
    #[cfg(feature = "agent-verified-tls")]
    {
        if !valid_agent_config(std::path::Path::new(&path)) {
            eprintln!("Agent deployment could not be loaded or accepted.");
            return ExitCode::from(2);
        }
        println!("{}", r#"{"configuration":"accepted","connectionChecked":false,"credentialsChecked":false}"#);
        ExitCode::SUCCESS
    }
}

#[cfg(feature = "agent-verified-tls")]
fn valid_agent_config(path: &std::path::Path) -> bool {
    use redmi_wire_core::agent_provider::{deployment::Deployment, tls::Connector};
    Deployment::load_selected(path).is_ok_and(|route| {
        // This only initializes the same TLS configuration as the desktop reader.
        // Deliberately do not open the Connector or create a credential source.
        Connector::new(route.scope, route.route, route.tls_name, route.private_ca_der).is_ok()
    })
}

#[cfg(all(test, feature = "agent-verified-tls"))]
mod agent_config_tests {
    use super::valid_agent_config;
    use std::io::Write;

    #[test]
    fn validates_fixture_anchor_without_opening_the_route() {
        let cert: String = include_bytes!("../tests/fixtures/agent-tls/root.der")
            .iter().map(|byte| format!("{byte:02x}")).collect();
        let mut config = serde_json::json!({
            "version":1, "agentHost":"agent.example.test", "agentPort":9443,
            "deviceId":"a".repeat(32), "socket":"192.0.2.1:9443",
            "tlsName":"relay.example.test", "privateCaDerHex":cert
        });
        let save = |data: &serde_json::Value| {
            let mut file = tempfile::NamedTempFile::new().unwrap();
            writeln!(file, "{data}").unwrap();
            file
        };
        let valid = save(&config);
        assert!(valid_agent_config(valid.path()));
        let accepted = config.clone();
        // A syntactically hex DER sequence still needs the real trust parser.
        config["privateCaDerHex"] = serde_json::json!("3000");
        assert!(!valid_agent_config(save(&config).path()));
        config = accepted;
        config["credential"] = serde_json::json!("not-part-of-the-format");
        assert!(!valid_agent_config(save(&config).path()));
    }
}

fn run(mut args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let mut address = None;
    let mut executable = PathBuf::from("adb");
    while let Some(arg) = args.next() {
        if arg == "--help" || arg == "-h" {
            println!("redmi-wire-core ADDRESS[:PORT] [--adb PATH]\nRead-only device diagnostics.\nredmi-wire-core identify-edid --file PATH\nOffline saved EDID classification.\nredmi-wire-core compare-read --report PATH --expected PATH\nOffline saved report comparison.\nredmi-wire-core brightness-curve --file PATH --display ID --bucket sdr|hdr ACTION\nOffline brightness curve review or new local copy.\nredmi-wire-core verify-agent-apk --file PATH\nOffline Agent release-pin check.\nredmi-wire-core rule-day --file PATH --day YYYY-MM-DD [--compare PATH | --assume-starting-profile ID]\nOffline saved profile schedule preview.\nredmi-wire-core profile-plan --file PATH --profile ID --source INPUT --signal sdr|hdr\nOffline saved settings explanation.\nredmi-wire-core profiles --file LIB list\nredmi-wire-core profiles --file LIB rule-at HH:MM [--profile PROFILE_ID]\nredmi-wire-core profiles --file LIB export PROFILE_ID NEW_FILE\nOffline settings-only export to a new file.");
            println!("{}\nOffline portable library backup, inspection, restore, or merge.", profile_backup_cli::USAGE);
            println!("{}\nOffline read-only preference display.", preferences_cli::USAGE);
            println!("{}\nOffline runtime log counts only.", log_summary_cli::USAGE);
            println!("{AGENT_CONFIG_USAGE}");
            println!("{}", fixture_session_cli::USAGE);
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
    let mut args = env::args_os().skip(1).peekable();
    if args.peek().is_some_and(|arg| arg == "identify-edid") {
        args.next();
        return identify_edid(args);
    }
    if args.peek().is_some_and(|arg| arg == "compare-read") {
        args.next();
        return compare_read_cli::run(args);
    }
    if args.peek().is_some_and(|arg| arg == "brightness-curve") {
        args.next();
        return brightness_curve_cli::run(args);
    }
    if args.peek().is_some_and(|arg| arg == "check-agent-config") {
        args.next();
        return check_agent_config(args);
    }
    if args.peek().is_some_and(|arg| arg == "verify-agent-apk") {
        args.next();
        return agent_apk_cli::run(args);
    }
    if args.peek().is_some_and(|arg| arg == "rule-day") {
        args.next();
        return rule_day_cli::run(args);
    }
    if args.peek().is_some_and(|arg| arg == "profiles") {
        args.next();
        return profiles_cli::run(args);
    }
    if args.peek().is_some_and(|arg| arg == "profile-backup") {
        args.next();
        return profile_backup_cli::run(args);
    }
    if args.peek().is_some_and(|arg| arg == "profile-plan") {
        args.next();
        return profile_plan_cli::run(args);
    }
    if args.peek().is_some_and(|arg| arg == "preferences") {
        args.next();
        return preferences_cli::run(args);
    }
    if args.peek().is_some_and(|arg| arg == "log-summary") {
        args.next();
        return log_summary_cli::run(args);
    }
    if args.peek().is_some_and(|arg| arg == "fixture-session") {
        args.next();
        return fixture_session_cli::run(args);
    }
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => { eprintln!("ADB: {error}"); ExitCode::FAILURE }
    }
}
