//! Shared policy and result projection for the desktop's three basic controls.
//! This module operates on observations only. A plan is not permission to send.

use super::{worker::ReadSnapshot, ActiveInput};
use crate::Source;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalInput {
    Hdmi1,
    Hdmi2,
    Dp,
    UsbC,
}

impl ExternalInput {
    pub const fn as_source(self) -> Source {
        match self {
            Self::Hdmi1 => Source::Hdmi1,
            Self::Hdmi2 => Source::Hdmi2,
            Self::Dp => Source::Dp,
            Self::UsbC => Source::UsbC,
        }
    }
}

impl From<ExternalInput> for ActiveInput {
    fn from(value: ExternalInput) -> Self { value.as_source().into() }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case", deny_unknown_fields)]
pub enum Control {
    Backlight(u8),
    Volume(u8),
    Input(ExternalInput),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Allowed {
    pub backlight: bool,
    pub volume: bool,
    pub input: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocked {
    NotAllowed,
    InvalidValue,
    MissingBaseline,
    AlreadyObserved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Observed {
    Backlight(u8),
    Volume(u8),
    Input(ActiveInput),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "status", content = "observed", rename_all = "snake_case")]
pub enum Outcome {
    Rejected,
    Unknown,
    Confirmed(Observed),
    Mismatch(Observed),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ack {
    Rejected,
    Uncertain,
    Accepted,
}

/// Scoped planning data. The caller must still check the actual connection,
/// exclusive operation ownership, write authorization, and packet correlation.
pub struct Plan {
    stamp: (u64, u64, usize),
    target: Control,
    baseline: Observed,
    hdr: Option<bool>,
    volume_max: Option<u8>,
    baseline_mute: Option<bool>,
}

impl Plan {
    pub fn prepare(baseline: &ReadSnapshot, target: Control, allowed: Allowed) -> Result<Self, Blocked> {
        let requested = match target {
            Control::Backlight(value) => {
                if !allowed.backlight { return Err(Blocked::NotAllowed); }
                if !(1..=100).contains(&value) { return Err(Blocked::InvalidValue); }
                baseline.signal_hdr.ok_or(Blocked::MissingBaseline)?;
                Observed::Backlight(value)
            }
            Control::Volume(value) => {
                if !allowed.volume { return Err(Blocked::NotAllowed); }
                let max = baseline.volume_max.filter(|max| (1..=100).contains(max)).ok_or(Blocked::MissingBaseline)?;
                if value > max { return Err(Blocked::InvalidValue); }
                baseline.muted.ok_or(Blocked::MissingBaseline)?;
                Observed::Volume(value)
            }
            Control::Input(source) => {
                if !allowed.input { return Err(Blocked::NotAllowed); }
                if baseline.active_input == Some(ActiveInput::Desktop) { return Err(Blocked::MissingBaseline); }
                Observed::Input(source.into())
            }
        };
        let before = sample(baseline, target).ok_or(Blocked::MissingBaseline)?;
        if requested == before && !matches!(target, Control::Volume(_) if baseline.muted == Some(true)) {
            return Err(Blocked::AlreadyObserved);
        }
        Ok(Self {
            stamp: stamp(baseline), target, baseline: before, hdr: baseline.signal_hdr,
            volume_max: baseline.volume_max, baseline_mute: baseline.muted,
        })
    }

    pub const fn target(&self) -> Control { self.target }
    pub const fn baseline(&self) -> Observed { self.baseline }
    pub const fn unmute(&self) -> Option<bool> {
        if matches!(self.target, Control::Volume(_)) { self.baseline_mute } else { None }
    }

    /// Pass a **separately correlated** post-ACK observation, never the ACK
    /// body, cached pre-write state or echoed parameters. This method does not
    /// perform I/O, establish authenticity, or infer a retry is safe.
    pub fn reconcile(&self, ack: Ack, readback: Option<&ReadSnapshot>) -> Outcome {
        let state = match (ack, readback) {
            (Ack::Rejected, _) => return Outcome::Rejected,
            (Ack::Accepted, Some(state)) if stamp(state) == self.stamp => state,
            _ => return Outcome::Unknown,
        };
        let Some(observation) = sample(state, self.target) else { return Outcome::Unknown; };
        let matches = match (self.target, observation) {
            (Control::Backlight(value), Observed::Backlight(actual)) => {
                if state.signal_hdr != self.hdr { return Outcome::Unknown; }
                value == actual
            }
            (Control::Volume(value), Observed::Volume(actual)) => {
                if state.volume_max != self.volume_max || state.muted.is_none() { return Outcome::Unknown; }
                value == actual && state.muted == Some(false)
            }
            (Control::Input(source), Observed::Input(actual)) => ActiveInput::from(source) == actual,
            _ => return Outcome::Unknown,
        };
        if matches { Outcome::Confirmed(observation) } else { Outcome::Mismatch(observation) }
    }
}

fn stamp(state: &ReadSnapshot) -> (u64, u64, usize) {
    (state.revision, state.generation, state.selected_id)
}

fn sample(state: &ReadSnapshot, target: Control) -> Option<Observed> {
    match target {
        Control::Backlight(_) => state.backlight.filter(|v| (1..=100).contains(v)).map(Observed::Backlight),
        Control::Volume(_) => state.volume.filter(|v| state.volume_max.is_some_and(|max| *v <= max)).map(Observed::Volume),
        Control::Input(_) => state.active_input.map(Observed::Input),
    }
}
