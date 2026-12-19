//! Offline audio page, typed edit previews, and scoped synthetic comparisons.
//! No operation in this module reads or changes a device or system audio route.

use crate::agent_audio::{inspect_audio, AudioInspection, IntegerId, Observation};
use std::{num::NonZeroU64, sync::Arc};

pub const EQ_HZ: [u16; 5] = [120, 500, 1500, 4500, 10000];

const EQ_FIELDS: [&str; 5] = [
    "eq_band120", "eq_band500", "eq_band1500", "eq_band4500", "eq_band10000",
];

macro_rules! choices {
    ($name:ident { $($variant:ident = $id:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        #[repr(u8)]
        pub enum $name { $($variant = $id),+ }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            pub fn from_id(id: i64) -> Option<Self> {
                match id {
                    $($id => Some(Self::$variant),)+
                    _ => None,
                }
            }

            pub const fn id(self) -> u8 { self as u8 }
        }
    };
}

choices!(SoundMode {
    Standard = 0, Cinema = 1, News = 2, Music = 3, Opera = 4, Custom = 100,
});
choices!(MonitorOutput { Speakers = 0, Headphones = 5, HdmiEarc = 8 });

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reading<T> {
    Known(T),
    Unknown,
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice<T> {
    Listed(T),
    /// A real reported vendor ID, not a selectable value or capability flag.
    Unlisted(IntegerId),
}

/// Monitor's output picker and the host's default audio route are independent.
/// This classification is supplied by a fixture, never inferred from a picker.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HostRoute {
    TargetMonitor,
    Other,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SoundSupport {
    Advertised,
    Unsupported,
    #[default]
    Unknown,
}

/// Caller-supplied identity and connection generation of a synthetic session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scope {
    pub target: NonZeroU64,
    pub generation: NonZeroU64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Context {
    /// None means disconnected or unscoped.
    pub session: Option<Scope>,
    pub preset_exclusive: bool,
    pub sound_support: SoundSupport,
    /// Informational for this page; basic and advanced page edits do not
    /// require the host to be routed to the monitor.
    pub host_route: HostRoute,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    Available,
    NoSession,
    PresetExclusive,
    CapabilityUnknown,
    Unsupported,
}

impl Context {
    pub fn gate(self, advanced: bool) -> Gate {
        if self.session.is_none() {
            Gate::NoSession
        } else if self.preset_exclusive {
            Gate::PresetExclusive
        } else if !advanced || self.sound_support == SoundSupport::Advertised {
            Gate::Available
        } else if self.sound_support == SoundSupport::Unknown {
            Gate::CapabilityUnknown
        } else {
            Gate::Unsupported
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioPage {
    pub host_route: HostRoute,
    pub basic_gate: Gate,
    pub advanced_gate: Gate,
    pub volume: Reading<u8>,
    pub muted: Reading<bool>,
    pub monitor_output: Reading<Choice<MonitorOutput>>,
    pub mode: Reading<Choice<SoundMode>>,
    /// Surround, dialogue, bass.
    pub dap: [Reading<u8>; 3],
    /// Fixed order given by EQ_HZ.
    pub eq: [Reading<i8>; 5],
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Bodies<'a> {
    pub basic: Option<&'a [u8]>,
    pub sound: Option<&'a [u8]>,
}

fn known<T>(value: Option<T>) -> Reading<T> {
    value.map_or(Reading::Unknown, Reading::Known)
}

fn number(audio: &AudioInspection, key: &str) -> Option<i64> {
    match audio.values.get(key)? {
        Observation::Integer(value) => Some(*value),
        _ => None,
    }
}

fn choice<T>(
    audio: &AudioInspection,
    key: &str,
    from_id: impl FnOnce(i64) -> Option<T>,
) -> Reading<Choice<T>> {
    match audio.values.get(key) {
        Some(Observation::OpenInteger(id)) => Reading::Known(
            id.as_str().parse().ok().and_then(from_id).map_or_else(
                || Choice::Unlisted(id.clone()),
                Choice::Listed,
            ),
        ),
        _ => Reading::Unknown,
    }
}

pub fn project(context: Context, bodies: Bodies<'_>) -> AudioPage {
    let scoped = context.session.is_some();
    let sound = (scoped && context.sound_support == SoundSupport::Advertised)
        .then_some(bodies.sound).flatten();
    // The explicit D08 capability check above takes precedence over #95's
    // legacy provisional support when the capability member is absent.
    let audio = inspect_audio(None, scoped.then_some(bodies.basic).flatten(), sound);
    let unsupported = context.sound_support == SoundSupport::Unsupported;
    AudioPage {
        host_route: context.host_route,
        basic_gate: context.gate(false),
        advanced_gate: context.gate(true),
        volume: known(number(&audio, "volume").and_then(|v| u8::try_from(v).ok())),
        muted: known(match audio.values.get("muted") {
            Some(Observation::Boolean(muted)) => Some(*muted),
            _ => None,
        }),
        monitor_output: if unsupported { Reading::Unsupported } else {
            choice(&audio, "audio_output_device", MonitorOutput::from_id)
        },
        mode: if unsupported { Reading::Unsupported } else {
            choice(&audio, "sound_mode", SoundMode::from_id)
        },
        dap: ["dap_surround", "dap_dialogue_enhance", "dap_bass_enhance"].map(|key| {
            if unsupported { Reading::Unsupported } else {
                known(number(&audio, key).and_then(|v| u8::try_from(v).ok()))
            }
        }),
        eq: EQ_FIELDS.map(|key| {
            if unsupported { Reading::Unsupported } else {
                known(number(&audio, key).and_then(|v| i8::try_from(v).ok()))
            }
        }),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Effect { Surround = 0, Dialogue = 1, Bass = 2 }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Band { Hz120 = 0, Hz500 = 1, Hz1500 = 2, Hz4500 = 3, Hz10000 = 4 }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edit<'a> {
    Volume(i64),
    Mute(bool),
    Output(MonitorOutput),
    Mode(SoundMode),
    Dap(Effect, i64),
    Eq(&'a [(Band, i64)]),
    ResetEq,
}

impl Edit<'_> {
    fn advanced(self) -> bool {
        !matches!(self, Self::Volume(_) | Self::Mute(_))
    }
}

/// Inert, validated comparison expectations. No wire encoder operates on
/// these values. Only an intent returned by begin is pending.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Volume { value: u8, unmute: bool },
    Mute(bool),
    Output(MonitorOutput),
    Mode(SoundMode),
    Dap(Effect, u8),
    Eq([i8; 5]),
}

impl Intent {
    fn advanced(self) -> bool {
        !matches!(self, Self::Volume { .. } | Self::Mute(_))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanError { Blocked(Gate), EmptyEqEdit, RevisionExhausted }

#[derive(Debug, Clone)]
pub struct Ticket {
    owner: Arc<()>,
    scope: Scope,
    revision: u64,
}

impl Ticket {
    pub fn scope(&self) -> Scope { self.scope }
    pub fn revision(&self) -> u64 { self.revision }
}

#[derive(Debug, Clone)]
pub struct Preview {
    ticket: Ticket,
    intent: Intent,
}

impl Preview {
    pub fn ticket(&self) -> &Ticket { &self.ticket }
    pub fn intent(&self) -> Intent { self.intent }
}

/// Only the corresponding independent read body can establish a comparison.
/// The caller (fixture harness) attests to provenance; content alone cannot.
#[derive(Debug, Clone, Copy)]
pub enum Evidence<'a> {
    None,
    AcceptedAck,
    RawActionMirror(&'a [u8]),
    StateCapture(&'a [u8]),
    SoundCapture(&'a [u8]),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comparison {
    StaleOrUnknownTicket,
    Retired,
    AwaitingAcceptance,
    AwaitingIndependentCapture,
    WrongCaptureKind,
    NoRelevantValues,
    Partial,
    Mismatch,
    Matched,
}

/// One pending preview per instance. A valid new preview supersedes its
/// predecessor; there is no transport scheduler or optimistic state cache.
#[derive(Debug, Default)]
pub struct Workflow {
    owner: Arc<()>,
    revision: u64,
    pending: Option<Preview>,
    accepted: bool,
}

impl Workflow {
    /// Feed context transitions even between comparisons. Losing scope or
    /// applicability retires the previous expectation permanently.
    pub fn reconcile(&mut self, context: Context) -> bool {
        let retire = self.pending.as_ref().is_some_and(|p| {
            context.session != Some(p.ticket.scope)
                || context.gate(p.intent.advanced()) != Gate::Available
        });
        if retire { self.pending = None; self.accepted = false; }
        retire
    }

    pub fn begin(
        &mut self,
        context: Context,
        pre_edit: Bodies<'_>,
        edit: Edit<'_>,
    ) -> Result<Preview, PlanError> {
        self.reconcile(context);
        let gate = context.gate(edit.advanced());
        let Some(scope) = context.session.filter(|_| gate == Gate::Available) else {
            return Err(PlanError::Blocked(gate));
        };
        let intent = match edit {
            Edit::Volume(value) => Intent::Volume {
                value: value.clamp(0, 100) as u8,
                unmute: project(context, pre_edit).muted == Reading::Known(true),
            },
            Edit::Mute(value) => Intent::Mute(value),
            Edit::Output(value) => Intent::Output(value),
            Edit::Mode(value) => Intent::Mode(value),
            Edit::Dap(kind, value) => Intent::Dap(kind, value.clamp(0, 10) as u8),
            Edit::ResetEq => Intent::Eq([0; 5]),
            Edit::Eq([]) => return Err(PlanError::EmptyEqEdit),
            Edit::Eq(edits) => {
                let mut levels = project(context, pre_edit).eq.map(|v| match v {
                    Reading::Known(level) => level,
                    _ => 0, // Request preview only; never used as readback.
                });
                for &(band, level) in edits {
                    levels[band as usize] = level.clamp(-10, 10) as i8;
                }
                Intent::Eq(levels)
            }
        };
        let revision = self.revision.checked_add(1).ok_or(PlanError::RevisionExhausted)?;
        self.revision = revision;
        let ticket = Ticket { owner: Arc::clone(&self.owner), scope, revision };
        let preview = Preview { ticket, intent };
        self.pending = Some(preview.clone());
        self.accepted = false;
        Ok(preview)
    }

    /// Supply the ticket associated with the fixture record at capture time.
    /// A partial fixture may be retried with a new complete capture; separate
    /// partial bodies are never combined. Match/mismatch retires the preview.
    pub fn compare(&mut self, context: Context, ticket: &Ticket, evidence: Evidence<'_>) -> Comparison {
        if self.reconcile(context) { return Comparison::Retired; }
        let Some(current) = self.pending.as_ref() else {
            return Comparison::StaleOrUnknownTicket;
        };
        let stamp = &current.ticket;
        if !Arc::ptr_eq(&stamp.owner, &ticket.owner)
            || stamp.scope != ticket.scope || stamp.revision != ticket.revision
        {
            return Comparison::StaleOrUnknownTicket;
        }
        if matches!(evidence, Evidence::AcceptedAck) {
            self.accepted = true;
            return Comparison::AwaitingIndependentCapture;
        }
        if !self.accepted { return Comparison::AwaitingAcceptance; }
        let bodies = match evidence {
            Evidence::None | Evidence::RawActionMirror(_) => {
                return Comparison::AwaitingIndependentCapture;
            }
            Evidence::StateCapture(bytes) if !current.intent.advanced() => {
                Bodies { basic: Some(bytes), sound: None }
            }
            Evidence::SoundCapture(bytes) if current.intent.advanced() => {
                Bodies { basic: None, sound: Some(bytes) }
            }
            _ => return Comparison::WrongCaptureKind,
        };
        let page = project(context, bodies);
        let values: [Option<bool>; 5];
        let needed = match current.intent {
            Intent::Volume { value, unmute } => {
                values = [compare(&page.volume, &value), compare(&page.muted, &false), None, None, None];
                if unmute { 2 } else { 1 }
            }
            Intent::Mute(value) => { values = single(compare(&page.muted, &value)); 1 }
            Intent::Output(value) => {
                values = single(compare(&page.monitor_output, &Choice::Listed(value))); 1
            }
            Intent::Mode(value) => {
                values = single(compare(&page.mode, &Choice::Listed(value))); 1
            }
            Intent::Dap(effect, value) => {
                values = single(compare(&page.dap[effect as usize], &value)); 1
            }
            Intent::Eq(levels) => {
                values = std::array::from_fn(|i| compare(&page.eq[i], &levels[i])); 5
            }
        };
        let values = &values[..needed];
        if values.contains(&Some(false)) {
            self.pending = None;
            Comparison::Mismatch
        } else if values.iter().all(Option::is_some) {
            self.pending = None;
            Comparison::Matched
        } else if values.iter().all(Option::is_none) {
            Comparison::NoRelevantValues
        } else {
            Comparison::Partial
        }
    }
}

fn single(value: Option<bool>) -> [Option<bool>; 5] { [value, None, None, None, None] }

fn compare<T: PartialEq>(observation: &Reading<T>, expected: &T) -> Option<bool> {
    match observation {
        Reading::Known(value) => Some(value == expected),
        _ => None,
    }
}
