//! D05 overview model for offline synthetic replay. These values cannot establish
//! device identity, actual connectivity, host attachment, or permission.
//!
//! References: silence1422/GProCopilot v1.0.6 @ 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d,
//! OverviewView, Overview cards, MonitorConnectionCard and MonitorSnapshot
//! (MIT, copyright (c) 2026 silenceLee; see third_party/gprocopilot/LICENSE).
//! Python reference: gpro_dashboard, gpro_view_state, gpro_refresh at 46e0193.

use crate::{agent_audio::BasicAudio, display_catalog::hdr_state, shell_state::{ActiveSource, Connection, Fact}, Source};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope { Overview, Picture, Audio, Game, Source, Light }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConnectionFacts {
    pub state: Connection,
    pub attached: Fact<bool>,
    /// Fixture describes whether a saved target exists, not its address or identity.
    pub saved_monitor: Fact<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionStatus {
    Unknown, Offline, Connecting, ConnectedAttachmentUnknown, ConnectedDetached, ConnectedAttached,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub settings: Fact<bool>,
    pub video_signal: Fact<bool>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Read<T> {
    #[default]
    Missing,
    Failed,
    Observed(T),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SourceSample {
    pub desktop: Option<bool>,
    pub external: Option<Source>,
}

impl SourceSample {
    fn active(self) -> Option<ActiveSource> {
        match self.desktop {
            Some(true) => Some(ActiveSource::Desktop),
            Some(false) => self.external.map(ActiveSource::Input),
            None => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Picture {
    /// Canonical decoded global settings mirror, not Agent.state.
    pub backlight_mirror: Option<u8>,
    /// Normalized UI scene ID, not a raw MTK ID.
    pub mode: Option<i32>,
    pub contrast: Option<u8>,
    pub color_temperature: Option<i32>,
    pub gamut: Option<i32>,
    pub local_dimming: Option<i32>,
    pub sharpness: Option<u8>,
    pub dynamic_definition: Option<u8>,
    pub response_time: Option<u8>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OverviewFixture {
    pub capabilities: Capabilities,
    pub before: Read<SourceSample>,
    pub after: Read<SourceSample>,
    pub device_state: Read<BasicAudio>,
    pub picture: Read<Picture>,
    pub signal_hdr: Read<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Evidence {
    FixtureDeviceState, FixtureSourcePair, FixtureSettings, FixtureBacklightMirror, FixtureSignal, FixtureModeInference,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading<T> {
    /// No usable observation in this report. Values are never substituted from older reports.
    Unknown,
    ReadFailed,
    Unsupported,
    /// An observation was usable but cannot be attributed to a stable active source.
    SourceUnconfirmed,
    Observed { value: T, evidence: Evidence },
    /// A display-only value; not evidence of current device state.
    Hint { value: T, evidence: Evidence },
}

impl<T: Copy> Reading<T> {
    pub fn value(self) -> Option<T> {
        match self { Self::Observed { value, .. } => Some(value), _ => None }
    }

    pub fn display_value(self) -> Option<T> {
        match self { Self::Hint { value, .. } => Some(value), _ => self.value() }
    }

    fn map<U>(self, f: impl FnOnce(T) -> Option<U>) -> Reading<U> {
        match self {
            Self::Observed { value, evidence } => match f(value) {
                Some(value) => Reading::Observed { value, evidence },
                None => Reading::Unknown,
            },
            Self::Hint { value, evidence } => match f(value) {
                Some(value) => Reading::Hint { value, evidence },
                None => Reading::Unknown,
            },
            Self::Unknown => Reading::Unknown,
            Self::ReadFailed => Reading::ReadFailed,
            Self::Unsupported => Reading::Unsupported,
            Self::SourceUnconfirmed => Reading::SourceUnconfirmed,
        }
    }

    fn anchored(self, stable: bool) -> Self {
        if !stable && matches!(self, Self::Observed { .. }) { Self::SourceUnconfirmed } else { self }
    }
}

fn reading<T>(read: Read<T>, capability: Fact<bool>, evidence: Evidence) -> Reading<T> {
    if matches!(capability, Fact::Known(false) | Fact::Unavailable) {
        return Reading::Unsupported;
    }
    match read {
        Read::Observed(value) => Reading::Observed { value, evidence },
        Read::Missing => Reading::Unknown,
        Read::Failed => Reading::ReadFailed,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MirrorStatus { Match, Mismatch }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BrightnessVolume {
    pub backlight: Reading<u8>,
    pub state_backlight: Reading<u8>,
    pub settings_backlight: Reading<u8>,
    pub xiaomi_backlight: Reading<u8>,
    pub mirror_status: Reading<MirrorStatus>,
    /// Native volume steps and bound, not a computed percent.
    pub volume: Reading<u8>,
    pub volume_max: Reading<u8>,
    pub muted: Reading<bool>,
    pub contrast: Reading<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayMode {
    pub mode: Reading<i32>,
    pub signal_hdr: Reading<bool>,
    /// Signal first; a mode-based inference is explicitly marked as such.
    pub hdr: Reading<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColorSettings {
    pub temperature: Reading<i32>,
    pub gamut: Reading<i32>,
    pub local_dimming: Reading<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageEnhancement {
    pub sharpness: Reading<u8>,
    pub dynamic_definition: Reading<u8>,
    pub response_time: Reading<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputSource {
    pub active: Reading<ActiveSource>,
    /// External-port hint, never promoted to active when desktop is unknown.
    pub last_external: Reading<Source>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OverviewReport {
    pub capabilities: Capabilities,
    pub brightness_volume: BrightnessVolume,
    pub display_mode: DisplayMode,
    pub color_settings: ColorSettings,
    pub image_enhancement: ImageEnhancement,
    pub input_source: InputSource,
}

fn bounded(value: Option<u8>, min: u8, max: u8) -> Option<u8> {
    value.filter(|n| (min..=max).contains(n))
}

pub(crate) fn project(batch: OverviewFixture) -> OverviewReport {
    use Evidence::*;
    // Compare active sources, not the external settings mirror while on Desktop.
    let pair = match (batch.before, batch.after) {
        (Read::Observed(before), Read::Observed(after)) => {
            let active = before.active().filter(|first| Some(*first) == after.active());
            let hint = if before.desktop.is_none() && after.desktop.is_none() {
                before.external.filter(|first| Some(*first) == after.external)
            } else { None };
            Read::Observed((active, hint))
        }
        (Read::Failed, _) | (_, Read::Failed) => Read::Failed,
        _ => Read::Missing,
    };
    let pair = reading(pair, Fact::Unknown, FixtureSourcePair);
    let active = match pair {
        Reading::Observed { value: (None, _), .. } => Reading::SourceUnconfirmed,
        pair => pair.map(|p| p.0),
    };
    let stable = active.value().is_some();
    let last_external = pair.map(|p| p.1);
    // A matching connector without a desktop discriminator is sufficient
    // to display a settings mirror as a hint, never as active-state proof.
    let settings_backlight = reading(batch.picture, batch.capabilities.settings, FixtureBacklightMirror)
        .map(|p| bounded(p.backlight_mirror, 1, 100))
        .anchored(stable || last_external.value().is_some());
    let settings_backlight = match settings_backlight {
        Reading::Observed { value, evidence } => Reading::Hint { value, evidence },
        other => other,
    };
    let picture = reading(batch.picture, batch.capabilities.settings, FixtureSettings).anchored(stable);
    let signal_hdr = reading(batch.signal_hdr, batch.capabilities.video_signal, FixtureSignal).anchored(stable);
    let mode = picture.map(|p| p.mode);
    let hdr = match (signal_hdr, hdr_state(None, mode.value())) {
        (Reading::Observed { .. }, _) | (Reading::SourceUnconfirmed, _) => signal_hdr,
        (_, Some(value)) => Reading::Observed { value, evidence: FixtureModeInference },
        _ => signal_hdr,
    };
    let basic = reading(batch.device_state, Fact::Unknown, FixtureDeviceState);
    let state_backlight = |b: BasicAudio| bounded(b.state_backlight, 1, 100);
    let xiaomi_backlight = |b: BasicAudio| bounded(b.xiaomi_backlight, 1, 100);
    let canonical_state = basic.map(|b| bounded(b.backlight, 1, 100));
    let backlight = if canonical_state.value().is_some() || settings_backlight.display_value().is_none() {
        canonical_state
    } else { settings_backlight };
    OverviewReport {
        capabilities: batch.capabilities,
        brightness_volume: BrightnessVolume {
            backlight,
            state_backlight: basic.map(state_backlight),
            settings_backlight,
            xiaomi_backlight: basic.map(xiaomi_backlight),
            mirror_status: basic.map(|b| Some(if state_backlight(b)? == xiaomi_backlight(b)? {
                MirrorStatus::Match
            } else { MirrorStatus::Mismatch })),
            volume: basic.map(|b| bounded(b.volume, 0, 100)),
            volume_max: basic.map(|b| {
                bounded(b.volume_max, 1, 100).filter(|max| b.volume.is_none_or(|v| v <= *max))
            }),
            muted: basic.map(|b| b.muted),
            contrast: picture.map(|p| bounded(p.contrast, 0, 100)),
        },
        display_mode: DisplayMode { mode, signal_hdr, hdr },
        color_settings: ColorSettings {
            temperature: picture.map(|p| p.color_temperature),
            gamut: picture.map(|p| p.gamut),
            local_dimming: picture.map(|p| p.local_dimming),
        },
        image_enhancement: ImageEnhancement {
            sharpness: picture.map(|p| bounded(p.sharpness, 0, 100)),
            dynamic_definition: picture.map(|p| bounded(p.dynamic_definition, 0, 3)),
            response_time: picture.map(|p| bounded(p.response_time, 1, 3)),
        },
        input_source: InputSource { active, last_external },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Card { Connection, BrightnessVolume, DisplayMode, ColorSettings, ImageEnhancement, InputSource, Automation, Version }

const CARDS: &[Card] = &[
    Card::Connection, Card::BrightnessVolume, Card::DisplayMode, Card::ColorSettings,
    Card::ImageEnhancement, Card::InputSource, Card::Automation, Card::Version,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    /// Synthetic identity, strictly increases on target change or reconnect.
    pub generation: u64,
    /// Strictly increasing within a generation. Assigned at observation start.
    pub revision: u64,
}

#[derive(Debug)]
pub struct RefreshTicket {
    owner: Arc<()>,
    stamp: Stamp,
    scope: Scope,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejected { Obsolete, InvalidStamp, NotConnected, WrongScope, ForeignTicket }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Snapshot<'a> {
    Offline,
    Waiting,
    /// The previous report was invalidated by a newer request. Stale values are not exposed.
    Stale { last_overview: Stamp },
    Current { stamp: Stamp, report: &'a OverviewReport },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overview<'a> {
    pub connection: ConnectionStatus,
    pub connection_stamp: Option<Stamp>,
    pub saved_monitor: Fact<bool>,
    pub cards: &'static [Card],
    pub snapshot: Snapshot<'a>,
}

/// Holds only one generation and publishes whole reports. It is not a session,
/// a controller, a source-switch adapter, or an authorization gate.
pub struct OfflineOverview {
    owner: Arc<()>,
    connection: ConnectionFacts,
    connection_stamp: Option<Stamp>,
    revision: Option<Stamp>,
    generation_closed: bool,
    last_overview: Option<Stamp>,
    report: Option<OverviewReport>,
    pending: Option<(Stamp, Scope)>,
}

impl Default for OfflineOverview {
    fn default() -> Self {
        Self {
            owner: Arc::new(()), connection: ConnectionFacts::default(), connection_stamp: None,
            revision: None, generation_closed: false, last_overview: None, report: None, pending: None,
        }
    }
}

impl OfflineOverview {
    fn check_stamp(&self, stamp: Stamp) -> Result<(), Rejected> {
        if stamp.generation == 0 || stamp.revision == 0 { return Err(Rejected::InvalidStamp); }
        if self.revision.is_some_and(|old| stamp.generation < old.generation
            || (stamp.generation == old.generation && stamp.revision <= old.revision)) {
            return Err(Rejected::Obsolete);
        }
        Ok(())
    }

    pub fn observe_connection(&mut self, stamp: Stamp, facts: ConnectionFacts) -> Result<(), Rejected> {
        self.check_stamp(stamp)?;
        let new_generation = self.connection_stamp.is_none_or(|old| stamp.generation != old.generation);
        if !new_generation && self.generation_closed && facts.state == Connection::Connected {
            return Err(Rejected::Obsolete);
        }
        if new_generation {
            self.last_overview = None;
            self.generation_closed = false;
        } else if facts.state != Connection::Connected && self.connection.state == Connection::Connected {
            self.generation_closed = true;
            self.last_overview = None;
        }
        self.connection = facts;
        self.connection_stamp = Some(stamp);
        self.revision = Some(stamp);
        self.report = None;
        self.pending = None;
        Ok(())
    }

    /// A newer scope supersedes the preceding one, even when this model does not
    /// consume that scope's payload. No other page can refresh the overview by proxy.
    pub fn begin_refresh(&mut self, stamp: Stamp, scope: Scope) -> Result<RefreshTicket, Rejected> {
        self.check_stamp(stamp)?;
        if self.connection.state != Connection::Connected { return Err(Rejected::NotConnected); }
        if self.connection_stamp.is_none_or(|old| stamp.generation != old.generation) {
            return Err(Rejected::Obsolete);
        }
        self.revision = Some(stamp);
        self.pending = Some((stamp, scope));
        self.report = None;
        Ok(RefreshTicket { owner: Arc::clone(&self.owner), stamp, scope })
    }

    pub fn publish_overview(&mut self, ticket: RefreshTicket, batch: OverviewFixture) -> Result<(), Rejected> {
        if !Arc::ptr_eq(&self.owner, &ticket.owner) { return Err(Rejected::ForeignTicket); }
        if self.pending != Some((ticket.stamp, ticket.scope)) { return Err(Rejected::Obsolete); }
        if ticket.scope != Scope::Overview { return Err(Rejected::WrongScope); }
        self.report = Some(project(batch));
        self.last_overview = Some(ticket.stamp);
        self.pending = None;
        Ok(())
    }

    pub fn view(&self) -> Overview<'_> {
        let (connection, cards, snapshot) = match self.connection.state {
            Connection::Connected => {
                let status = match self.connection.attached {
                    Fact::Known(true) => ConnectionStatus::ConnectedAttached,
                    Fact::Known(false) => ConnectionStatus::ConnectedDetached,
                    _ => ConnectionStatus::ConnectedAttachmentUnknown,
                };
                let snapshot = match (self.last_overview, self.report.as_ref()) {
                    (Some(stamp), Some(report)) => Snapshot::Current { stamp, report },
                    (Some(last_overview), None) => Snapshot::Stale { last_overview },
                    _ => Snapshot::Waiting,
                };
                (status, &CARDS[1..], snapshot)
            }
            state => {
                let status = match state {
                    Connection::Connecting => ConnectionStatus::Connecting,
                    Connection::Disconnected => ConnectionStatus::Offline,
                    _ => ConnectionStatus::Unknown,
                };
                (status, CARDS, Snapshot::Offline)
            }
        };
        Overview { connection, connection_stamp: self.connection_stamp,
            saved_monitor: self.connection.saved_monitor, cards, snapshot }
    }
}
