//! JSON adapter for the built-in synthetic session.
use redmi_wire_core::{
    display_catalog as display,
    fixture_session::{FixtureFrame, FixtureScenario, Projection},
    offline_overview::Reading,
    shell_state::{Fact, MainView, Page, TrayBody, TrayView},
};
use serde::Serialize;
use serde_json::{json, Value};
use std::{ffi::OsString, fmt::Debug, process::ExitCode};

pub const USAGE: &str = "redmi-wire-core fixture-session normal|partial|disconnected\nReplay one built-in synthetic session (no device or local file inputs).";

fn reading_json<T: Copy + Serialize>(reading: Reading<T>) -> Value {
    match reading {
        Reading::Observed { value, evidence } =>
            json!({"status":"observed", "value":value, "evidence":debug(evidence)}),
        Reading::Hint { value, evidence } =>
            json!({"status":"hint", "value":value, "evidence":debug(evidence)}),
        Reading::ReadFailed => json!({"status":"read-failed"}),
        Reading::SourceUnconfirmed => json!({"status":"source-unconfirmed"}),
        Reading::Unsupported => json!({"status":"unsupported"}),
        Reading::Unknown => json!({"status":"unknown"}),
    }
}

fn debug(value: impl Debug) -> String {
    format!("{value:?}")
}

fn known<T: Serialize>(fact: Fact<T>) -> Option<T> {
    match fact { Fact::Known(v) => Some(v), _ => None }
}

fn shell_json(main: MainView, tray: TrayView) -> Value {
    let body = match tray.body {
        TrayBody::Connected(quick) => json!({
            "status":"connected", "backlight":known(quick.backlight.value),
            "volume_percent":known(quick.volume.value), "muted":known(quick.muted.value),
            "source":debug(quick.source.value), "matches_main":main.quick == Some(quick),
        }),
        TrayBody::ConnectionPrompt(action) => json!({"status":"connection-prompt", "action":debug(action)}),
    };
    json!({
        "page":main.selection.map(Page::id),
        "enabled_pages":main.sidebar.iter().filter_map(|(p,on)| on.then_some(p.id())).collect::<Vec<_>>(),
        "tray_open":tray.open,
        "tray":body,
    })
}

fn frame_json(frame: &FixtureFrame) -> Value {
    let shell = shell_json(frame.main, frame.tray);
    let revision = frame.revision;
    let Projection::Current(frame) = &frame.projection else {
        return json!({
            "revision":frame.revision, "shell":shell, "overview":{"status":"offline"},
            "retired_result":"obsolete", "display":null, "audio":null, "gaming":null,
        });
    };
    let report = &frame.overview;
    let light = report.brightness_volume;
    let active_source = report.input_source.active;
    let display_mode = match &frame.picture_mode {
        display::State::Available { observation, .. } => {
            let value = match observation {
                display::Observation::Observed { value, .. } => Some(*value),
                display::Observation::Missing => None,
            };
            json!({"status":"available","mode":value})
        }
        state => json!({"status":debug(state)}),
    };

    json!({
        "revision":revision,
        "shell":shell,
        "overview":{
            "status":"current", "backlight":reading_json(light.backlight),
            "volume_native":reading_json(light.volume), "hdr":reading_json(report.display_mode.hdr),
            "active_source":debug(active_source), "external_hint":debug(report.input_source.last_external),
        },
        "display":display_mode,
        "audio":{"sound_effect":debug(frame.audio.sound_effect_status),
                 "page_values":frame.audio.page_values(),"unavailable":frame.audio.unavailable},
        "gaming":{"state":known(frame.game.game_mode), "hdr":known(frame.game.hdr_domain),
                  "crosshair_gate":debug(frame.crosshair_gate), "crosshair_style":frame.game.crosshair_readback_style.map(debug)},
    })
}

pub fn run(mut args: impl Iterator<Item = OsString>) -> ExitCode {
    let first = args.next();
    let Some(scenario) = first.as_deref().and_then(|arg| arg.to_str()).filter(|_| args.next().is_none()) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match scenario {
        "--help" | "-h" => { println!("{USAGE}"); ExitCode::SUCCESS }
        name => match FixtureScenario::parse(name).map(FixtureScenario::replay) {
            Some(Ok(session)) => {
                let frames = session.frames.iter().map(frame_json).collect::<Vec<_>>();
                let report = json!({"fixture_only":true,"scenario":scenario,"frames":frames});
                println!("{report:#}");
                ExitCode::SUCCESS
            }
            Some(Err(error)) => { eprintln!("Synthetic replay failed: {error}"); ExitCode::FAILURE }
            None => { eprintln!("{USAGE}"); ExitCode::from(2) }
        },
    }
}
