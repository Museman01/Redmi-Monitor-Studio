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
    use windows_sys::Win32::{Devices::Display::*, Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_PARAMETER, LUID}};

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
                "bitsPerChannel":positive(current.bits_per_channel),"api":"advanced_color_2","error":null});
        }
        let mut legacy: DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO = unsafe { zeroed() };
        legacy.header = header(DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO, size_of_val(&legacy), adapter, id);
        let old_code = unsafe { DisplayConfigGetDeviceInfo(&mut legacy.header) };
        if old_code == 0 {
            let flags = unsafe { legacy.Anonymous.value };
            // Advanced color active does not uniquely identify HDR vs WCG.
            let mode = if flags & 2 == 0 { "sdr" } else { "unknown" };
            return json!({"mode":mode,"hdrSupported":null,"bitsPerChannel":positive(legacy.bitsPerColorChannel),
                "api":"legacy_advanced_color","error":null,"advancedColorEnabled": flags & 2 != 0});
        }
        json!({"mode":"unknown","hdrSupported":null,"bitsPerChannel":null,"api":"unavailable",
            "error":format!("AdvancedColor2: {code}; legacy: {old_code}")})
    }

    // wingdi.h: DISPLAYCONFIG_PATH_SUPPORT_VIRTUAL_MODE.
    const VIRTUAL_MODE_PATH: u32 = 0x08;
    fn mode_index(raw: u32, split: bool) -> Option<usize> {
        if split {
            let index = raw >> 16; // low word describes the desktop-image mode.
            (index != 0xffff).then_some(index as usize)
        } else {
            (raw != u32::MAX).then_some(raw as usize)
        }
    }
    fn positive(value: u32) -> Option<u32> { (value > 0).then_some(value) }
    fn signal(path: &DISPLAYCONFIG_PATH_INFO, modes: &[DISPLAYCONFIG_MODE_INFO], virtual_aware: bool) -> Option<Value> {
        let target = &path.targetInfo;
        if target.targetAvailable == 0 { return None; }
        let raw = unsafe { target.Anonymous.modeInfoIdx };
        let mode = modes.get(mode_index(raw, virtual_aware && path.flags & VIRTUAL_MODE_PATH != 0)?)?;
        if mode.infoType != DISPLAYCONFIG_MODE_INFO_TYPE_TARGET || mode.id != target.id
            || mode.adapterId.HighPart != target.adapterId.HighPart || mode.adapterId.LowPart != target.adapterId.LowPart {
            return None;
        }
        // The target signal belongs to this output, not to its potentially
        // shared clone-group source. vSyncFreq is mode timing, not live VRR telemetry.
        let timing = unsafe { mode.Anonymous.targetMode.targetVideoSignalInfo };
        let resolution = positive(timing.activeSize.cx).zip(positive(timing.activeSize.cy))
            .map(|(width,height)|json!({"width":width,"height":height}));
        let refresh = positive(timing.vSyncFreq.Numerator).zip(positive(timing.vSyncFreq.Denominator))
            .map(|(numerator,denominator)|json!({"numerator":numerator,"denominator":denominator}));
        (resolution.is_some() || refresh.is_some()).then(||json!({"resolution":resolution,"refresh":refresh}))
    }

    pub(super) fn query(include_binding:bool) -> Result<Value, String> {
        let flags = QDC_ONLY_ACTIVE_PATHS | QDC_VIRTUAL_MODE_AWARE | QDC_VIRTUAL_REFRESH_RATE_AWARE;
        match query_with_flags(include_binding, flags) {
            Err(ERROR_INVALID_PARAMETER) => query_with_flags(include_binding, QDC_ONLY_ACTIVE_PATHS | QDC_VIRTUAL_MODE_AWARE),
            r => r,
        }.map_err(|code| match code {
            ERROR_INSUFFICIENT_BUFFER => "Display topology changed during all three attempts".into(),
            u32::MAX => "Invalid display topology count or query limit exceeded".into(),
            _ => format!("Windows display query failed: {code}"),
        })
    }

    fn query_with_flags(include_binding:bool, flags:u32) -> Result<Value,u32> {
        for _ in 0..3 {
            let (mut paths_len, mut modes_len) = (0, 0);
            let code = unsafe { GetDisplayConfigBufferSizes(flags, &mut paths_len, &mut modes_len) };
            if code != 0 { return Err(code); }
            if paths_len > MAX_PATHS || modes_len > MAX_MODES { return Err(u32::MAX); }
            if paths_len == 0 { return Ok(json!([])); }
            let mut paths: Vec<DISPLAYCONFIG_PATH_INFO> = vec![unsafe { zeroed() }; paths_len as usize];
            let mut modes: Vec<DISPLAYCONFIG_MODE_INFO> = vec![unsafe { zeroed() }; modes_len as usize];
            let code = unsafe { QueryDisplayConfig(flags, &mut paths_len, paths.as_mut_ptr(),
                &mut modes_len, modes.as_mut_ptr(), null_mut()) };
            if code == ERROR_INSUFFICIENT_BUFFER { continue; }
            if code != 0 { return Err(code); }
            if paths_len as usize > paths.len() || modes_len as usize > modes.len() {
                return Err(u32::MAX);
            }
            paths.truncate(paths_len as usize);
            modes.truncate(modes_len as usize);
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
                    "color":color(adapter,id),"signal":signal(&path,&modes,flags & QDC_VIRTUAL_MODE_AWARE != 0),"nameError":if name_code == 0 {None} else {Some(name_code)}});
                if include_binding && name_code==0{
                    let binding=name(&info.monitorDevicePath);
                    if !binding.is_empty(){output["binding"]=json!(binding);}
                }
                outputs.push(output);
            }
            return Ok(json!(outputs));
        }
        Err(ERROR_INSUFFICIENT_BUFFER)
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
        fn signal_uses_target_identity_and_split_virtual_index() {
            let mut path: DISPLAYCONFIG_PATH_INFO = unsafe {zeroed()};
            path.flags=VIRTUAL_MODE_PATH;
            path.targetInfo.id=12;
            path.targetInfo.targetAvailable=1;
            path.targetInfo.Anonymous.modeInfoIdx=(1<<16)|77;
            let mut modes: [DISPLAYCONFIG_MODE_INFO;2]=unsafe {zeroed()};
            modes[1].id=12;
            modes[1].infoType=DISPLAYCONFIG_MODE_INFO_TYPE_TARGET;
            let mut timing:DISPLAYCONFIG_VIDEO_SIGNAL_INFO=unsafe{zeroed()};
            timing.activeSize.cx=3840;
            timing.activeSize.cy=2160;
            timing.vSyncFreq.Numerator=60000;
            timing.vSyncFreq.Denominator=1001;
            modes[1].Anonymous.targetMode=DISPLAYCONFIG_TARGET_MODE{targetVideoSignalInfo:timing};
            let info=signal(&path,&modes,true).unwrap();
            assert_eq!(info["resolution"],json!({"width":3840,"height":2160}));
            assert_eq!(info["refresh"],json!({"numerator":60000,"denominator":1001}));
            assert!(signal(&path,&modes,false).is_none());
            modes[1].adapterId.LowPart=99;
            assert!(signal(&path,&modes,true).is_none());
            assert_eq!(mode_index(u32::MAX,true),None);
            assert_eq!(mode_index(u32::MAX,false),None);
        }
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
