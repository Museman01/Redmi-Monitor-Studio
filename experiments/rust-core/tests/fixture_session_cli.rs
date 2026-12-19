use serde_json::{json, Value};
use std::process::{Command, Output};

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_redmi-wire-core"))
        .arg("fixture-session")
        .args(args)
        .output()
        .unwrap()
}

fn report(scenario: &str) -> Value {
    let output = cli(&[scenario]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(output.stderr.is_empty());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["fixture_only"], true);
    assert_eq!(report["scenario"], scenario);
    report
}

#[test]
fn tray_refresh_feeds_shared_readback_into_the_connected_projections() {
    let result = report("normal");
    assert_eq!(result["frames"].as_array().unwrap().len(), 1);
    let frame = &result["frames"][0];
    let tray = &frame["shell"]["tray"];
    let overview = &frame["overview"];
    assert_eq!(frame["revision"], 2);
    assert_eq!(frame["shell"]["tray_open"], true);
    assert_eq!(frame["shell"]["enabled_pages"], json!(["overview","picture","audio","game","light","automation","settings"]));
    assert_eq!(tray["matches_main"], true);
    assert_eq!(tray["source"], "Known(Input(Hdmi1))");
    assert_eq!(tray["backlight"], overview["backlight"]["value"]);
    assert_eq!(tray["backlight"], 71);
    assert_eq!(tray["volume_percent"], 30);
    assert_eq!(overview["volume_native"]["value"], 15);
    assert_eq!(tray["muted"], false);
    assert_eq!(overview["hdr"]["value"], false);
    assert_eq!(frame["display"], json!({"status":"available","mode":4}));
    assert_eq!(frame["audio"]["sound_effect"], "Complete");
    let values = &frame["audio"]["page_values"];
    assert_eq!(values["volume"], overview["volume_native"]["value"]);
    assert_eq!(values["volume_max"], 50);
    assert_eq!(values["muted"], tray["muted"]);
    assert_eq!(frame["gaming"]["hdr"], overview["hdr"]["value"]);
    assert_eq!(frame["gaming"]["state"], true);
    assert_eq!(frame["gaming"]["crosshair_gate"], "Eligible");
    assert_eq!(frame["gaming"]["crosshair_style"], "WhiteDot");
}

#[test]
fn partial_refresh_hints_are_not_tray_facts_and_old_values_do_not_leak() {
    let result = report("partial");
    assert_eq!(result["frames"].as_array().unwrap().len(), 2);
    assert_eq!(result["frames"][0]["shell"]["tray"]["backlight"], 71);
    let frame = &result["frames"][1];
    let tray = &frame["shell"]["tray"];
    let overview = &frame["overview"];
    assert_eq!(frame["revision"], 3);
    assert_eq!(frame["shell"]["page"], "game");
    assert_eq!(tray["status"], "connected");
    assert_eq!(tray["matches_main"], true);
    for field in ["backlight", "volume_percent", "muted"] {
        assert!(tray[field].is_null(), "must clear {field}");
    }
    assert_eq!(tray["source"], "Unknown");
    assert_eq!(overview["backlight"], json!({"status":"hint","value":42,"evidence":"FixtureBacklightMirror"}));
    assert_eq!(overview["volume_native"]["status"], "read-failed");
    assert_eq!(overview["hdr"]["status"], "read-failed");
    assert_eq!(overview["active_source"], "SourceUnconfirmed");
    assert_eq!(frame["audio"]["page_values"], json!({}));
    assert_eq!(frame["audio"]["unavailable"], json!(["device_state","sound_effect"]));
    assert_eq!(frame["display"]["status"], "DependencyUnknown");
    assert_eq!(frame["gaming"]["crosshair_gate"], "NoContext");
    assert!(frame["gaming"]["crosshair_style"].is_null());
}

#[test]
fn disconnect_retires_inflight_data_and_replaces_tray_controls() {
    let result = report("disconnected");
    assert_eq!(result["frames"].as_array().unwrap().len(), 2);
    assert_eq!(result["frames"][0]["overview"]["status"], "current");
    let frame = &result["frames"][1];
    assert_eq!(frame["revision"], 4);
    assert_eq!(frame["retired_result"], "obsolete");
    assert_eq!(frame["overview"], json!({"status":"offline"}));
    assert_eq!(frame["shell"]["page"], "overview");
    assert_eq!(frame["shell"]["enabled_pages"], json!(["overview","automation","settings"]));
    assert_eq!(frame["shell"]["tray"], json!({"status":"connection-prompt","action":"Reconnect"}));
    for field in ["display", "audio", "gaming"] {
        assert!(frame[field].is_null());
    }
}

#[test]
fn only_closed_fixture_names_are_accepted_and_no_extra_args_are_consumed() {
    assert!(cli(&["--help"]).status.success());
    for args in [
        &[][..], &["192.0.2.1"], &["input.json"], &["--file", "input.json"],
        &["normal", "--adb", "fake"], &["partial", "disconnected"], &["--help", "normal"],
    ] {
        let output = cli(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("fixture-session"));
    }
}
