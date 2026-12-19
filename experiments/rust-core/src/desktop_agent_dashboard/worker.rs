//! Serialized owner-approved read path. The application supplies an
//! independently authenticated provider, never one derived from UI data.
use super::{
    owner::{Error, Phase, SelectionOwner, Status, VerifiedGeneration},
    ActiveInput, Card, DashboardRead, DesktopDashboard,
};
use crate::{
    agent_deadline_channel::{ExactDeadlineChannel, ExactDeadlineDriver},
    agent_identity::KnownDeviceStore,
    agent_trusted_session::AuthenticatedProvider,
};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadSnapshot {
    pub revision: u64,
    pub generation: u64,
    pub selected_id: usize,
    pub backlight: Option<u8>,
    pub volume: Option<u8>,
    pub volume_max: Option<u8>,
    pub muted: Option<bool>,
    pub signal_hdr: Option<bool>,
    pub active_input: Option<ActiveInput>,
}

pub trait ReadWorker {
    fn connect(&mut self, owner: &SelectionOwner, revision: u64, generation: u64) -> Result<Status, Error>;
    fn read(&mut self, owner: &SelectionOwner, revision: u64, generation: u64) -> Result<ReadSnapshot, Error>;
    fn retire_if_obsolete(&mut self, owner: &SelectionOwner);
}

pub struct Worker<D, C, S, P> {
    dashboard: DesktopDashboard<D, C>,
    store: S,
    provider: P,
    active: Option<VerifiedGeneration>,
}

impl<D, C, S, P> Worker<D, C, S, P> {
    pub fn new(dashboard: DesktopDashboard<D, C>, store: S, provider: P) -> Self {
        Self { dashboard, store, provider, active: None }
    }
}

fn exact(status: &Status, revision: u64, generation: u64, phase: Phase) -> Result<usize, Error> {
    if status.revision != revision { return Err(Error::StaleRevision); }
    if status.generation != generation { return Err(Error::StaleGeneration); }
    if status.phase != phase { return Err(Error::NotPending); }
    status.selected_id.ok_or(Error::InvalidCandidate)
}

impl<D, C, S, P> ReadWorker for Worker<D, C, S, P>
where D: ExactDeadlineDriver, C: FnMut() -> u64, S: KnownDeviceStore,
    P: AuthenticatedProvider<S::Handle, Channel = ExactDeadlineChannel<D>>,
{
    fn connect(&mut self, owner: &SelectionOwner, revision: u64, generation: u64) -> Result<Status, Error> {
        let selected = exact(&owner.status()?, revision, generation, Phase::Pending)?;
        self.retire_if_obsolete(owner);
        let active = owner.establish(generation, &mut self.dashboard, &mut self.store, &mut self.provider)?;
        let current = owner.status()?;
        if exact(&current, revision, generation, Phase::ProviderVerified) != Ok(selected)
            || !owner.is_current(&active) {
            let _ = self.dashboard.cancel();
            return Err(Error::StaleGeneration);
        }
        self.active = Some(active);
        Ok(current)
    }

    fn read(&mut self, owner: &SelectionOwner, revision: u64, generation: u64) -> Result<ReadSnapshot, Error> {
        self.retire_if_obsolete(owner);
        let selected_id = exact(&owner.status()?, revision, generation, Phase::ProviderVerified)?;
        let active = self.active.as_ref().ok_or(Error::ProviderUnavailable)?;
        let result = owner.refresh_with_source(active, &mut self.dashboard);
        self.retire_if_obsolete(owner);
        let DashboardRead { basic, signal_hdr, active_input, .. } = result?;
        if exact(&owner.status()?, revision, generation, Phase::ProviderVerified)? != selected_id
            || !self.active.as_ref().is_some_and(|active| owner.is_current(active)) {
            return Err(Error::StaleGeneration);
        }
        Ok(ReadSnapshot { revision, generation, selected_id, backlight: basic.backlight,
            volume: basic.volume, volume_max: basic.volume_max, muted: basic.muted, active_input,
            signal_hdr: match signal_hdr { Card::Observed(value) => Some(value), _ => None } })
    }

    fn retire_if_obsolete(&mut self, owner: &SelectionOwner) {
        if self.active.as_ref().is_some_and(|active| !owner.is_current(active)) {
            let _ = self.dashboard.cancel();
            self.active = None;
        }
    }
}
