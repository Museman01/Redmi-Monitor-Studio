//! Opt-in native foreground event observer. Only the offline virtual lab is reachable.
use redmi_wire_core::{event_gate::EventGate, lab::Trigger, lab_store::LabStore, simulation::Event};
use serde_json::{json, Value};
use std::{sync::{Arc, Mutex}, thread::JoinHandle};

type SharedLab = Arc<Mutex<LabStore>>;
#[derive(Default)]
struct Status {
    latest: Option<String>,
    changes: u64,
    dispatched: u64,
    dropped: u64,
    error: Option<String>,
}
#[derive(Default)]
pub struct Observer {
    status: Arc<Mutex<Status>>,
    #[cfg(windows)]
    worker: Option<Worker>,
}
#[cfg(windows)]
struct Worker { id: u32, thread: JoinHandle<()> }

impl Observer {
    pub fn status(&self) -> Result<Value, String> {
        #[cfg(windows)]
        let active = self.worker.as_ref().is_some_and(|w| !w.thread.is_finished());
        #[cfg(not(windows))]
        let active = false;
        let status = self.status.lock().map_err(|_| "Observer status lock failed")?;
        Ok(json!({"active":active,"supported":cfg!(windows),"latest":status.latest,
            "changes":status.changes,"dispatched":status.dispatched,"dropped":status.dropped,"error":status.error}))
    }

    #[cfg(windows)]
    pub fn set_enabled(&mut self, enabled: bool, lab: SharedLab) -> Result<Value, String> {
        if self.worker.as_ref().is_some_and(|w| w.thread.is_finished()) { self.stop()?; }
        if enabled && self.worker.is_none() {
            self.status = Arc::new(Mutex::new(Status::default()));
            self.worker = Some(platform::start(lab, Arc::clone(&self.status))?);
        } else if !enabled { self.stop()?; }
        self.status()
    }
    #[cfg(not(windows))]
    pub fn set_enabled(&mut self, enabled: bool, _lab: SharedLab) -> Result<Value, String> {
        if enabled { return Err("Windows foreground events unavailable on this OS".into()); }
        self.status()
    }

    #[cfg(windows)]
    fn stop(&mut self) -> Result<(), String> {
        if let Some(worker) = self.worker.take() {
            if !worker.thread.is_finished() && !platform::quit(worker.id) {
                if !worker.thread.is_finished() {
                    self.worker = Some(worker);
                    return Err("Could not stop foreground observer".into());
                }
            }
            worker.thread.join().map_err(|_| "Observer thread failed")?;
        }
        // Clear process name immediately on disable.
        if let Ok(mut s) = self.status.lock() { s.latest = None; }
        Ok(())
    }
}

#[cfg(windows)]
impl Drop for Observer { fn drop(&mut self) { let _ = self.stop(); } }

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{cell::RefCell, mem::zeroed, path::Path, ptr::null_mut, sync::mpsc::sync_channel, thread};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HWND},
        System::Threading::{GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION},
        UI::{
            Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK},
            WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId, GetMessageW, PeekMessageW,
                PostThreadMessageW, TranslateMessage, DispatchMessageW, MSG, PM_NOREMOVE, WM_QUIT,
                EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT},
        },
    };

    struct Context { gate: EventGate, lab: SharedLab, status: Arc<Mutex<Status>> }
    thread_local! { static CONTEXT: RefCell<Option<Context>> = const { RefCell::new(None) }; }

    fn process_name(hwnd: HWND) -> Option<String> {
        if hwnd.is_null() { return None; }
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid); }
        if pid == 0 { return None; }
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() { return None; }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) };
        unsafe { CloseHandle(handle); }
        if ok == 0 || len == 0 || len as usize > buf.len() { return None; }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        let name = Path::new(&path).file_name()?.to_str()?.to_ascii_lowercase();
        if name.len() > 128 || name.chars().any(char::is_control) { return None; }
        Some(name)
    }

    fn observe(hwnd: HWND) {
        CONTEXT.with(|cell| {
            let Ok(mut slot) = cell.try_borrow_mut() else { return };
            let Some(ctx) = slot.as_mut() else { return };
            let Some(name) = process_name(hwnd) else {
                // Unknown process breaks continuity: next readable app rebaselines.
                ctx.gate.reset();
                if let Ok(mut s) = ctx.status.lock() { s.latest = None; }
                return;
            };
            let edge = ctx.gate.foreground(&name);
            if let Ok(mut s) = ctx.status.lock() { s.latest = Some(name); }
            let Some(Event::ForegroundApp(app)) = edge else { return };
            if let Ok(mut s) = ctx.status.lock() { s.changes = s.changes.saturating_add(1); }
            // Never wait behind a disk write or native command inside the hook.
            // A busy lab drops the event rather than replaying stale focus later.
            let result = match ctx.lab.try_lock() {
                Ok(mut lab) => Some(lab.dispatch_event(Trigger::ForegroundApp(app))),
                Err(_) => None,
            };
            if let Ok(mut s) = ctx.status.lock() {
                match result {
                    Some(Ok(_)) => s.dispatched = s.dispatched.saturating_add(1),
                    Some(Err(e)) => { s.dropped = s.dropped.saturating_add(1); s.error = Some(e); }
                    None => s.dropped = s.dropped.saturating_add(1),
                }
            };
        });
    }

    unsafe extern "system" fn callback(_: HWINEVENTHOOK, _: u32, hwnd: HWND, _: i32, _: i32, _: u32, _: u32) {
        // Never unwind through a Windows callback.
        let _ = std::panic::catch_unwind(|| {
            // A queued notification may describe a window that is no longer foreground.
            if hwnd==unsafe{GetForegroundWindow()}{observe(hwnd);}
        });
    }

    pub(super) fn quit(id: u32) -> bool {
        unsafe { PostThreadMessageW(id, WM_QUIT, 0, 0) != 0 }
    }

    pub(super) fn start(lab: SharedLab, status: Arc<Mutex<Status>>) -> Result<Worker, String> {
        let (ready_tx, ready_rx) = sync_channel::<Result<u32, String>>(1);
        let thread = thread::Builder::new().name("foreground-events".into()).spawn(move || {
            unsafe {
                let mut message: MSG = zeroed();
                // Create the message queue before publishing the thread ID.
                PeekMessageW(&mut message, null_mut(), 0, 0, PM_NOREMOVE);
                CONTEXT.with(|slot| *slot.borrow_mut() = Some(Context {gate:EventGate::default(),lab,status:Arc::clone(&status)}));
                let hook = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, null_mut(),
                    Some(callback), 0, 0, WINEVENT_OUTOFCONTEXT);
                if hook.is_null() {
                    let _ = ready_tx.send(Err(std::io::Error::last_os_error().to_string()));
                    return;
                }
                observe(GetForegroundWindow());
                if ready_tx.send(Ok(GetCurrentThreadId())).is_ok() {
                    loop {
                        let result = GetMessageW(&mut message, null_mut(), 0, 0);
                        if result <= 0 {
                            if result < 0 { if let Ok(mut s)=status.lock() {s.error=Some(std::io::Error::last_os_error().to_string());} }
                            break;
                        }
                        TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                }
                UnhookWinEvent(hook);
                CONTEXT.with(|slot| *slot.borrow_mut()=None);
            }
        }).map_err(|e|e.to_string())?;
        match ready_rx.recv() {
            Ok(Ok(id)) => Ok(Worker{id,thread}),
            Ok(Err(e)) => {let _=thread.join();Err(e)},
            Err(e) => {let _=thread.join();Err(e.to_string())}
        }
    }
}
