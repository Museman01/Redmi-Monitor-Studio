use super::{GProAgentCredentialKey, GProAgentCredentialRecord};
use crate::agent_identity::{Endpoint, StoreError};

const NS: &str = "org.museman.redmimonitorstudio/GProAgent/v1";
const MAGIC: &[u8; 8] = b"RMSGPRO1";
const HEADER_LEN: usize = 45;
const MAX_HOST_LEN: usize = 253;
const MAX_PAYLOAD_LEN: usize = 512;
const MAX_RECORD_LEN: usize = HEADER_LEN + MAX_HOST_LEN + MAX_PAYLOAD_LEN;

fn target_name(key: &GProAgentCredentialKey) -> Vec<u16> {
    let scope = key.scope();
    format!(
        "{NS}/{}/{}/{}",
        scope.device_id.as_str(),
        scope.endpoint.port(),
        scope.endpoint.host()
    )
    .encode_utf16()
    .chain([0])
    .collect()
}

fn metadata<'a>(
    key: &GProAgentCredentialKey,
    blob: &'a [u8],
) -> Result<(&'a str, u16, &'a str), StoreError> {
    let invalid = StoreError::InvalidRecord;
    if !(HEADER_LEN..=MAX_RECORD_LEN).contains(&blob.len()) || &blob[..8] != MAGIC {
        return Err(invalid);
    }
    let host_len = usize::from(blob[8]);
    let port = u16::from_be_bytes([blob[9], blob[10]]);
    let id = std::str::from_utf8(&blob[11..43]).map_err(|_| invalid)?;
    let payload_len = usize::from(u16::from_be_bytes([blob[43], blob[44]]));
    if !(1..=MAX_HOST_LEN).contains(&host_len)
        || !(1..=MAX_PAYLOAD_LEN).contains(&payload_len)
        || blob.len() != HEADER_LEN + host_len + payload_len
    {
        return Err(invalid);
    }
    let host =
        std::str::from_utf8(&blob[HEADER_LEN..HEADER_LEN + host_len]).map_err(|_| invalid)?;
    let endpoint = Endpoint::new(host, port).map_err(|_| invalid)?;
    let scope = key.scope();
    // Compare canonical, independently stored bytes as well as the typed endpoint.
    // Canonicalization never turns a different record into a valid lookup result.
    if endpoint.host() != host || endpoint != scope.endpoint || id != scope.device_id.as_str() {
        return Err(invalid);
    }
    Ok((host, port, id))
}

#[cfg(test)]
fn decode<H>(
    key: &GProAgentCredentialKey,
    bytes: &[u8],
    retain: impl FnOnce() -> H,
) -> Result<GProAgentCredentialRecord<H>, StoreError> {
    let (host, port, id) = metadata(key, bytes)?;
    GProAgentCredentialRecord::from_verified_entry(host, port, id, retain())
}

#[cfg(all(windows, feature = "windows-agent-credential-manager"))]
mod native {
    use super::{metadata, target_name, GProAgentCredentialKey, GProAgentCredentialRecord, MAX_RECORD_LEN};
    use crate::agent_identity::{DeviceScope, StoreError};
    use crate::windows_agent_credential_source::{
        NamedGProAgentCredentialSource, WindowsAgentCredentialStore,
    };
    use std::{fmt, ptr::NonNull};
    use windows_sys::Win32::{
        Foundation::{GetLastError, ERROR_NOT_FOUND},
        Security::Credentials::{
            CredFree, CredReadW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
        },
    };

    /// An opaque native allocation scoped to the current owner thread. Its
    /// contents do not implement formatting, serialization, or byte access.
    pub struct WindowsNamedCredential {
        raw: NonNull<CREDENTIALW>,
        #[cfg(feature = "agent-client-proof")]
        scope: DeviceScope,
    }

    #[cfg(feature = "agent-client-proof")]
    impl crate::agent_provider::ScopedClientCredential for WindowsNamedCredential {
        fn release(
            self, scope: &DeviceScope, generation: u64,
        ) -> Result<crate::agent_client_proof::ClientToken, crate::agent_trusted_session::ProviderError> {
            use crate::agent_trusted_session::ProviderError;
            let denied = ProviderError::AuthenticationFailed;
            if self.scope != *scope || generation == 0 { return Err(denied); }
            // SAFETY: this owned CredReadW row and its blob remain allocated.
            // Its shape and routing metadata were checked before it left the store.
            let row = unsafe { self.raw.as_ref() };
            let size = row.CredentialBlobSize as usize;
            if row.CredentialBlob.is_null() || size > MAX_RECORD_LEN { return Err(denied); }
            // SAFETY: the row owns the blob until the consuming handle drops.
            let blob = unsafe { std::slice::from_raw_parts(row.CredentialBlob, size) };
            let host_size = usize::from(*blob.get(8).ok_or(denied)?);
            let payload = blob.get(super::HEADER_LEN + host_size..).ok_or(denied)?;
            let key: [u8; 32] = payload.strip_prefix(b"AGV3KEY1").ok_or(denied)?
                .try_into().map_err(|_| denied)?;
            Ok(crate::agent_client_proof::ClientToken::from_owned_bytes(scope.clone(), generation, key))
        }
    }

    impl fmt::Debug for WindowsNamedCredential {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("WindowsNamedCredential([redacted])")
        }
    }

    impl Drop for WindowsNamedCredential {
        fn drop(&mut self) {
            // SAFETY: exactly one successful CredReadW transferred ownership.
            unsafe { CredFree(self.raw.as_ptr().cast()) }
        }
    }

    /// Only constructible through the scope-bound store; no arbitrary name,
    /// native record search, migration or write API is offered.
    pub struct WindowsNamedCredentialSource {
        _private: (),
    }

    /// Construct an opt-in reader without performing I/O. The caller must use
    /// the intended interactive user's logon token (no impersonation), and its
    /// latest owner-provisioned registry at lookup and release.
    pub fn bind_windows_credential_manager(
        scope: DeviceScope,
    ) -> WindowsAgentCredentialStore<WindowsNamedCredentialSource> {
        WindowsAgentCredentialStore::new(scope, WindowsNamedCredentialSource { _private: () })
    }

    impl NamedGProAgentCredentialSource for WindowsNamedCredentialSource {
        type Handle = WindowsNamedCredential;

        fn read_gpro_agent_entry(
            &mut self,
            key: &GProAgentCredentialKey,
        ) -> Result<Option<GProAgentCredentialRecord<Self::Handle>>, StoreError> {
            let target = target_name(key);
            let mut raw = std::ptr::null_mut();
            // SAFETY: target is NUL-terminated; raw is a valid out-parameter.
            // On failure Windows transfers no allocation.
            if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut raw) } == 0 {
                // SAFETY: last-error is collected immediately on the same thread.
                return match unsafe { GetLastError() } {
                    ERROR_NOT_FOUND => Ok(None),
                    _ => Err(StoreError::Unavailable),
                };
            }
            let owner = WindowsNamedCredential {
                raw: NonNull::new(raw).ok_or(StoreError::InvalidRecord)?,
                #[cfg(feature = "agent-client-proof")]
                scope: key.scope().clone(),
            };
            let invalid = StoreError::InvalidRecord;
            // SAFETY: the owner retains the successful CredReadW allocation.
            let row = unsafe { owner.raw.as_ref() };
            if row.Type != CRED_TYPE_GENERIC
                || row.Persist != CRED_PERSIST_LOCAL_MACHINE
                || row.Flags != 0
                || row.AttributeCount != 0
                || row.TargetName.is_null()
                || row.CredentialBlob.is_null()
            {
                return Err(invalid);
            }
            // TargetName is a native NUL-terminated string. A mismatch or an
            // early terminator returns before the next read, with a fixed cap.
            for (index, expected) in target.into_iter().enumerate() {
                // SAFETY: prior matching nonzero units guarantee this read is
                // inside the documented string, including its terminator.
                if unsafe { *row.TargetName.add(index) } != expected {
                    return Err(invalid);
                }
            }
            let len = row.CredentialBlobSize as usize;
            if len == 0 || len > MAX_RECORD_LEN {
                return Err(invalid);
            }
            // Keep the native allocation separate from the borrow during
            // validation. Only validated routing metadata is copied.
            let (host, port, id) = {
                // SAFETY: CredReadW owns the non-null byte buffer of its
                // declared length until the outer owner is dropped.
                let blob = unsafe { std::slice::from_raw_parts(row.CredentialBlob, len) };
                metadata(key, blob)?
            };
            let record = GProAgentCredentialRecord::from_verified_entry(host, port, id, ())?;
            Ok(Some(GProAgentCredentialRecord { scope: record.scope, handle: owner }))
        }
    }
}

#[cfg(all(windows, feature = "windows-agent-credential-manager"))]
pub use native::{bind_windows_credential_manager, WindowsNamedCredential, WindowsNamedCredentialSource};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_identity::{AgentDeviceId, DeviceScope, IdentityError, ProvisionedDevices};
    use crate::windows_agent_credential_source::{NamedGProAgentCredentialSource, WindowsAgentCredentialStore};
    use std::{cell::Cell, rc::Rc};

    const ID: &str = "0123456789abcdef0123456789abcdef";
    const OTHER: &str = "fedcba9876543210fedcba9876543210";

    fn scope(host: &str, port: u16, id: &str) -> DeviceScope {
        DeviceScope {
            endpoint: Endpoint::new(host, port).unwrap(),
            device_id: AgentDeviceId::new(id).unwrap(),
        }
    }

    fn record(host: &[u8], port: u16, id: &str, payload: &[u8]) -> Vec<u8> {
        let mut bytes = MAGIC.to_vec();
        bytes.push(host.len().try_into().unwrap());
        bytes.extend(port.to_be_bytes());
        bytes.extend(id.as_bytes());
        bytes.extend(u16::try_from(payload.len()).unwrap().to_be_bytes());
        bytes.extend(host);
        bytes.extend(payload);
        bytes
    }

    struct Fixture {
        bytes: Vec<u8>,
        names: Rc<std::cell::RefCell<Vec<Vec<u16>>>>,
        drops: Rc<Cell<u8>>,
    }

    #[derive(Debug)]
    struct FixtureHandle(Rc<Cell<u8>>);

    impl Drop for FixtureHandle {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    impl NamedGProAgentCredentialSource for Fixture {
        type Handle = FixtureHandle;

        fn read_gpro_agent_entry(
            &mut self,
            key: &GProAgentCredentialKey,
        ) -> Result<Option<GProAgentCredentialRecord<Self::Handle>>, StoreError> {
            self.names.borrow_mut().push(target_name(key));
            let handle = FixtureHandle(self.drops.clone());
            decode(key, &self.bytes, || handle).map(Some)
        }
    }

    fn fixture(
        scoped: &DeviceScope,
        bytes: Vec<u8>,
    ) -> (
        WindowsAgentCredentialStore<Fixture>,
        Rc<std::cell::RefCell<Vec<Vec<u16>>>>,
        Rc<Cell<u8>>,
    ) {
        let names = Rc::new(std::cell::RefCell::new(Vec::new()));
        let drops = Rc::new(Cell::new(0));
        (
            WindowsAgentCredentialStore::new(
                scoped.clone(),
                Fixture { bytes, names: names.clone(), drops: drops.clone() },
            ),
            names,
            drops,
        )
    }

    #[test]
    fn exact_key_for_canonical_dns_and_ipv6_has_one_terminal_nul() {
        let lookup = scope("TV.Example.", 45800, ID);
        let registry = ProvisionedDevices::new([lookup.clone()]).unwrap();
        let (mut reader, names, drops) =
            fixture(&lookup, record(b"tv.example", 45800, ID, &[0, 4, 8]));
        let pending = reader.lookup(&registry, &lookup).unwrap();
        assert_eq!(names.borrow().as_slice(), &[
            format!("{NS}/{ID}/45800/tv.example\0").encode_utf16().collect::<Vec<_>>()
        ]);
        assert_eq!(drops.get(), 0);
        drop(pending.release(&registry, &lookup).unwrap());
        assert_eq!(drops.get(), 1);

        let ipv6 = scope("2001:db8:0:0::1", 45800, ID);
        let key = GProAgentCredentialKey(ipv6);
        assert_eq!(String::from_utf16(&target_name(&key)).unwrap(),
            format!("{NS}/{ID}/45800/2001:db8::1\0"));
    }

    #[test]
    fn malformed_or_cross_bound_records_drop_the_handle_without_release() {
        let lookup = scope("tv.example", 45800, ID);
        let registry = ProvisionedDevices::new([lookup.clone()]).unwrap();
        let plain = record(b"tv.example", 45800, ID, &[5]);
        let mut wrong_magic = plain.clone();
        wrong_magic[7] = b'2';
        let mut trailing = plain.clone();
        trailing.push(5);
        for bytes in [
            wrong_magic, trailing, plain[..HEADER_LEN].to_vec(),
            record(&[0xff], 45800, ID, &[5]),
            record(b"TV.Example", 45800, ID, &[5]),
            record(b"tv.example.", 45800, ID, &[5]),
            record(b"tv.example", 0, ID, &[5]),
            record(b"tv.example", 45801, ID, &[5]),
            record(b"tv.example", 45800, OTHER, &[5]),
            record(b"other.example", 45800, ID, &[5]),
            record(b"tv.example", 45800, ID, &[]),
            record(b"tv.example", 45800, ID, &[5; MAX_PAYLOAD_LEN + 1]),
        ] {
            let (mut reader, names, drops) = fixture(&lookup, bytes);
            assert_eq!(reader.lookup(&registry, &lookup).unwrap_err(), IdentityError::InvalidRecord);
            assert_eq!(names.borrow().len(), 1);
            assert_eq!(drops.get(), 1);
        }
    }

    #[test]
    fn stale_registry_blocks_native_query_and_release_at_distinct_boundaries() {
        let original = scope("tv.example", 45800, ID);
        let replacement = scope("new.example", 45800, ID);
        let before = ProvisionedDevices::new([original.clone()]).unwrap();
        let after = ProvisionedDevices::new([replacement]).unwrap();
        let (mut reader, names, drops) = fixture(&original, record(b"tv.example", 45800, ID, &[1]));
        assert!(reader.lookup(&after, &original).is_err());
        assert!(names.borrow().is_empty());
        let pending = reader.lookup(&before, &original).unwrap();
        assert!(pending.release(&after, &original).is_err());
        assert_eq!(names.borrow().len(), 1);
        assert_eq!(drops.get(), 1);
    }
}
