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

    fn resolution(width:u32,height:u32)->Option<Value>{
        (width>0&&height>0).then(||json!({"width":width,"height":height}))
    }
    fn refresh(r:DISPLAYCONFIG_RATIONAL)->Option<Value>{
        (r.Numerator>0&&r.Denominator>0).then(||json!({"numerator":r.Numerator,"denominator":r.Denominator}))
    }
    fn connection(kind:DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY)->Option<&'static str>{
        match kind {
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI=>Some("HDMI"),
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EXTERNAL=>Some("DisplayPort"),
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_USB_TUNNEL=>Some("DisplayPort (USB4)"),
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED=>Some("eDP"),
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL|DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS=>Some("internal"),
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DVI=>Some("DVI"),
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HD15=>Some("VGA"),
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_MIRACAST=>Some("Miracast"),
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_VIRTUAL=>Some("virtual"),
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_WIRED=>Some("indirect"),
            _=>None,
        }
    }
    fn mode_entry(modes:&[DISPLAYCONFIG_MODE_INFO], index:u32, kind:i32, adapter:LUID,id:u32)->Option<&DISPLAYCONFIG_MODE_INFO>{
        modes.get(index as usize).filter(|m|m.infoType==kind&&m.id==id
            &&m.adapterId.HighPart==adapter.HighPart&&m.adapterId.LowPart==adapter.LowPart)
    }
    fn display_signal(path:DISPLAYCONFIG_PATH_INFO,modes:&[DISPLAYCONFIG_MODE_INFO])->Value{
        let target=path.targetInfo;
        let source=path.sourceInfo;
        // QueryDisplayConfig is called without QDC_VIRTUAL_MODE_AWARE. In that
        // layout each path carries the full-width legacy modeInfoIdx.
        let ti=unsafe{target.Anonymous.modeInfoIdx};
        let si=unsafe{source.Anonymous.modeInfoIdx};
        let (signal_size,signal_rate)=mode_entry(modes,ti,DISPLAYCONFIG_MODE_INFO_TYPE_TARGET,target.adapterId,target.id)
            .map(|m|{
                // mode_entry verified the active union member.
                let v=unsafe{m.Anonymous.targetMode.targetVideoSignalInfo};
                (resolution(v.activeSize.cx,v.activeSize.cy),refresh(v.vSyncFreq))
            }).unwrap_or((None,None));
        let desktop_size=mode_entry(modes,si,DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,source.adapterId,source.id)
            .and_then(|m|{
                let v=unsafe{m.Anonymous.sourceMode};
                resolution(v.width,v.height)
            });
        // Do not substitute a preferred EDID mode or the potentially virtual
        // path refresh for missing physical timing.
        json!({"desktopResolution":desktop_size,"signalResolution":signal_size,
            "signalRefresh":signal_rate,"connector":connection(target.outputTechnology)})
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
                    "color":color(adapter,id),"nameError":if name_code == 0 {None} else {Some(name_code)}});
                if !include_binding{
                    output["signal"]=display_signal(path,&modes);
                }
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
        fn signal_does_not_substitute_unverified_mode_entries() {
            let adapter=LUID{LowPart:7,HighPart:9};
            let mut path=DISPLAYCONFIG_PATH_INFO::default();
            path.sourceInfo.adapterId=adapter;
            path.sourceInfo.id=3;
            path.sourceInfo.Anonymous.modeInfoIdx=0;
            path.targetInfo.adapterId=adapter;
            path.targetInfo.id=4;
            path.targetInfo.Anonymous.modeInfoIdx=1;
            path.targetInfo.outputTechnology=DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI;
            path.targetInfo.refreshRate=DISPLAYCONFIG_RATIONAL{Numerator:60,Denominator:1};
            let src=DISPLAYCONFIG_MODE_INFO{
                infoType:DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,id:3,adapterId:adapter,
                Anonymous:DISPLAYCONFIG_MODE_INFO_0{sourceMode:DISPLAYCONFIG_SOURCE_MODE{
                    width:1920,height:1080,..DISPLAYCONFIG_SOURCE_MODE::default()}}
            };
            let mut target=DISPLAYCONFIG_MODE_INFO{
                infoType:DISPLAYCONFIG_MODE_INFO_TYPE_TARGET,id:4,adapterId:adapter,
                Anonymous:DISPLAYCONFIG_MODE_INFO_0{targetMode:DISPLAYCONFIG_TARGET_MODE{
                    targetVideoSignalInfo:DISPLAYCONFIG_VIDEO_SIGNAL_INFO{
                        activeSize:DISPLAYCONFIG_2DREGION{cx:3840,cy:2160},
                        vSyncFreq:DISPLAYCONFIG_RATIONAL{Numerator:159970,Denominator:1000},
                        ..DISPLAYCONFIG_VIDEO_SIGNAL_INFO::default()
                    }}}
            };
            assert_eq!(display_signal(path,&[src,target]),json!({
                "desktopResolution":{"width":1920,"height":1080},
                "signalResolution":{"width":3840,"height":2160},
                "signalRefresh":{"numerator":159970,"denominator":1000},"connector":"HDMI"
            }));
            target.adapterId.LowPart=8;
            let unknown=display_signal(path,&[src,target]);
            assert!(unknown["signalResolution"].is_null());
            assert!(unknown["signalRefresh"].is_null());
            target.adapterId=adapter;
            target.infoType=DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE;
            assert!(display_signal(path,&[src,target])["signalRefresh"].is_null());
            assert!(display_signal(path,&[])["signalResolution"].is_null());
            assert!(refresh(DISPLAYCONFIG_RATIONAL{Numerator:160,Denominator:0}).is_none());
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
