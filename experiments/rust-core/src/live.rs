//! Explicitly selected ADB target and a limited source-control capability.
use crate::{adb::{normalize_address, Adb, AdbSourceBackend}, control::{Controller, Profile, Setting}, Source};
use serde_json::Value;
use std::{path::PathBuf, time::Duration};

pub struct LiveDevice {
    address: String,
    executable: PathBuf,
    timeout: Duration,
    fingerprint: String,
    serial: Option<String>,
    can_switch: bool,
}

fn field<'a>(report: &'a Value, key: &str) -> Option<&'a str> {
    report.get(key)?.get("value")?.as_str()
}

impl LiveDevice {
    pub fn connect(address: &str, executable: impl Into<PathBuf>, timeout: Duration)
        -> Result<(Self, Value), String>
    {
        Self::connect_inner(address, executable, timeout, false)
    }
    pub fn reconnect(address: &str, executable: impl Into<PathBuf>, timeout: Duration) -> Result<(Self, Value), String> {
        Self::connect_inner(address, executable, timeout, true)
    }
    fn connect_inner(address: &str, executable: impl Into<PathBuf>, timeout: Duration, retry: bool) -> Result<(Self, Value), String> {
        let address = normalize_address(address).map_err(|e| e.to_string())?;
        let executable = executable.into();
        let adb = Adb::new(&address, executable.clone(), timeout).map_err(|e| e.to_string())?;
        if retry { adb.reconnect() } else { adb.connect() }.map_err(|e| e.to_string())?;
        let serial_before=adb.serial().ok();
        let report = adb.diagnose();
        let serial=adb.serial().ok().filter(|s|serial_before.as_ref()==Some(s));
        let model = field(&report, "model").unwrap_or("");
        let fingerprint = field(&report, "fingerprint").unwrap_or("").to_owned();
        if model.is_empty() || fingerprint.is_empty() {
            return Err("Device identification incomplete; reconnect before control".into());
        }
        let can_switch = serial.is_some() && Profile::identify("", model) == Some(Profile::GPro2025)
            && field(&report, "source").and_then(|s| s.parse::<u8>().ok())
                .and_then(|s| Source::try_from(s).ok())
                .is_some_and(|s| Profile::GPro2025.supports(s));
        Ok((Self { address, executable, timeout, fingerprint, serial, can_switch }, report))
    }

    pub fn can_switch(&self) -> bool { self.can_switch }
    pub fn has_binding(&self)->bool{self.serial.is_some()}
    pub fn vendor_probe(&self)->Result<Value,String>{
        let serial=self.serial.as_ref().ok_or("Device serial unavailable; cannot bind probe")?;
        let adb=Adb::new(&self.address,self.executable.clone(),self.timeout).map_err(|e|e.to_string())?;
        let check=||->Result<(),String>{
            if adb.serial().map_err(|_|"Device binding unavailable")? != *serial ||
                adb.fingerprint().map_err(|_|"Firmware identity unavailable")? != self.fingerprint {
                return Err("Device identity changed; reconnect".into())
            }
            Ok(())
        };
        check()?;let result=adb.vendor_probe();check()?;Ok(result)
    }

    /// Read-only evidence, bound to the existing session and power epoch.
    pub fn picture_evidence(&self,guard:impl Fn()->bool)->Result<Value,String>{
        let serial=self.serial.as_ref().ok_or("Device serial unavailable; cannot bind capture")?;
        let adb=Adb::new(&self.address,self.executable.clone(),self.timeout).map_err(|e|e.to_string())?;
        let check=||->Result<(),String>{
            if !guard(){return Err("ADB session expired; reconnect".into())}
            if adb.serial().map_err(|_|"Device binding unavailable")? != *serial ||
                adb.fingerprint().map_err(|_|"Firmware identity unavailable")? != self.fingerprint {
                return Err("Device identity changed; reconnect".into())
            }
            if !guard(){return Err("ADB session expired; reconnect".into())}
            Ok(())
        };
        check()?;
        let model=adb.profile("").map_err(|e|e.to_string())?;
        if model!=Some(Profile::GPro2025){return Err("Picture cache capture is not enabled for this Android model".into())}
        if !guard(){return Err("ADB session expired; reconnect".into())}
        let mut result=adb.picture_cache().map_err(|e|e.to_string())?;
        check()?;
        if adb.profile("").map_err(|e|e.to_string())?!=model||!guard(){return Err("Device identity or lifecycle changed; reconnect".into())}
        result["profile"]=serde_json::json!("2025");
        result["firmware"]=serde_json::json!(&self.fingerprint);
        Ok(result)
    }

    pub fn switch_source(&self, id: u8) -> Result<u8, String> {
        self.switch_source_guarded(id,||true)
    }
    pub fn switch_source_guarded(&self,id:u8,guard:impl Fn()->bool+Send+Sync+'static)->Result<u8,String>{
        if !guard(){return Err("ADB session expired; reconnect".into())}
        let source = Source::try_from(id).map_err(|_| "Invalid source")?;
        if !self.can_switch || !Profile::GPro2025.supports(source) {
            return Err("Source control is not enabled for this target".into());
        }
        let adb = Adb::new(&self.address, self.executable.clone(), self.timeout).map_err(|e| e.to_string())?;
        adb.connect().map_err(|e| e.to_string())?;
        if adb.profile("").map_err(|e| e.to_string())? != Some(Profile::GPro2025)
            || adb.fingerprint().map_err(|e| e.to_string())? != self.fingerprint
        {
            return Err("Device identity changed; reconnect before control".into());
        }
        let serial=self.serial.as_ref().ok_or("Device serial unavailable")?;
        if adb.serial().map_err(|_|"Device binding unavailable")? != *serial {
            return Err("Device binding changed; reconnect before control".into());
        }
        let backend = AdbSourceBackend::bound(adb, Profile::GPro2025, serial.clone(),self.fingerprint.clone()).with_guard(guard);
        let state = Controller::new(Profile::GPro2025, backend).set(Setting::Source(source))
            .map_err(|e| format!("{e:?}"))?;
        state.source.map(|s| s as u8).ok_or_else(|| "No source readback".into())
    }
}
