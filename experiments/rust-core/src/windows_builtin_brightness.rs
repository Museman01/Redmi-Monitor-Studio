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

#[cfg(all(windows, feature = "windows-builtin-brightness-wmi"))]
pub mod wmi;

#[cfg(any(test, all(windows, feature = "windows-builtin-brightness-wmi")))]
fn wmi_bind_reading<'a>(
    selected: Selection<'a>,
    started_at: Instant,
    actual_key: &[u16],
    active: bool,
    level: u8,
    advertised: &[u8],
) -> Evidence<'a> {
    let key = selected.panel.provider_identity;
    if selected.panel.source != Source::WindowsBuiltinProvider
        || selected.panel.kind != PanelKind::BuiltIn
        || selected.domain != Domain::IntegerPercent
    {
        return Evidence::Unknown;
    }
    if key.is_empty() || key.len() > MAX_ID_BYTES || key.len() % 2 != 0
        || actual_key.is_empty() || actual_key.len() > MAX_ID_BYTES / 2
        || actual_key.contains(&0)
    {
        return Evidence::Invalid;
    }
    if key.len() / 2 != actual_key.len()
        || !key.chunks_exact(2).zip(actual_key).all(|(a, b)| u16::from_le_bytes([a[0], a[1]]) == *b)
        || !active
    {
        return Evidence::Unknown;
    }
    if level > 100 || advertised.is_empty() || advertised.len() > 101
        || advertised.iter().any(|&v| v > 100) || !advertised.contains(&level)
    {
        return Evidence::Invalid;
    }
    Evidence::Captured(Capture { panel: selected.panel, started_at, level: Level::IntegerPercent(level) })
}

#[cfg(test)]
mod wmi_boundary_tests {
    use super::*;

    #[test]
    fn wmi_key_and_advertised_level_must_match_the_independent_selection() {
        let selected = Selection {
            panel: PanelContext {
                provider_identity: &[b'A', 0, 0x23, 0x01],
                epoch: 1.try_into().unwrap(),
                source: Source::WindowsBuiltinProvider,
                kind: PanelKind::BuiltIn,
            },
            domain: Domain::IntegerPercent,
        };
        let now = Instant::now();
        let read = |key, active, val, levels| {
            admit(Some(selected), wmi_bind_reading(selected, now, key, active, val, levels), now)
        };
        assert_eq!(read(&[65, 0x123], true, 20, &[0, 20, 100]).unwrap().sync_input(), Some(0.2));
        assert_eq!(read(&[97, 0x123], true, 20, &[20]), Err(NotAdmitted::Unknown));
        assert_eq!(read(&[65, 0], true, 20, &[20]), Err(NotAdmitted::Invalid));
        assert_eq!(read(&[65, 0x123], false, 20, &[20]), Err(NotAdmitted::Unknown));
        assert_eq!(read(&[65, 0x123], true, 20, &[0, 100]), Err(NotAdmitted::Invalid));
        assert_eq!(read(&[65, 0x123], true, 20, &[20, 101]), Err(NotAdmitted::Invalid));
    }
}
