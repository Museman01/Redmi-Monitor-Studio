//! Pure ingress for a future trusted exact-interface EDID reader. No OS calls.
use super::{TargetKey, MAX_AGE, MAX_PATHS};
use crate::edid::{self, Classification};
use std::time::Instant;
mod enabled;
pub use enabled::{EnabledEvidence, EnabledError};
#[cfg(windows)]
pub use enabled::read_selected_enabled;

/// Opaque CCD device interface spelling. Accept only the conservative ASCII
/// subset of the SDK's 128 UTF-16 code units, including a required terminator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InterfacePath(String);

impl InterfacePath {
    pub fn from_ccd_buffer(units: &[u16; 128]) -> Option<Self> {
        let end = units.iter().position(|&unit| unit == 0)?;
        if units[end..].iter().any(|&unit| unit != 0)
            || !units[..end].iter().all(|unit| (0x21..=0x7e).contains(unit))
        {
            return None;
        }
        let path = String::from_utf16(&units[..end]).ok()?;
        if !path.starts_with(r"\\?\") || path.len() <= 4 {
            return None;
        }
        Some(Self(path))
    }
}

/// Explicit selection made by the scope owner, not a permission to read or act.
pub struct Selection<'a> {
    pub key: TargetKey,
    pub path: &'a InterfacePath,
}

pub struct InterfaceRow<'a> {
    pub key: TargetKey,
    pub path: Option<&'a InterfacePath>,
    pub active: bool,
    pub available: bool,
    pub forced: bool,
}

/// Caller supplies the entire capture, not only a filtered matching row.
pub struct Capture<'a> {
    pub started: Instant,
    pub finished: Instant,
    pub rows: &'a [InterfaceRow<'a>],
}

/// Observation from a separately trusted reader that independently bound the
/// returned binary EDID to the exact interface. Never wrap the saved EDID in
/// this type to manufacture provenance. No such native reader is wired here.
pub struct TrustedInterfaceEdid<'a> {
    pub opened_path: &'a InterfacePath,
    pub started: Instant,
    pub finished: Instant,
    pub raw: &'a [u8],
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Capacity,
    StaleOrUnordered,
    MissingOrChanged,
    Ambiguous,
    Unavailable,
    PropertyPathMismatch,
    InvalidObservedEdid,
    InvalidSavedEdid,
    VendorProductMismatch,
    /// The saved and observed EDID agree on vendor/product only. No proof of
    /// physical unit, present connection, firmware or write compatibility.
    VendorProductMatchOnly(Classification),
}

/// No default selection and no fallback to names, CCD numeric codes, path
/// fragments or alternative paths. Inputs must have trustworthy provenance;
/// this function never verifies or grants owner authorization.
pub fn correlate(
    selection: Selection<'_>,
    before: Capture<'_>,
    observed: TrustedInterfaceEdid<'_>,
    after: Capture<'_>,
    now: Instant,
    saved_edid: &[u8],
) -> Outcome {
    use Outcome::*;
    if !(before.started <= before.finished
        && before.finished <= observed.started
        && observed.started <= observed.finished
        && observed.finished <= after.started
        && after.started <= after.finished
        && after.finished <= now)
        || now.duration_since(before.started) > MAX_AGE
    {
        return StaleOrUnordered;
    }
    for capture in [before, after] {
        if let Err(outcome) = verify(&selection, capture.rows) {
            return outcome;
        }
    }
    if observed.opened_path != selection.path {
        return PropertyPathMismatch;
    }
    if edid::classify(observed.raw).is_err() {
        return InvalidObservedEdid;
    }
    let Ok(saved) = edid::classify(saved_edid) else {
        return InvalidSavedEdid;
    };
    if observed.raw[8..12] == saved_edid[8..12] {
        VendorProductMatchOnly(saved)
    } else {
        VendorProductMismatch
    }
}

fn verify(selection: &Selection<'_>, rows: &[InterfaceRow<'_>]) -> Result<(), Outcome> {
    use Outcome::*;
    if rows.len() > MAX_PATHS {
        return Err(Capacity);
    }
    // A differently cased spelling is not accepted as exact evidence, but
    // still competes with the selection rather than being ignored as unrelated.
    let mut related = rows.iter().filter(|row| {
        row.key == selection.key
            || row.path.is_some_and(|path| path.0.eq_ignore_ascii_case(&selection.path.0))
    });
    let Some(row) = related.next() else {
        return Err(MissingOrChanged);
    };
    if related.next().is_some() {
        return Err(Ambiguous);
    }
    if row.key != selection.key || row.path != Some(selection.path) {
        return Err(MissingOrChanged);
    }
    if !row.active || !row.available || row.forced {
        return Err(Unavailable);
    }
    // A second active path with no usable interface cannot be ruled out as
    // an alias. Do not let a lossy provider make an incomplete capture pass.
    if rows.iter().any(|other| other.active && other.path.is_none()) {
        return Err(Ambiguous);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn buffer(path: &str) -> [u16; 128] {
        let mut units = [0; 128];
        for (slot, value) in units.iter_mut().zip(path.encode_utf16()) {
            *slot = value;
        }
        units
    }

    fn edid(product: u8) -> [u8; 128] {
        let mut raw = [0; 128];
        raw[1..7].fill(255);
        raw[8..12].copy_from_slice(&[0x61, 0xa9, product, 0x30]);
        raw[127] = 0u8.wrapping_sub(raw.iter().copied().fold(0, u8::wrapping_add));
        raw
    }

    #[test]
    fn ccd_path_is_bounded_and_not_a_friendly_name() {
        assert!(InterfacePath::from_ccd_buffer(&buffer(r"\\?\DISPLAY#SYNTH")).is_some());
        assert!(InterfacePath::from_ccd_buffer(&buffer("G Pro 27U")).is_none());
        assert!(InterfacePath::from_ccd_buffer(&[65; 128]).is_none());
        let mut trailing = buffer(r"\\?\DISPLAY#SYNTH");
        trailing[127] = 1;
        assert!(InterfacePath::from_ccd_buffer(&trailing).is_none());
    }

    #[test]
    fn requires_exact_unique_selection_bracketed_around_trusted_property() {
        let path = InterfacePath::from_ccd_buffer(&buffer(r"\\?\DISPLAY#SYNTH")).unwrap();
        let alias = InterfacePath::from_ccd_buffer(&buffer(r"\\?\display#synth")).unwrap();
        let other = InterfacePath::from_ccd_buffer(&buffer(r"\\?\DISPLAY#OTHER")).unwrap();
        let key = TargetKey { adapter_high: -1, adapter_low: 9, id: 2 };
        let row = InterfaceRow { key, path: Some(&path), active: true, available: true, forced: false };
        let good = edid(9);
        let different = edid(7);
        let before = Instant::now();
        let at = |ms| before + std::time::Duration::from_millis(ms);
        let call = |before_rows, after_rows, opened_path, raw, property_start, saved, now| correlate(
            Selection { key, path: &path },
            Capture { started: at(0), finished: at(1), rows: before_rows },
            TrustedInterfaceEdid { opened_path, started: at(property_start), finished: at(3), raw },
            Capture { started: at(4), finished: at(5), rows: after_rows },
            at(now),
            saved,
        );
        let alone = std::slice::from_ref(&row);
        let extended = [
            InterfaceRow { ..row },
            InterfaceRow { key: TargetKey { id: 3, ..key }, path: Some(&other), ..row },
        ];
        assert!(matches!(call(&extended, alone, &path, &good, 2, &good, 5), Outcome::VendorProductMatchOnly(_)));
        assert_eq!(call(alone, &[], &path, &good, 2, &good, 5), Outcome::MissingOrChanged);
        let cases = [
            ([InterfaceRow { ..row }, InterfaceRow { key: TargetKey { id: 3, ..key }, path: Some(&alias), ..row }], Outcome::Ambiguous),
            ([InterfaceRow { ..row }, InterfaceRow { key: TargetKey { id: 3, ..key }, path: None, ..row }], Outcome::Ambiguous),
        ];
        for (rows, error) in &cases {
            assert_eq!(call(rows, alone, &path, &good, 2, &good, 5), *error);
        }
        let disconnected = [InterfaceRow { available: false, ..row }];
        assert_eq!(call(alone, &disconnected, &path, &good, 2, &good, 5), Outcome::Unavailable);
        assert_eq!(call(alone, alone, &alias, &good, 2, &good, 5), Outcome::PropertyPathMismatch);
        assert_eq!(call(alone, alone, &path, &good[..127], 2, &good, 5), Outcome::InvalidObservedEdid);
        assert_eq!(call(alone, alone, &path, &good, 2, &good[..127], 5), Outcome::InvalidSavedEdid);
        assert_eq!(call(alone, alone, &path, &different, 2, &good, 5), Outcome::VendorProductMismatch);
        assert_eq!(call(alone, alone, &path, &good, 0, &good, 5), Outcome::StaleOrUnordered);
        assert_eq!(call(alone, alone, &path, &good, 2, &good, 1001), Outcome::StaleOrUnordered);
    }
}
