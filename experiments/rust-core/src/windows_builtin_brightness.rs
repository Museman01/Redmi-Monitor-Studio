//! D14: admit already-captured built-in panel brightness as an optional pure sync input.
//! No native queries, inference from display names, Follow activation, or dispatch.
//! GProCopilot (6786a876f9ee5fbd31fbb037bb026ab93da6ca9d) checks
//! for a built-in display and an in-range reading before running sync.
//! Copyright (c) 2026 silenceLee; MIT, see third_party/gprocopilot/LICENSE.

use std::num::NonZeroU64;
use std::time::{Duration, Instant};

const MAX_ID_BYTES: usize = 512;
const MAX_AGE: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Reserved for evidence from a future caller-verified Windows provider.
    WindowsBuiltinProvider,
    Fixture,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelKind {
    BuiltIn,
    External,
    Unknown,
}

/// Identity is opaque, compared byte-for-byte within a provider and epoch.
/// This neither establishes a mapping between OS APIs nor proves selection or
/// built-in provenance. The caller must already have established those facts,
/// invalidating the epoch on topology change, reselection or provider restart.
#[derive(Clone, Copy)]
pub struct PanelContext<'a> {
    pub provider_identity: &'a [u8],
    pub epoch: NonZeroU64,
    pub source: Source,
    pub kind: PanelKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Domain {
    Fraction,
    IntegerPercent,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Level {
    Fraction(f64),
    IntegerPercent(u8),
}

#[derive(Clone, Copy)]
pub struct Selection<'a> {
    pub panel: PanelContext<'a>,
    pub domain: Domain,
}

#[derive(Clone, Copy)]
pub struct Capture<'a> {
    pub panel: PanelContext<'a>,
    /// Supplied from the same monotonic timeline as the consumer, at the
    /// beginning of acquisition (not when delayed results are delivered).
    pub started_at: Instant,
    pub level: Level,
}

#[derive(Clone, Copy)]
pub enum Evidence<'a> {
    Unsupported,
    Missing,
    Invalid,
    Unknown,
    Captured(Capture<'a>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotAdmitted {
    Unsupported,
    Missing,
    Invalid,
    Unknown,
    NoSelection,
    ExternalPanel,
    InvalidIdentity,
    WrongSource,
    WrongIdentity,
    WrongEpoch,
    FutureCapture,
    StaleCapture,
    WrongDomain,
    InvalidLevel,
}

/// Use only for the tick at which it was validated. Does not carry
/// authority to enable sync or control either display.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AdmittedBrightness(f64);

impl AdmittedBrightness {
    pub fn sync_input(self) -> Option<f64> {
        Some(self.0)
    }
}

pub fn admit(
    selection: Option<Selection<'_>>,
    evidence: Evidence<'_>,
    now: Instant,
) -> Result<AdmittedBrightness, NotAdmitted> {
    use NotAdmitted::*;
    let capture = match evidence {
        Evidence::Unsupported => return Err(Unsupported),
        Evidence::Missing => return Err(Missing),
        Evidence::Invalid => return Err(Invalid),
        Evidence::Unknown => return Err(Unknown),
        Evidence::Captured(capture) => capture,
    };
    let selected = selection.ok_or(NoSelection)?;
    for panel in [capture.panel, selected.panel] {
        match panel.kind {
            PanelKind::BuiltIn => {}
            PanelKind::External => return Err(ExternalPanel),
            PanelKind::Unknown => return Err(Unknown),
        }
        if panel.provider_identity.is_empty() || panel.provider_identity.len() > MAX_ID_BYTES {
            return Err(InvalidIdentity);
        }
    }
    if selected.panel.source != capture.panel.source {
        return Err(WrongSource);
    }
    if selected.panel.epoch != capture.panel.epoch {
        return Err(WrongEpoch);
    }
    if selected.panel.provider_identity != capture.panel.provider_identity {
        return Err(WrongIdentity);
    }
    let age = now.checked_duration_since(capture.started_at).ok_or(FutureCapture)?;
    if age > MAX_AGE {
        return Err(StaleCapture);
    }
    let level = match (selected.domain, capture.level) {
        (Domain::Fraction, Level::Fraction(value)) => value,
        (Domain::IntegerPercent, Level::IntegerPercent(value)) => f64::from(value) / 100.0,
        _ => return Err(WrongDomain),
    };
    // Unlike generic curve inputs, out-of-range sensor values are not clamped.
    if !(0.0..=1.0).contains(&level) {
        return Err(InvalidLevel);
    }
    Ok(AdmittedBrightness(level))
}
