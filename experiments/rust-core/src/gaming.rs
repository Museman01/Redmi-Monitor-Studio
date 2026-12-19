//! Offline D09 GamingView projection. No device commands, hooks, timer execution,
//! or rendering. A requested value and a read-back setting are not visible OSD proof.
//!
//! MIT adaptation of silence1422/GProCopilot @ 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d:
//! GamingView, GamePreset, ControlOptionCatalog, MonitorSnapshot, CrosshairStyleIcon;
//! see third_party/gprocopilot/LICENSE. Raw IDs cross-checked against Python 46e0193.

use crate::display_catalog::{hdr_state, OptionItem};
use crate::picture::Capability;
use crate::shell_state::Fact;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Field {
    Preset,
    Crosshair,
    DynamicCrosshair,
    Scope,
    ScopeNight,
    Mode320,
    FreeSync,
    FpsCounter,
    Stopwatch,
    Timer,
}

use Field::*;
pub const ORDER: [Field; 10] = [
    Preset, Crosshair, DynamicCrosshair, Scope, ScopeNight, Mode320, FreeSync,
    FpsCounter, Stopwatch, Timer,
];

const fn option(value: i32, label: &'static str) -> OptionItem {
    OptionItem { value, label }
}

const PRESET_SDR: [OptionItem; 6] = [
    option(10, "个人设定"), option(64, "FPS"), option(65, "RPG"),
    option(66, "RTS"), option(67, "MOBA"), option(68, "SPT"),
];
const PRESET_HDR: [OptionItem; 6] = [
    option(16, "个人设定"), option(25, "FPS"), option(26, "RPG"),
    option(27, "RTS"), option(28, "MOBA"), option(29, "SPT"),
];
const SWITCH: [OptionItem; 2] = [option(0, "关"), option(1, "开")];

const CROSSHAIR: &[OptionItem] = &[option(0, "关"), option(1, "准星一"), option(2, "准星二"),
    option(3, "准星三"), option(4, "准星四"), option(5, "准星五")];
const SCOPE: &[OptionItem] = &[option(0, "关"), option(1, "1.1x"), option(3, "1.3x"),
    option(5, "1.5x"), option(7, "1.7x"), option(10, "2.0x")];
const FPS_COUNTER: &[OptionItem] = &[option(0, "关"), option(1, "刷新率"), option(2, "柱状图")];
const TIMER: &[OptionItem] = &[option(0, "关"), option(60, "1分钟"), option(300, "5分钟"),
    option(1800, "30分钟"), option(3600, "60分钟")];

/// Preset values are MTK read-back IDs, not UI scene IDs or preset ordinals.
pub fn catalog(field: Field, hdr: Option<bool>) -> Option<&'static [OptionItem]> {
    Some(match field {
        Preset => if hdr? { &PRESET_HDR } else { &PRESET_SDR },
        Crosshair => CROSSHAIR,
        Scope => SCOPE,
        FpsCounter => FPS_COUNTER,
        Timer => TIMER,
        DynamicCrosshair | ScopeNight | Mode320 | FreeSync | Stopwatch => &SWITCH,
    })
}

fn preset_domain(raw: i32) -> Option<bool> {
    if PRESET_SDR.iter().any(|o| o.value == raw) { Some(false) }
    else if PRESET_HDR.iter().any(|o| o.value == raw) { Some(true) }
    else { None }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CrosshairStyle {
    Off,
    WhiteRingDot,
    WhiteDot,
    WhiteCrossDot,
    GreenChevron,
    GreenHollowCross,
}

impl CrosshairStyle {
    fn from_index(index: i32) -> Option<Self> {
        Some(match index {
            0 => Self::Off,
            1 => Self::WhiteRingDot,
            2 => Self::WhiteDot,
            3 => Self::WhiteCrossDot,
            4 => Self::GreenChevron,
            5 => Self::GreenHollowCross,
            _ => return None,
        })
    }
}

/// Session generation and source epoch are assigned by one synthetic feed.
/// Change either component on reconnect, target change, or source transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Context {
    pub generation: u64,
    pub source_epoch: u64,
}

/// Caller supplies at most its latest still-pending request; clear it on
/// completion, cancellation, or supersession. Projection never confirms it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingCrosshair {
    pub context: Context,
    pub index: i32,
}

/// Source-aware, already-decoded competitive flag. The adapter must normalize
/// with its validated active input; this API accepts no HDMI/DP/USB-C raw IDs.
#[derive(Clone, Copy, Debug, Default)]
pub struct CompetitiveFlag {
    pub readback: Fact<bool>,
    /// Capability for the logical flag, not a raw EDID/JNI value range.
    pub support: Fact<ToggleCapability>,
}

#[derive(Clone, Copy, Debug)]
pub struct ToggleCapability {
    pub can_select_off: bool,
    pub can_select_on: bool,
    pub writable: bool,
}

#[derive(Default)]
pub struct Snapshot {
    /// No active context is different from an active context with missing facts.
    pub context: Option<Context>,
    pub monitor_control: Fact<bool>,
    pub preset_exclusive: bool,
    pub signal_hdr: Fact<bool>,
    /// Normalized UI scene (not MTK), from this same source/session.
    pub picture_mode: Fact<i32>,
    /// MTK scenario fallback for game-state and preset readback.
    pub preset_scenario: Fact<i32>,
    /// Non-competitive fields only. Competitive entries here are ignored.
    /// Missing capability is unknown; an explicit unavailable capability is unsupported.
    pub capabilities: BTreeMap<Field, Fact<Capability>>,
    /// Non-competitive fields only. Competitive entries here are ignored.
    /// Missing readback is unknown, not zero or off.
    pub values: BTreeMap<Field, Fact<i32>>,
    pub mode_320: CompetitiveFlag,
    pub freesync: CompetitiveFlag,
    /// A local preference, not a readback or a toggle operation.
    pub link_vrr: Fact<bool>,
    pub pending_crosshair: Option<PendingCrosshair>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChoiceGate {
    NoContext,
    UnknownSupport,
    Unsupported,
    DomainUnavailable,
    NoCompatibleOptions,
    ControlUnknown,
    ControlUnavailable,
    ReadOnly,
    PresetExclusive,
    NeedsCompetitiveReadback,
    LinkedPeerUnavailable,
    LinkPreferenceUnknown,
    LinkPreferenceUnavailable,
    Eligible,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Observation {
    Unknown,
    Unavailable,
    Unsupported,
    /// Unrecognized values do not become options or turn into Off.
    Unrecognized(i32),
    OutsideDomain(i32),
    Known(OptionItem),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Control {
    pub field: Field,
    pub gate: ChoiceGate,
    pub options: Vec<OptionItem>,
    pub readback: Observation,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    /// Known(false) is upstream's non-game warning: assistance may not take
    /// effect. That is not a blanket ban on editing these settings.
    pub game_mode: Fact<bool>,
    /// Signal readback takes precedence over inference from normalized scene.
    pub hdr_domain: Fact<bool>,
    pub active_preset: Observation,
    pub controls: Vec<Control>,
    pub link_vrr: Fact<bool>,
    /// Display descriptors only. Pending never replaces readback.
    pub crosshair_readback_style: Option<CrosshairStyle>,
    pub crosshair_pending_style: Option<CrosshairStyle>,
}

fn accepted(cap: Capability, value: i32) -> bool {
    cap.step > 0 && value >= cap.min && value <= cap.max
        && (i64::from(value) - i64::from(cap.min)) % i64::from(cap.step) == 0
}

fn observation(raw: Fact<i32>, choices: &[OptionItem], known: &[OptionItem]) -> Observation {
    let value = match raw {
        Fact::Unknown => return Observation::Unknown,
        Fact::Unavailable => return Observation::Unavailable,
        Fact::Known(v) => v,
    };
    if let Some(option) = choices.iter().find(|o| o.value == value) {
        Observation::Known(*option)
    } else if known.iter().any(|o| o.value == value) {
        Observation::OutsideDomain(value)
    } else {
        Observation::Unrecognized(value)
    }
}

fn values(s: &Snapshot, field: Field) -> Fact<i32> {
    s.values.get(&field).copied().unwrap_or_default()
}

fn project_control(s: &Snapshot, field: Field, hdr: Fact<bool>) -> Control {
    let mut row = Control {
        field, gate: ChoiceGate::NoContext, options: Vec::new(), readback: Observation::Unavailable,
    };
    if s.context.is_none() { return row; }
    use ChoiceGate::*;
    let competitive = match field {
        Mode320 => Some(s.mode_320),
        FreeSync => Some(s.freesync),
        _ => None,
    };
    let cap = competitive.map_or_else(
        || s.capabilities.get(&field).copied().unwrap_or_default(),
        |flag| match flag.support {
            Fact::Known(t) => Fact::Known(Capability {
                min: i32::from(!t.can_select_off), max: i32::from(t.can_select_on),
                step: 1, writable: t.writable,
            }),
            Fact::Unknown => Fact::Unknown,
            Fact::Unavailable => Fact::Unavailable,
        },
    );
    let cap = match cap {
        Fact::Unknown => {
            row.gate = UnknownSupport;
            row.readback = Observation::Unknown;
            return row;
        }
        Fact::Unavailable => {
            row.gate = Unsupported;
            row.readback = Observation::Unsupported;
            return row;
        }
        Fact::Known(cap) => cap,
    };
    let hdr = if let Fact::Known(v) = hdr { Some(v) } else { None };
    let base = catalog(field, hdr);
    row.options = base.unwrap_or_default().iter().copied().filter(|o| accepted(cap, o.value)).collect();
    let mut raw = competitive.map_or_else(|| values(s, field), |flag| match flag.readback {
        Fact::Known(v) => Fact::Known(i32::from(v)),
        Fact::Unknown => Fact::Unknown,
        Fact::Unavailable => Fact::Unavailable,
    });
    let known: Vec<_> = if field == Preset {
        if !matches!(raw, Fact::Known(v) if preset_domain(v).is_some()) {
            match s.preset_scenario {
                Fact::Known(v) if preset_domain(v).is_some() => raw = s.preset_scenario,
                fallback if raw == Fact::Unknown => raw = fallback,
                _ => {}
            }
        }
        PRESET_SDR.into_iter().chain(PRESET_HDR).collect()
    } else {
        base.unwrap_or_default().to_vec()
    };
    row.readback = observation(raw, &row.options, &known);
    row.gate = if base.is_none() { DomainUnavailable }
        else if row.options.is_empty() { NoCompatibleOptions }
        else if matches!(s.monitor_control, Fact::Known(false) | Fact::Unavailable) { ControlUnavailable }
        else if s.monitor_control == Fact::Unknown { ControlUnknown }
        else if !cap.writable { ReadOnly }
        else if s.preset_exclusive { PresetExclusive }
        else if competitive.is_some_and(|flag| !matches!(flag.readback, Fact::Known(_))) {
            NeedsCompetitiveReadback
        } else { Eligible };
    row
}

fn status(s: &Snapshot) -> (Fact<bool>, Fact<bool>) {
    if s.context.is_none() { return (Fact::Unavailable, Fact::Unavailable); }
    let scene = match s.picture_mode {
        Fact::Known(v @ (0..=24)) => Some(v),
        _ => None,
    };
    // An unrecognized primary scene is not evidence of non-game mode.
    let game = match (scene, s.picture_mode, s.preset_scenario) {
        (Some(v), _, _) => Fact::Known(matches!(v, 4 | 15 | 19)),
        (_, Fact::Known(_), _) => Fact::Unknown,
        (_, _, Fact::Known(v)) if preset_domain(v).is_some() || v == 13 => Fact::Known(true),
        // Explicit MTK entries in MonitorHardwareSpec.pictureModeMtkToUI.
        // Recognized game values were handled above; unknown passthrough IDs
        // are not evidence of a non-game scene.
        (_, _, Fact::Known(0..=35 | 55 | 59 | 61 | 64..=73 | 75 | 76)) => Fact::Known(false),
        (_, Fact::Unavailable, Fact::Unavailable) => Fact::Unavailable,
        _ => Fact::Unknown,
    };
    let hdr = match s.signal_hdr {
        Fact::Known(v) => Fact::Known(v),
        fact => hdr_state(None, scene).map_or(fact, Fact::Known),
    };
    (game, hdr)
}

pub fn project(s: &Snapshot) -> View {
    let (game_mode, signal_hdr) = status(s);
    let mut controls: Vec<_> = ORDER.into_iter().map(|f| project_control(s, f, signal_hdr)).collect();
    let link_vrr = s.link_vrr;
    let kind = |field| controls.iter().find(|row| row.field == field).unwrap();
    let vrr = [kind(Mode320), kind(FreeSync)];
    let pair_eligible = vrr.iter().all(|r| r.gate == ChoiceGate::Eligible);
    let shared_options: Vec<_> = vrr[0].options.iter().copied()
        .filter(|o| vrr[1].options.contains(o)).collect();
    let crosshair = kind(Crosshair);
    let style = match crosshair.readback {
        Observation::Known(o) => CrosshairStyle::from_index(o.value),
        _ => None,
    };
    let pending = s.pending_crosshair.filter(|p| Some(p.context) == s.context)
        .filter(|p| crosshair.gate == ChoiceGate::Eligible
            && crosshair.options.iter().any(|o| o.value == p.index))
        .and_then(|p| CrosshairStyle::from_index(p.index));
    let preset = kind(Preset);
    let active_preset = match game_mode {
        Fact::Known(true) => preset.readback,
        Fact::Known(false) | Fact::Unavailable => Observation::Unavailable,
        Fact::Unknown => Observation::Unknown,
    };
    for row in controls.iter_mut().filter(|r| matches!(r.field, Mode320 | FreeSync)) {
        if row.gate != ChoiceGate::Eligible { continue; }
        match link_vrr {
            Fact::Known(true) if pair_eligible && !shared_options.is_empty() =>
                row.options.clone_from(&shared_options),
            Fact::Known(true) => row.gate = ChoiceGate::LinkedPeerUnavailable,
            Fact::Unknown => row.gate = ChoiceGate::LinkPreferenceUnknown,
            Fact::Unavailable => row.gate = ChoiceGate::LinkPreferenceUnavailable,
            Fact::Known(false) => {}
        }
    }
    View {
        game_mode, hdr_domain: signal_hdr, active_preset, controls, link_vrr,
        crosshair_readback_style: style, crosshair_pending_style: pending,
    }
}
