#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod agent_worker;
mod offline_startup;
mod agent_read_only_startup;
mod foreground;
mod time_observer;
mod hdr_observer;
mod display_query;
#[allow(dead_code)] // Pure adapter; not wired to any command or observer.
mod windows_color_evidence;
mod ble;
mod webview_memory;
mod lifecycle;
mod fixture_preview;
mod desktop_preferences;
use foreground::Observer;
use redmi_wire_core::{live::LiveDevice, lab::Request, lab_store::LabStore};
use serde_json::{json, Value};
use tauri::{Manager, menu::{Menu, MenuItem}, tray::{TrayIconBuilder, TrayIconEvent, MouseButton, MouseButtonState}};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use std::{sync::{Arc, Mutex}, time::Duration};

#[derive(Default)]
struct Session {
    generation: u32,
    device: Option<LiveDevice>,
    authorized: bool,
    epoch: u64,
}
type Shared = Arc<Mutex<Session>>;
impl Session{
    fn check_epoch(&mut self)->Result<(),String>{
        self.check_epoch_against(lifecycle::epoch())
    }
    fn check_epoch_against(&mut self, current:u64)->Result<(),String>{
        if self.epoch==current{Ok(())}else{
            self.device=None;self.authorized=false;
            Err("系统电源状态已变化，请重新连接".into())
        }
    }
}
#[tauri::command]
fn connection_epoch()->String{lifecycle::epoch().to_string()}

#[tauri::command]
async fn diagnose(address: String, retry: Option<bool>, state: tauri::State<'_, Shared>, busy:tauri::State<'_,DeviceBusy>) -> Result<Value, String> {
    let _guard=device_guard(busy.inner())?;
    let shared = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || {
        let mut session = shared.lock().map_err(|_| "Session lock failed")?;
        session.device = None;
        session.authorized = false;
        session.generation = session.generation.checked_add(1).ok_or("Session counter exhausted")?;
        let epoch=lifecycle::epoch();
        let (device, report) = if retry.unwrap_or(false) {
            LiveDevice::reconnect(&address, "adb", Duration::from_secs(10))?
        } else { LiveDevice::connect(&address, "adb", Duration::from_secs(10))? };
        if !lifecycle::unchanged(epoch){return Err("系统电源状态已变化，请重新连接".into())}
        session.epoch=epoch;
        let result = json!({"session": session.generation, "epoch":epoch.to_string(), "canSwitch": device.can_switch(), "bound":device.has_binding(), "capabilities":device.capabilities(), "report": report});
        session.device = Some(device);
        Ok(result)
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn inspect_lan_remote(ip: String, busy: tauri::State<'_, DeviceBusy>) -> Result<Value, String> {
    let _guard = device_guard(busy.inner())?;
    let epoch = lifecycle::epoch();
    tauri::async_runtime::spawn_blocking(move || {
        let observed = redmi_wire_core::lan_remote::inspect(&ip, || lifecycle::unchanged(epoch))?;
        if !lifecycle::unchanged(epoch) { return Err("连接已失效，请重新读取。".into()); }
        Ok(observed)
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn step_lan_volume(ip: String, name: String, expected: u64, up: bool, confirmed: bool,
  busy: tauri::State<'_, DeviceBusy>) -> Result<u64, String> {
    if !confirmed { return Err("请确认目标和音量操作。".into()); }
    let _guard = device_guard(busy.inner())?;
    let epoch = lifecycle::epoch();
    tauri::async_runtime::spawn_blocking(move || {
        redmi_wire_core::lan_remote::change_volume(&ip, &name, expected, up, || lifecycle::unchanged(epoch))
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn target_lan_volume(ip:String,name:String,expected:u64,target:u64,confirmed:bool,
  busy:tauri::State<'_,DeviceBusy>)->Result<redmi_wire_core::lan_remote::VolumeTarget,String>{
    if !confirmed{return Err("请确认目标设备和音量。".into());}
    let _guard=device_guard(busy.inner())?;
    let epoch=lifecycle::epoch();
    tauri::async_runtime::spawn_blocking(move||{
        redmi_wire_core::lan_remote::set_volume_target(&ip,&name,expected,target,||lifecycle::unchanged(epoch))
    }).await.map_err(|e|e.to_string())?
}

#[tauri::command]
async fn discover_adb(busy:tauri::State<'_,DeviceBusy>) -> Result<Value, String> {
    let _guard=device_guard(busy.inner())?;
    tauri::async_runtime::spawn_blocking(|| {
        let result = redmi_wire_core::adb::discover(std::path::Path::new("adb"), Duration::from_secs(5)).map_err(|e| e.to_string())?;
        serde_json::to_value(result).map_err(|e| e.to_string())
    }).await.map_err(|e| e.to_string())?
}
#[tauri::command]
async fn close_session(session_id: u32, state: tauri::State<'_, Shared>) -> Result<(), String> {
    let shared=Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || {
        let mut session=shared.lock().map_err(|_| "Session lock failed")?;
        if session.generation != session_id { return Err("Stale connection".into()); }
        session.device=None;
        session.authorized=false;
        session.generation=session.generation.checked_add(1).ok_or("Session counter exhausted")?;
        Ok(())
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn authorize_source(session_id:u32,enabled:bool,state:tauri::State<'_,Shared>, busy:tauri::State<'_,DeviceBusy>)->Result<bool,String>{
    let _guard=device_guard(busy.inner())?;
    let shared=Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move||{
        let mut session=shared.lock().map_err(|_|"Session lock failed")?;
        if session.generation!=session_id{return Err("Stale connection".into())}
        session.check_epoch()?;
        if enabled && !session.device.as_ref().is_some_and(LiveDevice::can_switch){return Err("Device is not eligible for source control".into())}
        session.authorized=enabled;
        Ok(session.authorized)
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
async fn vendor_probe(session_id:u32,state:tauri::State<'_,Shared>, busy:tauri::State<'_,DeviceBusy>)->Result<Value,String>{
    let _guard=device_guard(busy.inner())?;
    let shared=Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move||{
        let mut session=shared.lock().map_err(|_|"Session lock failed")?;
        if session.generation!=session_id{return Err("Stale connection".into())}
        session.check_epoch()?;
        let device=session.device.as_ref().ok_or("Reconnect before probe")?;
        let result=device.vendor_probe();
        session.check_epoch()?;
        if result.is_err(){session.device=None;session.authorized=false;}
        result
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
async fn picture_evidence(session_id:u32,state:tauri::State<'_,Shared>,busy:tauri::State<'_,DeviceBusy>)->Result<Value,String>{
    let _guard=device_guard(busy.inner())?;
    let shared=Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move||{
        let mut session=shared.lock().map_err(|_|"Session lock failed")?;
        if session.generation!=session_id{return Err("Stale connection".into())}
        session.check_epoch()?;
        let epoch=session.epoch;
        let device=session.device.as_ref().ok_or("Reconnect before capture")?;
        let result=device.picture_evidence(||lifecycle::unchanged(epoch));
        session.check_epoch()?;
        if result.is_err(){session.device=None;session.authorized=false;}
        result
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
async fn switch_source(session_id: u32, source: u8, state: tauri::State<'_, Shared>, busy:tauri::State<'_,DeviceBusy>) -> Result<u8, String> {
    let _guard=device_guard(busy.inner())?;
    let shared = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || {
        let mut session = shared.lock().map_err(|_| "Session lock failed")?;
        if session.generation != session_id { return Err("Stale connection; reconnect".into()); }
        session.check_epoch()?;
        if !session.authorized {return Err("Explicit control authorization required".into())}
        let device = session.device.take().ok_or("Reconnect before control")?;
        let epoch=session.epoch;
        let result = device.switch_source_guarded(source,move||lifecycle::unchanged(epoch));
        session.check_epoch()?;
        if result.is_ok() { session.device = Some(device); } else {session.authorized=false;}
        result
    }).await.map_err(|e| e.to_string())?
}

// Closed, built-in fixture replay; no managed state or native observer is passed in.
#[tauri::command]
fn preview_fixture_session(scenario: String) -> Result<Value, String> {
    fixture_preview::replay(&scenario)
}

// Opt-in closed drill: no managed state, dispatch, or native observer.
#[tauri::command]
fn preview_fixture_brightness(scenario: String) -> Result<Value, String> {
    fixture_preview::brightness(&scenario)
}

#[tauri::command]
fn preview_fixture_volume(scenario: String) -> Result<Value, String> {
    fixture_preview::volume(&scenario)
}

// Deliberately has no application state, provider, device or endpoint argument.
#[tauri::command]
fn replay_agent_controls(
    window: tauri::WebviewWindow,
    target: redmi_wire_core::desktop_agent_dashboard::control::Control,
    scenario: redmi_wire_core::desktop_agent_dashboard::control_replay::Scenario,
) -> Result<redmi_wire_core::desktop_agent_dashboard::control_replay::Report, String> {
    if window.label() != "main" { return Err("unavailable".into()); }
    redmi_wire_core::desktop_agent_dashboard::control_replay::run(target, scenario)
        .map_err(|_| "离线演练条件不满足".into())
}

// This state is distinct from the actual ADB session. No transport is reachable here.
#[tauri::command]
async fn offline_lab(request: Value, state: tauri::State<'_, Arc<Mutex<LabStore>>>) -> Result<Value, String> {
    let request: Request = serde_json::from_value(request).map_err(|e| e.to_string())?;
    let shared = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || {
        shared.lock().map_err(|_| "Offline lab lock failed")?.execute(request)
    }).await.map_err(|e| e.to_string())?
}

// Planning only. The hardware step still requires the separate BLE
// confirmation and an independently validated live observation receipt.
#[tauri::command]
fn plan_current_rule_event(target: String, lab: tauri::State<'_, Arc<Mutex<LabStore>>>) -> Result<Value, String> {
    lab.try_lock().map_err(|_| "规则数据正在更新，请重试。")?.host_actions(&target)
}

// Explicit rule preview from supplied civil-time facts; never a host event.
#[tauri::command]
fn preview_civil_rule_event(request: Value, lab: tauri::State<'_, Arc<Mutex<LabStore>>>) -> Result<Value, String> {
    lab.try_lock().map_err(|_| "规则数据正在更新，请重试。")?.preview_civil_rules(request)
}

type AgentSelectionOwner = redmi_wire_core::desktop_agent_dashboard::owner::SelectionOwner;
type AgentSelectionStatus = redmi_wire_core::desktop_agent_dashboard::owner::Status;

#[tauri::command]
fn agent_selection_status(window: tauri::WebviewWindow, owner: tauri::State<'_, AgentSelectionOwner>) -> Result<AgentSelectionStatus, String> {
    if window.label() != "main" { return Err("unavailable".into()); }
    owner.status().map_err(|error| format!("{error:?}"))
}

#[tauri::command]
async fn select_agent_candidate(window: tauri::WebviewWindow, revision: u64, generation: u64, id: usize,
    owner: tauri::State<'_, AgentSelectionOwner>, worker: tauri::State<'_, agent_worker::AgentWorker>,
) -> Result<AgentSelectionStatus, String> {
    if window.label() != "main" { return Err("unavailable".into()); }
    let status = owner.select(revision, generation, id).map_err(|error| format!("{error:?}"))?;
    worker.notify_retire();
    Ok(status)
}

#[tauri::command]
async fn cancel_agent_selection(window: tauri::WebviewWindow, revision: u64, generation: u64,
    owner: tauri::State<'_, AgentSelectionOwner>, worker: tauri::State<'_, agent_worker::AgentWorker>,
) -> Result<AgentSelectionStatus, String> {
    if window.label() != "main" { return Err("unavailable".into()); }
    let status = owner.cancel(revision, generation).map_err(|error| format!("{error:?}"))?;
    worker.notify_retire();
    Ok(status)
}

#[tauri::command]
async fn connect_selected_agent(window: tauri::WebviewWindow, revision: u64, generation: u64,
    worker: tauri::State<'_, agent_worker::AgentWorker>,
) -> Result<AgentSelectionStatus, String> {
    if window.label() != "main" { return Err("unavailable".into()); }
    let worker = worker.inner().clone();
    tauri::async_runtime::spawn_blocking(move || worker.connect(revision, generation))
        .await.map_err(|_| "Agent 工作进程不可用")?
}

#[tauri::command]
async fn refresh_agent_dashboard(window: tauri::WebviewWindow, revision: u64, generation: u64,
    worker: tauri::State<'_, agent_worker::AgentWorker>,
) -> Result<redmi_wire_core::desktop_agent_dashboard::worker::ReadSnapshot, String> {
    if window.label() != "main" { return Err("unavailable".into()); }
    let worker = worker.inner().clone();
    tauri::async_runtime::spawn_blocking(move || worker.read(revision, generation))
        .await.map_err(|_| "Agent 工作进程不可用")?
}

#[tauri::command]
async fn read_agent_picture(window: tauri::WebviewWindow, revision: u64, generation: u64,
    worker: tauri::State<'_, agent_worker::AgentWorker>,
) -> Result<redmi_wire_core::desktop_agent_dashboard::worker::PictureSnapshot, String> {
    if window.label() != "main" { return Err("unavailable".into()); }
    let worker = worker.inner().clone();
    tauri::async_runtime::spawn_blocking(move || worker.read_picture(revision, generation))
        .await.map_err(|_| "Agent 工作进程不可用")?
}


type ForegroundObserver = Arc<Mutex<Observer>>;

#[tauri::command]
fn foreground_status(state: tauri::State<'_, ForegroundObserver>) -> Result<Value, String> {
    state.lock().map_err(|_| "Observer lock failed")?.status()
}
#[tauri::command]
async fn set_foreground_observer(enabled: bool, state: tauri::State<'_, ForegroundObserver>,
    lab: tauri::State<'_, Arc<Mutex<LabStore>>>) -> Result<Value, String> {
    let observer = Arc::clone(state.inner());
    let lab = Arc::clone(lab.inner());
    tauri::async_runtime::spawn_blocking(move || {
        let result=observer.lock().map_err(|_| "Observer lock failed")?.set_enabled(enabled,Arc::clone(&lab));
        lab.lock().map_err(|_| "Rule lock failed")?.clear_host_event();
        result
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn windows_displays() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(display_query::query).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn change_windows_hdr(id: String, binding: String, expected: bool, enabled: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || display_query::change_hdr(&id, &binding, expected, enabled))
        .await.map_err(|e| e.to_string())?
}

// Serialize physical ADB/BLE operations across channels; no implicit failover.
#[derive(Default)]
struct DeviceBusy(std::sync::atomic::AtomicBool);
struct DeviceGuard<'a>(&'a std::sync::atomic::AtomicBool);
impl Drop for DeviceGuard<'_> {
    fn drop(&mut self) { self.0.store(false,std::sync::atomic::Ordering::Release); }
}
fn device_guard(busy:&DeviceBusy)->Result<DeviceGuard<'_>,String> {
    busy.0.compare_exchange(false,true,std::sync::atomic::Ordering::AcqRel,std::sync::atomic::Ordering::Acquire)
        .map_err(|_|"Another physical device operation is running".to_string())?;
    Ok(DeviceGuard(&busy.0))
}
#[tauri::command]
async fn scan_ble(busy:tauri::State<'_,DeviceBusy>)->Result<Value,String> {
    let _guard=device_guard(busy.inner())?;
    ble::scan().await
}
#[tauri::command]
async fn probe_ble(address:String,token:String,busy:tauri::State<'_,DeviceBusy>)->Result<Value,String> {
    let _guard=device_guard(busy.inner())?;
    ble::probe(address,token).await
}

#[tauri::command]
async fn apply_ble(address:String,token:String,changes:Vec<redmi_wire_core::gatt::NumericChange>,receipt:String,confirmed:bool,busy:tauri::State<'_,DeviceBusy>)->Result<Value,String>{
    if !confirmed{return Err("请确认写入".into())}
    if !redmi_wire_core::gatt::valid_batch(&changes){return Err("参数无效".into())}
    let _guard=device_guard(busy.inner())?;
    ble::apply(address,token,changes,receipt).await
}

type HdrObserver=Arc<Mutex<hdr_observer::HdrObserver>>;
#[tauri::command]
fn hdr_status(state:tauri::State<'_,HdrObserver>)->Result<Value,String>{
    state.lock().map_err(|_|"HDR observer lock failed")?.status()
}
#[tauri::command]
async fn set_hdr_observer(enabled:bool,id:Option<String>,state:tauri::State<'_,HdrObserver>,
    lab:tauri::State<'_,Arc<Mutex<LabStore>>>)->Result<Value,String>{
    let observer=Arc::clone(state.inner());
    let lab=Arc::clone(lab.inner());
    tauri::async_runtime::spawn_blocking(move||{
        let result=observer.lock().map_err(|_|"HDR observer lock failed")?.set_enabled(enabled,id,Arc::clone(&lab));
        lab.lock().map_err(|_| "Rule lock failed")?.clear_host_event();
        result
    }).await.map_err(|e|e.to_string())?
}
type ClockObserver=Arc<Mutex<time_observer::TimeObserver>>;
#[tauri::command]
fn time_status(state:tauri::State<'_,ClockObserver>)->Result<Value,String>{
    state.lock().map_err(|_|"Time observer lock failed")?.status()
}
#[tauri::command]
async fn set_time_observer(enabled:bool,state:tauri::State<'_,ClockObserver>,
    lab:tauri::State<'_,Arc<Mutex<LabStore>>>)->Result<Value,String>{
    let observer=Arc::clone(state.inner());
    let lab=Arc::clone(lab.inner());
    tauri::async_runtime::spawn_blocking(move||{
        let result=observer.lock().map_err(|_|"Time observer lock failed")?.set_enabled(enabled,Arc::clone(&lab));
        lab.lock().map_err(|_| "Rule lock failed")?.clear_host_event();
        result
    }).await.map_err(|e|e.to_string())?
}

fn window_shortcut() -> Shortcut {
    Shortcut::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyM)
}

fn show_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        webview_memory::sync(&window);
    }
}

fn hide_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
        webview_memory::sync(&window);
    }
}

#[derive(Default)]
struct TrayAvailable(std::sync::atomic::AtomicBool);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CloseAction {
    HideToTray,
    ShutdownAndClose,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToggleAction {
    Hide,
    Show,
}

fn decide_close_action(close_to_tray_pref: bool, tray_available: bool) -> CloseAction {
    if close_to_tray_pref && tray_available {
        CloseAction::HideToTray
    } else {
        CloseAction::ShutdownAndClose
    }
}

fn decide_toggle_action(visible: bool, focused: bool) -> ToggleAction {
    if visible && focused {
        ToggleAction::Hide
    } else {
        ToggleAction::Show
    }
}

fn toggle_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let visible = window.is_visible().unwrap_or(false);
        let focused = window.is_focused().unwrap_or(false);
        match decide_toggle_action(visible, focused) {
            ToggleAction::Hide => hide_window(app),
            ToggleAction::Show => show_window(app),
        }
    }
}

fn shutdown_runtime(app: &tauri::AppHandle) {
    if let Some(lab) = app.try_state::<Arc<Mutex<LabStore>>>() {
        if let Some(fg) = app.try_state::<ForegroundObserver>() {
            if let Ok(mut guard) = fg.lock() {
                let _ = guard.set_enabled(false, lab.inner().clone());
            }
        }
        if let Some(clock) = app.try_state::<ClockObserver>() {
            if let Ok(mut guard) = clock.lock() {
                let _ = guard.set_enabled(false, lab.inner().clone());
            }
        }
        if let Some(hdr) = app.try_state::<HdrObserver>() {
            if let Ok(mut guard) = hdr.lock() {
                let _ = guard.set_enabled(false, None, lab.inner().clone());
            }
        }
    }
    if let Some(worker) = app.try_state::<agent_worker::AgentWorker>() {
        worker.notify_retire();
    }
    if let Some(shared) = app.try_state::<Shared>() {
        if let Ok(mut session) = shared.lock() {
            session.authorized = false;
            session.device = None;
        }
    }
    let shortcuts = app.global_shortcut();
    let key = window_shortcut();
    if shortcuts.is_registered(key) {
        let _ = shortcuts.unregister(key);
    }
}

#[tauri::command]
fn sync_window_memory(window:tauri::WebviewWindow){
    if window.label()=="main"{webview_memory::sync(&window);}
}

#[tauri::command]
fn report_ui_ready(window:tauri::WebviewWindow,elapsed_ms:f64){
    if window.label()!="main"||!elapsed_ms.is_finite()||!(0.0..=60_000.0).contains(&elapsed_ms){return}
    if !matches!(std::env::var("RMS_MEASURE_MEMORY_TARGET").ok().as_deref(),Some("normal"|"adaptive")){return}
    if let Some(dir)=std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").map(std::path::PathBuf::from){
        if dir.is_dir()&&dir.file_name().and_then(|n|n.to_str()).is_some_and(|n|n.starts_with("rms-measure-")){
            let _=std::fs::write(dir.join("rms-ui-ready.txt"),format!("{elapsed_ms:.3}"));
        }
    }
}

#[tauri::command]
fn shortcut_enabled(app: tauri::AppHandle) -> bool {
    app.global_shortcut().is_registered(window_shortcut())
}

#[tauri::command]
fn set_window_shortcut(app: tauri::AppHandle, enabled: bool) -> Result<bool, String> {
    let shortcuts = app.global_shortcut();
    let key = window_shortcut();
    if enabled && !shortcuts.is_registered(key) {
        shortcuts.register(key).map_err(|e| e.to_string())?;
    } else if !enabled && shortcuts.is_registered(key) {
        shortcuts.unregister(key).map_err(|e| e.to_string())?;
    }
    Ok(shortcuts.is_registered(key))
}

// These settings commands have no filesystem path argument and no startup caller.
#[tauri::command]
async fn load_desktop_preferences(
    window: tauri::WebviewWindow,
    settings: tauri::State<'_, desktop_preferences::Managed>,
) -> Result<Value, String> {
    if window.label() != "main" { return Err("unavailable".into()); }
    let directory = window.app_handle().path().app_config_dir().map_err(|_| "unavailable")?;
    let owner = Arc::clone(settings.inner());
    tauri::async_runtime::spawn_blocking(move || {
        owner.lock().map_err(|_| "unavailable")?.load(&directory)
    }).await.map_err(|_| "unavailable")?.map_err(str::to_owned)
}

#[tauri::command]
async fn save_desktop_preferences(
    window: tauri::WebviewWindow,
    settings: tauri::State<'_, desktop_preferences::Managed>,
    token: String,
    draft: Value,
) -> Result<Value, String> {
    if window.label() != "main" { return Err("unavailable".into()); }
    let directory = window.app_handle().path().app_config_dir().map_err(|_| "unavailable")?;
    let owner = Arc::clone(settings.inner());
    tauri::async_runtime::spawn_blocking(move || {
        owner.lock().map_err(|_| "unavailable")?.save(&directory, &token, &draft)
    }).await.map_err(|_| "unavailable")?.map_err(str::to_owned)
}

fn main() {
    if let Some(mode) = offline_startup::command_line() {
        offline_startup::run(mode);
        return;
    }
    match agent_read_only_startup::command_line() {
        agent_read_only_startup::Intent::ReadOnly(path) => return agent_read_only_startup::run(Some(path)),
        agent_read_only_startup::Intent::Invalid => return agent_read_only_startup::run(None),
        agent_read_only_startup::Intent::Default => {}
    }
    tauri::Builder::default()
        .manage(Shared::default())
        .manage(desktop_preferences::Managed::default())
        .manage(DeviceBusy::default())
        .manage(ForegroundObserver::default())
        .manage(ClockObserver::default())
        .manage(AgentSelectionOwner::default())
        .manage(agent_worker::AgentWorker::default())
        .manage(HdrObserver::default())
        .manage(TrayAvailable::default())
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            match event {
                tauri::WindowEvent::Focused(_) => {
                    if let Some(view) = window.app_handle().get_webview_window("main") {
                        webview_memory::sync(&view);
                    }
                }
                tauri::WindowEvent::CloseRequested { api, .. } => {
                    let app = window.app_handle();
                    let close_pref = app
                        .path()
                        .app_config_dir()
                        .map(|dir| desktop_preferences::close_to_tray(&dir))
                        .unwrap_or(false);
                    let tray_ready = app
                        .try_state::<TrayAvailable>()
                        .is_some_and(|flag| flag.0.load(std::sync::atomic::Ordering::Acquire));
                    match decide_close_action(close_pref, tray_ready) {
                        CloseAction::HideToTray => {
                            api.prevent_close();
                            hide_window(app);
                        }
                        CloseAction::ShutdownAndClose => {
                            shutdown_runtime(app);
                        }
                    }
                }
                _ => {}
            }
        })
        .plugin(tauri_plugin_global_shortcut::Builder::new()
            .with_handler(|app, shortcut, event| {
                if shortcut == &window_shortcut() && event.state() == ShortcutState::Pressed {
                    toggle_window(app);
                }
            })
            .build())
        .setup(|app| {
            let path = app.path().app_config_dir()?.join("offline-rules.json");
            app.manage(Arc::new(Mutex::new(LabStore::open(path))));
            let open = MenuItem::with_id(app, "open", "打开窗口", true, None::<&str>)?;
            let hide = MenuItem::with_id(app, "hide", "隐藏窗口", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &hide, &quit])?;
            let mut tray = TrayIconBuilder::new()
                .tooltip("Redmi Monitor Studio")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => show_window(app),
                    "hide" => hide_window(app),
                    "quit" => {
                        shutdown_runtime(app);
                        app.exit(0);
                    }
                    _ => (),
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                        toggle_window(tray.app_handle());
                    }
                });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            match tray.build(app) {
                Ok(_) => {
                    app.state::<TrayAvailable>()
                        .0
                        .store(true, std::sync::atomic::Ordering::Release);
                }
                Err(e) => {
                    eprintln!("tray unavailable: {e}");
                }
            }
            if let Some(window)=app.get_webview_window("main"){
                if let Err(e)=webview_memory::install(&window){eprintln!("{e}");}
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![diagnose, inspect_lan_remote, step_lan_volume, target_lan_volume, discover_adb, close_session, authorize_source, vendor_probe, picture_evidence, switch_source, shortcut_enabled, set_window_shortcut, preview_fixture_session, preview_fixture_brightness, preview_fixture_volume, load_desktop_preferences, save_desktop_preferences, offline_lab, plan_current_rule_event, preview_civil_rule_event, agent_selection_status, select_agent_candidate, cancel_agent_selection, connect_selected_agent, refresh_agent_dashboard, read_agent_picture, replay_agent_controls, foreground_status, set_foreground_observer, windows_displays, change_windows_hdr, scan_ble, probe_ble, apply_ble, time_status, set_time_observer, hdr_status, set_hdr_observer, sync_window_memory, report_ui_ready, connection_epoch])
        .run(tauri::generate_context!())
        .expect("could not run Monitor Studio");
}

#[cfg(test)]
mod lifecycle_tests{
    use super::*;
    #[test]
    fn expired_session_loses_authorization(){
        let mut session=Session{epoch:12,authorized:true,..Session::default()};
        assert!(session.check_epoch_against(12).is_ok());
        assert!(session.authorized);
        assert!(session.check_epoch_against(13).is_err());
        assert!(!session.authorized);
        assert!(session.device.is_none());
        assert!(session.check_epoch_against(13).is_err());
    }

    #[test]
    fn close_action_shuts_down_on_normal_exit_or_unavailable_tray() {
        assert_eq!(decide_close_action(false, true), CloseAction::ShutdownAndClose);
        assert_eq!(decide_close_action(true, true), CloseAction::HideToTray);
        assert_eq!(decide_close_action(true, false), CloseAction::ShutdownAndClose);
        assert_eq!(decide_close_action(false, false), CloseAction::ShutdownAndClose);
    }

    #[test]
    fn toggle_action_covers_hide_restore_and_consecutive_switches() {
        assert_eq!(decide_toggle_action(true, true), ToggleAction::Hide);
        assert_eq!(decide_toggle_action(false, false), ToggleAction::Show);
        assert_eq!(decide_toggle_action(true, false), ToggleAction::Show);
        // Simulate consecutive hide -> restore -> hide -> restore transitions.
        let mut visible = true;
        let mut focused = true;
        for expected in [ToggleAction::Hide, ToggleAction::Show, ToggleAction::Hide, ToggleAction::Show] {
            let action = decide_toggle_action(visible, focused);
            assert_eq!(action, expected);
            match action {
                ToggleAction::Hide => { visible = false; focused = false; }
                ToggleAction::Show => { visible = true; focused = true; }
            }
        }
    }
}
