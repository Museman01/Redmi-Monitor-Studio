use crate::{ble, device_guard, lifecycle, DeviceBusy};
use redmi_wire_core::gatt::NumericChange;
use serde_json::Value;
use std::{sync::Mutex, time::{Duration, Instant}};
use tauri::{menu::{Menu, MenuItem}, AppHandle, Manager};

const TTL: Duration = Duration::from_secs(120);
const ID: &str = "monitor-studio";
const ACTIONS: [(&str, &str); 6] = [
    ("rms-brighter", "提高背光 5%"),
    ("rms-dimmer", "降低背光 5%"),
    ("rms-louder", "提高音量 5%"),
    ("rms-quieter", "降低音量 5%"),
    ("rms-mute", "静音（音量归零）"),
    ("rms-unmute", "恢复音量"),
];

struct Lease {
    address: String,
    token: String,
    state: Value,
    expires: Instant,
    epoch: u64,
    restore: Option<u8>,
}

impl Lease {
    fn active(&self) -> bool { Instant::now() < self.expires && lifecycle::unchanged(self.epoch) }
}

#[derive(Default)]
pub struct QuickTray(Mutex<(u64, Option<Lease>)>);

fn observed(state: &Value, kind: &str, min: u8) -> Option<u8> {
    let cap = &state["capabilities"][kind];
    if cap["min"].as_u64()? != u64::from(min) || cap["max"].as_u64()? != 100 || cap["step"].as_u64()? != 1 {
        return None;
    }
    let value = u8::try_from(state[kind].as_u64()?).ok()?;
    (min..=100).contains(&value).then_some(value)
}

fn planned(id: &str, state: &Value, restore: Option<u8>) -> Option<(NumericChange, Option<u8>)> {
    let (kind, min) = match id {
        "rms-brighter" | "rms-dimmer" => ("backlight", 1),
        "rms-louder" | "rms-quieter" | "rms-mute" | "rms-unmute" => ("volume", 0),
        _ => return None,
    };
    let expected = observed(state, kind, min)?;
    let (value, saved) = match id {
        "rms-brighter" | "rms-louder" => (expected.saturating_add(5).min(100), None),
        "rms-dimmer" | "rms-quieter" => (expected.saturating_sub(5).max(min), None),
        "rms-mute" if expected > 0 => (0, Some(expected)),
        "rms-unmute" if expected == 0 => (restore.filter(|v| (1..=100).contains(v))?, None),
        _ => return None,
    };
    if value == expected { return None; }
    Some((if kind == "backlight" { NumericChange::Backlight { expected, value } }
        else { NumericChange::Volume { expected, value } }, if kind == "backlight" { restore } else { saved }))
}

pub fn menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    // Build only items with an actual supported and applicable operation.
    let state = app.state::<QuickTray>();
    let (active, actions) = state.0.lock().ok().and_then(|s| {
        let lease=s.1.as_ref().filter(|l| l.active())?;
        Some((true, ACTIONS.iter().filter(|(id,_)|planned(id,&lease.state,lease.restore).is_some()).copied().collect::<Vec<_>>()))
    }).unwrap_or_default();
    let menu = Menu::new(app)?;
    menu.append(&MenuItem::with_id(app, "open", "打开窗口", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "hide", "隐藏窗口", true, None::<&str>)?)?;
    for (id,label) in actions {
        menu.append(&MenuItem::with_id(app, id, label, true, None::<&str>)?)?;
    }
    if active {
        menu.append(&MenuItem::with_id(app, "rms-stop", "关闭托盘控制", true, None::<&str>)?)?;
    }
    menu.append(&MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?)?;
    Ok(menu)
}

pub fn tray_id() -> &'static str { ID }

fn refresh(app: &AppHandle) {
    let owner=app.clone();
    let _=app.run_on_main_thread(move || {
        if let (Some(tray), Ok(menu))=(owner.tray_by_id(ID),menu(&owner)) {
            let _=tray.set_menu(Some(menu));
        }
    });
}

pub fn stop(app: &AppHandle) {
    let state=app.state::<QuickTray>();
    if let Ok(mut s)=state.0.lock() {
        s.0=s.0.wrapping_add(1);
        s.1=None;
    }
    refresh(app);
}

fn stop_if_current(app: &AppHandle, generation: u64) {
    let state=app.state::<QuickTray>();
    let changed=state.0.lock().is_ok_and(|mut s| {
        if s.0!=generation {return false}
        s.0=s.0.wrapping_add(1);
        s.1=None;
        true
    });
    if changed { refresh(app); }
}

#[tauri::command]
pub async fn enable_tray_controls(app: AppHandle,address: String,token: String,confirmed:bool) -> Result<Value,String> {
    if !confirmed {return Err("请确认要控制的显示器。".into())}
    let busy=app.state::<DeviceBusy>();
    let _guard=device_guard(busy.inner())?;
    stop(&app);
    let state=app.state::<QuickTray>();
    let generation=state.0.lock().map_err(|_|"托盘控制不可用")?.0;
    let epoch=lifecycle::epoch();
    // Authenticate and read first. Enabling the tray never changes the display.
    let result=ble::probe(address.clone(),token.clone()).await?;
    if observed(&result,"backlight",1).is_none() && observed(&result,"volume",0).is_none() {
        return Err("这台显示器不支持托盘调节。".into())
    }
    {
        let mut s=state.0.lock().map_err(|_|"托盘控制不可用")?;
        if s.0!=generation || !lifecycle::unchanged(epoch) {
            return Err("授权已失效，请重新读取。".into())
        }
        s.1=Some(Lease{address,token,state:result.clone(),epoch,expires:Instant::now()+TTL,restore:None});
    }
    refresh(&app);
    #[cfg(windows)]
    {
        let timer_app=app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(TTL).await;
            stop_if_current(&timer_app,generation);
        });
    }
    Ok(result)
}

#[tauri::command]
pub fn disable_tray_controls(app: AppHandle) { stop(&app); }

pub fn action(app: &AppHandle,id: &str) {
    if id=="rms-stop" {stop(app);return}
    if !ACTIONS.iter().any(|(action,_)|*action==id) {return}
    let app=app.clone();
    let id=id.to_owned();
    tauri::async_runtime::spawn(async move {
        let busy=app.state::<DeviceBusy>();
        let Ok(_guard)=device_guard(busy.inner()) else{return};
        let state=app.state::<QuickTray>();
        let candidate=state.0.lock().ok().and_then(|s|{
            let lease=s.1.as_ref().filter(|l|l.active())?;
            let receipt=lease.state["receipt"].as_str()?.to_owned();
            let (change,restore)=planned(&id,&lease.state,lease.restore)?;
            Some((s.0,lease.address.clone(),lease.token.clone(),receipt,change,restore))
        });
        let Some((generation,address,token,receipt,change,restore))=candidate else{refresh(&app);return};
        // Use the same single-use receipt, fresh pre-read, and readback as the main UI.
        match ble::apply(address,token,vec![change],receipt).await {
            Ok(result)=>{
                if let Ok(mut s)=state.0.lock(){
                    if s.0==generation {
                        if let Some(lease)=s.1.as_mut().filter(|l|l.active()){
                            lease.state=result;
                            lease.restore=restore;
                        }
                    }
                }
                refresh(&app);
            }
            Err(_)=>stop_if_current(&app,generation),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn plans_only_supported_bounded_actions_and_restores_own_mute() {
        let state=json!({"volume":4,"backlight":null,"capabilities":{"volume":{"min":0,"max":100,"step":1}}});
        assert!(planned("rms-dimmer",&state,None).is_none());
        assert!(matches!(planned("rms-mute",&state,None),Some((NumericChange::Volume{expected:4,value:0},Some(4)))));
        assert!(matches!(planned("rms-quieter",&state,None),Some((NumericChange::Volume{expected:4,value:0},None))));
        let mut muted=state;
        muted["volume"]=json!(0);
        assert!(planned("rms-mute",&muted,Some(4)).is_none());
        assert!(planned("rms-unmute",&muted,None).is_none());
        assert!(matches!(planned("rms-unmute",&muted,Some(4)),Some((NumericChange::Volume{expected:0,value:4},None))));
        assert!(planned("switch_source",&muted,None).is_none());
    }
}
