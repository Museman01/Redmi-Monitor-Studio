//! Serialized owner-approved read path. The application supplies an
//! independently authenticated provider, never one derived from UI data.
use super::{
    owner::{Error, Phase, SelectionOwner, Status, VerifiedGeneration},
    ActiveInput, Card, DashboardRead, DesktopDashboard,
};
use crate::{
    agent_deadline_channel::{ExactDeadlineChannel, ExactDeadlineDriver},
    agent_identity::{KnownDeviceStore, LegacyCredentialSource, ScopedCredentialSource},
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
    pub sound_effects: SoundEffects,

}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum SoundEffects {
    NotRead,
    Unsupported,
    Rejected,
    Malformed,
    Observed {
        mode_id: Option<String>,
        output_id: Option<String>,
        dap: [Option<i64>; 3],
        eq: [Option<i64>; 5],
    },
}

impl SoundEffects {
    pub(crate) fn from_card(card: &Card<crate::agent_audio::SoundEffectBody>) -> Self {
        match card {
            Card::Unsupported => Self::Unsupported,
            Card::Rejected => Self::Rejected,
            Card::Malformed => Self::Malformed,
            Card::Observed(body) => {
                let (mode, output, dap, eq) = body.desktop_values();
                let bound = |id: &str| (id.len() <= 64).then(|| id.to_owned());
                Self::Observed { mode_id: bound(mode), output_id: bound(output), dap, eq }
            }
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PictureSnapshot {
    pub revision: u64,
    pub generation: u64,
    pub selected_id: usize,
    pub levels: super::PictureLevels,
}

pub trait ReadWorker {
    fn connect(&mut self, owner: &SelectionOwner, revision: u64, generation: u64) -> Result<Status, Error>;
    fn read(&mut self, owner: &SelectionOwner, revision: u64, generation: u64) -> Result<ReadSnapshot, Error>;
    fn read_picture(&mut self, _owner: &SelectionOwner, _revision: u64, _generation: u64) -> Result<PictureSnapshot, Error> {
        Err(Error::ProviderUnavailable)
    }
    fn retire_if_obsolete(&mut self, owner: &SelectionOwner);
}

pub struct Worker<D, C, S, P> {
    dashboard: DesktopDashboard<D, C>,
    store: S,
    provider: P,
    active: Option<VerifiedGeneration>,
}

impl<D, C, S: KnownDeviceStore, P> Worker<D, C, LegacyCredentialSource<S>, P> {
    pub fn new(dashboard: DesktopDashboard<D, C>, store: S, provider: P) -> Self {
        Self::with_scoped_source(dashboard, LegacyCredentialSource(store), provider)
    }
}

impl<D, C, S: ScopedCredentialSource, P> Worker<D, C, S, P> {
    pub fn with_scoped_source(dashboard: DesktopDashboard<D, C>, store: S, provider: P) -> Self {
        Self { dashboard, store, provider, active: None }
    }
}

fn exact(status: &Status, revision: u64, generation: u64, phase: Phase) -> Result<usize, Error> {
    if status.revision != revision { return Err(Error::StaleRevision); }
    if status.generation != generation { return Err(Error::StaleGeneration); }
    if status.phase != phase { return Err(Error::NotPending); }
    status.selected_id.ok_or(Error::InvalidCandidate)
}

#[derive(Debug, PartialEq, Eq)]
pub enum WriteError {
    Selection(Error),
    Application(super::ApplyError),
}

/// Explicit backend-only settings transaction. The app deserializes no grant
/// and offers no IPC route to this method.
impl<D, C, S, P> Worker<D, C, S, P>
where D: ExactDeadlineDriver, C: FnMut() -> u64, S: ScopedCredentialSource,
    P: AuthenticatedProvider<S::Handle, Channel = ExactDeadlineChannel<D>>,
{
    pub fn apply(
        &mut self, owner: &SelectionOwner, revision: u64, generation: u64,
        target: super::control::Control, allowed: super::control::Allowed,
        authority: &mut dyn super::control_authority::ControlAuthority,
        settle: Option<&mut dyn super::control_authority::SourceSettle>,
    ) -> Result<super::control::Outcome, WriteError> {
        use super::control_authority::{ControlAuthority, Dispatch};
        struct Current<'a> {
            owner: &'a SelectionOwner,
            receipt: &'a VerifiedGeneration,
            inner: &'a mut dyn ControlAuthority,
        }
        impl ControlAuthority for Current<'_> {
            fn permits(&mut self, request: &Dispatch<'_>) -> bool {
                self.owner.is_current(self.receipt) && self.inner.permits(request)
                    && self.owner.is_current(self.receipt)
            }
        }

        self.retire_if_obsolete(owner);
        let scope = exact(&owner.status().map_err(WriteError::Selection)?, revision, generation, Phase::ProviderVerified)
            .map_err(WriteError::Selection)?;
        let receipt = self.active.as_ref().ok_or(WriteError::Selection(Error::ProviderUnavailable))?;
        if !owner.is_current(receipt) { return Err(WriteError::Selection(Error::StaleGeneration)); }
        let session = receipt.session().map_err(WriteError::Selection)?;
        let mut guard = Current { owner, receipt, inner: authority };
        let result = self.dashboard.apply_control(
            session, (revision, generation, scope), target, allowed, &mut guard,
            || owner.is_current(receipt), settle,
        );
        if !owner.is_current(receipt) {
            self.retire_if_obsolete(owner);
            return Err(WriteError::Selection(Error::StaleGeneration));
        }
        if !self.dashboard.is_ready(session) {
            let _ = owner.retired(receipt);
            self.retire_if_obsolete(owner);
        }
        result.map_err(WriteError::Application)
    }
}

impl<D, C, S, P> ReadWorker for Worker<D, C, S, P>
where D: ExactDeadlineDriver, C: FnMut() -> u64, S: ScopedCredentialSource,
    P: AuthenticatedProvider<S::Handle, Channel = ExactDeadlineChannel<D>>,
{
    fn connect(&mut self, owner: &SelectionOwner, revision: u64, generation: u64) -> Result<Status, Error> {
        let selected = exact(&owner.status()?, revision, generation, Phase::Pending)?;
        self.retire_if_obsolete(owner);
        let active = owner.establish_scoped(generation, &mut self.dashboard, &mut self.store, &mut self.provider)?;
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
        let DashboardRead { basic, signal_hdr, active_input, sound_effect, .. } = result?;
        if exact(&owner.status()?, revision, generation, Phase::ProviderVerified)? != selected_id
            || !self.active.as_ref().is_some_and(|active| owner.is_current(active)) {
            return Err(Error::StaleGeneration);
        }
        Ok(ReadSnapshot { revision, generation, selected_id, backlight: basic.backlight,
            volume: basic.volume, volume_max: basic.volume_max, muted: basic.muted, active_input,
            sound_effects: SoundEffects::from_card(&sound_effect),
            signal_hdr: match signal_hdr { Card::Observed(value) => Some(value), _ => None } })
    }

    fn read_picture(&mut self, owner: &SelectionOwner, revision: u64, generation: u64) -> Result<PictureSnapshot, Error> {
        self.retire_if_obsolete(owner);
        let selected_id = exact(&owner.status()?, revision, generation, Phase::ProviderVerified)?;
        let receipt = self.active.as_ref().ok_or(Error::ProviderUnavailable)?;
        if !owner.is_current(receipt) { return Err(Error::StaleGeneration); }
        let session = receipt.session()?;
        let result = self.dashboard.picture_levels(session);
        if !owner.is_current(receipt) {
            self.retire_if_obsolete(owner);
            return Err(Error::StaleGeneration);
        }
        if result.is_err() {
            let _ = owner.retired(receipt);
            self.retire_if_obsolete(owner);
        }
        Ok(PictureSnapshot { revision, generation, selected_id, levels: result.map_err(Error::Dashboard)? })
    }

    fn retire_if_obsolete(&mut self, owner: &SelectionOwner) {
        if self.active.as_ref().is_some_and(|active| !owner.is_current(active)) {
            let _ = self.dashboard.cancel();
            self.active = None;
        }
    }
}

/// Backend-only mailbox. Provider, exact clock and account-local credential
/// objects are created and dropped on the worker, not moved across threads.
/// Dropping the last mailbox stops the worker after any admitted operation.
pub mod thread {
    use super::{Error, PictureSnapshot, ReadSnapshot, ReadWorker, SelectionOwner, Status};
    use std::{io, sync::mpsc, thread};

    type Response<T> = mpsc::SyncSender<Result<T, Error>>;
    enum Request {
        Connect { revision: u64, generation: u64, reply: Response<Status> },
        Read { revision: u64, generation: u64, reply: Response<ReadSnapshot> },
        Picture { revision: u64, generation: u64, reply: Response<PictureSnapshot> },
        Retire,
    }

    #[derive(Clone)]
    pub struct Mailbox(mpsc::SyncSender<Request>);

    impl Mailbox {
        /// The factory may construct a non-Send backend, but must not connect
        /// or load credentials. User selection and connection are explicit calls.
        pub fn spawn<F, W>(owner: SelectionOwner, factory: F) -> io::Result<Self>
        where F: FnOnce() -> io::Result<W> + Send + 'static, W: ReadWorker + 'static,
        {
            let (requests, receiver) = mpsc::sync_channel(4);
            let (ready, started) = mpsc::sync_channel(0);
            thread::Builder::new().name("redmi-agent-worker".into()).spawn(move || {
                let mut worker = match factory() {
                    Ok(worker) => worker,
                    Err(_) => { let _ = ready.send(false); return; }
                };
                if ready.send(true).is_err() { return; }
                while let Ok(request) = receiver.recv() {
                    worker.retire_if_obsolete(&owner);
                    match request {
                        Request::Connect { revision, generation, reply } => {
                            let _ = reply.send(worker.connect(&owner, revision, generation));
                        }
                        Request::Read { revision, generation, reply } => {
                            let _ = reply.send(worker.read(&owner, revision, generation));
                        }
                        Request::Picture { revision, generation, reply } => {
                            let _ = reply.send(worker.read_picture(&owner, revision, generation));
                        }
                        Request::Retire => {}
                    }
                    // Selection/revocation updates the owner before the
                    // notification can be queued. Cover races during an I/O.
                    worker.retire_if_obsolete(&owner);
                }
            })?;
            if started.recv().ok() != Some(true) {
                return Err(io::Error::other("Agent worker unavailable"));
            }
            Ok(Self(requests))
        }

        pub fn connect(&self, revision: u64, generation: u64) -> Result<Status, Error> {
            self.call(|reply| Request::Connect { revision, generation, reply })
        }

        pub fn read(&self, revision: u64, generation: u64) -> Result<ReadSnapshot, Error> {
            self.call(|reply| Request::Read { revision, generation, reply })
        }

        pub fn read_picture(&self, revision: u64, generation: u64) -> Result<PictureSnapshot, Error> {
            self.call(|reply| Request::Picture { revision, generation, reply })
        }

        pub fn notify_retire(&self) {
            // If full, at least one admitted command will check revocation
            // itself before and after touching the backend.
            let _ = self.0.try_send(Request::Retire);
        }

        fn call<T>(&self, request: impl FnOnce(Response<T>) -> Request) -> Result<T, Error> {
            let (reply, read) = mpsc::sync_channel(1);
            self.0.try_send(request(reply)).map_err(|_| Error::ProviderUnavailable)?;
            read.recv().map_err(|_| Error::ProviderUnavailable)?
        }
    }
}
