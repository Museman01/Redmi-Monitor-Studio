//! Separate durable virtual and production volume rule sets, plus a short-lived
//! native event. Never store physical endpoints, receipts or execution state.
use crate::lab::{valid_id, Lab, Request, Trigger, MAX_RULE_DOCUMENT_BYTES};
use serde::{Deserialize,Serialize};
use serde_json::Value;
use std::{fs::{self, File}, io::{Read, Write}, path::{Path, PathBuf}, time::{Duration, Instant}};

pub struct LabStore {
    lab: Lab, path: PathBuf, warning: Option<String>,
    host_event: Option<(Trigger, Instant)>,
    live: LiveVolumeDocument, live_path: PathBuf, live_warning: Option<String>,
    next_volume_ticket:u64, volume_ticket:Option<VolumeTicket>,
}
const HOST_EVENT_LIFETIME: Duration=Duration::from_secs(45);
const MAX_LIVE_VOLUME_RULES:usize=24;
#[derive(Debug,Clone,Deserialize,Serialize)]
#[serde(deny_unknown_fields)]
pub struct LiveVolumeRule {
    pub id:String, pub enabled:bool, pub priority:i16, pub trigger:Trigger, pub volume:u8,
}
#[derive(Debug,Clone,Deserialize,Serialize)]
#[serde(tag="op",rename_all="snake_case",deny_unknown_fields)]
pub enum LiveVolumeRequest {
    List {},
    Save { rule:LiveVolumeRule },
    Delete { id:String },
    Plan { ip:String, name:String, expected:u8 },
}
struct VolumeTicket {
    number:u64, epoch:u64, ip:String, name:String, expected:u8, target:u8,
}
#[derive(Clone,Deserialize,Serialize)]
#[serde(deny_unknown_fields)]
struct LiveVolumeDocument { version:u8, rules:Vec<LiveVolumeRule> }
impl Default for LiveVolumeDocument {
    fn default()->Self { Self{version:1,rules:vec![]} }
}
fn valid_volume_rule(r:&LiveVolumeRule)->bool{
    valid_id(&r.id) && (-100..=100).contains(&r.priority) && r.trigger.event().valid()
        && r.volume<=100 && match &r.trigger {
            Trigger::ForegroundApp(name)=>name.trim().to_ascii_lowercase().ends_with(".exe") &&
                !name.contains(['\\','/',':']),
            _=>true,
        }
}
impl LiveVolumeDocument {
    fn parse(doc:&str)->Result<Self,String>{
        let parsed:Self=serde_json::from_str(doc).map_err(|_|"局域网音量规则文件格式无效。")?;
        let mut ids=std::collections::BTreeSet::new();
        if parsed.version!=1||parsed.rules.len()>MAX_LIVE_VOLUME_RULES
            || parsed.rules.iter().any(|r|!valid_volume_rule(r)||!ids.insert(&r.id)) {
            return Err("局域网音量规则文件格式无效。".into());
        }
        Ok(parsed)
    }
    fn winner(&self,trigger:&Trigger)->Option<&LiveVolumeRule>{
        let incoming=trigger.event();
        self.rules.iter().filter(|r|r.enabled&&r.trigger.event().matches(&incoming))
            .min_by(|a,b|b.priority.cmp(&a.priority).then_with(||a.id.cmp(&b.id)))
    }
}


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
        let live_path=path.with_file_name("live-lan-volume-rules.json");
        let (live,live_warning)=match load(&live_path){
            Ok(Some(doc))=>match LiveVolumeDocument::parse(&doc) {
                Ok(doc)=>(doc,None),Err(e)=>(LiveVolumeDocument::default(),Some(e))
            },
            Ok(None)=>(LiveVolumeDocument::default(),None),
            Err(_)=>(LiveVolumeDocument::default(),Some("无法读取局域网音量规则文件。".into())),
        };
        Self{lab,path,warning,host_event:None,live,live_path,live_warning,next_volume_ticket:0,volume_ticket:None}
    }
    /// No configuration write and no full snapshot allocation.
    pub fn dispatch_event(&mut self, event: Trigger) -> Result<usize, String> {
        let dispatched = self.lab.dispatch_event(event.clone())?;
        // Only direct calls by native Windows observers enter this path.
        // IPC Request::Dispatch executes inside Lab, not here.
        self.volume_ticket=None;
        self.host_event = Some((event, Instant::now()));
        Ok(dispatched)
    }
    pub fn clear_host_event(&mut self) { self.host_event = None; self.volume_ticket=None; }
    fn live_event(&self) -> Result<&Trigger,String> {
        let (event, at) = self.host_event.as_ref().ok_or("还没有近期的 Windows 触发事件。")?;
        if at.elapsed() >= HOST_EVENT_LIFETIME { return Err("Windows 触发事件已过期。".into()); }
        Ok(event)
    }
    pub fn host_actions(&self, target: &str) -> Result<Value, String> {
        let event=self.live_event()?;
        let actions = self.lab.selected_actions(event, target)?;
        Ok(serde_json::json!({"trigger":event,"actions":actions}))
    }
    pub fn live_volume_rules(&mut self, req:LiveVolumeRequest,epoch:u64)->Result<Value,String>{
        let response=|doc:&LiveVolumeDocument,warning:&Option<String>|
            serde_json::json!({"rules":doc.rules,"storageWarning":warning});
        if matches!(&req,LiveVolumeRequest::List{}){return Ok(response(&self.live,&self.live_warning));}
        if self.live_warning.is_some(){return Err("局域网音量规则文件无法读取，已保留原文件。".into());}
        let mut staged=self.live.clone();
        match req {
            LiveVolumeRequest::Plan{ip,name,expected}=>{
                self.volume_ticket=None;
                crate::lan_remote::address(&ip)?;
                if expected>100||!crate::lan_remote::valid_device_name(&name){
                    return Err("请重新读取目标显示器。".into());
                }
                let t=self.live_event()?.clone();
                let Some(r)=self.live.winner(&t) else{
                    return Ok(serde_json::json!({"trigger":t,"actions":[]}));
                };
                let (id,target)=(r.id.clone(),r.volume);
                let actions=serde_json::json!([{"id":id,"action":{"kind":"volume","value":target}}]);
                if expected==target {
                    return Ok(serde_json::json!({"trigger":t,"actions":actions}));
                }
                self.next_volume_ticket=self.next_volume_ticket.checked_add(1).ok_or("请重启程序后重新载入规则。")?;
                let number=self.next_volume_ticket;
                self.volume_ticket=Some(VolumeTicket{number,epoch,ip,name,expected,target});
                return Ok(serde_json::json!({"trigger":t,"actions":actions,"ticket":number.to_string()}));
            },
            LiveVolumeRequest::Save{rule}=>{
                if !valid_volume_rule(&rule){return Err("音量规则参数无效。".into());}
                if let Some(i)=staged.rules.iter().position(|r|r.id==rule.id){staged.rules[i]=rule;}
                else {
                    if staged.rules.len()>=MAX_LIVE_VOLUME_RULES{return Err("最多保存 24 条局域网音量规则。".into());}
                    staged.rules.push(rule);
                }
            },
            LiveVolumeRequest::Delete{id}=>{
                let i=staged.rules.iter().position(|r|r.id==id).ok_or("这条规则不存在。")?;
                staged.rules.remove(i);
            },
            LiveVolumeRequest::List{}=>unreachable!(),
        };
        let serialized=serde_json::to_string_pretty(&staged).map_err(|_|"无法保存局域网音量规则。")?;
        save(&self.live_path,&serialized).map_err(|_|"无法保存局域网音量规则，未更改现有规则。")?;
        self.live=staged;
        self.clear_host_event();
        Ok(response(&self.live,&self.live_warning))
    }
    /// Actual endpoint I/O runs after this lock is released. A rule ticket
    /// cannot be replayed, changed to a different target, or used after expiry.
    pub fn claim_live_volume(&mut self, number:&str, epoch:u64, ip:&str, name:&str, expected:u64, target:u64)->Result<(),String>{
        let ticket=self.volume_ticket.take().ok_or("音量规则已过期，请重新载入。")?;
        self.live_event()?;
        if ticket.number.to_string()!=number||ticket.epoch!=epoch||ticket.ip!=ip||ticket.name!=name||
            u64::from(ticket.expected)!=expected||u64::from(ticket.target)!=target {
            return Err("音量规则或目标设备已变化，请重新载入。".into());
        }
        Ok(())
    }
    pub fn execute(&mut self, request: Request) -> Result<Value, String> {
        let changes_rules = matches!(&request, Request::PutRule { .. } | Request::DeleteRule { .. } |
            Request::ImportRules { .. } | Request::Reset {});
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
        snapshot["storageWarning"] = serde_json::json!(self.warning);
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
    fn live(s:&mut LabStore, req:Value)->Result<Value,String>{
        s.live_volume_rules(serde_json::from_value(req).map_err(|e|e.to_string())?,7)
    }
    fn volume_rule(id:&str, volume:u8, priority:i16)->Value{
        json!({"id":id,"enabled":true,"priority":priority,"trigger":{"kind":"hdr","value":true},"volume":volume})
    }
    fn volume_plan()->Value{
        json!({"op":"plan","ip":"192.168.1.200","name":"REDMI G Pro 27U","expected":50})
    }
    #[test]
    fn production_rule_ticket_checks_scope_expiry_replacement_and_replay(){
        let d=tempfile::tempdir().unwrap(); let mut s=LabStore::open(d.path().join("offline-rules.json"));
        live(&mut s,json!({"op":"save","rule":volume_rule("night",45,10)})).unwrap();
        for case in 0..6 {
            s.dispatch_event(Trigger::Hdr(true)).unwrap();
            let v=live(&mut s,volume_plan()).unwrap();
            let ticket=v["ticket"].as_str().unwrap();
            if case==1{s.host_event.as_mut().unwrap().1-=Duration::from_secs(46);}
            if case==2{s.dispatch_event(Trigger::Hdr(true)).unwrap();}
            if case==3 {live(&mut s,volume_plan()).unwrap();}
            let expected=if case==4 {51}else{50};
            assert_eq!(s.claim_live_volume(ticket,if case==5{8}else{7},"192.168.1.200","REDMI G Pro 27U",expected,45).is_ok(),case==0);
            assert!(s.claim_live_volume(ticket,7,"192.168.1.200","REDMI G Pro 27U",50,45).is_err());
        }
    }
    #[test]
    fn live_volume_rules_use_only_native_events_and_do_not_touch_simulation(){
        let d=tempfile::tempdir().unwrap(); let path=d.path().join("offline-rules.json");
        let mut s=LabStore::open(path.clone());
        for r in [volume_rule("a",45,10),volume_rule("z",55,10),volume_rule("low",70,0)]{
            live(&mut s,json!({"op":"save","rule":r})).unwrap();
        }
        run(&mut s,json!({"op":"dispatch","event":{"kind":"hdr","value":true}})).unwrap();
        assert!(live(&mut s,volume_plan()).is_err());
        s.dispatch_event(Trigger::Hdr(true)).unwrap();
        assert_eq!(live(&mut s,volume_plan()).unwrap()["actions"],
            json!([{"id":"a","action":{"kind":"volume","value":45}}]));
        assert!(s.host_actions("virtual-2025").unwrap()["actions"].as_array().unwrap().is_empty());
        let mut disabled=volume_rule("a",40,10);disabled["enabled"]=json!(false);
        live(&mut s,json!({"op":"save","rule":disabled})).unwrap();
        assert!(live(&mut s,volume_plan()).is_err());
        s.dispatch_event(Trigger::Hdr(true)).unwrap();
        assert_eq!(live(&mut s,volume_plan()).unwrap()["actions"][0]["id"],"z");
        s.host_event.as_mut().unwrap().1-=Duration::from_secs(46);
        assert!(live(&mut s,volume_plan()).is_err());
        drop(s);
        let mut restart=LabStore::open(path.clone());
        assert_eq!(live(&mut restart,json!({"op":"list"})).unwrap()["rules"].as_array().unwrap().len(),3);
        assert!(live(&mut restart,volume_plan()).is_err());
        assert!(!path.exists());
    }
    #[test]
    fn live_volume_rules_reject_unknown_fields_paths_and_bad_values_without_saving(){
        let d=tempfile::tempdir().unwrap();let path=d.path().join("offline-rules.json");
        let mut s=LabStore::open(path);
        let mut extra=volume_rule("bad",35,0);extra["address"]=json!("192.0.2.42");
        let mut path_rule=volume_rule("bad",35,0);path_rule["trigger"]=json!({"kind":"foreground_app","value":"C:\\secret.exe"});
        for bad in [extra,path_rule,volume_rule("bad",101,0),volume_rule("bad",40,101)]{
            assert!(live(&mut s,json!({"op":"save","rule":bad})).is_err());
        }
        assert!(!s.live_path.exists());
        fs::write(&s.live_path,"bad-data").unwrap();let mut corrupt=LabStore::open(s.path.clone());
        assert!(live(&mut corrupt,json!({"op":"save","rule":volume_rule("good",45,10)})).is_err());
        assert_eq!(fs::read_to_string(&s.live_path).unwrap(),"bad-data");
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
