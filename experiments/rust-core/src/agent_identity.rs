//! Offline Agent routing identity and read-only credential lookup. This is not
//! authentication: neither a provisioned scope nor a store handle proves anything about
//! a live peer. Do not use model/EDID metadata or a peer hello to provision this registry.
//!
//! Based on Python's exact endpoint + device pairing checks (46e0193), with
//! per-device lookup checked against GProCopilot v1.0.6 (6786a876f9ee5fbd31fbb037bb026ab93da6ca9d,
//! copyright (c) 2026 silenceLee, MIT; see third_party/gprocopilot/LICENSE).
//! No network, filesystem, platform vault, or credential material is handled here.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::net::IpAddr;
use std::num::NonZeroU16;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Endpoint {
    host: Host,
    port: NonZeroU16,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
enum Host {
    Ip(IpAddr),
    Dns(String),
}

impl Endpoint {
    /// Accepts a bare host and separate port. Canonical DNS names are lower case
    /// without the root dot; IP literals are compared as addresses, not strings.
    /// Brackets, zones, whitespace, URLs and alternate numeric host syntax are rejected.
    /// This parses names only; allowlist membership is not a DNS or LAN trust check.
    pub fn new(host: &str, port: u16) -> Result<Self, IdentityError> {
        let port = NonZeroU16::new(port).ok_or(IdentityError::InvalidEndpoint)?;
        let host = if let Ok(ip) = host.parse::<IpAddr>() {
            Host::Ip(ip)
        } else {
            let dns = host.strip_suffix('.').unwrap_or(host);
            if dns.len() > 253
                || !dns.split('.').all(valid_label)
                || dns.split('.').all(numeric_label)
            {
                return Err(IdentityError::InvalidEndpoint);
            }
            Host::Dns(dns.to_ascii_lowercase())
        };
        Ok(Self { host, port })
    }

    pub fn host(&self) -> String {
        match &self.host {
            Host::Ip(ip) => ip.to_string(),
            Host::Dns(dns) => dns.clone(),
        }
    }

    pub fn port(&self) -> u16 {
        self.port.get()
    }
}

fn valid_label(label: &str) -> bool {
    (1..=63).contains(&label.len())
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn numeric_label(label: &str) -> bool {
    label.bytes().all(|b| b.is_ascii_digit())
        || label
            .strip_prefix("0x")
            .or_else(|| label.strip_prefix("0X"))
            .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_hexdigit()))
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct AgentDeviceId(String);

impl AgentDeviceId {
    pub fn new(id: &str) -> Result<Self, IdentityError> {
        if id.len() != 32 || !id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return Err(IdentityError::InvalidDeviceId);
        }
        Ok(Self(id.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeviceScope {
    pub endpoint: Endpoint,
    pub device_id: AgentDeviceId,
}

/// Failure categories only. No raw input, record, or store diagnostic is retained.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IdentityError {
    InvalidEndpoint,
    InvalidDeviceId,
    AmbiguousProvisioning,
    OutsideProvisionedScope,
    MissingRecord,
    InvalidRecord,
    StoreUnavailable,
    TargetChanged,
}

impl fmt::Display for IdentityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidEndpoint => "invalid Agent endpoint",
            Self::InvalidDeviceId => "invalid Agent device ID",
            Self::AmbiguousProvisioning => "ambiguous provisioned Agent scope",
            Self::OutsideProvisionedScope => "Agent target is outside the provisioned scope",
            Self::MissingRecord => "saved Agent credential record is missing",
            Self::InvalidRecord => "saved Agent credential record is invalid",
            Self::StoreUnavailable => "Agent credential store is unavailable",
            Self::TargetChanged => "Agent target changed after credential lookup",
        })
    }
}

impl std::error::Error for IdentityError {}

/// Trusted local allowlist snapshot, not a persisted selection or an authenticated session.
/// Provisioning and refresh are the caller's responsibility. Rebuild and look up again
/// on selection/configuration changes; there is no fallback to another ID or endpoint.
pub struct ProvisionedDevices(HashMap<AgentDeviceId, Endpoint>);

impl ProvisionedDevices {
    pub fn new(scopes: impl IntoIterator<Item = DeviceScope>) -> Result<Self, IdentityError> {
        let mut devices = HashMap::new();
        let mut endpoints = HashSet::new();
        for DeviceScope { endpoint, device_id } in scopes {
            if !endpoints.insert(endpoint.clone()) || devices.insert(device_id, endpoint).is_some() {
                return Err(IdentityError::AmbiguousProvisioning);
            }
        }
        Ok(Self(devices))
    }

    pub fn lookup<S: KnownDeviceStore>(
        &self,
        store: &mut S,
        requested: &DeviceScope,
    ) -> Result<ScopedCredential<S::Handle>, IdentityError> {
        self.require_scope(requested)?;
        let record = store
            .load(&requested.device_id)
            .map_err(|err| match err {
                StoreError::Unavailable => IdentityError::StoreUnavailable,
                StoreError::InvalidRecord => IdentityError::InvalidRecord,
            })?
            .ok_or(IdentityError::MissingRecord)?;
        if record.scope != *requested {
            return Err(IdentityError::InvalidRecord);
        }
        Ok(ScopedCredential(record))
    }

    pub(crate) fn require_scope(&self, scope: &DeviceScope) -> Result<(), IdentityError> {
        if self.0.get(&scope.device_id) != Some(&scope.endpoint) {
            return Err(IdentityError::OutsideProvisionedScope);
        }
        Ok(())
    }
}

/// Implementations must be supplied by a trusted adapter in a caller-appropriate local
/// account namespace. Load exactly the requested key; validate the saved record and
/// supply its scope from the record, never by echoing the request. Report no raw errors.
/// Handles should be opaque backend capabilities, not token bytes or strings.
pub trait KnownDeviceStore {
    type Handle;
    fn load(
        &mut self,
        device_id: &AgentDeviceId,
    ) -> Result<Option<SavedCredential<Self::Handle>>, StoreError>;
}

/// Backend-only credential admission for a complete owner-provisioned target.
/// Unlike KnownDeviceStore, implementations cannot be used by an ID-only lookup.
pub trait ScopedCredentialSource {
    type Handle;

    fn load_for(
        &mut self, current: &ProvisionedDevices, requested: &DeviceScope,
    ) -> Result<Self::Handle, IdentityError>;
}

/// Compatibility adapter for existing stores that already return saved scope
/// independently of their ID lookup. It cannot downgrade a scoped-only store.
pub struct LegacyCredentialSource<S>(pub S);

impl<S: KnownDeviceStore> ScopedCredentialSource for LegacyCredentialSource<S> {
    type Handle = S::Handle;

    fn load_for(&mut self, current: &ProvisionedDevices, requested: &DeviceScope) -> Result<Self::Handle, IdentityError> {
        current.lookup(&mut self.0, requested)?.into_handle_for(requested)
    }
}

impl<S: KnownDeviceStore> KnownDeviceStore for &mut S {
    type Handle = S::Handle;

    fn load(&mut self, id: &AgentDeviceId) -> Result<Option<SavedCredential<Self::Handle>>, StoreError> {
        (**self).load(id)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StoreError {
    Unavailable,
    InvalidRecord,
}

/// Store output carrying an opaque adapter handle and its saved scope. Neither
/// field is emitted by Debug, even when the handle type implements Debug.
pub struct SavedCredential<H> {
    scope: DeviceScope,
    handle: H,
}

impl<H> SavedCredential<H> {
    pub fn from_store(scope: DeviceScope, handle: H) -> Self {
        Self { scope, handle }
    }
}

impl<H> fmt::Debug for SavedCredential<H> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SavedCredential([redacted])")
    }
}

/// An allowlist-checked credential handle. Not a session and not proof of a live peer.
pub struct ScopedCredential<H>(SavedCredential<H>);

impl<H> ScopedCredential<H> {
    /// Consumes the wrapper and checks the caller's current scope before releasing
    /// its handle. Use immediately; this check does not track configuration revisions
    /// or connection lifetime, or protect callers who retain a stale current scope.
    pub fn into_handle_for(self, current: &DeviceScope) -> Result<H, IdentityError> {
        if self.0.scope != *current {
            return Err(IdentityError::TargetChanged);
        }
        Ok(self.0.handle)
    }
}

impl<H> fmt::Debug for ScopedCredential<H> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ScopedCredential([redacted])")
    }
}
