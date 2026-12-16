//! Explicitly selected ADB target and a limited source-control capability.
use crate::{adb::{normalize_address, Adb, AdbSourceBackend}, control::{Controller, Profile, Setting}, Source};
use serde_json::Value;
use std::{path::PathBuf, time::Duration};

pub struct LiveDevice {
    address: String,
    executable: PathBuf,
    timeout: Duration,
    fingerprint: String,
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
        let report = adb.diagnose();
        let model = field(&report, "model").unwrap_or("");
        let fingerprint = field(&report, "fingerprint").unwrap_or("").to_owned();
        if model.is_empty() || fingerprint.is_empty() {
            return Err("Device identification incomplete; reconnect before control".into());
        }
        let can_switch = Profile::identify("", model) == Some(Profile::GPro2025)
            && field(&report, "source").and_then(|s| s.parse::<u8>().ok())
                .and_then(|s| Source::try_from(s).ok())
                .is_some_and(|s| Profile::GPro2025.supports(s));
        Ok((Self { address, executable, timeout, fingerprint, can_switch }, report))
    }

    pub fn can_switch(&self) -> bool { self.can_switch }

    pub fn switch_source(&self, id: u8) -> Result<u8, String> {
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
        let backend = AdbSourceBackend::new(adb, Profile::GPro2025);
        let state = Controller::new(Profile::GPro2025, backend).set(Setting::Source(source))
            .map_err(|e| format!("{e:?}"))?;
        state.source.map(|s| s as u8).ok_or_else(|| "No source readback".into())
    }
}
