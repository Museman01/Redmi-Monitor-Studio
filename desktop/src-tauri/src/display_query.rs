//! Read-only Windows active output inspection. No polling or display writes.
use serde_json::{json, Value};

#[cfg(windows)]
pub fn query() -> Result<Value, String> { platform::query(false) }
#[cfg(windows)]
pub(crate) fn query_bound() -> Result<Value,String>{platform::query(true)}
#[cfg(not(windows))]
pub fn query() -> Result<Value, String> { Err("Windows display query unavailable".into()) }

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{collections::BTreeSet, mem::{size_of, zeroed}, ptr::null_mut};
    use windows_sys::Win32::{Devices::Display::*, Foundation::{ERROR_INSUFFICIENT_BUFFER, LUID}};

    // The 24H2-era SDK structure is absent from windows-sys 0.61.
    // ABI per wingdi.h: header + flags + encoding + bpc + mode (36 bytes).
    const GET_ADVANCED_COLOR_INFO_2: i32 = 15;
    #[repr(C)]
    struct ColorInfo2 {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
        flags: u32,
        encoding: i32,
        bits_per_channel: u32,
        active_mode: i32,
    }
    const _: () = assert!(size_of::<ColorInfo2>() == 36);
    const MAX_PATHS: u32 = 256;
    const MAX_MODES: u32 = 1024;

    fn header(kind: i32, size: usize, adapter: LUID, id: u32) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
        DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: kind, size: size as u32, adapterId: adapter, id }
    }
    fn name(buf: &[u16]) -> String {
        let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }
    fn active_mode(mode: i32) -> &'static str {
        match mode { 0 => "sdr", 1 => "wcg", 2 => "hdr", _ => "unknown" }
    }
    fn color(adapter: LUID, id: u32) -> Value {
        let mut current = ColorInfo2 {
            header: header(GET_ADVANCED_COLOR_INFO_2, size_of::<ColorInfo2>(), adapter, id),
            flags: 0, encoding: 0, bits_per_channel: 0, active_mode: -1,
        };
        let code = unsafe { DisplayConfigGetDeviceInfo(&mut current.header) };
        if code == 0 {
            return json!({"mode":active_mode(current.active_mode),"hdrSupported":current.flags & 16 != 0,
                "bitsPerChannel":current.bits_per_channel,"api":"advanced_color_2","error":null});
        }
        let mut legacy: DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO = unsafe { zeroed() };
        legacy.header = header(DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO, size_of_val(&legacy), adapter, id);
        let old_code = unsafe { DisplayConfigGetDeviceInfo(&mut legacy.header) };
        if old_code == 0 {
            let flags = unsafe { legacy.Anonymous.value };
            // Advanced color active does not uniquely identify HDR vs WCG.
            let mode = if flags & 2 == 0 { "sdr" } else { "unknown" };
            return json!({"mode":mode,"hdrSupported":null,"bitsPerChannel":legacy.bitsPerColorChannel,
                "api":"legacy_advanced_color","error":null,"advancedColorEnabled": flags & 2 != 0});
        }
        json!({"mode":"unknown","hdrSupported":null,"bitsPerChannel":null,"api":"unavailable",
            "error":format!("AdvancedColor2: {code}; legacy: {old_code}")})
    }

    pub(super) fn query(include_binding:bool) -> Result<Value, String> {
        for _ in 0..3 {
            let (mut paths_len, mut modes_len) = (0, 0);
            let code = unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths_len, &mut modes_len) };
            if code != 0 { return Err(format!("GetDisplayConfigBufferSizes: {code}")); }
            if paths_len > MAX_PATHS || modes_len > MAX_MODES { return Err("Display topology exceeds query limits".into()); }
            if paths_len == 0 { return Ok(json!([])); }
            let mut paths: Vec<DISPLAYCONFIG_PATH_INFO> = vec![unsafe { zeroed() }; paths_len as usize];
            let mut modes: Vec<DISPLAYCONFIG_MODE_INFO> = vec![unsafe { zeroed() }; modes_len as usize];
            let code = unsafe { QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut paths_len, paths.as_mut_ptr(),
                &mut modes_len, modes.as_mut_ptr(), null_mut()) };
            if code == ERROR_INSUFFICIENT_BUFFER { continue; }
            if code != 0 { return Err(format!("QueryDisplayConfig: {code}")); }
            if paths_len as usize > paths.len() || modes_len as usize > modes.len() {
                return Err("Invalid display topology count".into());
            }
            paths.truncate(paths_len as usize);
            let mut seen = BTreeSet::new();
            let mut outputs = Vec::new();
            for path in paths {
                let target = path.targetInfo;
                let adapter = target.adapterId;
                let id = target.id;
                let key = (adapter.HighPart, adapter.LowPart, id);
                if !seen.insert(key) { continue; }
                let mut info: DISPLAYCONFIG_TARGET_DEVICE_NAME = unsafe { zeroed() };
                info.header = header(DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, size_of_val(&info), adapter, id);
                let name_code = unsafe { DisplayConfigGetDeviceInfo(&mut info.header) };
                let label = if name_code == 0 { name(&info.monitorFriendlyDeviceName) } else { String::new() };
                let mut output=json!({"id":format!("{:08x}:{:08x}:{id}",adapter.HighPart as u32,adapter.LowPart),
                    "name":if label.is_empty() { "Unknown display".into() } else { label },
                    "color":color(adapter,id),"nameError":if name_code == 0 {None} else {Some(name_code)}});
                if include_binding && name_code==0{
                    let binding=name(&info.monitorDevicePath);
                    if !binding.is_empty(){output["binding"]=json!(binding);}
                }
                outputs.push(output);
            }
            return Ok(json!(outputs));
        }
        Err("Display topology changed during all three attempts".into())
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn sdk_layout_and_modes() {
            assert_eq!(size_of::<DISPLAYCONFIG_DEVICE_INFO_HEADER>(),20);
            assert_eq!(size_of::<ColorInfo2>(),36);
            assert_eq!(std::mem::offset_of!(ColorInfo2,active_mode),32);
            assert_eq!([active_mode(0),active_mode(1),active_mode(2),active_mode(3)],["sdr","wcg","hdr","unknown"]);
        }
        #[test]
        fn display_name_decoding() { assert_eq!(name(&[65,66,0,67]),"AB"); assert_eq!(name(&[]),""); }
        #[test]
        fn readonly_query_smoke() {
            // Hosted CI may have no interactive display topology.
            match query(false) {
                Ok(v) => { assert!(v.is_array()); assert!(v.as_array().unwrap().len() <= MAX_PATHS as usize); },
                Err(e) => { assert!(!e.is_empty()); eprintln!("Display query not available: {e}"); }
            }
        }
    }
}
