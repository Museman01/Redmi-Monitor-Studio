use crate::model::{self, Preview};
use std::{cell::RefCell, io, process::ExitCode, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
    Graphics::Gdi::{GetStockObject, GetSysColorBrush, COLOR_WINDOW, DEFAULT_GUI_FONT},
    System::LibraryLoader::GetModuleHandleW,
    UI::Input::KeyboardAndMouse::SetFocus,
    UI::WindowsAndMessaging::*,
};

#[cfg(feature = "windows-fixture-tray")]
mod tray;
#[cfg(feature = "windows-fixture-tray")]
use tray::Tray;

struct Host {
    model: Preview,
    buttons: [HWND; 7],
    page_title: HWND,
    content: HWND,
}

thread_local! {
    // Used only by this one UI thread/window. Never hold a borrow across Win32
    // calls that can synchronously re-enter the window procedure.
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

unsafe extern "system" fn window_proc(
    hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM,
) -> LRESULT {
    #[cfg(feature = "windows-fixture-tray")]
    if message == tray::CALLBACK {
        unsafe { tray::notify(hwnd, lparam) };
        return 0;
    }
    match message {
        WM_COMMAND if (wparam >> 16) & 0xffff == BN_CLICKED as usize && lparam != 0 => {
            let id = wparam as u16;
            let rendered = HOST.with(|slot| {
                let mut slot = slot.borrow_mut();
                let host = slot.as_mut()?;
                let index = usize::from(id.checked_sub(model::FIRST_NAV_ID)?);
                // Accept only the matching local navigation button, not menu or
                // accelerator commands and not a notification from another HWND.
                if host.buttons.get(index).copied() != Some(lparam as HWND) ||
                    !host.model.navigate(id)
                {
                    return None;
                }
                Some((host.page_title, host.content, host.model.view()))
            });
            if let Some((title, content, view)) = rendered {
                unsafe { render(title, content, &view) };
                return 0;
            }
        }
        WM_DESTROY => {
            #[cfg(feature = "windows-fixture-tray")]
            unsafe { tray::remove(hwnd) };
            HOST.with(|slot| *slot.borrow_mut() = None);
            unsafe { PostQuitMessage(0) };
            return 0;
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

unsafe fn render(title: HWND, content: HWND, view: &model::View) {
    unsafe {
        SetWindowTextW(title, wide(&format!("Current page: {}", model::label(view.page))).as_ptr());
        SetWindowTextW(content, wide(&view.content).as_ptr());
    }
}

// All HWNDs created here are owned by the top-level window. The stock font
// is borrowed; neither it nor the system background brush needs destruction.
unsafe fn child(
    parent: HWND, instance: HINSTANCE, class: &str, text: &str,
    style: WINDOW_STYLE, rect: [i32; 4], id: u16,
) -> io::Result<HWND> {
    let [x, y, width, height] = rect;
    let handle = unsafe {
        CreateWindowExW(0, wide(class).as_ptr(), wide(text).as_ptr(), WS_CHILD | WS_VISIBLE | style,
            x, y, width, height, parent, usize::from(id) as HMENU, instance, null_mut())
    };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    unsafe {
        SendMessageW(handle, WM_SETFONT, GetStockObject(DEFAULT_GUI_FONT) as WPARAM, 0);
    }
    Ok(handle)
}

unsafe fn populate(hwnd: HWND, instance: HINSTANCE) -> io::Result<Host> {
    let model = Preview::new();
    let view = model.view();
    let mut buttons = [null_mut(); 7];

    unsafe {
        child(hwnd, instance, "STATIC", model::BANNER, 0, [20, 16, 510, 22], 0)?;
        child(hwnd, instance, "STATIC", "Pages", 0, [20, 54, 130, 19], 0)?;
        for (index, (page, enabled)) in view.buttons.iter().copied().enumerate() {
            let style = WS_TABSTOP | if enabled { 0 } else { WS_DISABLED };
            buttons[index] = child(hwnd, instance, "BUTTON", model::label(page), style,
                [20, 77 + 34 * index as i32, 128, 29], model::FIRST_NAV_ID + index as u16)?;
        }
        let page_title = child(hwnd, instance, "STATIC", "", 0, [170, 54, 365, 20], 0)?;
        let content = child(hwnd, instance, "STATIC", "", 0, [170, 78, 365, 234], 0)?;
        child(hwnd, instance, "STATIC", model::FOOTER, 0, [20, 331, 515, 22], 0)?;
        render(page_title, content, &view);
        Ok(Host { model, buttons, page_title, content })
    }
}

unsafe fn run_window(_enable_tray: bool) -> io::Result<()> {
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        if instance.is_null() {
            return Err(io::Error::last_os_error());
        }
        let class = wide("GProOfflineFixturePreviewWindow");
        let registered = RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: GetSysColorBrush(COLOR_WINDOW),
            lpszClassName: class.as_ptr(),
            ..Default::default()
        });
        if registered == 0 {
            return Err(io::Error::last_os_error());
        }
        // A fixed-size shell keeps the seven controls reachable without
        // depending on a monitor/work-area probe or persisting placement.
        let hwnd = CreateWindowExW(
            0, class.as_ptr(), wide(model::TITLE).as_ptr(),
            WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            CW_USEDEFAULT, CW_USEDEFAULT, 570, 417,
            null_mut(), null_mut(), instance, null_mut(),
        );
        if hwnd.is_null() {
            return Err(io::Error::last_os_error());
        }
        let host = match populate(hwnd, instance) {
            Ok(host) => host,
            Err(error) => { DestroyWindow(hwnd); return Err(error); }
        };
        let first_button = host.buttons[0];
        HOST.with(|slot| *slot.borrow_mut() = Some(host));
        #[cfg(feature = "windows-fixture-tray")]
        let _tray = if _enable_tray {
            match Tray::register(hwnd) {
                Ok(tray) => Some(tray),
                Err(error) => {
                    if IsWindow(hwnd) != 0 {
                        DestroyWindow(hwnd);
                    }
                    return Err(error);
                }
            }
        } else {
            None
        };
        ShowWindow(hwnd, SW_SHOWNORMAL);
        SetFocus(first_button);
        let mut msg = MSG::default();
        loop {
            match GetMessageW(&mut msg, null_mut(), 0, 0) {
                -1 => {
                    let error = io::Error::last_os_error();
                    DestroyWindow(hwnd);
                    return Err(error);
                }
                0 => return Ok(()),
                _ => if IsDialogMessageW(hwnd, &msg) == 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                },
            }
        }
    }
}

pub fn run(_enable_tray: bool) -> ExitCode {
    match unsafe { run_window(_enable_tray) } {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            unsafe {
                MessageBoxW(null_mut(), wide(&format!("Unable to open the offline preview.\r\n{error}")).as_ptr(),
                    wide(model::TITLE).as_ptr(), MB_OK | MB_ICONERROR);
            }
            ExitCode::FAILURE
        }
    }
}
