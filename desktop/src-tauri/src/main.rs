#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use redmi_wire_core::adb::Adb;
use std::time::Duration;

#[tauri::command]
async fn diagnose(address: String) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let adb = Adb::new(&address, "adb", Duration::from_secs(10)).map_err(|e| e.to_string())?;
        adb.connect().map_err(|e| e.to_string())?;
        Ok(adb.diagnose())
    }).await.map_err(|e| e.to_string())?
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![diagnose])
        .run(tauri::generate_context!())
        .expect("could not run Monitor Studio");
}
