//! Replay of closed, built-in fictional scenarios with no live input or effect adapter.

use crate::{
    agent_audio::{self, AudioInspection},
    display_catalog::{self as display, Field as DisplayField},
    gaming::{self, Field as GameField},
    offline_overview::{
        Capabilities, ConnectionFacts, OfflineOverview, OverviewFixture, OverviewReport, Picture,
        Read, Reading, RefreshTicket, Rejected, Scope, Snapshot, SourceSample, Stamp,
    },
    picture::Capability,
    shell_state::{
        AppSnapshot, Connection, Event, Fact, Intent, LaunchMode, MainView, Page, ShellState, TrayView,
    },
    Source,
};
use serde_json::json;
use std::{collections::BTreeMap, fmt::Debug};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FixtureScenario {
    Normal,
    Partial,
    Disconnected,
}

impl FixtureScenario {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "normal" => Some(Self::Normal),
            "partial" => Some(Self::Partial),
            "disconnected" => Some(Self::Disconnected),
            _ => None,
        }
    }

    pub fn replay(self) -> Result<FixtureSession, String> {
        replay(self)
    }
}

pub struct FixtureSession {
    /// End-of-replay reducer for local navigation. Do not dispatch its intents.
    pub shell: ShellState,
    /// One frame per accepted refresh, plus a terminal frame after disconnect.
    pub frames: Vec<FixtureFrame>,
}

pub struct FixtureFrame {
    pub revision: u64,
    pub main: MainView,
    pub tray: TrayView,
    pub projection: Projection,
}

pub enum Projection {
    Current(Current),
    /// The connection dropped and the in-flight result was rejected as obsolete.
    Offline,
}

pub struct Current {
    pub overview: OverviewReport,
    pub picture_mode: display::State,
    pub audio: AudioInspection,
    pub game: gaming::View,
    pub crosshair_gate: gaming::ChoiceGate,
}

fn debug(value: impl Debug) -> String {
    format!("{value:?}")
}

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

fn publish_frame(
    model: &mut OfflineOverview,
    shell: &mut ShellState,
    ticket: RefreshTicket,
    batch: Batch,
) -> Result<FixtureFrame, String> {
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
    let (_, picture_mode) = display_views.into_iter()
        .find(|(field, _)| *field == DisplayField::PictureMode)
        .ok_or("missing display projection")?;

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
    let crosshair_gate = crosshair.gate;
    Ok(FixtureFrame {
        revision: stamp.revision,
        main: shell.main_view(),
        tray: shell.tray_view(),
        projection: Projection::Current(Current {
            overview: *report,
            picture_mode,
            audio,
            game,
            crosshair_gate,
        }),
    })
}

fn replay(scenario: FixtureScenario) -> Result<FixtureSession, String> {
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
    let mut frames = vec![normal];

    if scenario != FixtureScenario::Normal {
        shell.reduce(Event::Navigate(Some(Page::Game)));
        let ticket = model.begin_refresh(stamp(3), Scope::Overview).map_err(debug)?;
        if scenario == FixtureScenario::Partial {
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
            frames.push(FixtureFrame {
                revision: 4,
                main: shell.main_view(),
                tray: shell.tray_view(),
                projection: Projection::Offline,
            });
        }
    }
    Ok(FixtureSession { shell, frames })
}
