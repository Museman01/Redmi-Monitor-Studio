//! Explicit non-secret local provisioning metadata. There is no discovery,
//! environment variable fallback, connection, or credential in this format.
use crate::{agent_identity::{AgentDeviceId, DeviceScope, Endpoint}, local_file};
use serde::Deserialize;
use std::{io, net::SocketAddr, path::Path};

const MAX_CERT_BYTES: usize = 8192;
const MAX_CONFIG_BYTES: usize = 18_432;

pub struct Deployment {
    pub scope: DeviceScope,
    pub route: SocketAddr,
    pub tls_name: String,
    pub private_ca_der: Vec<u8>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Record {
    version: u8,
    agent_host: String,
    agent_port: u16,
    device_id: String,
    socket: String,
    tls_name: String,
    private_ca_der_hex: String,
}
fn invalid() -> io::Error { io::Error::new(io::ErrorKind::InvalidInput, "invalid Agent deployment") }

impl Deployment {
    pub fn load_selected(path: &Path) -> io::Result<Self> {
        Self::parse(&local_file::read_regular(path, 1, MAX_CONFIG_BYTES)?)
    }

    pub fn parse(input: &[u8]) -> io::Result<Self> {
        if input.len() > MAX_CONFIG_BYTES { return Err(invalid()); }
        let row: Record = serde_json::from_slice(input).map_err(|_| invalid())?;
        if row.version != 1 || row.agent_host.len() > 253 || row.tls_name.len() > 253 || row.socket.len() > 64 {
            return Err(invalid());
        }
        let scope = DeviceScope {
            endpoint: Endpoint::new(&row.agent_host, row.agent_port).map_err(|_| invalid())?,
            device_id: AgentDeviceId::new(&row.device_id).map_err(|_| invalid())?,
        };
        let route: SocketAddr = row.socket.parse().map_err(|_| invalid())?;
        if route.port() == 0 || route.ip().is_unspecified() || route.ip().is_multicast() {
            return Err(invalid());
        }
        let raw = row.private_ca_der_hex.as_bytes();
        if raw.is_empty() || raw.len() > MAX_CERT_BYTES * 2 || raw.len() % 2 != 0 { return Err(invalid()); }
        let decode = |b: u8| match b {
            b'0'..=b'9' => Some(b - b'0'), b'a'..=b'f' => Some(b - b'a' + 10), _ => None,
        };
        let mut der = Vec::with_capacity(raw.len() / 2);
        for pair in raw.chunks_exact(2) {
            let hi = decode(pair[0]).ok_or_else(invalid)?;
            let lo = decode(pair[1]).ok_or_else(invalid)?;
            der.push(hi << 4 | lo);
        }
        if der.first().copied() != Some(0x30) { return Err(invalid()); }
        let tls_name = Endpoint::new(&row.tls_name, route.port()).map_err(|_| invalid())?.host();
        if tls_name.parse::<std::net::IpAddr>().is_ok() || tls_name != row.tls_name { return Err(invalid()); }
        Ok(Self { scope, route, tls_name, private_ca_der: der })
    }
}
