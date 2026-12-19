//! Read-only adapter for a fresh, independently scoped root\wmi instance.
//!
//! Microsoft documents the WmiMonitorBrightness key and fields:
//! https://learn.microsoft.com/en-us/windows/win32/wmicoreprov/wmimonitorbrightness
//! https://learn.microsoft.com/en-us/windows/win32/api/wbemcli/nf-wbemcli-iwbemclassobject-get
//! https://learn.microsoft.com/en-us/windows/win32/wmisdk/numbers
//! It does not document InstanceName as a CCD target or EDID identity. No conversion,
//! COM activation, WMI query, or selection is performed by this module.

use super::{wmi_bind_reading, Domain, Evidence, PanelKind, Selection, Source, MAX_AGE, MAX_ID_BYTES};
use core::ffi::c_void;
use std::time::Instant;
use windows_sys::core::{HRESULT, PCWSTR};
use windows_sys::Win32::Foundation::SysStringLen;
use windows_sys::Win32::System::Ole::{
    SafeArrayGetDim, SafeArrayGetElement, SafeArrayGetElemsize, SafeArrayGetLBound,
    SafeArrayGetUBound, SafeArrayGetVartype,
};
use windows_sys::Win32::System::Variant::{
    VariantClear, VARIANT, VARIANT_0_0, VT_ARRAY, VT_BOOL, VT_BSTR, VT_I4, VT_UI1,
};
use windows_sys::Win32::System::Wmi::WBEM_E_NOT_FOUND;

// IWbemClassObject starts with IUnknown, then GetQualifierSet, then Get.
#[repr(C)]
struct VtablePrefix {
    preceding: [*const c_void; 4],
    get: unsafe extern "system" fn(
        *mut c_void, PCWSTR, i32, *mut VARIANT, *mut i32, *mut i32,
    ) -> HRESULT,
}

struct Property(VARIANT);
impl Drop for Property {
    fn drop(&mut self) {
        // IWbemClassObject::Get transfers ownership of populated VARIANT values.
        unsafe { VariantClear(&mut self.0) };
    }
}

impl Property {
    fn raw(&self) -> VARIANT_0_0 {
        unsafe { self.0.Anonymous.Anonymous }
    }

    fn copy_bstr(&self, buf: &mut [u16]) -> Option<usize> {
        let value = self.raw();
        if value.vt != VT_BSTR {
            return None;
        }
        let ptr = unsafe { value.Anonymous.bstrVal };
        if ptr.is_null() {
            return None;
        }
        let len = unsafe { SysStringLen(ptr) } as usize;
        buf.get_mut(..len)?.copy_from_slice(unsafe { std::slice::from_raw_parts(ptr, len) });
        Some(len)
    }

    fn copy_levels(&self, out: &mut [u8; 101]) -> Option<usize> {
        let value = self.raw();
        if value.vt != VT_ARRAY | VT_UI1 {
            return None;
        }
        let arr = unsafe { value.Anonymous.parray };
        let (mut vt, mut lo, mut hi) = (0, 0, 0);
        if arr.is_null()
            || unsafe { SafeArrayGetDim(arr) } != 1
            || unsafe { SafeArrayGetElemsize(arr) } != 1
            || unsafe { SafeArrayGetVartype(arr, &mut vt) } != 0
            || vt != VT_UI1
            || unsafe { SafeArrayGetLBound(arr, 1, &mut lo) } != 0
            || unsafe { SafeArrayGetUBound(arr, 1, &mut hi) } != 0
        {
            return None;
        }
        let len = usize::try_from(i64::from(hi) - i64::from(lo) + 1).ok()?;
        for (i, v) in out.get_mut(..len)?.iter_mut().enumerate() {
            let index = lo.checked_add(i as i32)?;
            if unsafe { SafeArrayGetElement(arr, &index, (v as *mut u8).cast()) } != 0 {
                return None;
            }
        }
        Some(len)
    }
}

/// Read properties of one caller-owned, already resolved WmiMonitorBrightness
/// instance. The caller must resolve the exact owner-selected built-in WMI key
/// independently and pass its raw, case-preserved UTF-16LE bytes as selection
/// identity. Never pass WMI names fabricated from another API's identity.
/// Ambiguity, access failures and missing platform support during resolution
/// must be handled by the caller; never turn them into a different instance.
///
/// # Safety
/// `instance` must be a live, callable IWbemClassObject interface pointer for
/// that instance in the local root\wmi namespace, valid in the caller's COM
/// apartment throughout this call. The caller owns its reference. Acquisition
/// must start at `started_at` before resolving it in this epoch; do not supply
/// cached objects or a new timestamp for an earlier acquisition. Only pass the
/// result through admission with the current selection and a fresh clock read.
pub unsafe fn read_instance<'a>(
    selected: Selection<'a>,
    started_at: Instant,
    instance: *mut c_void,
) -> Evidence<'a> {
    if selected.panel.kind != PanelKind::BuiltIn
        || selected.panel.source != Source::WindowsBuiltinProvider
        || selected.domain != Domain::IntegerPercent
        || Instant::now().checked_duration_since(started_at).is_none_or(|age| age > MAX_AGE)
    {
        return Evidence::Unknown;
    }
    if instance.is_null() {
        return Evidence::Missing;
    }
    let vtable = unsafe { &**instance.cast::<*const VtablePrefix>() };
    let get = |field: &str| -> Result<Property, Evidence<'a>> {
        // All names supplied below are short ASCII string literals.
        let mut key = [0u16; 32];
        for (dest, byte) in key.iter_mut().zip(field.bytes()) {
            *dest = u16::from(byte);
        }
        let mut val = Property(VARIANT::default());
        let hr = unsafe {
            (vtable.get)(instance, key.as_ptr(), 0, &mut val.0, core::ptr::null_mut(), core::ptr::null_mut())
        };
        match hr {
            0 => Ok(val),
            WBEM_E_NOT_FOUND => Err(Evidence::Missing),
            _ => Err(Evidence::Unknown),
        }
    };

    fn read<'a>(
        selected: Selection<'a>, started_at: Instant,
        get: impl Fn(&str) -> Result<Property, Evidence<'a>>,
    ) -> Result<Evidence<'a>, Evidence<'a>> {
        let mut key = [0; MAX_ID_BYTES / 2];
        let class_len = get("__CLASS")?.copy_bstr(&mut key).ok_or(Evidence::Invalid)?;
        if !key[..class_len].iter().copied().eq("WmiMonitorBrightness".encode_utf16()) {
            return Err(Evidence::Unknown);
        }
        let len = get("InstanceName")?.copy_bstr(&mut key).ok_or(Evidence::Invalid)?;
        let expected = selected.panel.provider_identity;
        if len == 0 || expected.len() != len * 2 || key[..len].contains(&0)
            || !expected.chunks_exact(2).zip(&key[..len]).all(|(a, b)| {
                u16::from_le_bytes([a[0], a[1]]) == *b
            })
        {
            return Err(Evidence::Unknown);
        }
        let active = get("Active")?.raw();
        let current = get("CurrentBrightness")?.raw();
        let count = get("Levels")?.raw();
        if active.vt != VT_BOOL || current.vt != VT_UI1 || count.vt != VT_I4 {
            return Err(Evidence::Invalid);
        }
        let active = match unsafe { active.Anonymous.boolVal } {
            -1 => true,
            0 => false,
            _ => return Err(Evidence::Invalid),
        };
        let mut levels = [0; 101];
        let size = get("Level")?.copy_levels(&mut levels).ok_or(Evidence::Invalid)?;
        if size as i32 != unsafe { count.Anonymous.lVal } {
            return Err(Evidence::Invalid);
        }
        Ok(wmi_bind_reading(selected, started_at, &key[..len], active, unsafe { current.Anonymous.bVal }, &levels[..size]))
    }
    match read(selected, started_at, get) {
        Ok(evidence) | Err(evidence) => evidence,
    }
}
