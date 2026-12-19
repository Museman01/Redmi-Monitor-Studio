//! An exact-interface Windows property distinct from EDID or link identity.

use super::{InterfacePath, Outcome, Selection, TargetKey};
#[cfg(any(windows, test))]
use super::{Capture, MAX_AGE};
use std::time::Instant;

#[derive(Debug, PartialEq, Eq)]
pub enum EnabledError {
    Selection(Outcome),
    NoPostCapture,
    PropertyUnavailable,
    MalformedProperty,
}

/// Bracketed indication for the exact selected interface, not proof of a
/// physical device, matching EDID, HDR/DDC support, or authority to write.
#[derive(PartialEq, Eq)]
pub struct EnabledEvidence {
    key: TargetKey,
    path: InterfacePath,
    enabled: bool,
    finished: Instant,
}

impl std::fmt::Debug for EnabledEvidence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EnabledEvidence").field("enabled", &self.enabled).finish_non_exhaustive()
    }
}

impl EnabledEvidence {
    pub fn matches_selection(&self, expected: &Selection<'_>) -> bool {
        self.key == expected.key && &self.path == expected.path
    }
    pub fn key(&self) -> TargetKey { self.key }
    pub fn enabled(&self) -> bool { self.enabled }
    pub fn finished(&self) -> Instant { self.finished }
}

#[cfg(any(windows, test))]
fn probe<'a>(
    selection: Selection<'_>,
    before: Capture<'_>,
    clock: impl Fn() -> Instant,
    property: impl FnOnce(&InterfacePath) -> Result<bool, EnabledError>,
    capture_again: impl FnOnce() -> Option<Capture<'a>>,
) -> Result<EnabledEvidence, EnabledError> {
    let started = clock();
    let stale = || EnabledError::Selection(Outcome::StaleOrUnordered);
    if before.started > before.finished || before.finished > started
        || started.duration_since(before.started) > MAX_AGE
    {
        return Err(stale());
    }
    super::verify(&selection, before.rows).map_err(EnabledError::Selection)?;
    let enabled = property(selection.path)?;
    let property_finished = clock();
    if property_finished < started || property_finished.duration_since(before.started) > MAX_AGE {
        return Err(stale());
    }
    let after = capture_again().ok_or(EnabledError::NoPostCapture)?;
    let now = clock();
    if !(property_finished <= after.started && after.started <= after.finished && after.finished <= now)
        || now.duration_since(before.started) > MAX_AGE
    {
        return Err(stale());
    }
    super::verify(&selection, after.rows).map_err(EnabledError::Selection)?;
    Ok(EnabledEvidence { key: selection.key, path: selection.path.clone(), enabled, finished: now })
}

#[cfg(any(windows, test))]
fn decode(kind: u32, len: u32, value: u8) -> Result<bool, EnabledError> {
    // DEVPROP_TYPE_BOOLEAN, DEVPROP_FALSE and DEVPROP_TRUE (devpropdef.h).
    match (kind, len, value) {
        (17, 1, 0) => Ok(false),
        (17, 1, 255) => Ok(true),
        _ => Err(EnabledError::MalformedProperty),
    }
}

/// Source-only, read-only query of DEVPKEY_DeviceInterface_Enabled. The
/// trusted owner supplies the already authorized selection, a full prior CCD
/// capture and a new full capture callback. Recheck the selection generation
/// outside this API before presenting its result; CCD reads are not atomic.
#[cfg(windows)]
pub fn read_selected_enabled<'a>(
    selection: Selection<'_>,
    before: Capture<'_>,
    capture_again: impl FnOnce() -> Option<Capture<'a>>,
) -> Result<EnabledEvidence, EnabledError> {
    use windows_sys::Win32::Devices::{
        DeviceAndDriverInstallation::{CM_Get_Device_Interface_PropertyW, CR_SUCCESS},
        Properties::DEVPKEY_DeviceInterface_Enabled,
    };
    probe(selection, before, Instant::now, |path| {
        let mut units = [0u16; 128];
        for (dst, src) in units.iter_mut().zip(path.0.encode_utf16()) {
            *dst = src;
        }
        let (mut kind, mut len, mut value) = (0u32, 1u32, 0u8);
        // SAFETY: InterfacePath guarantees at most 127 accepted UTF-16
        // units; units is NUL-terminated. The one-byte buffer matches len,
        // and all passed pointers remain valid throughout the call.
        let status = unsafe {
            CM_Get_Device_Interface_PropertyW(
                units.as_ptr(), &DEVPKEY_DeviceInterface_Enabled,
                &mut kind, &mut value, &mut len, 0,
            )
        };
        if status != CR_SUCCESS {
            return Err(EnabledError::PropertyUnavailable);
        }
        decode(kind, len, value)
    }, capture_again)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{InterfaceRow, tests::buffer};
    use std::cell::Cell;
    use std::time::Duration;

    #[test]
    fn strict_boolean_shape() {
        assert_eq!(decode(17, 1, 0), Ok(false));
        assert_eq!(decode(17, 1, 255), Ok(true));
        for (kind, len, byte) in [(17, 1, 1), (17, 0, 0), (17, 2, 255), (0x1011, 1, 255)] {
            assert_eq!(decode(kind, len, byte), Err(EnabledError::MalformedProperty));
        }
    }

    #[test]
    fn exact_path_and_complete_fresh_capture_required_before_and_after_lookup() {
        let path = InterfacePath::from_ccd_buffer(&buffer(r"\\?\DISPLAY#SYNTH")).unwrap();
        let alias = InterfacePath::from_ccd_buffer(&buffer(r"\\?\display#synth")).unwrap();
        let key = TargetKey { adapter_high: 0, adapter_low: 0, id: 9 };
        let row = InterfaceRow { key, path: Some(&path), active: true, available: true, forced: false };
        let good = [InterfaceRow { ..row }];
        let aliases = [
            InterfaceRow { ..row },
            InterfaceRow { key: TargetKey { id: 10, ..key }, path: Some(&alias), ..row },
        ];
        let switched = [InterfaceRow { path: Some(&alias), ..row }];
        let base = Instant::now();
        let at = |ms| base + Duration::from_millis(ms);
        let calls = Cell::new(0);
        let run = |before, after, started, property_end, end| {
            let t = Cell::new(0);
            probe(
                Selection { key, path: &path },
                Capture { started: at(0), finished: at(1), rows: before },
                || {
                    let value = [started, property_end, end][t.get()];
                    t.set(t.get() + 1);
                    at(value)
                },
                |chosen| {
                    assert_eq!(chosen, &path);
                    calls.set(calls.get() + 1);
                    Ok(true)
                },
                || Some(Capture { started: at(4), finished: at(5), rows: after }),
            )
        };
        assert_eq!(run(&aliases, &good, 2, 3, 6), Err(EnabledError::Selection(Outcome::Ambiguous)));
        assert_eq!(run(&good, &good, 1001, 1002, 1003), Err(EnabledError::Selection(Outcome::StaleOrUnordered)));
        assert_eq!(calls.get(), 0);
        let evidence = run(&good, &good, 2, 3, 6).unwrap();
        assert!(evidence.matches_selection(&Selection { key, path: &path }));
        assert!(!evidence.matches_selection(&Selection { key, path: &alias }));
        assert_eq!(run(&good, &switched, 2, 3, 6), Err(EnabledError::Selection(Outcome::MissingOrChanged)));
        assert_eq!(run(&good, &good, 2, 6, 7), Err(EnabledError::Selection(Outcome::StaleOrUnordered)));
        assert_eq!(calls.get(), 3);
    }
}
