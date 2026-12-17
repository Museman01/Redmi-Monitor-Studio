//! Explicitly enabled, single-output HDR observation for the virtual lab.
//! Never sends a command to a monitor. No polling before opt-in.
use redmi_wire_core::{event_gate::EventGate,lab::Trigger,lab_store::LabStore,simulation::Event};
use serde_json::{json,Value};
use std::{sync::{Arc,Mutex,mpsc::{self,Sender,RecvTimeoutError}},thread::{self,JoinHandle},time::Duration};
type SharedLab=Arc<Mutex<LabStore>>;
const INTERVAL:Duration=Duration::from_secs(5);
#[derive(Default)]
struct Status{
    id:Option<String>,name:Option<String>,mode:Option<String>,
    samples:u64,edges:u64,matched:u64,dropped:u64,error:Option<String>,
}
#[derive(Default)]
pub struct HdrObserver{status:Arc<Mutex<Status>>,worker:Option<Worker>}
struct Worker{stop:Sender<()>,thread:JoinHandle<()>}
#[derive(Debug)]
struct Sample{binding:String,name:String,mode:String}
fn select(outputs:&Value,id:&str)->Result<Sample,String>{
    let outputs=outputs.as_array().ok_or("Invalid display topology")?;
    let mut candidates=outputs.iter().filter(|v|v["id"].as_str()==Some(id));
    let output=candidates.next().ok_or("所选显示输出已断开")?;
    if candidates.next().is_some(){return Err("显示输出标识冲突".into())}
    let binding=output["binding"].as_str().filter(|s|!s.is_empty()&&s.len()<=2048&&!s.chars().any(char::is_control))
        .ok_or("无法确认显示输出身份")?.to_owned();
    let name=output["name"].as_str().unwrap_or("未知显示器").chars().take(128).collect();
    let mode=match output["color"]["mode"].as_str(){
        Some("hdr")=>"hdr",Some("sdr")=>"sdr",Some("wcg")=>"wcg",_=>"unknown",
    }.to_owned();
    Ok(Sample{binding,name,mode})
}
fn transition(gate:&mut EventGate,mode:&str)->Option<Event>{
    match mode{
        "hdr"=>gate.hdr(true),
        "sdr"|"wcg"=>gate.hdr(false),
        _=>{gate.reset();None}
    }
}
fn observe(gate:&mut EventGate,lab:&SharedLab,status:&Arc<Mutex<Status>>,sample:Sample){
    let edge=transition(gate,&sample.mode);
    if let Ok(mut s)=status.lock(){
        s.mode=Some(sample.mode);
        s.name=Some(sample.name);
        s.samples=s.samples.saturating_add(1);
    }
    let Some(Event::Hdr(enabled))=edge else{return};
    let result=match lab.try_lock(){
        Ok(mut lab)=>Some(lab.dispatch_event(Trigger::Hdr(enabled))),
        Err(_)=>None,
    };
    if let Ok(mut s)=status.lock(){
        s.edges=s.edges.saturating_add(1);
        match result{
            Some(Ok(n))=>s.matched=s.matched.saturating_add(n as u64),
            Some(Err(e))=>{s.dropped=s.dropped.saturating_add(1);s.error=Some(e);}
            None=>s.dropped=s.dropped.saturating_add(1),
        }
    }
}
impl HdrObserver{
    pub fn status(&self)->Result<Value,String>{
        let active=self.worker.as_ref().is_some_and(|w|!w.thread.is_finished());
        let s=self.status.lock().map_err(|_|"HDR status lock failed")?;
        Ok(json!({"active":active,"supported":cfg!(windows),"id":s.id,"name":s.name,"mode":s.mode,
            "samples":s.samples,"edges":s.edges,"matched":s.matched,"dropped":s.dropped,"error":s.error}))
    }
    pub fn set_enabled(&mut self,enabled:bool,id:Option<String>,lab:SharedLab)->Result<Value,String>{
        if self.worker.as_ref().is_some_and(|w|w.thread.is_finished()){self.stop()?;}
        if !enabled{self.stop()?;return self.status()}
        #[cfg(not(windows))]
        {let _=(id,lab);return Err("HDR observation requires Windows".into())}
        #[cfg(windows)]
        {
            let id=id.filter(|s|!s.is_empty()&&s.len()<=64).ok_or("请选择显示输出")?;
            if self.worker.is_some(){
                if self.status.lock().map_err(|_|"HDR status lock failed")?.id.as_deref()!=Some(id.as_str()){
                    return Err("请先停止当前 HDR 监听".into())
                }
                return self.status()
            }
            let epoch=crate::lifecycle::epoch();
            let baseline=select(&crate::display_query::query_bound()?,&id)?;
            if !crate::lifecycle::unchanged(epoch){return Err("电源状态已变化，请重新启用监听".into())}
            let status=Arc::new(Mutex::new(Status{id:Some(id.clone()),name:Some(baseline.name.clone()),
                mode:Some(baseline.mode.clone()),samples:1,..Status::default()}));
            let shared=Arc::clone(&status);
            let (stop,rx)=mpsc::channel::<()>();
            let thread=thread::Builder::new().name("hdr-events".into()).spawn(move||{
                let mut gate=EventGate::default();
                let _=transition(&mut gate,&baseline.mode);
                loop{
                    if !matches!(rx.recv_timeout(INTERVAL),Err(RecvTimeoutError::Timeout)){break}
                    let sample=(||->Result<Sample,String>{
                        if !crate::lifecycle::unchanged(epoch){return Err("电源状态已变化，请重新启用监听".into())}
                        let sample=select(&crate::display_query::query_bound()?,&id)?;
                        if sample.binding!=baseline.binding{return Err("显示输出身份已变化，请重新选择".into())}
                        if !crate::lifecycle::unchanged(epoch){return Err("电源状态已变化，请重新启用监听".into())}
                        Ok(sample)
                    })();
                    match rx.try_recv(){
                        Ok(())|Err(mpsc::TryRecvError::Disconnected)=>break,
                        Err(mpsc::TryRecvError::Empty)=>{}
                    }
                    match sample{
                        Ok(sample)=>observe(&mut gate,&lab,&shared,sample),
                        Err(e)=>{if let Ok(mut s)=shared.lock(){s.mode=None;s.error=Some(e);}break}
                    }
                }
            }).map_err(|e|e.to_string())?;
            self.status=status;
            self.worker=Some(Worker{stop,thread});
            self.status()
        }
    }
    fn stop(&mut self)->Result<(),String>{
        if let Some(w)=self.worker.take(){let _=w.stop.send(());w.thread.join().map_err(|_|"HDR observer thread failed")?;}
        Ok(())
    }
}
impl Drop for HdrObserver{fn drop(&mut self){let _=self.stop();}}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn selected_output_requires_unique_binding(){
        let value=json!([{"id":"a","binding":"path-a","name":"A","color":{"mode":"hdr"}},
            {"id":"b","binding":"path-b","name":"B","color":{"mode":"sdr"}}]);
        assert_eq!(select(&value,"b").unwrap().binding,"path-b");
        assert_eq!(select(&value,"a").unwrap().mode,"hdr");
        assert!(select(&value,"c").is_err());
        assert!(select(&json!([{"id":"a","color":{"mode":"hdr"}}]),"a").is_err());
        assert!(select(&json!([value[0].clone(),value[0].clone()]),"a").is_err());
    }
    #[test]
    fn unknown_gap_rebaselines_and_wcg_is_not_hdr(){
        let mut g=EventGate::default();
        assert_eq!(transition(&mut g,"hdr"),None);
        assert_eq!(transition(&mut g,"hdr"),None);
        assert_eq!(transition(&mut g,"wcg"),Some(Event::Hdr(false)));
        assert_eq!(transition(&mut g,"sdr"),None);
        assert_eq!(transition(&mut g,"unknown"),None);
        assert_eq!(transition(&mut g,"hdr"),None);
        assert_eq!(transition(&mut g,"sdr"),Some(Event::Hdr(false)));
    }
    #[test]
    fn baseline_and_busy_drop_no_replay(){
        let lab=Arc::new(Mutex::new(LabStore::open(std::env::temp_dir().join(format!("rms-hdr-test-{}-no-rules.json",std::process::id())))));
        let status=Arc::new(Mutex::new(Status::default()));
        let mut gate=EventGate::default();
        let sample=|mode:&str|Sample{binding:"test".into(),name:"Fixture".into(),mode:mode.into()};
        observe(&mut gate,&lab,&status,sample("sdr"));
        let held=lab.lock().unwrap();
        observe(&mut gate,&lab,&status,sample("hdr"));
        drop(held);
        observe(&mut gate,&lab,&status,sample("hdr"));
        let s=status.lock().unwrap();
        assert_eq!(s.samples,3);assert_eq!(s.edges,1);assert_eq!(s.dropped,1);assert_eq!(s.matched,0);
    }
}
