//! D02: pure provisioning preview and an in-memory upgrade/restore fixture reducer.
//! Adapted from GProCopilot (c) 2026 silenceLee (MIT), pinned at
//! 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d, and the Python port at 46e0193.
//! Neither plans nor observations authorize or perform an operation.

use crate::agent_apk::PINNED_VERSION_CODE;
use std::{collections::BTreeSet, sync::Arc};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixturePin {
    Missing,
    Rejected,
    Matched,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProvisionBlock {
    AdbUnavailable,
    AdbUnavailableForUpdate,
    PinMissing,
    PinRejected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProvisionPreview {
    NoChange,
    Connect,
    StartService,
    InstallAndStart,
    UpdateAndStart,
    Blocked(ProvisionBlock),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProvisionFixture {
    pub adb_connected: bool,
    pub tcp_ready: bool,
    pub package_installed: bool,
    pub process_running: bool,
    pub installed_version: Option<u32>,
    pub pin: FixturePin,
}

/// Version precedence mirrors the upstream preview, but install/update require a
/// matching pin *observation* rather than merely the presence of a file.
pub fn preview(fixture: ProvisionFixture) -> ProvisionPreview {
    use ProvisionPreview::*;
    let install = |action| match fixture.pin {
        FixturePin::Matched => action,
        FixturePin::Missing => Blocked(ProvisionBlock::PinMissing),
        FixturePin::Rejected => Blocked(ProvisionBlock::PinRejected),
    };
    if fixture.installed_version.is_some_and(|v| v < PINNED_VERSION_CODE) {
        if !fixture.adb_connected {
            return Blocked(ProvisionBlock::AdbUnavailableForUpdate);
        }
        return install(if fixture.package_installed { UpdateAndStart } else { InstallAndStart });
    }

    match (fixture.tcp_ready, fixture.adb_connected, fixture.package_installed, fixture.process_running) {
        (true, _, _, _) => NoChange,
        (false, false, _, _) => Blocked(ProvisionBlock::AdbUnavailable),
        (false, true, false, _) => install(InstallAndStart),
        (false, true, true, false) => StartService,
        (false, true, true, true) => Connect,
    }
}

/// Opaque numbered *fixture slots*, not actual IDs, hostnames or ports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct FixtureTarget {
    pub device_slot: u32,
    pub host_slot: u32,
    pub endpoint_slot: u32,
}

/// Caller-supplied workflow epoch: change this on a new ownership context.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FixtureOwner {
    pub target: FixtureTarget,
    pub generation: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixtureSession {
    Disconnected,
    Unauthenticated,
    Authenticated { version: Option<u32> },
}

impl FixtureSession {
    fn authenticated(self) -> bool {
        matches!(self, Self::Authenticated { .. })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Readiness {
    pub saved: bool,
    pub owner: Option<FixtureOwner>,
    pub session: FixtureSession,
    pub pin: FixturePin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct RestoreKey(u32, u32);

impl From<FixtureTarget> for RestoreKey {
    fn from(target: FixtureTarget) -> Self {
        Self(target.device_slot, target.host_slot)
    }
}

// Both package and bundled version are singleton pins in this reducer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct FailureKey(FixtureTarget, u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Assessment {
    Busy,
    NotReady,
    RestorePending,
    NotNeeded,
    PinMissing,
    PinRejected,
    Cooldown,
    SnapshotRequired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryGate {
    Busy,
    ReverifyOwner,
    NotRequired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingReading {
    Off,
    On,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepResult {
    Observed,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Observation {
    Baseline { session: FixtureSession, setting: SettingReading },
    TemporaryAccess(StepResult),
    DebugConnection(StepResult),
    Install(StepResult),
    Reconnect(FixtureSession),
    RestoreReadback { session: FixtureSession, setting: SettingReading },
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Baseline,
    TemporaryAccess,
    DebugConnection,
    Install,
    Reconnect,
    RestoreReadback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    BaselineUnconfirmed,
    TemporaryAccessFailed,
    DebugConnectionFailed,
    InstallFailed,
    SessionMissing,
    VersionNotUpdated,
    RestoreUnconfirmed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Abort {
    OwnerChanged,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Upgraded,
    Restored,
    Failed(Failure),
    Aborted(Abort),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplayError {
    StaleAttempt,
    UnexpectedObservation { expected: Phase },
}

/// Opaque fixture ticket, unique even across independent reducers.
#[derive(Debug, Clone)]
pub struct Attempt(Arc<()>);

impl PartialEq for Attempt {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for Attempt {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    Awaiting(Phase),
    Finished { outcome: Outcome, restore_pending: bool },
}

#[derive(Debug, Clone, Copy)]
enum Flow {
    Upgrade(FailureKey),
    Recover,
}

#[derive(Debug, Clone)]
struct Active {
    ticket: Attempt,
    owner: FixtureOwner,
    flow: Flow,
    phase: Phase,
    primary_failure: Option<Failure>,
    install_claimed: bool,
}

/// Owns synthetic replay state only. Dropping the reducer loses all state;
/// this is not a persistent recovery journal.
#[derive(Debug, Default)]
pub struct FixtureLifecycle {
    active: Option<Active>,
    obligations: BTreeSet<RestoreKey>,
    failed: BTreeSet<FailureKey>,
}

impl FixtureLifecycle {
    pub fn restore_pending(&self, target: FixtureTarget) -> bool {
        self.obligations.contains(&target.into())
    }

    pub fn assess(&self, input: Readiness) -> Assessment {
        self.assess_upgrade(input).0
    }

    fn assess_upgrade(&self, input: Readiness) -> (Assessment, Option<FailureKey>) {
        use Assessment::*;
        if self.active.is_some() {
            return (Busy, None);
        }
        let Some(owner) = input.owner.filter(|_| input.saved && input.session.authenticated()) else {
            return (NotReady, None);
        };
        if self.restore_pending(owner.target) {
            return (RestorePending, None);
        }
        let FixtureSession::Authenticated { version: Some(v) } = input.session else {
            return (NotNeeded, None);
        };
        if !(1..PINNED_VERSION_CODE).contains(&v) {
            return (NotNeeded, None);
        }
        match input.pin {
            FixturePin::Missing => return (PinMissing, None),
            FixturePin::Rejected => return (PinRejected, None),
            FixturePin::Matched => {}
        }
        let key = FailureKey(owner.target, v);
        if self.failed.contains(&key) {
            return (Cooldown, None);
        }
        (SnapshotRequired, Some(key))
    }

    /// Mirrors manual retry clearing session failure keys only, while idle and saved.
    pub fn clear_retry_cooldown(&mut self, saved: bool) -> bool {
        if !saved || self.active.is_some() {
            return false;
        }
        self.failed.clear();
        true
    }

    pub fn begin_upgrade(&mut self, input: Readiness) -> Result<Attempt, Assessment> {
        let (gate, key) = self.assess_upgrade(input);
        match (input.owner, key) {
            (Some(owner), Some(key)) => Ok(self.begin(owner, Flow::Upgrade(key), Phase::Baseline)),
            _ => Err(gate),
        }
    }

    /// Retry restoration for the original device/host only, with fresh matching
    /// ownership evidence. This is independent of artifact/version readiness.
    pub fn begin_recovery(
        &mut self,
        target: FixtureTarget,
        current_owner: Option<FixtureOwner>,
        session: FixtureSession,
    ) -> Result<Attempt, RecoveryGate> {
        use RecoveryGate::*;
        if self.active.is_some() {
            return Err(Busy);
        }
        if !self.restore_pending(target) {
            return Err(NotRequired);
        }
        let Some(owner) = current_owner.filter(|o| o.target == target && session.authenticated()) else {
            return Err(ReverifyOwner);
        };
        Ok(self.begin(owner, Flow::Recover, Phase::RestoreReadback))
    }

    fn begin(&mut self, owner: FixtureOwner, flow: Flow, phase: Phase) -> Attempt {
        let ticket = Attempt(Arc::new(()));
        self.active = Some(Active { ticket: ticket.clone(), owner, flow, phase, primary_failure: None, install_claimed: false });
        ticket
    }

    pub fn phase(&self) -> Option<Phase> {
        self.active.as_ref().map(|active| active.phase)
    }

    pub(crate) fn claim_install_slot(&mut self, ticket: &Attempt, owner: FixtureOwner) -> bool {
        let Some(active) = self.active.as_mut() else { return false };
        if &active.ticket != ticket || active.owner != owner || active.phase != Phase::Install
            || active.install_claimed
        {
            return false;
        }
        active.install_claimed = true;
        true
    }

    pub(crate) fn matches_claimed_install(&self, ticket: &Attempt, owner: FixtureOwner) -> bool {
        self.active.as_ref().is_some_and(|active| {
            &active.ticket == ticket && active.owner == owner && active.phase == Phase::Install
                && active.install_claimed
        })
    }

    /// Consume one ordered fixture observation. Unexpected phase/ticket inputs
    /// cannot advance or discharge an attempt. A changed owner aborts instead
    /// of interpreting the event as evidence from the original device.
    pub fn observe(
        &mut self,
        ticket: &Attempt,
        owner: Option<FixtureOwner>,
        observation: Observation,
    ) -> Result<Progress, ReplayError> {
        if matches!(observation, Observation::Install(_))
            && self.active.as_ref().is_some_and(|active| {
                &active.ticket == ticket && active.install_claimed
            })
        {
            return Err(ReplayError::StaleAttempt);
        }
        self.observe_inner(ticket, owner, observation)
    }

    pub(crate) fn observe_claimed_install(
        &mut self, ticket: &Attempt, owner: FixtureOwner, result: StepResult,
    ) -> Result<Progress, ReplayError> {
        if !self.matches_claimed_install(ticket, owner) {
            return Err(ReplayError::StaleAttempt);
        }
        self.observe_inner(ticket, Some(owner), Observation::Install(result))
    }

    fn observe_inner(
        &mut self, ticket: &Attempt, owner: Option<FixtureOwner>, observation: Observation,
    ) -> Result<Progress, ReplayError> {
        let Some(active) = self.active.as_ref().filter(|a| &a.ticket == ticket).cloned() else {
            return Err(ReplayError::StaleAttempt);
        };
        if owner != Some(active.owner) {
            return Ok(self.finish(active, Outcome::Aborted(Abort::OwnerChanged)));
        }
        if observation == Observation::Cancelled {
            return Ok(self.finish(active, Outcome::Aborted(Abort::Cancelled)));
        }

        use Observation::*;
        use SettingReading::*;
        use StepResult::Observed;
        let progress = match (active.phase, observation) {
            (Phase::Baseline, Baseline { session, setting }) => match (session.authenticated(), setting) {
                (true, Off) => {
                    self.obligations.insert(active.owner.target.into());
                    self.advance(active, Phase::TemporaryAccess)
                }
                (true, On) => self.advance(active, Phase::DebugConnection),
                _ => self.fail(active, Failure::BaselineUnconfirmed),
            },
            (Phase::TemporaryAccess, TemporaryAccess(Observed)) => self.advance(active, Phase::DebugConnection),
            (Phase::TemporaryAccess, TemporaryAccess(_)) => self.fail(active, Failure::TemporaryAccessFailed),
            (Phase::DebugConnection, DebugConnection(Observed)) => self.advance(active, Phase::Install),
            (Phase::DebugConnection, DebugConnection(_)) => self.fail(active, Failure::DebugConnectionFailed),
            (Phase::Install, Install(Observed)) => self.advance(active, Phase::Reconnect),
            (Phase::Install, Install(_)) => self.fail(active, Failure::InstallFailed),
            (Phase::Reconnect, Reconnect(session)) => match session {
                FixtureSession::Authenticated { version: Some(v) } if v >= PINNED_VERSION_CODE => {
                    if self.restore_pending(active.owner.target) {
                        self.advance(active, Phase::RestoreReadback)
                    } else {
                        self.finish(active, Outcome::Upgraded)
                    }
                }
                FixtureSession::Authenticated { .. } => self.fail(active, Failure::VersionNotUpdated),
                _ => self.fail(active, Failure::SessionMissing),
            },
            (Phase::RestoreReadback, RestoreReadback { session, setting }) => {
                let confirmed = session.authenticated() && setting == Off;
                if confirmed {
                    self.obligations.remove(&active.owner.target.into());
                }
                let outcome = match active.primary_failure {
                    Some(failure) => Outcome::Failed(failure),
                    None if !confirmed => Outcome::Failed(Failure::RestoreUnconfirmed),
                    None => match active.flow {
                        Flow::Upgrade(_) => {
                            if matches!(session, FixtureSession::Authenticated { version: Some(v) } if v >= PINNED_VERSION_CODE) {
                                Outcome::Upgraded
                            } else {
                                Outcome::Failed(Failure::VersionNotUpdated)
                            }
                        }
                        Flow::Recover => Outcome::Restored,
                    },
                };
                self.finish(active, outcome)
            }
            _ => return Err(ReplayError::UnexpectedObservation { expected: active.phase }),
        };
        Ok(progress)
    }

    fn advance(&mut self, mut active: Active, phase: Phase) -> Progress {
        active.phase = phase;
        self.active = Some(active);
        Progress::Awaiting(phase)
    }

    fn fail(&mut self, mut active: Active, reason: Failure) -> Progress {
        if self.restore_pending(active.owner.target) {
            active.primary_failure = Some(reason);
            self.advance(active, Phase::RestoreReadback)
        } else {
            self.finish(active, Outcome::Failed(reason))
        }
    }

    fn finish(&mut self, active: Active, outcome: Outcome) -> Progress {
        self.active = None;
        if let (Flow::Upgrade(key), Outcome::Failed(_)) = (active.flow, outcome) {
            self.failed.insert(key);
        }
        Progress::Finished { outcome, restore_pending: self.restore_pending(active.owner.target) }
    }
}
