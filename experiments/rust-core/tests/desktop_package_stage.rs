use redmi_wire_core::offline_update_policy::package::*;
use sha2::{Digest, Sha256};
use std::io::{self, Cursor, Read};

const DATA: &[u8] = b"fixture package, not an installer";

fn metadata() -> ApprovedMetadata {
    ApprovedMetadata {
        exact: PackageIdentity {
            channel: "private-stable".into(),
            release_id: "release-4".into(),
            tag: "v2.10.0".into(),
            version: "2.10".into(),
            asset_id: "asset-11".into(),
            target: WindowsTarget::X86_64,
        },
        byte_len: DATA.len() as u64,
        sha256: Sha256::digest(DATA).into(),
    }
}

fn stager() -> UpdateStager {
    UpdateStager::new("private-stable".into(), "2.9", WindowsTarget::X86_64).unwrap()
}

#[derive(Default)]
struct Source {
    bytes: Vec<u8>,
    calls: Vec<PackageIdentity>,
    fail_read: bool,
}

struct Chunks {
    cursor: Cursor<Vec<u8>>,
    fail: bool,
}

impl Read for Chunks {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.fail {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let limited = out.len().min(3);
        self.cursor.read(&mut out[..limited])
    }
}

impl PackageSource for Source {
    type Input = Chunks;

    fn open_exact(&mut self, exact: &PackageIdentity) -> io::Result<Chunks> {
        self.calls.push(exact.clone());
        Ok(Chunks {
            cursor: Cursor::new(self.bytes.clone()),
            fail: self.fail_read,
        })
    }
}

#[test]
fn stages_exact_metadata_and_hands_verified_bytes_off_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut stager = stager();
    let approval = metadata();
    let exact = approval.exact.clone();
    let pick = stager.select_approved(approval).ok().unwrap();
    let mut source = Source { bytes: DATA.to_vec(), ..Source::default() };
    let first = stager.stage(&pick, &mut source, dir.path()).ok().unwrap();
    assert_eq!(stager.stage(&pick, &mut source, dir.path()).err(), Some(StageError::StageOccupied));
    assert_eq!(source.calls.len(), 1);
    let mut verified = stager.handoff(first).ok().unwrap();
    assert_eq!(verified.identity(), &exact);
    assert_eq!(verified.byte_len(), DATA.len() as u64);
    assert_eq!(source.calls, [exact]);
    let mut bytes = Vec::new();
    verified.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, DATA);
    assert_eq!(stager.stage(&pick, &mut source, dir.path()).err(), Some(StageError::StaleSelection));
    let next = stager.select_approved(metadata()).ok().unwrap();
    assert_eq!(stager.stage(&next, &mut source, dir.path()).err(), Some(StageError::StageOccupied));
    drop(verified);
    drop(stager.stage(&next, &mut source, dir.path()).ok().unwrap());
    drop(stager.stage(&next, &mut source, dir.path()).ok().unwrap());
    assert_eq!(source.calls.len(), 3);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn replaced_same_asset_or_foreign_selection_does_not_authorize_handoff() {
    let dir = tempfile::tempdir().unwrap();
    let mut origin = stager();
    let mut foreign = stager();
    let pick = origin.select_approved(metadata()).ok().unwrap();
    let _foreign_pick = foreign.select_approved(metadata()).ok().unwrap();
    let mut source = Source { bytes: DATA.to_vec(), ..Source::default() };
    let staged = origin.stage(&pick, &mut source, dir.path()).ok().unwrap();
    assert_eq!(foreign.handoff(staged).err(), Some(StageError::StaleSelection));
    let staged = origin.stage(&pick, &mut source, dir.path()).ok().unwrap();
    origin.revoke();
    let new_pick = origin.select_approved(metadata()).ok().unwrap();
    assert_eq!(origin.stage(&new_pick, &mut source, dir.path()).err(), Some(StageError::StageOccupied));
    assert_eq!(origin.handoff(staged).err(), Some(StageError::StaleSelection));
    assert_eq!(origin.stage(&pick, &mut source, dir.path()).err(), Some(StageError::StaleSelection));
    assert_eq!(source.calls.len(), 2);
    drop(origin.stage(&new_pick, &mut source, dir.path()).ok().unwrap());
}

#[test]
fn truncated_oversized_corrupt_and_interrupted_streams_leave_no_package() {
    let dir = tempfile::tempdir().unwrap();
    let mut stager = stager();
    let pick = stager.select_approved(metadata()).ok().unwrap();
    let mut long = DATA.to_vec();
    long.push(b'!');
    let mut corrupt = DATA.to_vec();
    corrupt[0] ^= 1;
    for (bytes, interrupted, error) in [
        (DATA[..DATA.len() - 1].to_vec(), false, StageError::LengthMismatch),
        (long, false, StageError::LengthMismatch),
        (corrupt, false, StageError::DigestMismatch),
        (DATA.to_vec(), true, StageError::Unavailable),
    ] {
        let mut source = Source { bytes, fail_read: interrupted, ..Source::default() };
        assert_eq!(stager.stage(&pick, &mut source, dir.path()).err(), Some(error));
        assert_eq!(source.calls.len(), 1);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}

#[test]
fn fails_closed_on_wrong_channel_platform_invalid_package_and_downgrade() {
    let mut stager = stager();
    for (alter, error) in [
        (0, StageError::WrongChannelOrTarget),
        (1, StageError::WrongChannelOrTarget),
        (2, StageError::InvalidMetadata),
        (3, StageError::InvalidMetadata),
        (4, StageError::NotNewerStable),
        (5, StageError::NotNewerStable),
    ] {
        let mut approval = metadata();
        match alter {
            0 => approval.exact.channel = "other-stable".into(),
            1 => approval.exact.target = WindowsTarget::Arm64,
            2 => approval.byte_len = MAX_PACKAGE_BYTES + 1,
            3 => approval.exact.asset_id = "../outside".into(),
            4 => {
                approval.exact.tag = "v2.8".into();
                approval.exact.version = "2.8".into();
            }
            _ => {
                approval.exact.tag = "v3.0-rc1".into();
                approval.exact.version = "3.0-rc1".into();
            }
        }
        assert_eq!(stager.select_approved(approval).err(), Some(error));
    }
}

#[test]
fn reentrant_source_cannot_fetch_again_while_the_first_stage_owns_quota() {
    struct Reenter<'a> {
        stager: &'a UpdateStager,
        pick: &'a Selection,
        dir: &'a std::path::Path,
    }

    impl PackageSource for Reenter<'_> {
        type Input = Cursor<&'static [u8]>;

        fn open_exact(&mut self, _: &PackageIdentity) -> io::Result<Self::Input> {
            let mut nested = Source { bytes: DATA.to_vec(), ..Source::default() };
            assert_eq!(
                self.stager.stage(self.pick, &mut nested, self.dir).err(),
                Some(StageError::StageOccupied)
            );
            assert!(nested.calls.is_empty());
            Ok(Cursor::new(DATA))
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let mut stager = stager();
    let pick = stager.select_approved(metadata()).ok().unwrap();
    let staged = stager.stage(&pick, &mut Reenter {
        stager: &stager,
        pick: &pick,
        dir: dir.path(),
    }, dir.path()).ok().unwrap();
    drop(staged);
    let mut source = Source { bytes: DATA.to_vec(), ..Source::default() };
    drop(stager.stage(&pick, &mut source, dir.path()).ok().unwrap());
    assert_eq!(source.calls.len(), 1);
}
