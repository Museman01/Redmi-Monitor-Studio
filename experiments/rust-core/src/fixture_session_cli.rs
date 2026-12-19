//! Built-in synthetic session. This adapter has no live data source or intent dispatcher.

use redmi_wire_core::{
    agent_audio,
    display_catalog::{self as display, Field as DisplayField},
    gaming::{self, Field as GameField},
    offline_overview::{
        Capabilities, ConnectionFacts, OfflineOverview, OverviewFixture, Picture, Read, Reading,
        RefreshTicket, Rejected, Scope, Snapshot, SourceSample, Stamp,
    },
    picture::Capability,
    shell_state::{
        AppSnapshot, Connection, Event, Fact, Intent, LaunchMode, Page, ShellState, TrayBody,
    },
    Source,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::{collections::BTreeMap, ffi::OsString, fmt::Debug, process::ExitCode};

pub const USAGE: &str = "redmi-wire-core fixture-session normal|partial|disconnected\nReplay one built-in synthetic session (no device or local file inputs).";

const BASIC: &[u8] = br#"{"volume":15,"max":50,"muted":false,"backlight":71,"xiaomi_backlight":62}"#;
const SOUND: &[u8] = br#"{"activeModeId":3,"outputDevice":1,"dapSurround":0,"dapDialogueEnhance":2,"dapBassEnhance":4,"eqLevels":[0,1,2,-1,0]}"#;

#[derive(Clone, Copy)]
struct Batch {
    overview: OverviewFixture,
    state_body: Option<&'static [u8]>,
    sound_body: Option<&'static [u8]>,
}

fn batch(partial: bool) -> Batch {
    let source = Read::Observed(SourceSample {
        desktop: (!partial).then_some(false),
        external: Some(Source::Hdmi1),
    });
    let state_body = (!partial).then_some(BASIC);
    Batch {
        overview: OverviewFixture {
            before: source,
            after: source,
            picture: Read::Observed(Picture {
                mode: Some(4),
                backlight_mirror: Some(42),
                ..Default::default()
            }),
            signal_hdr: if partial { Read::Failed } else { Read::Observed(false) },
            capabilities: Capabilities {
                settings: Fact::Known(true),
                video_signal: Fact::Known(true),
            },
            device_state: match state_body.and_then(|raw| agent_audio::parse_basic(raw).ok()) {
                Some(value) => Read::Observed(value),
                None => Read::Failed,
            },
        },
        state_body,
        sound_body: (!partial).then_some(SOUND),
    }
}

fn stamp(revision: u64) -> Stamp {
    Stamp { generation: 1, revision }
}

fn connection(state: Connection) -> ConnectionFacts {
    ConnectionFacts {
        state,
        attached: Fact::Known(false),
        saved_monitor: Fact::Known(true),
    }
}

fn observed<T: Copy>(reading: Reading<T>) -> Fact<T> {
    match reading {
        Reading::Observed { value, .. } => Fact::Known(value),
        Reading::Unsupported => Fact::Unavailable,
        _ => Fact::Unknown,
    }
}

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

fn shell_json(shell: &ShellState) -> Value {
    let main = shell.main_view();
    let tray = shell.tray_view();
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

fn publish_frame(
    model: &mut OfflineOverview,
    shell: &mut ShellState,
    ticket: RefreshTicket,
    batch: Batch,
) -> Result<Value, String> {
    // No downstream views are built for rejected/stale batches. Audio bodies
    // and the overview sample always come from the same accepted refresh.
    model.publish_overview(ticket, batch.overview).map_err(debug)?;
    let view = model.view();
    let Snapshot::Current { stamp, report } = view.snapshot else {
        return Err("no current synthetic overview".into());
    };
    let light = report.brightness_volume;
    let mode = report.display_mode.mode;
    let signal = report.display_mode.signal_hdr;
    let active_source = report.input_source.active;
    // Shell volume is a percentage; overview and audio are native steps.
    let volume = light.volume.value().zip(light.volume_max.value()).map(|(value, max)| {
        ((u16::from(value) * 100 + u16::from(max) / 2) / u16::from(max)) as u8
    });
    shell.reduce(Event::Observe(AppSnapshot {
        connection: Connection::Connected,
        attached: Fact::Known(false),
        saved_monitor: view.saved_monitor,
        source_generation: Some(stamp.generation),
        source_revision: stamp.revision,
        source: observed(active_source),
        source_switch_available: Fact::Known(true),
        switching_source: Fact::Known(false),
        monitor_control: Fact::Known(true),
        // An overview display hint is deliberately not a tray readback.
        backlight: observed(light.backlight),
        volume: volume.map_or(Fact::Unknown, Fact::Known),
        muted: observed(light.muted),
        ..Default::default()
    }));

    let picture_modes = Capability { min: 0, max: 24, step: 1, writable: true };
    let display_views = display::project(
        &BTreeMap::from([(DisplayField::PictureMode, picture_modes)]),
        &mode.value().map(|m| BTreeMap::from([(DisplayField::PictureMode, m)])).unwrap_or_default(),
        signal.value(),
    );
    let display_mode = display_views.iter().find(|(field, _)| *field == DisplayField::PictureMode)
        .ok_or("missing display projection")?;
    let display_mode = match &display_mode.1 {
        display::State::Available { observation, .. } => {
            let value = match observation {
                display::Observation::Observed { value, .. } => Some(*value),
                display::Observation::Missing => None,
            };
            json!({"status":"available","mode":value})
        }
        state => json!({"status":debug(state)}),
    };

    // Pass evidence from the accepted report, not from the raw fixture or
    // inferred HDR. A source hint alone cannot establish a gaming context.
    let game = gaming::project(&gaming::Snapshot {
        context: active_source.value().map(|_| gaming::Context { generation: stamp.generation, source_epoch: 1 }),
        monitor_control: Fact::Known(true),
        signal_hdr: observed(signal),
        picture_mode: observed(mode),
        capabilities: BTreeMap::from([(GameField::Crosshair, Fact::Known(
            Capability { min: 0, max: 5, step: 1, writable: true },
        ))]),
        values: BTreeMap::from([(GameField::Crosshair, Fact::Known(2))]),
        ..Default::default()
    });
    let crosshair = game.controls.iter().find(|c| c.field == GameField::Crosshair)
        .ok_or("missing crosshair projection")?;
    let audio = agent_audio::inspect_audio(Some(&json!({"soundEffect":true})), batch.state_body, batch.sound_body);
    Ok(json!({
        "revision":stamp.revision,
        "shell":shell_json(shell),
        "overview":{
            "status":"current", "backlight":reading_json(light.backlight),
            "volume_native":reading_json(light.volume), "hdr":reading_json(report.display_mode.hdr),
            "active_source":debug(active_source), "external_hint":debug(report.input_source.last_external),
        },
        "display":display_mode,
        "audio":{"sound_effect":debug(audio.sound_effect_status),
                 "page_values":audio.page_values(),"unavailable":audio.unavailable},
        "gaming":{"state":known(game.game_mode), "hdr":known(game.hdr_domain),
                  "crosshair_gate":debug(crosshair.gate), "crosshair_style":game.crosshair_readback_style.map(debug)},
    }))
}

fn replay(scenario: &str) -> Result<Value, String> {
    let mut shell = ShellState::new(LaunchMode::Manual, Default::default());
    let mut model = OfflineOverview::default();
    model.observe_connection(stamp(1), connection(Connection::Connected)).map_err(debug)?;
    shell.reduce(Event::Observe(AppSnapshot {
        connection: Connection::Connected, source_generation: Some(1), source_revision: 1,
        ..Default::default()
    }));
    if shell.reduce(Event::OpenTray) != [Intent::RefreshTrayOverviewAndVolume] {
        return Err("tray did not request a synthetic refresh".into());
    }

    let healthy = batch(false);
    let ticket = model.begin_refresh(stamp(2), Scope::Overview).map_err(debug)?;
    let normal = publish_frame(&mut model, &mut shell, ticket, healthy)?;
    shell.reduce(Event::Navigate(Some(Page::Game)));
    let mut frames = vec![normal];

    if scenario != "normal" {
        let ticket = model.begin_refresh(stamp(3), Scope::Overview).map_err(debug)?;
        if scenario == "partial" {
            let partial = batch(true);
            frames.push(publish_frame(&mut model, &mut shell, ticket, partial)?);
        } else {
            model.observe_connection(stamp(4), connection(Connection::Disconnected)).map_err(debug)?;
            shell.reduce(Event::Observe(AppSnapshot {
                connection: Connection::Disconnected, saved_monitor: model.view().saved_monitor,
                ..Default::default()
            }));
            if model.publish_overview(ticket, healthy.overview) != Err(Rejected::Obsolete)
                || model.view().snapshot != Snapshot::Offline
            {
                return Err("retired synthetic result was not rejected".into());
            }
            frames.push(json!({
                "revision":4, "shell":shell_json(&shell), "overview":{"status":"offline"},
                "retired_result":"obsolete", "display":null, "audio":null, "gaming":null,
            }));
        }
    }
    Ok(json!({"fixture_only":true,"scenario":scenario,"frames":frames}))
}

pub fn run(mut args: impl Iterator<Item = OsString>) -> ExitCode {
    let first = args.next();
    let Some(scenario) = first.as_deref().and_then(|arg| arg.to_str()).filter(|_| args.next().is_none()) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match scenario {
        "--help" | "-h" => { println!("{USAGE}"); ExitCode::SUCCESS }
        "normal" | "partial" | "disconnected" => match replay(scenario) {
            Ok(report) => { println!("{report:#}"); ExitCode::SUCCESS }
            Err(error) => { eprintln!("Synthetic replay failed: {error}"); ExitCode::FAILURE }
        },
        _ => { eprintln!("{USAGE}"); ExitCode::from(2) }
    }
}
