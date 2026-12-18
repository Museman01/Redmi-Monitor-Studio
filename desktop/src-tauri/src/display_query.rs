//! Windows active output inspection and explicitly confirmed per-output HDR control.
use serde_json::{json, Value};

#[cfg(windows)]
pub fn query() -> Result<Value, String> { platform::query(false) }
#[cfg(windows)]
pub(crate) fn query_bound() -> Result<Value,String>{platform::query(true)}
#[cfg(not(windows))]
pub fn query() -> Result<Value, String> { Err("Windows display query unavailable".into()) }

pub(crate) fn change_hdr(id: &str, binding: &str, expected: bool, enabled: bool, epoch: u64) -> Result<(), String> {
    #[cfg(windows)]
    { platform::change_hdr(id, binding, expected, enabled, epoch) }
    #[cfg(not(windows))]
    { let _ = (id, binding, expected, enabled, epoch); Err("仅支持 Windows 桌面客户端".into()) }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{
        collections::BTreeSet,
        hash::{BuildHasher, RandomState},
        mem::{size_of, zeroed},
        ptr::null_mut,
        sync::{LazyLock, Mutex},
        time::Duration,
    };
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
    // Windows 11 24H2+ HDR-only request, not legacy SET_ADVANCED_COLOR_STATE,
    // which can affect WCG/ACM as well. Header plus enableHdr bitfield (24 bytes).
    const SET_HDR_STATE: i32 = 16;
    #[repr(C)]
    struct SetHdr {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
        flags: u32,
    }
    const _: () = assert!(size_of::<SetHdr>() == 24);
    const HDR_SUPPORTED: u32 = 1 << 4;
    const HDR_USER_ENABLED: u32 = 1 << 5;
    const LIMITED_BY_POLICY: u32 = 1 << 3;
    static BINDING_KEY: LazyLock<RandomState> = LazyLock::new(RandomState::new);
    static HDR_WRITE_LOCK: Mutex<()> = Mutex::new(());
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
    fn modern_color(adapter: LUID, id: u32) -> Result<ColorInfo2, i32> {
        let mut current = ColorInfo2 {
            header: header(GET_ADVANCED_COLOR_INFO_2, size_of::<ColorInfo2>(), adapter, id),
            flags: 0, encoding: 0, bits_per_channel: 0, active_mode: -1,
        };
        // Pass the address of the whole writable C packet, not a field subobject.
        let code = unsafe { DisplayConfigGetDeviceInfo(std::ptr::addr_of_mut!(current).cast()) };
        if code == 0 { Ok(current) } else { Err(code) }
    }

    fn control_state(flags: u32, mode: i32) -> Option<bool> {
        let enabled = flags & HDR_USER_ENABLED != 0;
        if flags & HDR_SUPPORTED == 0 || flags & LIMITED_BY_POLICY != 0 { return None; }
        match (mode, enabled) {
            (0 | 1, false) | (2, true) => Some(enabled),
            _ => None,
        }
    }

    fn binding_key(adapter: LUID, id: u32, path: &str, epoch: u64) -> String {
        format!("{:016x}", BINDING_KEY.hash_one((adapter.HighPart, adapter.LowPart, id, path, epoch)))
    }

    fn color(adapter: LUID, id: u32, path: &str, include_control: bool, epoch: u64) -> Value {
        let code = match modern_color(adapter, id) {
            Ok(current) => {
                let mut out = json!({"mode":active_mode(current.active_mode),
                    "hdrSupported":current.flags & HDR_SUPPORTED != 0,
                    "bitsPerChannel":current.bits_per_channel,"api":"advanced_color_2","error":null});
                if include_control && !path.is_empty() && crate::lifecycle::unchanged(epoch) {
                    if let Some(enabled) = control_state(current.flags, current.active_mode) {
                        out["hdrControl"] = json!({"binding":binding_key(adapter, id, path, epoch),"enabled":enabled});
                    }
                }
                return out;
            }
            Err(code) => code,
        };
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

    struct ActiveTopology {
        paths: Vec<DISPLAYCONFIG_PATH_INFO>,
        modes: Vec<DISPLAYCONFIG_MODE_INFO>,
    }

    fn active_topology() -> Result<ActiveTopology, String> {
        for _ in 0..3 {
            let (mut paths_len, mut modes_len) = (0, 0);
            let code = unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths_len, &mut modes_len) };
            if code != 0 { return Err(format!("GetDisplayConfigBufferSizes: {code}")); }
            if paths_len > MAX_PATHS || modes_len > MAX_MODES { return Err("Display topology exceeds query limits".into()); }
            if paths_len == 0 { return Ok(ActiveTopology { paths: Vec::new(), modes: Vec::new() }); }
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
            return Ok(ActiveTopology { paths, modes });
        }
        Err("Display topology changed during all three attempts".into())
    }

    fn output_id(adapter: LUID, id: u32) -> String {
        format!("{:08x}:{:08x}:{id}", adapter.HighPart as u32, adapter.LowPart)
    }

    fn target_name(adapter: LUID, id: u32) -> Result<DISPLAYCONFIG_TARGET_DEVICE_NAME, i32> {
        let mut info: DISPLAYCONFIG_TARGET_DEVICE_NAME = unsafe { zeroed() };
        info.header = header(DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, size_of_val(&info), adapter, id);
        let code = unsafe { DisplayConfigGetDeviceInfo(&mut info.header) };
        if code == 0 { Ok(info) } else { Err(code) }
    }

    pub(super) fn query(include_binding:bool) -> Result<Value, String> {
        let epoch = crate::lifecycle::epoch();
        let mut seen = BTreeSet::new();
        let mut outputs = Vec::new();
        let ActiveTopology { paths, modes } = active_topology()?;
        for path in paths {
            let target = path.targetInfo;
            let adapter = target.adapterId;
            let id = target.id;
            if !seen.insert((adapter.HighPart, adapter.LowPart, id)) { continue; }
            let info = target_name(adapter, id);
            let (mut label, binding) = info.as_ref().map(|n| (
                name(&n.monitorFriendlyDeviceName), name(&n.monitorDevicePath)
            )).unwrap_or_default();
            let allow_hdr = !include_binding && target.targetAvailable != 0 && !label.is_empty();
            if label.is_empty() { label = "Unknown display".into(); }
            let mut output = json!({"id":output_id(adapter,id), "name":label,
                "color":color(adapter,id,&binding,allow_hdr,epoch),
                "nameError":info.err()});
            if !include_binding { output["signal"] = display_signal(path, &modes); }
            if include_binding && !binding.is_empty() { output["binding"] = json!(binding); }
            outputs.push(output);
        }
        Ok(json!(outputs))
    }

    fn find_target(id: &str) -> Result<(LUID, u32, String), String> {
        for p in active_topology()?.paths {
            let t = p.targetInfo;
            if t.targetAvailable != 0 && output_id(t.adapterId, t.id) == id {
                let names = target_name(t.adapterId, t.id).map_err(|_| "无法核对显示输出，请刷新列表")?;
                let path = name(&names.monitorDevicePath);
                if !path.is_empty() && !name(&names.monitorFriendlyDeviceName).is_empty() {
                    return Ok((t.adapterId, t.id, path));
                }
            }
        }
        Err("找不到原显示输出，请刷新列表".into())
    }

    pub(super) fn change_hdr(id: &str, binding: &str, expected: bool, enabled: bool, epoch: u64) -> Result<(), String> {
        if id.len() > 32 || binding.len() != 16 || expected == enabled {
            return Err("HDR 请求无效，请刷新列表".into());
        }
        let _lock = HDR_WRITE_LOCK.try_lock().map_err(|_| "另一项 HDR 切换尚未完成")?;
        crate::hdr_write::once(
            || crate::lifecycle::unchanged(epoch),
            || {
                let (adapter, target, path) = find_target(id)?;
                if binding_key(adapter, target, &path, epoch) != binding {
                    return Err("显示输出已变化，未切换 HDR。请刷新列表".into());
                }
                let before = modern_color(adapter, target).map_err(|_| "无法读取独立 HDR 状态，未切换")?;
                if control_state(before.flags, before.active_mode) != Some(expected) {
                    return Err("HDR 状态或权限已变化，未切换。请刷新列表".into());
                }
                // The path number may have been reused while reading the HDR state.
                let (next_adapter, next_id, next_path) = find_target(id)?;
                if binding_key(next_adapter, next_id, &next_path, epoch) != binding {
                    return Err("显示输出已变化，未切换 HDR。请刷新列表".into());
                }
                Ok((next_adapter, next_id))
            },
            |(adapter, target)| {
                let packet = SetHdr { header: header(SET_HDR_STATE, size_of::<SetHdr>(), *adapter, *target),
                    flags: u32::from(enabled) };
                // The repr(C) packet starts with the header and includes the HDR-only payload.
                let code = unsafe { DisplayConfigSetDeviceInfo(std::ptr::addr_of!(packet).cast()) };
                if code == 0 { Ok(()) } else {
                    Err(format!("Windows 未确认 HDR 请求（错误 {code}）。请刷新列表检查状态"))
                }
            },
            |_, current| {
                // A driver may report the old mode for a short time. Retry reads only.
                for _ in 0..5 {
                    std::thread::sleep(Duration::from_millis(200));
                    if !current() { return false; }
                    let Ok((adapter, target, path)) = find_target(id) else { continue; };
                    if binding_key(adapter, target, &path, epoch) != binding { return false; }
                    if let Ok(after) = modern_color(adapter, target) {
                        if control_state(after.flags, after.active_mode) == Some(enabled) {
                            return find_target(id).is_ok_and(|(a, t, p)|
                                binding_key(a, t, &p, epoch) == binding);
                        }
                    }
                }
                false
            },
        )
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
        fn hdr_write_requires_capability_policy_and_consistent_state() {
            assert_eq!(size_of::<SetHdr>(), 24);
            assert_eq!(std::mem::offset_of!(SetHdr, flags), 20);
            assert_eq!(control_state(HDR_SUPPORTED, 0), Some(false));
            assert_eq!(control_state(HDR_SUPPORTED, 1), Some(false));
            assert_eq!(control_state(HDR_SUPPORTED | HDR_USER_ENABLED, 2), Some(true));
            assert_eq!(control_state(HDR_SUPPORTED | LIMITED_BY_POLICY, 0), None);
            assert_eq!(control_state(0, 0), None);
            assert_eq!(control_state(HDR_SUPPORTED, 2), None);
            assert_eq!(control_state(HDR_SUPPORTED | HDR_USER_ENABLED, 0), None);
            assert_eq!(control_state(HDR_SUPPORTED, 99), None);
            let adapter = LUID { HighPart: 0, LowPart: 7 };
            assert_ne!(binding_key(adapter, 1, "a", 0), binding_key(adapter, 2, "a", 0));
            assert_ne!(binding_key(adapter, 1, "a", 0), binding_key(adapter, 1, "b", 0));
            assert_ne!(binding_key(adapter, 1, "a", 0), binding_key(adapter, 1, "a", 1));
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
