//! One opt-in notification icon, owned by the fixture window's UI thread.
use super::{wide, HOST};
use std::{cell::Cell, io, mem::size_of, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, RECT},
    UI::{Shell::*, WindowsAndMessaging::*},
};

pub(super) const CALLBACK: u32 = WM_APP + 1;
const ICON_ID: u16 = 1;
const NIN_KEYSELECT: u32 = NIN_SELECT + 1; // shellapi.h: NIN_SELECT | NINF_KEY
const OPEN: u32 = 1;
const EXIT: u32 = 2;
const TIP: &str = "GPro | Offline fixture (fictional data)";

thread_local! {
    static OWNER: Cell<HWND> = const { Cell::new(null_mut()) };
    static MENU_OPEN: Cell<bool> = const { Cell::new(false) };
}

fn data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: u32::from(ICON_ID),
        ..Default::default()
    }
}

pub(super) struct Tray(HWND);

impl Tray {
    pub(super) unsafe fn register(hwnd: HWND) -> io::Result<Self> {
        let mut data = data(hwnd);
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = CALLBACK;
        // Shared system icon. Its lifetime is managed by Windows.
        data.hIcon = unsafe { LoadIconW(null_mut(), IDI_APPLICATION) };
        let mut tip = [0; 128];
        for (dest, src) in tip[..127].iter_mut().zip(TIP.encode_utf16()) {
            *dest = src;
        }
        data.szTip = tip;
        if data.hIcon.is_null() || unsafe { Shell_NotifyIconW(NIM_ADD, &data) } == 0 {
            return Err(io::Error::other("Could not add the offline fixture icon"));
        }

        // No callbacks are accepted until version 4 is established. A failed
        // negotiation (or reentrant owner destruction) rolls back the add.
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        if unsafe { Shell_NotifyIconW(NIM_SETVERSION, &data) } == 0
            || unsafe { IsWindow(hwnd) } == 0
        {
            unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
            return Err(io::Error::other("Could not initialize the offline fixture icon"));
        }
        OWNER.set(hwnd);
        Ok(Self(hwnd))
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // Fallback for a message loop exit without WM_DESTROY.
        unsafe { remove(self.0) };
    }
}

pub(super) unsafe fn remove(hwnd: HWND) {
    if OWNER.get() == hwnd {
        // Clear ownership before a Shell call can re-enter the procedure.
        OWNER.set(null_mut());
        unsafe { Shell_NotifyIconW(NIM_DELETE, &data(hwnd)) };
    }
}

pub(super) unsafe fn notify(hwnd: HWND, notification: LPARAM) {
    let icon = ((notification as usize >> 16) & 0xffff) as u16;
    if icon != ICON_ID || OWNER.get() != hwnd || MENU_OPEN.get() {
        return;
    }
    match u32::from(notification as u16) {
        NIN_SELECT | NIN_KEYSELECT => unsafe { show_preview(hwnd) },
        WM_CONTEXTMENU => unsafe { show_menu(hwnd) },
        _ => {}
    }
}

unsafe fn show_preview(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        if OWNER.get() == hwnd {
            SetForegroundWindow(hwnd);
        }
    }
}

struct Menu(HMENU);

impl Drop for Menu {
    fn drop(&mut self) {
        unsafe { DestroyMenu(self.0) };
    }
}

struct MenuGuard;

impl Drop for MenuGuard {
    fn drop(&mut self) {
        MENU_OPEN.set(false);
    }
}

unsafe fn append(menu: &Menu, flags: u32, id: u32, label: &str) -> bool {
    // AppendMenuW copies the string; the UTF-16 buffer lives for the call.
    unsafe { AppendMenuW(menu.0, flags, id as usize, wide(label).as_ptr()) != 0 }
}

unsafe fn show_menu(hwnd: HWND) {
    MENU_OPEN.set(true);
    let _guard = MenuGuard;
    // Take an owned snapshot before any reentrant calls, including the modal
    // popup loop. No reference into HOST crosses a Win32 call.
    let labels = HOST.with(|slot| slot.borrow().as_ref().map(|host| host.model.tray_labels()));
    let Some(labels) = labels else { return };

    unsafe {
        let mut rect = RECT::default();
        // WM_CONTEXTMENU does not promise version-4 anchor coordinates. Ask
        // the Shell for this icon's screen rect (also for keyboard requests).
        if Shell_NotifyIconGetRect(
            &NOTIFYICONIDENTIFIER {
                cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
                hWnd: hwnd,
                uID: u32::from(ICON_ID),
                ..Default::default()
            },
            &mut rect,
        ) < 0 || OWNER.get() != hwnd {
            return;
        }
        let handle = CreatePopupMenu();
        if handle.is_null() {
            return;
        }
        let menu = Menu(handle);
        if !append(&menu, MF_STRING | MF_GRAYED, 0, TIP)
            || !labels.iter().all(|label| append(&menu, MF_STRING | MF_GRAYED, 0, label))
            || AppendMenuW(handle, MF_SEPARATOR, 0, std::ptr::null()) == 0
            || !append(&menu, MF_STRING, OPEN, "Open preview")
            || !append(&menu, MF_STRING, EXIT, "Exit preview")
            || OWNER.get() != hwnd
            || SetForegroundWindow(hwnd) == 0
            || OWNER.get() != hwnd
        {
            return;
        }

        // Return a selection directly, not an ambient WM_COMMAND. No
        // action can run if the window was destroyed during the modal loop.
        let command = TrackPopupMenu(
            handle, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            rect.left, rect.top, 0, hwnd, std::ptr::null(),
        ) as u32;
        drop(menu);
        if OWNER.get() == hwnd {
            PostMessageW(hwnd, WM_NULL, 0, 0); // Shell popup dismissal contract.
            match command {
                OPEN => show_preview(hwnd),
                EXIT => { DestroyWindow(hwnd); }
                _ => { Shell_NotifyIconW(NIM_SETFOCUS, &data(hwnd)); }
            }
        }
    }
}
