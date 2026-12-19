//! Offline pin comparison for already-read Agent APK bytes.
//! The embedded pin comes from the Python verifier at 48e71b5.
//! This does not open files, check file stability, parse APKs, verify Android
//! signing certificates, or authorize installation.

use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

pub const PINNED_REPOSITORY: &str = "silence1422/GProCopilotAgent";
pub const PINNED_TAG: &str = "v2.0";
pub const PINNED_VERSION_CODE: u32 = 12;
pub const PINNED_SIZE_BYTES: usize = 65_963;
pub const PINNED_SHA256: [u8; 32] = [
    0x2c, 0xbb, 0x95, 0x83, 0x20, 0x7e, 0x5d, 0x4b,
    0xeb, 0x15, 0x92, 0x32, 0x2f, 0xa4, 0x2d, 0x1a,
    0x5a, 0xe0, 0x97, 0xc7, 0x11, 0x76, 0x9a, 0x84,
    0x7c, 0xf4, 0xed, 0x05, 0xf5, 0x8d, 0x3d, 0xcc,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifyError {
    SizeMismatch,
    Sha256Mismatch,
}

/// Check exact size and SHA-256 against the embedded Agent release pin.
///
/// Supply a stable byte snapshot. A wrong length is rejected before hashing;
/// this function never hashes more than `PINNED_SIZE_BYTES` bytes.
pub fn verify_pinned_apk(bytes: &[u8]) -> Result<(), VerifyError> {
    verify_against_pin(bytes, PINNED_SIZE_BYTES, &PINNED_SHA256)
}

fn verify_against_pin(bytes: &[u8], size: usize, sha256: &[u8; 32]) -> Result<(), VerifyError> {
    if bytes.len() != size {
        return Err(VerifyError::SizeMismatch);
    }
    let digest: [u8; 32] = Sha256::digest(bytes).into();
    if bool::from(digest.ct_eq(sha256)) {
        Ok(())
    } else {
        Err(VerifyError::Sha256Mismatch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYNTHETIC_SHA256: [u8; 32] = [
        0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea,
        0x41, 0x41, 0x40, 0xde, 0x5d, 0xae, 0x22, 0x23,
        0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c,
        0xb4, 0x10, 0xff, 0x61, 0xf2, 0x00, 0x15, 0xad,
    ];

    #[test]
    fn embedded_pin_matches_python_reference() {
        assert_eq!(PINNED_REPOSITORY, "silence1422/GProCopilotAgent");
        assert_eq!(PINNED_TAG, "v2.0");
        assert_eq!(PINNED_VERSION_CODE, 12);
        assert_eq!(PINNED_SIZE_BYTES, 65_963);
        let hex: String = PINNED_SHA256
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(
            hex,
            "2cbb9583207e5d4beb1592322fa42d1a5ae097c711769a847cf4ed05f58d3dcc"
        );
    }

    #[test]
    fn synthetic_pin_accepts_only_the_exact_bytes() {
        assert_eq!(verify_against_pin(b"abc", 3, &SYNTHETIC_SHA256), Ok(()));
        assert_eq!(
            verify_against_pin(b"abd", 3, &SYNTHETIC_SHA256),
            Err(VerifyError::Sha256Mismatch)
        );
        for bytes in [b"".as_slice(), b"ab".as_slice(), b"abcd".as_slice()] {
            assert_eq!(
                verify_against_pin(bytes, 3, &SYNTHETIC_SHA256),
                Err(VerifyError::SizeMismatch)
            );
        }
    }

    #[test]
    fn real_pin_rejects_synthetic_bytes_at_and_around_exact_size() {
        let bytes = vec![0; PINNED_SIZE_BYTES + 1];
        assert_eq!(
            verify_pinned_apk(&bytes[..PINNED_SIZE_BYTES - 1]),
            Err(VerifyError::SizeMismatch)
        );
        assert_eq!(
            verify_pinned_apk(&bytes[..PINNED_SIZE_BYTES]),
            Err(VerifyError::Sha256Mismatch)
        );
        assert_eq!(verify_pinned_apk(&bytes), Err(VerifyError::SizeMismatch));
    }
}
