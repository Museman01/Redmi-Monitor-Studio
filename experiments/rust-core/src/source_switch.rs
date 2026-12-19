//! D07 offline source picker and source-switch readback planner.
//!
//! Reference: GProCopilot v1.0.6, 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d
//! (copyright (c) 2026 silenceLee, MIT; see third_party/gprocopilot/LICENSE).
//! Ports and stricter model/readback gates follow the Python reference fixtures.
//! No transport, timers, authorization, or integration with the 2025 live adapter.

use crate::Source;
use std::sync::atomic::{AtomicU64, Ordering};

// In-process identity only, not a device attestation or an authorization token.
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

const COMMON: &[Source] = &[Source::Hdmi1, Source::Hdmi2, Source::Dp];
const ALL: &[Source] = &[Source::Hdmi1, Source::Hdmi2, Source::Dp, Source::UsbC];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model {
    Xmi3009,
    Xmi27b3,
    Unknown,
    Unavailable,
}

impl Model {
    /// Physical/model picker options, not a claim that the switch backend is writable.
    pub const fn ports(self) -> &'static [Source] {
        match self {
            Self::Xmi3009 => ALL,
            Self::Xmi27b3 => COMMON,
            Self::Unknown | Self::Unavailable => &[],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Session {
    pub id: u64,
    /// Strictly increasing across attachments to this planner, even for a different id.
    pub generation: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    pub model: Model,
    /// Explicit evidence for the XMI3009 reference firmware (1.0.1.33), not EDID alone.
    pub reference_revision_verified: bool,
    pub read_only: bool,
    pub source_switch: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unavailable {
    Disconnected,
    UnknownModel,
    ModelUnavailable,
    UnqualifiedRevision,
    ReadOnly,
    CapabilityUnknown,
    CapabilityUnsupported,
}

impl Policy {
    fn availability(self) -> Result<(), Unavailable> {
        match self.model {
            Model::Unknown => return Err(Unavailable::UnknownModel),
            Model::Unavailable => return Err(Unavailable::ModelUnavailable),
            Model::Xmi27b3 => return Err(Unavailable::UnqualifiedRevision),
            Model::Xmi3009 if !self.reference_revision_verified => {
                return Err(Unavailable::UnqualifiedRevision)
            }
            Model::Xmi3009 => {}
        }
        if self.read_only {
            return Err(Unavailable::ReadOnly);
        }
        match self.source_switch {
            None => Err(Unavailable::CapabilityUnknown),
            Some(false) => Err(Unavailable::CapabilityUnsupported),
            Some(true) => Ok(()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Observation {
    pub session: Session,
    /// Monotone position in this session's observation stream.
    pub revision: u64,
    /// Raw monitor last-source setting. Missing and unrecognized values are not selections.
    pub last_source_raw: Option<i32>,
    /// Independently observed desktop status, never inferred from a last-source value.
    pub desktop: Option<bool>,
}

impl Observation {
    fn supported_source(self, model: Model) -> Option<Source> {
        let source = Source::try_from(u8::try_from(self.last_source_raw?).ok()?).ok()?;
        model.ports().contains(&source).then_some(source)
    }

    fn current(self, model: Model) -> Current {
        match self.desktop {
            Some(true) => Current::Desktop,
            Some(false) => self.supported_source(model).map_or(Current::Unknown, Current::External),
            None => Current::Unknown,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Current {
    Unknown,
    Desktop,
    External(Source),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picker {
    Menu,
    Page,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct View {
    pub ports: &'static [Source],
    pub availability: Result<(), Unavailable>,
    pub interactive: bool,
    /// UI highlight only; it can be frozen or merely last-reported, never a confirmation.
    pub highlighted: Option<Source>,
    pub last_source_raw: Option<i32>,
    pub current: Current,
    pub requested: Option<Source>,
    pub completion: Option<Completion>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestId {
    instance: u64,
    session: Session,
    number: u64,
    target: Source,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwitchIntent {
    pub id: RequestId,
}

impl SwitchIntent {
    pub const COMMAND: &'static str = "source.switch";
    pub const INPUT_KEY: &'static str = "input";
    pub const TIMEOUT_MS: u64 = 4_000;

    pub const fn target(self) -> Source {
        self.id.target
    }

    pub const fn input_value(self) -> u8 {
        self.target() as u8
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadbackIntent {
    id: RequestId,
    after_revision: u64,
}

impl ReadbackIntent {
    pub const DELAY_MS: u64 = 800;

    pub const fn after_revision(self) -> u64 {
        self.after_revision
    }

    /// The fixture caller binds its independent post-delay sample to the
    /// descriptor used to obtain it. This planner cannot authenticate a sample.
    pub const fn capture(self, observation: Observation) -> ReadbackCapture {
        ReadbackCapture { provenance: self, observation }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadbackCapture {
    provenance: ReadbackIntent,
    observation: Observation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selection {
    Unavailable(Unavailable),
    UnsupportedPort,
    AlreadySelected,
    Pending,
    IdentifierExhausted,
    Planned(SwitchIntent),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ack {
    Accepted,
    Rejected,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Completion {
    pub session: Session,
    pub target: Source,
    pub outcome: Outcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Confirmed,
    Mismatch(Current),
    Unconfirmed,
    Rejected,
    SessionLost,
}

#[derive(Debug, Clone, Copy)]
struct Pending {
    intent: SwitchIntent,
    readback: Option<ReadbackIntent>,
    menu_highlight: Option<Source>,
}

#[derive(Debug, Default)]
pub struct Planner {
    instance: Option<u64>,
    active: Option<(Session, Policy)>,
    last_generation: Option<u64>,
    sequence: u64,
    observation: Option<Observation>,
    current: Option<Current>,
    pending: Option<Pending>,
    completion: Option<Completion>,
}

impl Planner {
    /// Attaching never returns a switch intent. New policy/evidence needs a fresh generation.
    pub fn attach(&mut self, session: Session, policy: Policy) -> bool {
        if self.last_generation.is_some_and(|prior| session.generation <= prior) {
            return false;
        }
        if self.active.is_some() {
            self.invalidate_session();
        }
        self.completion = None;
        self.last_generation = Some(session.generation);
        self.active = Some((session, policy));
        true
    }

    pub fn disconnect(&mut self, session: Session) -> bool {
        if !self.active.is_some_and(|(active, _)| session == active) {
            return false;
        }
        self.invalidate_session();
        true
    }

    fn invalidate_session(&mut self) {
        self.completion = None;
        if self.pending.is_some() {
            self.finish(Outcome::SessionLost);
        }
        self.active = None;
        self.observation = None;
        self.current = None;
    }

    /// A normal snapshot can refresh display hints, but cannot complete a switch.
    pub fn observe(&mut self, observation: Observation) -> bool {
        if !self.is_new(observation) {
            return false;
        }
        let (_, policy) = self.active.expect("checked by is_new");
        self.observation = Some(observation);
        if self.pending.is_none() {
            self.current = Some(observation.current(policy.model));
        }
        true
    }

    fn is_new(&self, observation: Observation) -> bool {
        self.active.is_some_and(|(active, _)| active == observation.session)
            && self.observation.is_none_or(|prior| observation.revision > prior.revision)
    }

    pub fn view(&self, picker: Picker) -> View {
        let model = self.active.map_or(Model::Unavailable, |(_, p)| p.model);
        let availability = self.active.map_or(Err(Unavailable::Disconnected), |(_, p)| p.availability());
        let highlighted = match (picker, self.pending) {
            (Picker::Menu, Some(_)) if self.observation.is_some_and(|o| o.desktop == Some(true)) => None,
            (Picker::Menu, Some(pending)) => pending.menu_highlight,
            _ => self.observation.filter(|o| o.desktop != Some(true))
                .and_then(|o| o.supported_source(model)),
        };
        View {
            ports: model.ports(),
            availability,
            interactive: availability.is_ok() && self.pending.is_none(),
            highlighted,
            last_source_raw: self.observation.and_then(|o| o.last_source_raw),
            current: self.current.unwrap_or(Current::Unknown),
            requested: self.pending.map(|p| p.intent.target()),
            completion: self.completion,
        }
    }

    /// Only the menu suppresses an already selected button. The page forwards it.
    pub fn select(&mut self, picker: Picker, target: Source) -> Selection {
        let view = self.view(picker);
        if let Err(reason) = view.availability {
            return Selection::Unavailable(reason);
        }
        if !view.ports.contains(&target) {
            return Selection::UnsupportedPort;
        }
        if self.pending.is_some() {
            return Selection::Pending;
        }
        if picker == Picker::Menu && view.highlighted == Some(target) {
            return Selection::AlreadySelected;
        }
        let Some(number) = self.sequence.checked_add(1) else {
            return Selection::IdentifierExhausted;
        };
        let instance = match self.instance {
            Some(instance) => instance,
            None => {
                let Ok(instance) = NEXT_INSTANCE.fetch_update(
                    Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1),
                ) else {
                    return Selection::IdentifierExhausted;
                };
                self.instance = Some(instance);
                instance
            }
        };
        let (session, _) = self.active.expect("availability checked");
        self.sequence = number;
        let intent = SwitchIntent { id: RequestId { instance, session, number, target } };
        self.pending = Some(Pending { intent, readback: None, menu_highlight: view.highlighted });
        self.completion = None;
        self.current = None;
        Selection::Planned(intent)
    }

    /// Actual independent baseline, not the UI highlight or requested target.
    pub(crate) fn fixture_source_baseline(
        &self,
        session: Session,
        source: Source,
    ) -> Option<Observation> {
        let (active, policy) = self.active?;
        if active != session || policy.model != Model::Xmi3009 {
            return None;
        }
        self.observation.filter(|observation| {
            observation.session == session
                && observation.current(policy.model) == Current::External(source)
        })
    }

    pub(crate) fn is_unacknowledged(&self, intent: SwitchIntent) -> bool {
        self.pending.is_some_and(|p| p.intent == intent && p.readback.is_none())
    }

    /// Ack only schedules a descriptor for one independent readback. The caller supplies
    /// the latest stream position at ACK to exclude observations captured before this step.
    pub fn acknowledge(&mut self, id: RequestId, ack: Ack, barrier: u64) -> Option<ReadbackIntent> {
        let pending = self.pending.as_mut().filter(|p| p.intent.id == id && p.readback.is_none())?;
        match ack {
            Ack::Accepted => {
                let after_revision = self.observation.map_or(barrier, |o| barrier.max(o.revision));
                let readback = ReadbackIntent { id, after_revision };
                pending.readback = Some(readback);
                Some(readback)
            }
            Ack::Rejected => {
                self.finish(Outcome::Rejected);
                None
            }
            Ack::Unknown => {
                self.finish(Outcome::Unconfirmed);
                None
            }
        }
    }

    /// Use only the independent capture made after the descriptor's delay. Neither a
    /// duplicate snapshot nor an observation from another session can resolve the request.
    pub fn readback(&mut self, intent: ReadbackIntent, capture: ReadbackCapture) -> bool {
        if capture.provenance != intent {
            return false;
        }
        let observation = capture.observation;
        let Some(pending) = self.pending.filter(|p| p.readback == Some(intent)) else {
            return false;
        };
        if !self.is_new(observation) || observation.revision <= intent.after_revision {
            return false;
        }
        let (_, policy) = self.active.expect("checked by is_new");
        let observed = observation.current(policy.model);
        self.observation = Some(observation);
        self.current = Some(observed);
        self.finish(match observed {
            Current::External(source) if source == pending.intent.target() => Outcome::Confirmed,
            Current::Unknown => Outcome::Unconfirmed,
            other => Outcome::Mismatch(other),
        });
        true
    }

    /// End a missing/timed-out readback or transport result, without retrying the switch.
    pub fn expire(&mut self, id: RequestId) -> bool {
        if !self.pending.is_some_and(|p| p.intent.id == id) {
            return false;
        }
        self.finish(Outcome::Unconfirmed);
        true
    }

    fn finish(&mut self, outcome: Outcome) {
        if let Some(pending) = self.pending.take() {
            self.completion = Some(Completion {
                session: pending.intent.id.session,
                target: pending.intent.target(),
                outcome,
            });
        }
    }
}
