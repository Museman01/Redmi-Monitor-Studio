//! D01 offline connection policy. No transport, authentication, persistence, timers
//! or discovery probes. All outcomes and clock ticks come from the caller.

use crate::agent_identity::{AgentDeviceId, DeviceScope, Endpoint};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);
pub const ATTEMPT_TIMEOUT_MS: u64 = 5_000;
pub const RETRY_DELAYS_MS: [u64; 3] = [3_000, 8_000, 20_000];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Manual,
    Saved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocked {
    MissingAuthorization,
    StaleAuthorization,
    InvalidAuthorization,
    OutsideProvisionedScope,
    EndpointMismatch,
    StaleEndpointEvidence,
    InvalidEndpointEvidence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrdinaryFailure {
    Unreachable,
    Timeout,
    ConnectionLost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthorizationError {
    NonIncreasingRevision,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventError {
    StaleEvent,
    ClockReversed,
}

/// Caller-owned offline provisioning evidence, never a peer claim or credential.
/// An empty provisioned set authorizes no targets; duplicate bindings are invalid.
pub enum Authorization {
    Missing,
    Stale,
    Invalid,
    Provisioned(Vec<DeviceScope>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ticket {
    instance: u64,
    sequence: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttemptId(Ticket);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionId(Ticket);

/// A one-shot fixture request, not an instruction to open a real connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attempt {
    pub id: AttemptId,
    pub scope: DeviceScope,
    pub origin: Origin,
    /// 0 is explicit selection; 1 through 3 are reconnect attempts.
    pub retry: usize,
    pub expires_at_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Observation {
    /// Fixture says the selected scope was reached. This is not authentication.
    Ready(DeviceScope),
    Failure(OrdinaryFailure),
    Rejected(EvidenceFailure),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvidenceFailure {
    StaleEndpoint,
    InvalidEndpoint,
    StaleAuthorization,
    InvalidAuthorization,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Connecting {
        expires_at_ms: u64,
    },
    Ready {
        session: SessionId,
    },
    Waiting {
        until_ms: u64,
        retry: usize,
        reason: OrdinaryFailure,
    },
    Exhausted(OrdinaryFailure),
    Blocked(Blocked),
    Cancelled,
    /// The caller's clock cannot represent the next deadline.
    ClockExhausted,
}

pub struct Controller {
    instance: u64,
    sequence: u64,
    last_ms: u64,
    revision: Option<u64>,
    allowed: Result<AllowedSet, Blocked>,
    selected: Option<(DeviceScope, Origin)>,
    pending: Option<AttemptId>,
    // A timed-out attempt can veto its queued retry with a negative observation
    // until that retry starts. It cannot report readiness or another failure.
    timed_out: Option<AttemptId>,
    retries_used: usize,
    phase: Phase,
}

impl Default for Controller {
    fn default() -> Self {
        let instance = NEXT_INSTANCE
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .expect("controller identities exhausted");
        Self {
            instance,
            sequence: 0,
            last_ms: 0,
            revision: None,
            allowed: Err(Blocked::MissingAuthorization),
            selected: None,
            pending: None,
            timed_out: None,
            retries_used: 0,
            phase: Phase::Idle,
        }
    }
}

impl Controller {
    pub const fn phase(&self) -> Phase {
        self.phase
    }

    pub fn selection(&self) -> Option<(&DeviceScope, Origin)> {
        self.selected.as_ref().map(|(scope, origin)| (scope, *origin))
    }

    /// Authorization cannot be installed out of order. Any newer snapshot
    /// retires work under the old one, even if the new allowlist looks identical.
    /// Recovery is explicit: select again with the new snapshot in place.
    pub fn replace_authorization(
        &mut self,
        revision: u64,
        authorization: Authorization,
    ) -> Result<(), AuthorizationError> {
        if self.revision.is_some_and(|previous| revision <= previous) {
            return Err(AuthorizationError::NonIncreasingRevision);
        }
        self.revision = Some(revision);
        self.allowed = match authorization {
            Authorization::Missing => Err(Blocked::MissingAuthorization),
            Authorization::Stale => Err(Blocked::StaleAuthorization),
            Authorization::Invalid => Err(Blocked::InvalidAuthorization),
            Authorization::Provisioned(scopes) => validate(scopes),
        };
        if self.selected.take().is_some() {
            self.pending = None;
            self.timed_out = None;
            self.phase = Phase::Blocked(
                self.allowed.as_ref().err().copied().unwrap_or(Blocked::StaleAuthorization),
            );
        }
        Ok(())
    }

    /// Explicit owner selection only. Saved metadata never starts work at startup.
    /// A new selection retires any previous attempt, reconnect schedule or session.
    pub fn select(
        &mut self,
        scope: DeviceScope,
        origin: Origin,
        now_ms: u64,
    ) -> Result<Option<Attempt>, EventError> {
        self.clock(now_ms)?;
        self.pending = None;
        self.timed_out = None;
        self.selected = Some((scope, origin));
        self.retries_used = 0;
        Ok(self.attempt(now_ms))
    }

    pub fn cancel(&mut self) {
        self.pending = None;
        self.timed_out = None;
        self.selected = None;
        self.phase = Phase::Cancelled;
    }

    /// Advance a deterministic clock. A delayed tick launches at most one retry
    /// starting at the tick; it never backfills missed intervals.
    pub fn tick(&mut self, now_ms: u64) -> Result<Option<Attempt>, EventError> {
        self.clock(now_ms)?;
        match self.phase {
            Phase::Connecting { expires_at_ms } if now_ms >= expires_at_ms => {
                let id = self.pending.take().expect("connecting requires attempt");
                self.timeout(id, expires_at_ms);
                Ok(None)
            }
            Phase::Waiting { until_ms, retry, .. } if now_ms >= until_ms => {
                self.timed_out = None;
                self.retries_used = retry;
                Ok(self.attempt(now_ms))
            }
            _ => Ok(None),
        }
    }

    /// No success can override timeout. Only negative endpoint/authorization
    /// evidence from the timed-out attempt can veto a retry that has not begun.
    /// Other duplicate, superseded and foreign results do not advance the clock.
    pub fn complete(
        &mut self,
        id: AttemptId,
        observation: Observation,
        now_ms: u64,
    ) -> Result<(), EventError> {
        if self.timed_out == Some(id) {
            let blocked = self.negative_evidence(&observation).ok_or(EventError::StaleEvent)?;
            self.clock(now_ms)?;
            self.timed_out = None;
            self.block(blocked);
            return Ok(());
        }
        let Phase::Connecting { expires_at_ms } = self.phase else {
            return Err(EventError::StaleEvent);
        };
        if self.pending != Some(id) {
            return Err(EventError::StaleEvent);
        }
        self.clock(now_ms)?;
        self.pending = None;
        if let Some(blocked) = self.negative_evidence(&observation) {
            self.block(blocked);
            return Ok(());
        }
        if now_ms >= expires_at_ms {
            self.timeout(id, expires_at_ms);
            return Err(EventError::StaleEvent);
        }
        match observation {
            Observation::Ready(_) => self.phase = Phase::Ready { session: SessionId(id.0) },
            Observation::Failure(reason) => self.schedule(reason, now_ms),
            Observation::Rejected(_) => unreachable!("negative evidence handled above"),
        }
        Ok(())
    }

    /// Process a synthetic interruption only for the current ready session.
    pub fn interrupt(
        &mut self,
        session: SessionId,
        reason: OrdinaryFailure,
        now_ms: u64,
    ) -> Result<(), EventError> {
        if self.phase != (Phase::Ready { session }) {
            return Err(EventError::StaleEvent);
        }
        self.clock(now_ms)?;
        self.schedule(reason, now_ms);
        Ok(())
    }

    /// Invalidate a ready session on synthetic endpoint or authorization evidence.
    /// Unlike an interruption, evidence failure never schedules a reconnect.
    pub fn reject_session(
        &mut self,
        session: SessionId,
        reason: EvidenceFailure,
        now_ms: u64,
    ) -> Result<(), EventError> {
        if self.phase != (Phase::Ready { session }) {
            return Err(EventError::StaleEvent);
        }
        self.clock(now_ms)?;
        self.block(Self::evidence_block(reason));
        Ok(())
    }

    fn clock(&mut self, now_ms: u64) -> Result<(), EventError> {
        if now_ms < self.last_ms {
            return Err(EventError::ClockReversed);
        }
        self.last_ms = now_ms;
        Ok(())
    }

    fn negative_evidence(&self, observation: &Observation) -> Option<Blocked> {
        match observation {
            Observation::Rejected(reason) => Some(Self::evidence_block(*reason)),
            Observation::Ready(scope) if self.selection().map(|(chosen, _)| chosen) != Some(scope) => {
                Some(Blocked::EndpointMismatch)
            }
            _ => None,
        }
    }

    fn evidence_block(reason: EvidenceFailure) -> Blocked {
        match reason {
            EvidenceFailure::StaleEndpoint => Blocked::StaleEndpointEvidence,
            EvidenceFailure::InvalidEndpoint => Blocked::InvalidEndpointEvidence,
            EvidenceFailure::StaleAuthorization => Blocked::StaleAuthorization,
            EvidenceFailure::InvalidAuthorization => Blocked::InvalidAuthorization,
        }
    }

    fn block(&mut self, blocked: Blocked) {
        if matches!(blocked, Blocked::StaleAuthorization | Blocked::InvalidAuthorization) {
            self.allowed = Err(blocked);
        }
        self.phase = Phase::Blocked(blocked);
    }

    fn timeout(&mut self, id: AttemptId, expires_at_ms: u64) {
        self.schedule(OrdinaryFailure::Timeout, expires_at_ms);
        if matches!(self.phase, Phase::Waiting { .. }) {
            self.timed_out = Some(id);
        }
    }

    fn attempt(&mut self, now_ms: u64) -> Option<Attempt> {
        let (scope, origin) = self.selected.as_ref().expect("attempt requires selection");
        let reason = match &self.allowed {
            Ok(allowed) if allowed.get(&scope.device_id) == Some(&scope.endpoint) => None,
            Ok(_) => Some(Blocked::OutsideProvisionedScope),
            Err(reason) => Some(*reason),
        };
        if let Some(reason) = reason {
            self.phase = Phase::Blocked(reason);
            return None;
        }
        let Some(expires_at_ms) = now_ms.checked_add(ATTEMPT_TIMEOUT_MS) else {
            self.phase = Phase::ClockExhausted;
            return None;
        };
        self.sequence = self.sequence.checked_add(1).expect("attempt identities exhausted");
        let id = AttemptId(Ticket { instance: self.instance, sequence: self.sequence });
        self.pending = Some(id);
        self.phase = Phase::Connecting { expires_at_ms };
        Some(Attempt { id, scope: scope.clone(), origin: *origin, retry: self.retries_used, expires_at_ms })
    }

    fn schedule(&mut self, reason: OrdinaryFailure, now_ms: u64) {
        // Budget belongs to the explicit selection, not a transient success:
        // an intermittent fixture cannot keep the controller retrying forever.
        self.phase = match RETRY_DELAYS_MS.get(self.retries_used) {
            Some(delay) => match now_ms.checked_add(*delay) {
                Some(until_ms) => Phase::Waiting { until_ms, retry: self.retries_used + 1, reason },
                None => Phase::ClockExhausted,
            },
            None => Phase::Exhausted(reason),
        };
    }
}

type AllowedSet = HashMap<AgentDeviceId, Endpoint>;

fn validate(scopes: Vec<DeviceScope>) -> Result<AllowedSet, Blocked> {
    let mut endpoints = HashSet::new();
    let mut devices = HashMap::new();
    for DeviceScope { endpoint, device_id } in scopes {
        if !endpoints.insert(endpoint.clone()) || devices.insert(device_id, endpoint).is_some() {
            return Err(Blocked::InvalidAuthorization);
        }
    }
    Ok(devices)
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum HostOrder {
    Ip(IpAddr),
    Dns(String),
}

/// Canonicalize and deduplicate fixture rows, ignoring malformed rows. Exact
/// saved endpoint is displayed first; other results are numeric IP then canonical
/// DNS order, with port tie-breaker. A result is a hint, not an authorization.
pub fn fixture_candidates<'a>(
    rows: impl IntoIterator<Item = (&'a str, u16)>,
    saved_hint: Option<&Endpoint>,
) -> Vec<Endpoint> {
    let mut ordered = BTreeMap::new();
    for (host, port) in rows {
        let Ok(endpoint) = Endpoint::new(host, port) else {
            continue;
        };
        let canonical = endpoint.host();
        let order = canonical.parse::<IpAddr>().map(HostOrder::Ip).unwrap_or(HostOrder::Dns(canonical));
        ordered.insert((saved_hint != Some(&endpoint), order, port), endpoint);
    }
    ordered.into_values().collect()
}
