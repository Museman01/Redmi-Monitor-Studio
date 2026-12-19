//! Ordered Agent v3 handshake over an independently verified transport.
//! Transport peer authentication belongs to the installed platform connector;
//! this layer uses the existing interoperable client proof and does not treat
//! wire claims as peer attestation or start discovery/reconnection.

#[cfg(feature = "agent-verified-tls")]
pub mod tls;
#[cfg(feature = "agent-verified-tls")]
pub mod deployment;

use crate::{
    agent_client_proof::{authenticate_client, ClientToken, PendingProofChannel, MAX_AUTH_LINE},
    agent_deadline_channel::{ExactDeadlineChannel, ExactDeadlineClock, ExactDeadlineDriver, OperationBudget},
    agent_identity::DeviceScope,
    agent_trusted_session::{Authenticated, AuthenticatedProvider, ProviderError},
};
use std::io;

/// The independently authenticated, owned same-stream result of a transport
/// connector. Never construct this from an address or from Agent hello fields.
pub struct VerifiedOpening<D> {
    pub peer: DeviceScope,
    pub generation: u64,
    pub expires_at_ms: u64,
    pub driver: D,
}

pub trait VerifiedConnector {
    type Driver: ExactDeadlineDriver;

    /// Independently authenticate the exact permitted peer on this same
    /// stream. The connector owns native network/address policy and may not
    /// use the caller's client token. On failure drop partial connections.
    fn open_verified(
        &mut self, selected: &DeviceScope, generation: u64, budget: &OperationBudget<'_>,
    ) -> Result<VerifiedOpening<Self::Driver>, ProviderError>;
}

/// A credential handle can only turn into client-material for its exact
/// selected scope after the independent channel admission check.
pub trait ScopedClientCredential {
    fn release(self, scope: &DeviceScope, generation: u64) -> Result<ClientToken, ProviderError>;
}

pub struct AgentProvider<C> {
    connector: C,
    clock: ExactDeadlineClock,
}

impl<C> AgentProvider<C> {
    pub fn new(connector: C, clock: ExactDeadlineClock) -> Self { Self { connector, clock } }
}

impl<C: VerifiedConnector, H: ScopedClientCredential> AuthenticatedProvider<H> for AgentProvider<C> {
    type Channel = ExactDeadlineChannel<C::Driver>;

    fn establish(
        &mut self, selected: &DeviceScope, generation: u64, handle: H, deadline: u64,
    ) -> Result<Authenticated<Self::Channel>, ProviderError> {
        self.clock.budget(deadline).remaining().map_err(map_io)?;
        let opening = self.connector.open_verified(selected, generation, &self.clock.budget(deadline))?;
        if opening.peer != *selected || opening.generation != generation {
            return Err(ProviderError::AuthenticationFailed);
        }
        let end = deadline.min(opening.expires_at_ms);
        let mut driver = opening.driver;
        let hello = line(&mut driver, &self.clock.budget(end), MAX_AUTH_LINE)?;
        let token = handle.release(selected, generation)?;
        let clock = self.clock.clone();
        authenticate_client(
            Authenticated {
                verified_scope: opening.peer.clone(), verified_generation: generation,
                expires_at_ms: opening.expires_at_ms, verified_hello: hello.clone(),
                channel: Pending { driver, clock: clock.clone(), peer: opening.peer,
                    generation, expiry: opening.expires_at_ms, hello },
            },
            selected, generation, token, deadline, move || clock.sample().unwrap_or(u64::MAX),
        )
    }
}

struct Pending<D> {
    driver: D,
    clock: ExactDeadlineClock,
    peer: DeviceScope,
    generation: u64,
    expiry: u64,
    hello: Vec<u8>,
}

impl<D: ExactDeadlineDriver> PendingProofChannel for Pending<D> {
    type Ready = ExactDeadlineChannel<D>;

    fn exchange(
        mut self, mut frame: &[u8], max_reply: usize, deadline: u64,
    ) -> Result<(Self::Ready, Vec<u8>), ProviderError> {
        let budget = self.clock.budget(deadline.min(self.expiry));
        while !frame.is_empty() {
            budget.remaining().map_err(map_io)?;
            let sent = self.driver.write_before(frame, &budget).map_err(map_io)?;
            if sent == 0 || sent > frame.len() { return Err(ProviderError::Unavailable); }
            frame = &frame[sent..];
        }
        budget.remaining().map_err(map_io)?;
        self.driver.flush_before(&budget).map_err(map_io)?;
        let reply = line(&mut self.driver, &budget, max_reply.min(MAX_AUTH_LINE))?;
        let channel = self.clock.wrap(Authenticated {
            verified_scope: self.peer, verified_generation: self.generation, expires_at_ms: self.expiry,
            verified_hello: self.hello, channel: self.driver,
        }).channel;
        Ok((channel, reply))
    }
}

fn line<D: ExactDeadlineDriver>(
    driver: &mut D, budget: &OperationBudget<'_>, maximum: usize,
) -> Result<Vec<u8>, ProviderError> {
    let mut out = Vec::with_capacity(maximum.min(256));
    let mut byte = [0];
    while out.len() < maximum {
        budget.remaining().map_err(map_io)?;
        if driver.read_before(&mut byte, budget).map_err(map_io)? != 1 {
            return Err(ProviderError::AuthenticationFailed);
        }
        out.push(byte[0]);
        if byte[0] == b'\n' {
            budget.remaining().map_err(map_io)?;
            return Ok(out);
        }
    }
    Err(ProviderError::AuthenticationFailed)
}

fn map_io(error: io::Error) -> ProviderError {
    if error.kind() == io::ErrorKind::TimedOut { ProviderError::Deadline } else { ProviderError::Unavailable }
}
