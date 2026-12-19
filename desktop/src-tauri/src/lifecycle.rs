//! Invalidate device authorization and cached discovery across Windows power transitions.
use std::sync::atomic::{AtomicU64, Ordering};

static EPOCH: AtomicU64 = AtomicU64::new(0);

pub fn epoch() -> u64 { EPOCH.load(Ordering::Acquire) }
pub fn invalidate() { EPOCH.fetch_add(1, Ordering::AcqRel); }
pub fn unchanged(previous: u64) -> bool { epoch() == previous }

/// PBT_APMSUSPEND (4), PBT_APMRESUMESUSPEND (7), PBT_APMRESUMEAUTOMATIC (18).
pub fn is_power_transition(wparam: usize) -> bool {
    matches!(wparam, 4 | 7 | 18)
}

#[cfg(windows)]
mod power_observer {
    use std::cell::RefCell;
    use tauri::WebviewWindow;
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        UI::{
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::{WM_NCDESTROY, WM_POWERBROADCAST},
        },
    };

    const SUBCLASS_ID: usize = 0x524d_5350;

    thread_local! {
        static ON_TRANSITION: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
    }

    unsafe extern "system" fn subclass(
        hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM, id: usize, _: usize,
    ) -> LRESULT {
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(hwnd, Some(subclass), id);
            ON_TRANSITION.with(|slot| { slot.borrow_mut().take(); });
            return DefSubclassProc(hwnd, msg, w, l);
        }
        if msg == WM_POWERBROADCAST && super::is_power_transition(w) {
            super::invalidate();
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                ON_TRANSITION.with(|slot| {
                    if let Some(callback) = slot.borrow().as_ref() {
                        callback();
                    }
                });
            }));
        }
        DefSubclassProc(hwnd, msg, w, l)
    }

    pub fn install(window: &WebviewWindow, on_transition: impl Fn() + 'static) -> Result<(), String> {
        let hwnd = window.hwnd().map_err(|e| e.to_string())?.0 as HWND;
        ON_TRANSITION.with(|slot| *slot.borrow_mut() = Some(Box::new(on_transition)));
        if unsafe { SetWindowSubclass(hwnd, Some(subclass), SUBCLASS_ID, 0) } == 0 {
            ON_TRANSITION.with(|slot| { slot.borrow_mut().take(); });
            return Err("Power transition observer unavailable".into());
        }
        Ok(())
    }
}

#[cfg(windows)]
pub fn install_power_observer(
    window: &tauri::WebviewWindow, on_transition: impl Fn() + 'static,
) -> Result<(), String> {
    power_observer::install(window, on_transition)
}

#[cfg(not(windows))]
pub fn install_power_observer(
    _window: &tauri::WebviewWindow, _on_transition: impl Fn() + 'static,
) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_broadcast_filter_and_epoch_invalidation() {
        assert!(is_power_transition(4));
        assert!(is_power_transition(7));
        assert!(is_power_transition(18));
        assert!(!is_power_transition(0));
        assert!(!is_power_transition(10));
        let before = epoch();
        assert!(unchanged(before));
        invalidate();
        assert!(!unchanged(before));
        assert!(epoch() > before);
    }
}
