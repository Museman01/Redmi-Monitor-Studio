//! Explicit, non-executing staging for a Windows desktop package.
//! The owner supplies approved metadata independently of the byte transport.

use super::{Identity, Version};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub const MAX_PACKAGE_BYTES: u64 = 256 * 1024 * 1024;
const BLOCK_BYTES: usize = 32 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsTarget {
    X86_64,
    Arm64,
}

/// IDs are opaque locator keys, not paths or URLs. The source must resolve
/// only the exact key requested; no fallback or latest lookup is authorized.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageIdentity {
    pub channel: String,
    pub release_id: String,
    pub tag: String,
    pub version: String,
    pub asset_id: String,
    pub target: WindowsTarget,
}

/// Host-verified input. Construct this only after an owner-approved metadata
/// adapter verifies release provenance. No wire parser, inferred provenance,
/// publisher authentication or signature verification is provided here.
pub struct ApprovedMetadata {
    pub exact: PackageIdentity,
    pub byte_len: u64,
    pub sha256: [u8; 32],
}

/// Treated as an untrusted byte source. A production implementation must
/// enforce its own timeout, cancellation and endpoint policy. The verifier
/// bounds bytes and calls, not the time spent in a blocking implementation.
pub trait PackageSource {
    type Input: Read;
    fn open_exact(&mut self, exact: &PackageIdentity) -> io::Result<Self::Input>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageError {
    InvalidMetadata,
    WrongChannelOrTarget,
    NotNewerStable,
    StaleSelection,
    StageOccupied,
    Unavailable,
    Storage,
    LengthMismatch,
    DigestMismatch,
}

pub struct Selection(Identity);

struct Active {
    selection: Identity,
    metadata: ApprovedMetadata,
}

struct StageLease(Arc<AtomicBool>);

impl StageLease {
    fn acquire(occupied: &Arc<AtomicBool>) -> Result<Self, StageError> {
        occupied.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .map_err(|_| StageError::StageOccupied)?;
        Ok(Self(Arc::clone(occupied)))
    }
}

impl Drop for StageLease {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

pub struct UpdateStager {
    approved_channel: String,
    installed: Version,
    target: WindowsTarget,
    active: Option<Active>,
    occupied: Arc<AtomicBool>,
}

/// An opaque staging file with no exposed path or writable handle.
pub struct StagedPackage {
    selection: Identity,
    exact: PackageIdentity,
    byte_len: u64,
    file: File,
    // Drop after the file so another stage cannot overlap a live handle.
    lease: StageLease,
}

/// A one-shot, read-only handoff. No relocation, extraction, launch,
/// registry work, or installer entry point exists. Dropping closes the file.
pub struct VerifiedPackage {
    exact: PackageIdentity,
    byte_len: u64,
    file: File,
    // Drop after the file.
    _lease: StageLease,
}

impl VerifiedPackage {
    pub fn identity(&self) -> &PackageIdentity {
        &self.exact
    }

    pub fn byte_len(&self) -> u64 {
        self.byte_len
    }
}

impl Read for VerifiedPackage {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        self.file.read(output)
    }
}

fn token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value.as_bytes()[0].is_ascii_alphanumeric()
        && value.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

impl UpdateStager {
    pub fn new(channel: String, installed: &str, target: WindowsTarget) -> Result<Self, StageError> {
        if !token(&channel) {
            return Err(StageError::InvalidMetadata);
        }
        Ok(Self {
            approved_channel: channel,
            installed: Version::parse(installed).ok_or(StageError::InvalidMetadata)?,
            target,
            active: None,
            occupied: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Called by the trusted owner after explicit selection, not by an
    /// automatic scheduler. Every re-selection retires any preceding grant.
    pub fn select_approved(&mut self, metadata: ApprovedMetadata) -> Result<Selection, StageError> {
        self.revoke();
        let exact = &metadata.exact;
        if exact.channel != self.approved_channel || exact.target != self.target {
            return Err(StageError::WrongChannelOrTarget);
        }
        if !token(&exact.release_id) || !token(&exact.asset_id) || !token(&exact.tag)
            || metadata.byte_len == 0 || metadata.byte_len > MAX_PACKAGE_BYTES
        {
            return Err(StageError::InvalidMetadata);
        }
        let version = Version::parse(&exact.version).ok_or(StageError::InvalidMetadata)?;
        let tag = Version::parse(&exact.tag).ok_or(StageError::InvalidMetadata)?;
        if tag != version {
            return Err(StageError::InvalidMetadata);
        }
        if version.is_prerelease() || version <= self.installed {
            return Err(StageError::NotNewerStable);
        }
        let selection = Identity::new();
        self.active = Some(Active { selection: selection.clone(), metadata });
        Ok(Selection(selection))
    }

    /// Revocation invalidates the grant, not an existing file lease.
    /// Only dropping that staged or handed-off file frees staging capacity.
    pub fn revoke(&mut self) {
        self.active = None;
    }

    /// The owner supplies a private local staging directory. The backing
    /// file is opened before fetching and never reopened by name.
    pub fn stage<S: PackageSource>(
        &self,
        selection: &Selection,
        source: &mut S,
        private_staging_dir: &Path,
    ) -> Result<StagedPackage, StageError> {
        let active = self.active.as_ref().filter(|active| active.selection == selection.0)
            .ok_or(StageError::StaleSelection)?;
        let metadata = &active.metadata;
        // Claim the only slot before local storage or any user-supplied
        // operations; a reentrant valid stage must not open another source.
        let lease = StageLease::acquire(&self.occupied)?;
        let mut file = tempfile::tempfile_in(private_staging_dir).map_err(|_| StageError::Storage)?;
        let mut input = source.open_exact(&metadata.exact).map_err(|_| StageError::Unavailable)?;
        let mut remaining = metadata.byte_len;
        let mut hash = Sha256::new();
        let mut block = [0; BLOCK_BYTES];
        while remaining > 0 {
            let capacity = remaining.min(BLOCK_BYTES as u64) as usize;
            let read = input.read(&mut block[..capacity]).map_err(|_| StageError::Unavailable)?;
            if read == 0 || read > capacity {
                return Err(StageError::LengthMismatch);
            }
            hash.update(&block[..read]);
            file.write_all(&block[..read]).map_err(|_| StageError::Storage)?;
            remaining -= read as u64;
        }
        if input.read(&mut block[..1]).map_err(|_| StageError::Unavailable)? != 0 {
            return Err(StageError::LengthMismatch);
        }
        let observed: [u8; 32] = hash.finalize().into();
        if observed != metadata.sha256 {
            return Err(StageError::DigestMismatch);
        }
        file.seek(SeekFrom::Start(0)).map_err(|_| StageError::Storage)?;
        Ok(StagedPackage {
            selection: active.selection.clone(),
            exact: metadata.exact.clone(),
            byte_len: metadata.byte_len,
            file,
            lease,
        })
    }

    /// Only the active grant can hand off the staged bytes, even across
    /// equivalent versions, newer selections for the same asset, or owners.
    pub fn handoff(&mut self, staged: StagedPackage) -> Result<VerifiedPackage, StageError> {
        if !self.active.as_ref().is_some_and(|active| {
            active.selection == staged.selection && active.metadata.exact == staged.exact
        }) {
            return Err(StageError::StaleSelection);
        }
        self.revoke();
        Ok(VerifiedPackage { exact: staged.exact, byte_len: staged.byte_len, file: staged.file, _lease: staged.lease })
    }
}
