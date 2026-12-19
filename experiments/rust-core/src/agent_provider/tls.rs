//! Explicitly provisioned TLS transport for an Agent endpoint or dedicated
//! relay. The backend owner must supply a route that is configured out of
//! band to serve exactly one scoped Agent. No fallback and no platform roots.
use super::{VerifiedConnector, VerifiedOpening};
use crate::{
    agent_deadline_channel::{ExactDeadlineClock, ExactDeadlineDriver, OperationBudget},
    agent_identity::DeviceScope,
    agent_trusted_session::ProviderError,
};
use rustls::{
    pki_types::{CertificateDer, ServerName},
    ClientConfig, ClientConnection, RootCertStore, StreamOwned,
};
use std::{io::{self, Read, Write}, net::{SocketAddr, TcpStream}, sync::Arc};

const MAX_CERT_BYTES: usize = 8192;
const MAX_SESSION_MS: u64 = 30 * 60 * 1000;

/// Configured only by the trusted local deployment owner; UI and discovery
/// do not configure routes or trust roots. Provision a dedicated private CA
/// and a DNS identity for the expected relay; do not accept its CA from the
/// wire or use a general shared CA. The relay must exclusively front the
/// intended device over a separately trusted downstream route.
pub struct Connector {
    scope: DeviceScope,
    route: SocketAddr,
    expected_name: ServerName<'static>,
    config: Arc<ClientConfig>,
}

impl Connector {
    pub fn new(scope: DeviceScope, route: SocketAddr, expected_name: String, root_der: Vec<u8>) -> Result<Self, ProviderError> {
        let bad = ProviderError::AuthenticationFailed;
        if route.port() == 0 || route.ip().is_unspecified() || route.ip().is_multicast()
            || root_der.is_empty() || root_der.len() > MAX_CERT_BYTES { return Err(bad); }
        let name = ServerName::try_from(expected_name).map_err(|_| bad)?;
        if !matches!(name, ServerName::DnsName(_)) { return Err(bad); }
        let mut roots = RootCertStore::empty();
        roots.add(CertificateDer::from(root_der)).map_err(|_| bad)?;
        let config = ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions().map_err(|_| bad)?
            .with_root_certificates(roots).with_no_client_auth();
        Ok(Self { scope, route, expected_name: name, config: Arc::new(config) })
    }
}

impl VerifiedConnector for Connector {
    type Driver = Driver;

    fn open_verified(
        &mut self, selected: &DeviceScope, generation: u64, budget: &OperationBudget<'_>,
    ) -> Result<VerifiedOpening<Driver>, ProviderError> {
        if *selected != self.scope || generation == 0 { return Err(ProviderError::AuthenticationFailed); }
        let socket = TcpStream::connect_timeout(&self.route, budget.remaining().map_err(super::map_io)?)
            .map_err(super::map_io)?;
        let conn = ClientConnection::new(self.config.clone(), self.expected_name.clone())
            .map_err(|_| ProviderError::AuthenticationFailed)?;
        let mut stream = StreamOwned::new(conn, DeadlineSocket {
            socket, clock: budget.clock().clone(), deadline: budget.deadline_ms(),
        });
        // Run the library's verified handshake before creating any Agent
        // hello/proof phase. No supplied Agent packet can alter this check.
        while stream.conn.is_handshaking() {
            budget.remaining().map_err(super::map_io)?;
            stream.conn.complete_io(&mut stream.sock).map_err(|err| {
                if err.kind() == io::ErrorKind::InvalidData { ProviderError::AuthenticationFailed }
                else { super::map_io(err) }
            })?;
        }
        budget.remaining().map_err(super::map_io)?;
        let expiry = budget.clock().sample().and_then(|now| now.checked_add(MAX_SESSION_MS))
            .ok_or(ProviderError::Deadline)?;
        Ok(VerifiedOpening {
            peer: self.scope.clone(), generation, expires_at_ms: expiry, driver: Driver(stream),
        })
    }
}

struct DeadlineSocket {
    socket: TcpStream,
    clock: ExactDeadlineClock,
    deadline: u64,
}

impl DeadlineSocket {
    fn arm(&self) -> io::Result<std::time::Duration> { self.clock.budget(self.deadline).remaining() }
}

impl Read for DeadlineSocket {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        self.socket.set_read_timeout(Some(self.arm()?))?;
        let result = self.socket.read(out);
        self.arm()?;
        result
    }
}

impl Write for DeadlineSocket {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        self.socket.set_write_timeout(Some(self.arm()?))?;
        let result = self.socket.write(input);
        self.arm()?;
        result
    }

    fn flush(&mut self) -> io::Result<()> {
        self.socket.set_write_timeout(Some(self.arm()?))?;
        let result = self.socket.flush();
        self.arm()?;
        result
    }
}

/// A TLS stream, not a writable fixture. Qualifying monitor writes requires
/// a separate driver and an explicit local policy, never this connector.
pub struct Driver(StreamOwned<ClientConnection, DeadlineSocket>);

impl Driver {
    fn use_budget<T>(
        &mut self, budget: &OperationBudget<'_>,
        operation: impl FnOnce(&mut StreamOwned<ClientConnection, DeadlineSocket>) -> io::Result<T>,
    ) -> io::Result<T> {
        budget.remaining()?;
        // The socket holds the clock of the TLS opening. Both checks apply
        // the same absolute deadline to every socket I/O inside rustls.
        if !budget.clock().same_instance(&self.0.sock.clock) {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        }
        self.0.sock.deadline = budget.deadline_ms();
        let result = operation(&mut self.0);
        budget.remaining()?;
        result
    }
}

impl ExactDeadlineDriver for Driver {
    fn read_before(&mut self, out: &mut [u8], budget: &OperationBudget<'_>) -> io::Result<usize> {
        self.use_budget(budget, |tls| tls.read(out))
    }

    fn write_before(&mut self, input: &[u8], budget: &OperationBudget<'_>) -> io::Result<usize> {
        self.use_budget(budget, |tls| tls.write(input))
    }

    fn flush_before(&mut self, budget: &OperationBudget<'_>) -> io::Result<()> {
        self.use_budget(budget, Write::flush)
    }
}
