//! Opt-in D04 snapshot boundary. No control, routing, or authorization.
use std::time::{Duration, Instant};
pub mod selected;

pub const MAX_PATHS: usize = 64;
const MAX_AGE: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TargetKey {
    /// These fields are local to an observation, not persistent device IDs.
    pub adapter_high: i32,
    pub adapter_low: u32,
    pub id: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codes {
    /// Win32 reports two valid EDID values; their byte order is not assumed.
    WindowsReported { manufacturer: u16, product: u16 },
    /// Only supply from a trusted source that has normalized the observed EDID
    /// for this exact target and capture. These are the four bytes at EDID 8..12.
    NormalizedEdid([u8; 4]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TargetRow {
    pub key: TargetKey,
    pub active: bool,
    pub available: bool,
    pub forced: bool,
    pub codes: Option<Codes>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Comparison {
    Stale,
    Missing,
    Ambiguous,
    Unavailable,
    UntrustedCodes,
    InvalidSavedEdid,
    VendorProductMismatch,
    /// Only the vendor/product pair matches. No physical unit, firmware,
    /// link identity, live EDID equivalence, or write compatibility is proven.
    VendorProductMatchOnly(crate::edid::Classification),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Inventory {
    // Timestamp the start, not the end, to include time spent collecting rows.
    capture_started: Instant,
    rows: Vec<TargetRow>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum InventoryError {
    Capacity,
    TopologyChanged,
    BufferSizes(u32),
    QueryPaths(u32),
    TargetName(i32),
}

/// Compare a capture sourced from the trusted display provider, not arbitrary
/// serialized rows. Supply the entire active path inventory; do not prefilter
/// by label, ID, or preferred monitor. An incomplete capture is not evidence.
impl Inventory {
    pub fn from_trusted_capture(
        capture_started: Instant,
        rows: &[TargetRow],
    ) -> Result<Self, InventoryError> {
        if rows.len() > MAX_PATHS {
            return Err(InventoryError::Capacity);
        }
        Ok(Self { capture_started, rows: rows.to_vec() })
    }

    pub fn rows(&self) -> &[TargetRow] {
        &self.rows
    }

    /// This is a narrowly scoped observation, not a check before taking action.
    pub fn compare_saved_edid(&self, now: Instant, saved_raw: &[u8]) -> Comparison {
        use Comparison::*;
        if now.checked_duration_since(self.capture_started).is_none_or(|age| age > MAX_AGE) {
            return Stale;
        }
        let row = match self.rows.as_slice() {
            [] => return Missing,
            [row] => row,
            _ => return Ambiguous,
        };
        if !row.active || !row.available || row.forced {
            return Unavailable;
        }
        let Some(Codes::NormalizedEdid(bytes)) = row.codes else {
            return UntrustedCodes;
        };
        let Ok(saved) = crate::edid::classify(saved_raw) else {
            return InvalidSavedEdid;
        };
        // Byte order comes from D04's validated binary EDID, not native CCD.
        if saved_raw[8..12] != bytes {
            return VendorProductMismatch;
        }
        VendorProductMatchOnly(saved)
    }
}

#[cfg(windows)]
mod native;
#[cfg(windows)]
pub use native::query_active_targets;
