//! Durable virtual rules only; no physical endpoints, journal or execution state.
use crate::lab::{Lab, Request, Trigger, MAX_RULE_DOCUMENT_BYTES};
use serde_json::Value;
use std::{fs::{self, File}, io::{Read, Write}, path::{Path, PathBuf}, time::{Duration, Instant}};

mod civil_preview;
use civil_preview::RulePreview;

pub struct LabStore {
    lab: Lab, path: PathBuf, warning: Option<String>,
    host_event: Option<(Trigger, Instant)>,
    rule_preview: RulePreview,
    rules_revision: u64,
}
const HOST_EVENT_LIFETIME: Duration=Duration::from_secs(45);

fn load(path: &Path) -> Result<Option<String>, String> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let mut bytes = Vec::new();
    file.take(MAX_RULE_DOCUMENT_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() > MAX_RULE_DOCUMENT_BYTES { return Err("Rule document too large".into()); }
    String::from_utf8(bytes).map(Some).map_err(|e| e.to_string())
}
fn save(path: &Path, document: &str) -> Result<(), String> {
    if document.len() > MAX_RULE_DOCUMENT_BYTES { return Err("Rule document too large".into()); }
    let parent = path.parent().ok_or("No configuration directory")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    tmp.write_all(document.as_bytes()).map_err(|e| e.to_string())?;
    tmp.as_file().sync_all().map_err(|e| e.to_string())?;
    tmp.persist(path).map_err(|e| e.error.to_string())?;
    Ok(())
}
impl LabStore {
    pub fn open(path: PathBuf) -> Self {
        let mut lab = Lab::default();
        let warning = match load(&path) {
            Ok(Some(doc)) => lab.import_rules(&doc).err(),
            Ok(None) => None,
            Err(e) => Some(e),
        };
        Self { lab, path, warning, host_event: None, rule_preview: RulePreview::default(), rules_revision: 0 }
    }
    /// No configuration write and no full snapshot allocation.
    pub fn dispatch_event(&mut self, event: Trigger) -> Result<usize, String> {
        let dispatched = self.lab.dispatch_event(event.clone())?;
        // Only direct calls by native Windows observers enter this path.
        // IPC Request::Dispatch executes inside Lab, not here.
        self.host_event = Some((event, Instant::now()));
        Ok(dispatched)
    }
    pub fn clear_host_event(&mut self) { self.host_event = None; }
    pub fn host_actions(&self, target: &str) -> Result<Value, String> {
        let (event, at) = self.host_event.as_ref().ok_or("还没有近期的 Windows 触发事件。")?;
        if at.elapsed() >= HOST_EVENT_LIFETIME { return Err("Windows 触发事件已过期。".into()); }
        let actions = self.lab.selected_actions(event, target)?;
        Ok(serde_json::json!({"trigger":event,"actions":actions}))
    }
    /// Desktop-only planning boundary. Never installs a host event, accesses
    /// a physical device, writes storage, or executes even virtual actions.
    pub fn preview_civil_rules(&mut self, request: Value) -> Result<Value, String> {
        self.rule_preview.run(&self.lab, self.rules_revision, request)
    }
    pub fn execute(&mut self, request: Request) -> Result<Value, String> {
        let changes_rules = matches!(&request, Request::PutRule { .. } | Request::DeleteRule { .. } |
            Request::ImportRules { .. } | Request::Reset {});
        let next_revision = if changes_rules {
            Some(self.rules_revision.checked_add(1)
                .filter(|revision| *revision <= civil_preview::MAX_JSON_INTEGER)
                .ok_or("Rules revision exhausted")?)
        } else { None };
        if changes_rules {
            // Stage the change against the same fixed virtual device registry.
            let mut staged = Lab::default();
            staged.import_rules(&self.lab.rules_document()?)?;
            staged.execute(request.clone())?;
            save(&self.path, &staged.rules_document()?)?;
            self.warning = None;
            self.clear_host_event();
        }
        let mut snapshot = self.lab.execute(request)?;
        if let Some(revision) = next_revision { self.rules_revision = revision; }
        snapshot["storageWarning"] = serde_json::json!(self.warning);
        snapshot["rulesRevision"] = serde_json::json!(self.rules_revision);
        Ok(snapshot)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn run(s: &mut LabStore, req: Value) -> Result<Value, String> {
        s.execute(serde_json::from_value(req).map_err(|e| e.to_string())?)
    }
    fn put() -> Value {
        json!({"op":"put_rule","rule":{"id":"hdr","target":"virtual-2025","enabled":true,"priority":10,
            "trigger":{"kind":"hdr","value":true},"action":{"kind":"backlight","value":85}}})
    }
    #[test]
    fn recent_real_event_plans_winning_rules_only_and_never_replays_virtual_injections() {
        use std::time::Duration;
        let dir = tempfile::tempdir().unwrap();
        let mut s = LabStore::open(dir.path().join("rules.json"));
        run(&mut s, put()).unwrap();
        let mut tie = put();
        tie["rule"]["id"] = json!("late");
        tie["rule"]["action"]["value"] = json!(72);
        run(&mut s,tie).unwrap();
        let mut other = put();
        other["rule"]["id"] = json!("other");
        other["rule"]["target"] = json!("virtual-2026");
        other["rule"]["priority"] = json!(100);
        run(&mut s,other).unwrap();
        run(&mut s,json!({"op":"dispatch","event":{"kind":"hdr","value":true}})).unwrap();
        assert!(s.host_actions("virtual-2025").is_err());
        s.dispatch_event(Trigger::Hdr(true)).unwrap();
        assert_eq!(s.host_actions("virtual-2025").unwrap()["actions"],
            json!([{"id":"hdr","action":{"kind":"backlight","value":85}}]));
        assert_eq!(s.host_actions("virtual-2026").unwrap()["actions"][0]["id"],"other");
        assert!(s.host_actions("unknown").is_err());
        s.host_event.as_mut().unwrap().1 -= Duration::from_secs(46);
        assert!(s.host_actions("virtual-2025").is_err());
        s.dispatch_event(Trigger::Hdr(true)).unwrap();
        run(&mut s,put()).unwrap();
        assert!(s.host_actions("virtual-2025").is_err());
    }
    #[test]
    fn restart_restores_rules_without_replay() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rules.json");
        let mut s = LabStore::open(path.clone());
        run(&mut s, put()).unwrap();
        run(&mut s,json!({"op":"dispatch","event":{"kind":"hdr","value":true}})).unwrap();
        drop(s);
        let mut s = LabStore::open(path.clone());
        let v = run(&mut s,json!({"op":"snapshot"})).unwrap();
        assert_eq!(v["rules"].as_array().unwrap().len(),1);
        assert_eq!(v["devices"][0]["state"]["backlight"],65);
        assert_eq!(v["devices"][0]["writes"],0);
        assert_eq!(v["journal"].as_array().unwrap().len(),0);
        run(&mut s,json!({"op":"reset"})).unwrap();
        let v = run(&mut LabStore::open(path),json!({"op":"snapshot"})).unwrap();
        assert_eq!(v["rules"].as_array().unwrap().len(),0);
    }
    #[test]
    fn time_dispatch_without_file_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rules.json");
        let mut s = LabStore::open(path.clone());
        let mut rule = put();
        rule["rule"]["trigger"] = json!({"kind":"minute","value":1380});
        run(&mut s,rule).unwrap();
        // A directory cannot be replaced by the normal atomic rules-file save.
        // Dispatch must still succeed without touching this path.
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert_eq!(s.dispatch_event(Trigger::Minute(1379)).unwrap(),0);
        assert_eq!(s.dispatch_event(Trigger::Minute(1380)).unwrap(),1);
        assert!(s.dispatch_event(Trigger::Minute(1440)).is_err());
        let v=run(&mut s,json!({"op":"snapshot"})).unwrap();
        assert_eq!(v["devices"][0]["state"]["backlight"],85);
        assert_eq!(v["journal"].as_array().unwrap().len(),1);
        assert!(path.is_dir());
    }
    #[test]
    fn failed_save_preserves_in_memory_rules() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rules.json");
        let mut s = LabStore::open(path.clone());
        run(&mut s,put()).unwrap();
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(run(&mut s,json!({"op":"delete_rule","id":"hdr"})).is_err());
        assert_eq!(run(&mut s,json!({"op":"snapshot"})).unwrap()["rules"].as_array().unwrap().len(),1);
    }
    #[test]
    fn corrupt_file_preserved_until_explicit_change() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rules.json");
        fs::write(&path,b"invalid").unwrap();
        let mut s = LabStore::open(path.clone());
        let v = run(&mut s,json!({"op":"snapshot"})).unwrap();
        assert!(v["storageWarning"].is_string());
        assert_eq!(fs::read(&path).unwrap(),b"invalid");
        run(&mut s,put()).unwrap();
        assert!(run(&mut s,json!({"op":"snapshot"})).unwrap()["storageWarning"].is_null());
    }
    #[test]
    fn import_transactional_and_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rules.json");
        let mut s = LabStore::open(path.clone());
        run(&mut s,put()).unwrap();
        let before = fs::read(&path).unwrap();
        let rule = put()["rule"].clone();
        for doc in [
            json!({"version":2,"rules":[]}).to_string(),
            json!({"version":1,"rules":[rule.clone(),rule]}).to_string(),
            "x".repeat(MAX_RULE_DOCUMENT_BYTES+1),
        ] {
            assert!(run(&mut s,json!({"op":"import_rules","document":doc})).is_err());
            assert_eq!(fs::read(&path).unwrap(),before);
        }
        let v = run(&mut s,json!({"op":"import_rules","document":json!({"version":1,"rules":[]}).to_string()})).unwrap();
        assert_eq!(v["rules"].as_array().unwrap().len(),0);
    }
}
