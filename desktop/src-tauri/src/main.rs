#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use redmi_wire_core::live::LiveDevice;
use serde_json::{json, Value};
use std::{sync::{Arc, Mutex}, time::Duration};

#[derive(Default)]
struct Session {
    generation: u32,
    device: Option<LiveDevice>,
}
type Shared = Arc<Mutex<Session>>;

#[tauri::command]
async fn diagnose(address: String, state: tauri::State<'_, Shared>) -> Result<Value, String> {
    let shared = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || {
        let mut session = shared.lock().map_err(|_| "Session lock failed")?;
        session.device = None;
        session.generation = session.generation.checked_add(1).ok_or("Session counter exhausted")?;
        let (device, report) = LiveDevice::connect(&address, "adb", Duration::from_secs(10))?;
        let result = json!({"session": session.generation, "canSwitch": device.can_switch(), "report": report});
        session.device = Some(device);
        Ok(result)
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn switch_source(session_id: u32, source: u8, state: tauri::State<'_, Shared>) -> Result<u8, String> {
    let shared = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || {
        let mut session = shared.lock().map_err(|_| "Session lock failed")?;
        if session.generation != session_id { return Err("Stale connection; reconnect".into()); }
        let device = session.device.take().ok_or("Reconnect before control")?;
        let result = device.switch_source(source);
        if result.is_ok() { session.device = Some(device); }
        result
    }).await.map_err(|e| e.to_string())?
}

fn main() {
    tauri::Builder::default()
        .manage(Shared::default())
        .invoke_handler(tauri::generate_handler![diagnose, switch_source])
        .run(tauri::generate_context!())
        .expect("could not run Monitor Studio");
}
