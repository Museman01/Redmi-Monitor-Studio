//! Account-local GProCopilot credential source contract. The optional Windows
//! Credential Manager backend is separate from legacy stores and peer trust.

use crate::agent_identity::{
    AgentDeviceId, DeviceScope, Endpoint, IdentityError, ProvisionedDevices, ScopedCredentialSource, StoreError,
};
use std::fmt;

#[cfg(all(windows, feature = "windows-agent-credential-manager"))]
pub use credential_manager::{bind_windows_credential_manager, WindowsNamedCredential, WindowsNamedCredentialSource};

#[cfg(any(test, all(windows, feature = "windows-agent-credential-manager")))]
mod credential_manager;

/// A logical GPro Agent key, not a native target name. A backend must map it to
/// exactly one documented, app-owned entry for the current user; it cannot
/// accept arbitrary native names through this interface.
pub struct GProAgentCredentialKey(DeviceScope);

impl GProAgentCredentialKey {
    pub fn scope(&self) -> &DeviceScope {
        &self.0
    }
}

impl fmt::Debug for GProAgentCredentialKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("GProAgentCredentialKey([redacted])")
    }
}

/// Bounded projection of a verified GPro entry. The saved endpoint and ID must
/// come from independently validated stored metadata, not from the lookup key.
/// No serialized format is implied or accepted here.
pub struct GProAgentCredentialRecord<H> {
    scope: DeviceScope,
    handle: H,
}

impl<H> GProAgentCredentialRecord<H> {
    /// Validate shape before accepting the scope. The trusted backend is
    /// responsible for verifying record type, namespace and stored provenance.
    /// Supply only an owned opaque handle, never raw credential bytes.
    pub fn from_verified_entry(
        saved_host: &str,
        saved_port: u16,
        saved_device_id: &str,
        handle: H,
    ) -> Result<Self, StoreError> {
        if saved_host.len() > 254 || saved_device_id.len() != 32 {
            return Err(StoreError::InvalidRecord);
        }
        let endpoint = Endpoint::new(saved_host, saved_port).map_err(|_| StoreError::InvalidRecord)?;
        let device_id = AgentDeviceId::new(saved_device_id).map_err(|_| StoreError::InvalidRecord)?;
        Ok(Self {
            scope: DeviceScope { endpoint, device_id },
            handle,
        })
    }
}

impl<H> fmt::Debug for GProAgentCredentialRecord<H> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("GProAgentCredentialRecord([redacted])")
    }
}

/// Trusted, account-local backend contract. Read only the exact named GPro
/// entry represented by the key, once. Do not enumerate, probe for alternative
/// entries, write, or expose raw native diagnostics. If the native namespace or
/// entry format is unverified, do not attempt a read.
pub trait NamedGProAgentCredentialSource {
    /// Ownership transfers on success; the handle's Drop must release any
    /// native resource if validation or a later scope check rejects it.
    type Handle;

    fn read_gpro_agent_entry(
        &mut self,
        key: &GProAgentCredentialKey,
    ) -> Result<Option<GProAgentCredentialRecord<Self::Handle>>, StoreError>;
}

/// Restricts a source instance to a single trusted local provisioning snapshot.
/// It deliberately does not implement the legacy ID-only store trait:
///
/// ```compile_fail,E0277
/// use redmi_wire_core::agent_identity::KnownDeviceStore;
/// use redmi_wire_core::windows_agent_credential_source::{
///     NamedGProAgentCredentialSource, WindowsAgentCredentialStore,
/// };
///
/// fn legacy_lookup<S: KnownDeviceStore>(_source: &mut S) {}
/// fn no_id_only_lookup<S: NamedGProAgentCredentialSource>(
///     store: &mut WindowsAgentCredentialStore<S>,
/// ) {
///     legacy_lookup(store);
/// }
/// ```
///
/// ```compile_fail,E0061
/// use redmi_wire_core::agent_identity::DeviceScope;
/// use redmi_wire_core::windows_agent_credential_source::{
///     NamedGProAgentCredentialSource, WindowsAgentCredentialStore,
/// };
///
/// fn no_lookup_without_registry<S: NamedGProAgentCredentialSource>(
///     store: &mut WindowsAgentCredentialStore<S>,
///     scope: &DeviceScope,
/// ) {
///     let _ = store.lookup(scope);
/// }
/// ```
pub struct WindowsAgentCredentialStore<S> {
    key: GProAgentCredentialKey,
    source: S,
}

impl<S: NamedGProAgentCredentialSource> WindowsAgentCredentialStore<S> {
    pub fn new(provisioned: DeviceScope, source: S) -> Self {
        Self {
            key: GProAgentCredentialKey(provisioned),
            source,
        }
    }

    /// Admit only the exact explicitly requested endpoint and ID from the
    /// caller's latest authoritative registry. Never read using a stale bound
    /// key, even when the current endpoint uses the same device ID.
    pub fn lookup(
        &mut self,
        current_registry: &ProvisionedDevices,
        requested: &DeviceScope,
    ) -> Result<PendingWindowsAgentCredential<S::Handle>, IdentityError> {
        current_registry.require_scope(requested)?;
        if requested != &self.key.0 {
            return Err(IdentityError::TargetChanged);
        }
        let record = self
            .source
            .read_gpro_agent_entry(&self.key)
            .map_err(|err| match err {
                StoreError::Unavailable => IdentityError::StoreUnavailable,
                StoreError::InvalidRecord => IdentityError::InvalidRecord,
            })?
            .ok_or(IdentityError::MissingRecord)?;
        if record.scope != *requested {
            return Err(IdentityError::InvalidRecord);
        }
        Ok(PendingWindowsAgentCredential(record))
    }
}

impl<S: NamedGProAgentCredentialSource> ScopedCredentialSource for WindowsAgentCredentialStore<S> {
    type Handle = S::Handle;

    fn load_for(
        &mut self, current: &ProvisionedDevices, requested: &DeviceScope,
    ) -> Result<Self::Handle, IdentityError> {
        self.lookup(current, requested)?.release(current, requested)
    }
}

impl<S> fmt::Debug for WindowsAgentCredentialStore<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("WindowsAgentCredentialStore([redacted])")
    }
}

/// A pending Windows source result. Unlike a legacy credential, it cannot
/// release the handle with only an endpoint and ID:
///
/// ```compile_fail,E0599
/// use redmi_wire_core::agent_identity::DeviceScope;
/// use redmi_wire_core::windows_agent_credential_source::PendingWindowsAgentCredential;
///
/// fn no_scope_only_release<H>(pending: PendingWindowsAgentCredential<H>, current: &DeviceScope) {
///     let _ = pending.into_handle_for(current);
/// }
/// ```
///
/// ```compile_fail,E0061
/// use redmi_wire_core::agent_identity::DeviceScope;
/// use redmi_wire_core::windows_agent_credential_source::PendingWindowsAgentCredential;
///
/// fn no_release_without_registry<H>(
///     pending: PendingWindowsAgentCredential<H>,
///     current: &DeviceScope,
/// ) {
///     let _ = pending.release(current);
/// }
/// ```
pub struct PendingWindowsAgentCredential<H>(GProAgentCredentialRecord<H>);

impl<H> PendingWindowsAgentCredential<H> {
    /// Consumes this result and checks the current selection and its membership
    /// in the caller's latest owner-approved registry. No new read occurs.
    /// This does not continuously revoke an already released handle.
    pub fn release(
        self,
        current_registry: &ProvisionedDevices,
        current: &DeviceScope,
    ) -> Result<H, IdentityError> {
        current_registry.require_scope(current)?;
        if self.0.scope != *current {
            return Err(IdentityError::TargetChanged);
        }
        Ok(self.0.handle)
    }
}

impl<H> fmt::Debug for PendingWindowsAgentCredential<H> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PendingWindowsAgentCredential([redacted])")
    }
}
