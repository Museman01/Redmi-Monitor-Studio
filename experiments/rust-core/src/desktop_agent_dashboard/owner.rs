//! Desktop application mailbox. A trusted host owns provisioning, transport,
//! and its Dashboard on one worker. IPC may only select/cancel a catalog row.

use super::{DashboardError, DashboardRead, DashboardSession, DesktopDashboard};
use crate::{
    agent_deadline_channel::{ExactDeadlineChannel, ExactDeadlineDriver},
    agent_identity::{DeviceScope, KnownDeviceStore, LegacyCredentialSource, ProvisionedDevices, ScopedCredentialSource},
    agent_trusted_session::AuthenticatedProvider,
    connection_controller::{Authorization, Origin},
};
use serde::Serialize;
use std::sync::{Arc, Mutex};

const MAX_CANDIDATES: usize = 64;
const MAX_JSON_COUNTER: u64 = (1 << 53) - 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase { Disconnected, Pending, ProviderVerified, Failed }

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub id: usize,
    pub host: String,
    pub port: u16,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub revision: u64,
    pub generation: u64,
    pub provider_configured: bool,
    pub phase: Phase,
    pub selected_id: Option<usize>,
    pub candidates: Vec<Candidate>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Lock, StaleRevision, StaleGeneration, InvalidCatalog, InvalidCandidate,
    ProviderUnavailable, NotPending, Exhausted, Dashboard(DashboardError),
}

struct State {
    revision: u64,
    generation: u64,
    catalog: Option<Vec<DeviceScope>>,
    choice: Option<usize>,
    phase: Phase,
    claimed: bool,
}

impl Default for State {
    fn default() -> Self {
        Self { revision: 0, generation: 0, catalog: None, choice: None,
            phase: Phase::Disconnected, claimed: false }
    }
}

impl State {
    fn advance(&mut self) -> Result<(), Error> {
        // Even exhaustion removes any previous publication.
        self.phase = Phase::Disconnected;
        self.choice = None;
        self.claimed = false;
        self.generation = self.generation.checked_add(1)
            .filter(|next| *next <= MAX_JSON_COUNTER).ok_or(Error::Exhausted)?;
        Ok(())
    }

    fn status(&self) -> Status {
        Status {
            revision: self.revision,
            generation: self.generation,
            provider_configured: self.catalog.is_some(),
            phase: self.phase,
            selected_id: self.choice,
            candidates: self.catalog.as_deref().unwrap_or_default().iter().enumerate()
                .map(|(id, scope)| Candidate { id, host: scope.endpoint.host(), port: scope.endpoint.port() })
                .collect(),
        }
    }
}

/// No default provider, discovery, credential load, retries, or worker.
#[derive(Default, Clone)]
pub struct SelectionOwner(Arc<Mutex<State>>);

/// Opaque result for backend lifecycle notifications. No dashboard session or
/// scope is sent to the renderer. The actual provider worker owns the session.
pub struct VerifiedGeneration {
    owner: Arc<Mutex<State>>,
    generation: u64,
    session: DashboardSession,
}

impl VerifiedGeneration {
    pub(crate) fn session(&self) -> Result<DashboardSession, Error> {
        let state = self.owner.lock().map_err(|_| Error::Lock)?;
        if state.generation != self.generation || state.phase != Phase::ProviderVerified {
            return Err(Error::StaleGeneration);
        }
        Ok(self.session)
    }
}

impl Drop for VerifiedGeneration {
    fn drop(&mut self) {
        if let Ok(mut state) = self.owner.lock() {
            if state.generation == self.generation && state.phase == Phase::ProviderVerified {
                let _ = state.advance();
            }
        }
    }
}

/// Mailbox reads and selections can occur while the serialized dashboard worker
/// is busy. Only that worker can establish or refresh an authenticated channel.
impl SelectionOwner {
    pub fn status(&self) -> Result<Status, Error> {
        Ok(self.0.lock().map_err(|_| Error::Lock)?.status())
    }

    /// Backend-only owner event. Catalog data must originate from a trusted
    /// provisioning source, never ADB/discovery, disk headings, or the renderer.
    /// None explicitly detaches the provider and revokes all UI evidence.
    pub fn replace_catalog(&self, revision: u64, catalog: Option<Vec<DeviceScope>>) -> Result<(), Error> {
        let mut state = self.0.lock().map_err(|_| Error::Lock)?;
        if revision <= state.revision || revision > MAX_JSON_COUNTER { return Err(Error::StaleRevision); }
        state.revision = revision;
        state.catalog = None;
        state.advance()?;
        if let Some(scopes) = catalog {
            if scopes.len() > MAX_CANDIDATES || ProvisionedDevices::new(scopes.iter().cloned()).is_err() {
                return Err(Error::InvalidCatalog);
            }
            state.catalog = Some(scopes);
        }
        Ok(())
    }

    /// Explicit user choice from the exact current catalog view. Binds a new
    /// generation before any provider observation and never starts transport.
    pub fn select(&self, revision: u64, generation: u64, id: usize) -> Result<Status, Error> {
        let mut state = self.0.lock().map_err(|_| Error::Lock)?;
        if revision != state.revision { return Err(Error::StaleRevision); }
        if generation != state.generation { return Err(Error::StaleGeneration); }
        if state.catalog.as_ref().ok_or(Error::ProviderUnavailable)?.get(id).is_none() {
            return Err(Error::InvalidCandidate);
        }
        state.advance()?;
        state.choice = Some(id);
        state.phase = Phase::Pending;
        Ok(state.status())
    }

    pub fn cancel(&self, revision: u64, generation: u64) -> Result<Status, Error> {
        let mut state = self.0.lock().map_err(|_| Error::Lock)?;
        if revision != state.revision { return Err(Error::StaleRevision); }
        if generation != state.generation { return Err(Error::StaleGeneration); }
        state.advance()?;
        Ok(state.status())
    }

    /// Called only by the future independently trusted worker on explicit
    /// selection. The worker owns this dashboard and must retire it on owner
    /// revocation or whenever its real channel expires/fails; status is last
    /// verification, never a liveness probe or permission to route controls.
    pub fn establish<D, C, S, P>(
        &self, generation: u64, dashboard: &mut DesktopDashboard<D, C>, store: &mut S, provider: &mut P,
    ) -> Result<VerifiedGeneration, Error>
    where D: ExactDeadlineDriver, C: FnMut() -> u64, S: KnownDeviceStore,
          P: AuthenticatedProvider<S::Handle, Channel = ExactDeadlineChannel<D>>,
    {
        self.establish_scoped(generation, dashboard, &mut LegacyCredentialSource(store), provider)
    }

    pub(crate) fn establish_scoped<D, C, S, P>(
        &self, generation: u64, dashboard: &mut DesktopDashboard<D, C>, store: &mut S, provider: &mut P,
    ) -> Result<VerifiedGeneration, Error>
    where D: ExactDeadlineDriver, C: FnMut() -> u64, S: ScopedCredentialSource,
          P: AuthenticatedProvider<S::Handle, Channel = ExactDeadlineChannel<D>>,
    {
        let (catalog, scope) = {
            let mut state = self.0.lock().map_err(|_| Error::Lock)?;
            if generation != state.generation { return Err(Error::StaleGeneration); }
            if state.phase != Phase::Pending || state.claimed { return Err(Error::NotPending); }
            let catalog = state.catalog.as_ref().ok_or(Error::ProviderUnavailable)?;
            let scope = catalog.get(state.choice.ok_or(Error::InvalidCandidate)?)
                .ok_or(Error::InvalidCandidate)?.clone();
            let catalog = catalog.clone();
            state.claimed = true;
            (catalog, scope)
        };
        let outcome = dashboard.replace_provisioning(generation, Authorization::Provisioned(catalog))
            .and_then(|_| dashboard.connect_scoped(scope, Origin::Manual, store, Some(provider)));
        let mut state = match self.0.lock() {
            Ok(state) => state,
            Err(_) => { let _ = dashboard.cancel(); return Err(Error::Lock); }
        };
        if state.generation != generation || state.phase != Phase::Pending {
            drop(state);
            let _ = dashboard.cancel();
            return Err(Error::StaleGeneration);
        }
        match outcome {
            Ok(session) => {
                state.phase = Phase::ProviderVerified;
                Ok(VerifiedGeneration { owner: Arc::clone(&self.0), generation, session })
            }
            Err(error) => {
                state.phase = Phase::Failed;
                drop(state);
                let _ = dashboard.cancel();
                Err(Error::Dashboard(error))
            }
        }
    }

    /// Confirm the receipt belongs to this mailbox and is still current.
    pub fn is_current(&self, receipt: &VerifiedGeneration) -> bool {
        Arc::ptr_eq(&self.0, &receipt.owner) && receipt.session().is_ok()
    }

    /// Backend-only ordinary dashboard refresh. Return no data if the owner
    /// changed while the worker was reading. Do not expose raw receipts.
    pub fn refresh<D: ExactDeadlineDriver, C: FnMut() -> u64>(
        &self, receipt: &VerifiedGeneration, dashboard: &mut DesktopDashboard<D, C>,
    ) -> Result<DashboardRead, Error> {
        self.refresh_group(receipt, dashboard, false)
    }

    pub(crate) fn refresh_with_source<D: ExactDeadlineDriver, C: FnMut() -> u64>(
        &self, receipt: &VerifiedGeneration, dashboard: &mut DesktopDashboard<D, C>,
    ) -> Result<DashboardRead, Error> {
        self.refresh_group(receipt, dashboard, true)
    }

    fn refresh_group<D: ExactDeadlineDriver, C: FnMut() -> u64>(
        &self, receipt: &VerifiedGeneration, dashboard: &mut DesktopDashboard<D, C>, include_input: bool,
    ) -> Result<DashboardRead, Error> {
        if !Arc::ptr_eq(&self.0, &receipt.owner) { return Err(Error::StaleGeneration); }
        let session = receipt.session()?;
        let observation = if include_input { dashboard.refresh_with_source(session) } else { dashboard.refresh(session) }.cloned();
        if !self.is_current(receipt) {
            let _ = dashboard.cancel();
            return Err(Error::StaleGeneration);
        }
        match observation {
            Ok(value) => Ok(value),
            Err(error) => {
                let mut state = self.0.lock().map_err(|_| Error::Lock)?;
                if state.generation == receipt.generation { state.advance()?; }
                Err(Error::Dashboard(error))
            }
        }
    }

    /// Worker reports that its exact generation was lost/expired. A stale
    /// receipt cannot affect a replacement. This is not exposed over IPC.
    pub fn retired(&self, receipt: &VerifiedGeneration) -> Result<(), Error> {
        if !Arc::ptr_eq(&self.0, &receipt.owner) { return Err(Error::StaleGeneration); }
        let mut state = self.0.lock().map_err(|_| Error::Lock)?;
        if state.generation != receipt.generation || state.phase != Phase::ProviderVerified {
            return Err(Error::StaleGeneration);
        }
        state.advance()
    }
}
