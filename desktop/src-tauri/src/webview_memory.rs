//! Event-driven WebView2 memory targets. No suspension, trimming or polling.
use tauri::WebviewWindow;

fn low_target(hidden:bool,minimized:bool,normal_only:bool)->bool{
    !normal_only&&(hidden||minimized)
}

#[cfg(windows)]
pub fn sync(window:&WebviewWindow){
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19,COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows_core::Interface;
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsWindow,IsWindowVisible,IsIconic};
    let Ok(hwnd)=window.hwnd() else{return};
    // Only an integer HWND crosses the dispatcher; COM stays on its owning thread.
    let handle=hwnd.0 as usize;
    let _=window.with_webview(move|view|{
        let hwnd=handle as windows_sys::Win32::Foundation::HWND;
        if unsafe{IsWindow(hwnd)}==0{return}
        // Read the real native state at execution, not a possibly stale frontend hint.
        let hidden=unsafe{IsWindowVisible(hwnd)}==0;
        let minimized=unsafe{IsIconic(hwnd)}!=0;
        let mode=std::env::var("RMS_MEASURE_MEMORY_TARGET").ok();
        let low=low_target(hidden,minimized,mode.as_deref()==Some("normal"));
        let target=if low{COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW}else{COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL};
        let result=(||->windows_core::Result<()>{
            let core=unsafe{view.controller().CoreWebView2()}?;
            let core:ICoreWebView2_19=core.cast()?;
            let mut current=COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL;
            unsafe{
                core.MemoryUsageTargetLevel(&mut current)?;
                if current!=target{core.SetMemoryUsageTargetLevel(target)?;}
                core.MemoryUsageTargetLevel(&mut current)?;
            }
            if current!=target{return Err(windows_core::Error::from_hresult(windows_core::HRESULT(0x80004005u32 as i32)))}
            Ok(())
        })();
        // Optional local benchmark evidence, never written in normal operation.
        // No paths, credentials or device state in the trace.
        if matches!(mode.as_deref(),Some("normal"|"adaptive")){
            if let Some(dir)=std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").map(std::path::PathBuf::from){
                if dir.is_dir()&&dir.file_name().and_then(|n|n.to_str()).is_some_and(|n|n.starts_with("rms-measure-")){
                    let state=if result.is_err(){"unavailable"}else if low{"low"}else{"normal"};
                    let _=std::fs::write(dir.join("rms-memory-target.txt"),state);
                }
            }
        }
    });
}
#[cfg(not(windows))]
pub fn sync(_window:&WebviewWindow){}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn normal_visible_low_hidden_or_minimized(){
        assert!(!low_target(false,false,false));
        assert!(low_target(true,false,false));
        assert!(low_target(false,true,false));
        assert!(low_target(true,true,false));
        for (h,m) in [(false,false),(true,false),(false,true),(true,true)]{
            assert!(!low_target(h,m,true));
        }
    }
}
