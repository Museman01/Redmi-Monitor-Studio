//! Typed, hardware-independent IPC boundary for the offline lab.
use crate::{control::{Profile, Setting, State}, simulation::{Event, Fault, Fleet, Outcome, Rule, MAX_RULES}, Source};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case", deny_unknown_fields)]
pub enum Trigger { Hdr(bool), ForegroundApp(String), Minute(u16) }
impl Trigger {
    pub(crate) fn event(&self) -> Event {
        match self { Self::Hdr(v) => Event::Hdr(*v), Self::ForegroundApp(v) => Event::ForegroundApp(v.clone()), Self::Minute(v) => Event::Minute(*v) }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action { Source(u8), Backlight(u8), Volume(u8) }
impl Action {
    fn setting(&self, profile: Profile) -> Result<Setting, String> {
        match *self {
            Self::Source(v) => {
                let s = Source::try_from(v).map_err(|_| "Invalid source")?;
                if !profile.supports(s) { return Err("Source not supported by this virtual display".into()); }
                Ok(Setting::Source(s))
            }
            Self::Backlight(v) if (1..=100).contains(&v) => Ok(Setting::Backlight(v)),
            Self::Volume(v) if v <= 100 => Ok(Setting::Volume(v)),
            _ => Err("Setting out of range".into()),
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleInput {
    pub id: String, pub target: String, pub enabled: bool, pub priority: i32,
    pub trigger: Trigger, pub action: Action,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaultInput { None, Offline, RejectWrite, IgnoreWrite, LostReadback }
impl From<FaultInput> for Fault {
    fn from(v: FaultInput) -> Self {
        match v { FaultInput::None => Self::None, FaultInput::Offline => Self::Offline, FaultInput::RejectWrite => Self::RejectWrite,
            FaultInput::IgnoreWrite => Self::IgnoreWrite, FaultInput::LostReadback => Self::LostReadback }
    }
}
impl From<Fault> for FaultInput {
    fn from(v: Fault) -> Self {
        match v { Fault::None => Self::None, Fault::Offline => Self::Offline, Fault::RejectWrite => Self::RejectWrite,
            Fault::IgnoreWrite => Self::IgnoreWrite, Fault::LostReadback => Self::LostReadback }
    }
}
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Snapshot {},
    PutRule { rule: RuleInput },
    DeleteRule { id: String },
    SetFault { target: String, fault: FaultInput },
    Dispatch { event: Trigger },
    ClearJournal {},
    ImportRules { document: String },
    Reset {},
}

pub const MAX_RULE_DOCUMENT_BYTES: usize = 65536;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleDocument { version: u8, rules: Vec<RuleInput> }

pub struct Lab { fleet: Fleet, rules: Vec<RuleInput>, prepared: Vec<Rule> }
impl Default for Lab {
    fn default() -> Self { Self { fleet: Fleet::standard(), rules: Vec::new(), prepared: Vec::new() } }
}
pub(crate) fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
fn state_json(s: State) -> Value {
    json!({"source": s.source.map(|s| s as u8), "volume":s.volume, "backlight":s.backlight,"muted":s.muted})
}
impl Lab {
    fn compile(&self, rule: &RuleInput) -> Result<Rule, String> {
        if !valid_id(&rule.id) { return Err("Invalid rule ID".into()); }
        let monitor = self.fleet.device(&rule.target).ok_or("Unknown virtual target")?;
        let trigger = rule.trigger.event();
        if !trigger.valid() { return Err("Invalid event".into()); }
        Ok(Rule { id: rule.id.clone(), target: rule.target.clone(), enabled: rule.enabled, priority: rule.priority,
            trigger, action: rule.action.setting(monitor.profile())? })
    }
    pub fn rules_document(&self) -> Result<String, String> {
        serde_json::to_string_pretty(&RuleDocument { version: 1, rules: self.rules.clone() }).map_err(|e| e.to_string())
    }
    pub fn import_rules(&mut self, document: &str) -> Result<(), String> {
        if document.len() > MAX_RULE_DOCUMENT_BYTES { return Err("Rule document too large".into()); }
        let next: RuleDocument = serde_json::from_str(document).map_err(|e| e.to_string())?;
        if next.version != 1 { return Err("Unsupported rule document version".into()); }
        if next.rules.len() > MAX_RULES { return Err("Rule limit reached".into()); }
        let mut ids = std::collections::BTreeSet::new();
        let mut prepared = Vec::with_capacity(next.rules.len());
        for rule in &next.rules {
            prepared.push(self.compile(rule)?);
            if !ids.insert(rule.id.as_str()) { return Err("Duplicate rule ID".into()); }
        }
        self.rules = next.rules;
        self.prepared = prepared;
        Ok(())
    }
    /// Event adapters do not need to serialize the full UI snapshot.
    pub fn dispatch_event(&mut self, event: Trigger) -> Result<usize, String> {
        let event = event.event();
        if !event.valid() { return Err("Invalid event".into()); }
        Ok(self.fleet.dispatch_prepared(&event, &self.prepared))
    }
    /// Select exactly the same winners as the lab, without reading any virtual
    /// display state or executing an I/O operation.
    pub(crate) fn selected_actions(&self, event: &Trigger, target: &str) -> Result<Value, String> {
        if self.fleet.device(target).is_none() { return Err("Unknown rule group".into()); }
        let event = event.event();
        if !event.valid() { return Err("Invalid event".into()); }
        let actions: Vec<_> = crate::simulation::winners(&event, &self.prepared)
            .into_iter().filter(|((group, _), _)| *group == target)
            .map(|(_, rule)| {
                let action = match rule.action { Setting::Source(v) => Action::Source(v as u8),
                    Setting::Backlight(v) => Action::Backlight(v), Setting::Volume(v) => Action::Volume(v) };
                json!({"id": rule.id, "action": action})
            }).collect();
        Ok(json!(actions))
    }
    pub fn execute(&mut self, request: Request) -> Result<Value, String> {
        let mut matched = None;
        match request {
            Request::Snapshot {} => {},
            Request::PutRule { rule } => {
                let compiled = self.compile(&rule)?;
                if let Some(index) = self.rules.iter().position(|r| r.id == rule.id) {
                    self.rules[index] = rule;
                    self.prepared[index] = compiled;
                } else {
                    if self.rules.len() >= MAX_RULES { return Err("Rule limit reached".into()); }
                    self.rules.push(rule);
                    self.prepared.push(compiled);
                }
            }
            Request::DeleteRule { id } => {
                let index = self.rules.iter().position(|r| r.id == id).ok_or("Unknown rule")?;
                self.rules.remove(index);
                self.prepared.remove(index);
            }
            Request::SetFault { target, fault } => self.fleet.set_fault(&target, fault.into()).map_err(|e| format!("{e:?}"))?,
            Request::Dispatch { event } => {
                matched = Some(self.dispatch_event(event)?);
            }
            Request::ClearJournal {} => self.fleet.clear_journal(),
            Request::ImportRules { document } => self.import_rules(&document)?,
            Request::Reset {} => *self = Self::default(),
        }
        Ok(self.snapshot(matched))
    }
    fn snapshot(&self, matched: Option<usize>) -> Value {
        let devices: Vec<_> = self.fleet.devices().map(|(id, device)| {
            let inputs: Vec<_> = [Source::Dp, Source::Hdmi1, Source::Hdmi2, Source::UsbC].into_iter()
                .filter(|source| device.profile().supports(*source)).map(|source| source as u8).collect();
            json!({"id":id, "inputs":inputs,
                "state":state_json(device.state()), "writes":device.writes(), "fault":FaultInput::from(device.fault())})
        }).collect();
        let journal: Vec<_> = self.fleet.journal().iter().rev().map(|entry| {
            let (status, detail) = match entry.outcome {
                Outcome::Confirmed(_) => ("confirmed", String::new()),
                Outcome::InvalidSetting => ("invalid_setting", String::new()),
                Outcome::NotConfirmed => ("not_confirmed", String::new()),
                Outcome::Failed(e) => ("failed", format!("{e:?}")),
                Outcome::SkippedAfterFailure => ("skipped", String::new()),
            };
            let action = match entry.setting { Setting::Source(v) => Action::Source(v as u8),
                Setting::Backlight(v) => Action::Backlight(v), Setting::Volume(v) => Action::Volume(v) };
            json!({"sequence":entry.sequence,"target":entry.target,"rule":entry.rule,"action":action,"status":status,"detail":detail})
        }).collect();
        json!({"devices":devices,"rules":self.rules,"journal":journal,"matched":matched})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(lab: &mut Lab, v: Value) -> Result<Value, String> {
        lab.execute(serde_json::from_value(v).map_err(|e| e.to_string())?)
    }
    #[test]
    fn snapshot_reports_input_capabilities_without_model_year() {
        let mut lab = Lab::default();
        let snapshot = run(&mut lab, json!({"op":"snapshot"})).unwrap();
        let devices = snapshot["devices"].as_array().unwrap();
        for (id, inputs) in [("virtual-2025", json!([29,23,24])), ("virtual-2026", json!([29,23,24,30]))] {
            let device = devices.iter().find(|device| device["id"].as_str() == Some(id)).unwrap();
            assert_eq!(device["inputs"], inputs);
            assert!(device.get("model").is_none());
        }
    }
    fn rule(id: &str, target: &str, value: u8) -> Value {
        json!({"op":"put_rule","rule":{"id":id,"target":target,"enabled":true,"priority":10,
            "trigger":{"kind":"hdr","value":true},"action":{"kind":"backlight","value":value}}})
    }
    #[test]
    fn prepared_rules_stay_in_sync() {
        let mut lab = Lab::default();
        let mut r=rule("a","virtual-2025",70);
        run(&mut lab,r.clone()).unwrap();
        assert_eq!(lab.dispatch_event(Trigger::Hdr(true)).unwrap(),1);
        r["rule"]["action"]["value"]=json!(85);
        r["rule"]["trigger"]=json!({"kind":"foreground_app","value":" GAME.EXE "});
        run(&mut lab,r.clone()).unwrap();
        assert_eq!(lab.dispatch_event(Trigger::Hdr(true)).unwrap(),0);
        assert_eq!(lab.dispatch_event(Trigger::ForegroundApp("game.exe".into())).unwrap(),1);
        assert_eq!(lab.snapshot(None)["devices"][0]["state"]["backlight"],85);
        let doc=lab.rules_document().unwrap();
        run(&mut lab,json!({"op":"delete_rule","id":"a"})).unwrap();
        assert_eq!(lab.dispatch_event(Trigger::ForegroundApp("game.exe".into())).unwrap(),0);
        lab.import_rules(&doc).unwrap();
        assert_eq!(lab.dispatch_event(Trigger::ForegroundApp("game.exe".into())).unwrap(),1);
        assert!(lab.import_rules("{bad").is_err());
        assert_eq!(lab.dispatch_event(Trigger::ForegroundApp("game.exe".into())).unwrap(),1);
        run(&mut lab,json!({"op":"reset"})).unwrap();
        assert_eq!(lab.dispatch_event(Trigger::ForegroundApp("game.exe".into())).unwrap(),0);
    }
    #[test]
    #[ignore = "timing comparison; no machine-dependent threshold"]
    fn benchmark_event_dispatch() {
        use std::{hint::black_box,time::Instant};
        let mut lab=Lab::default();
        for i in 0..MAX_RULES {
            let mut r=rule(&format!("r{i}"),"virtual-2025",70);
            r["rule"]["trigger"]=json!({"kind":"foreground_app","value":format!("app{i}.exe")});
            run(&mut lab,r).unwrap();
        }
        let mut baseline=Fleet::standard();
        let iterations=20_000;
        for name in ["missing.exe","app63.exe"] {
            let start=Instant::now();
            for _ in 0..iterations {
                let event=Event::ForegroundApp(name.into());
                let rules=lab.rules.iter().map(|r|lab.compile(r)).collect::<Result<Vec<_>,_>>().unwrap();
                black_box(baseline.dispatch(&event,&rules).unwrap());
            }
            let old=start.elapsed();
            let start=Instant::now();
            for _ in 0..iterations {
                black_box(lab.dispatch_event(Trigger::ForegroundApp(name.into())).unwrap());
            }
            let new=start.elapsed();
            println!("dispatch {name}: {iterations} events; baseline={:.3} ms; prepared={:.3} ms; ratio={:.2}x",old.as_secs_f64()*1000.0,new.as_secs_f64()*1000.0,old.as_secs_f64()/new.as_secs_f64());
        }
        assert_eq!(baseline.device("virtual-2025").unwrap().state(),lab.fleet.device("virtual-2025").unwrap().state());
        assert_eq!(baseline.journal(),lab.fleet.journal());
    }
    #[test]
    fn wire_roundtrip_update_delete_and_reset() {
        let mut lab = Lab::default();
        let s = run(&mut lab, json!({"op":"snapshot"})).unwrap();
        assert_eq!(s["devices"].as_array().unwrap().len(), 2);
        run(&mut lab, rule("a","virtual-2025",70)).unwrap();
        run(&mut lab, rule("a","virtual-2025",85)).unwrap();
        let s = run(&mut lab, json!({"op":"dispatch","event":{"kind":"hdr","value":true}})).unwrap();
        assert_eq!(s["matched"], 1); assert_eq!(s["devices"][0]["state"]["backlight"],85);
        assert_eq!(s["devices"][1]["state"]["backlight"],65); assert_eq!(s["journal"][0]["status"],"confirmed");
        assert_eq!(s["rules"].as_array().unwrap().len(),1);
        let s = run(&mut lab,json!({"op":"delete_rule","id":"a"})).unwrap();
        assert_eq!(s["rules"].as_array().unwrap().len(),0);
        let s = run(&mut lab,json!({"op":"reset"})).unwrap();
        assert_eq!(s["devices"][0]["state"]["backlight"],65);
        assert_eq!(s["journal"].as_array().unwrap().len(),0);
    }
    #[test]
    fn bad_input_is_transactional() {
        let mut lab = Lab::default();
        run(&mut lab,rule("a","virtual-2025",70)).unwrap();
        for bad in [
            rule("a","virtual-2025",0), rule("a","real-ip",70), rule("../x","virtual-2025",70),
            json!({"op":"put_rule","rule":{"id":"a","target":"virtual-2025","enabled":true,"priority":0,
              "trigger":{"kind":"hdr","value":true},"action":{"kind":"source","value":30}}}),
            json!({"op":"dispatch","event":{"kind":"minute","value":1440}}),
            json!({"op":"dispatch","event":{"kind":"hdr","value":"true"}}),
            json!({"op":"snapshot","unexpected":1}),
        ] { assert!(run(&mut lab,bad.clone()).is_err(), "accepted invalid request: {bad}"); }
        let s = run(&mut lab,json!({"op":"snapshot"})).unwrap();
        assert_eq!(s["rules"][0]["action"]["value"],70);
        assert_eq!(s["devices"][0]["writes"],0);
    }
    #[test]
    fn fault_and_journal_contract() {
        let mut lab = Lab::default();
        run(&mut lab,rule("a","virtual-2025",85)).unwrap();
        run(&mut lab,rule("b","virtual-2026",75)).unwrap();
        run(&mut lab,json!({"op":"set_fault","target":"virtual-2025","fault":"lost_readback"})).unwrap();
        let s = run(&mut lab,json!({"op":"dispatch","event":{"kind":"hdr","value":true}})).unwrap();
        assert_eq!(s["devices"][0]["state"]["backlight"],85);
        assert_eq!(s["devices"][0]["fault"],"lost_readback");
        assert_eq!(s["journal"][1]["status"],"failed");
        assert_eq!(s["journal"][1]["detail"],"ReadbackLost");
        assert_eq!(s["journal"][0]["status"],"confirmed");
        let s = run(&mut lab,json!({"op":"clear_journal"})).unwrap();
        assert_eq!(s["journal"].as_array().unwrap().len(),0);
        assert_eq!(s["rules"].as_array().unwrap().len(),2);
    }
}
