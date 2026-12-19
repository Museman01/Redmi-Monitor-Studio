//! Local clock automation for the virtual lab only. No hardware or disk access.
use redmi_wire_core::{event_gate::EventGate, lab::Trigger, lab_store::LabStore, simulation::Event};
use serde_json::{json, Value};
use std::{sync::{Arc, Mutex, mpsc::{self, Sender, RecvTimeoutError}}, thread::{self, JoinHandle}, time::Duration};

type SharedLab=Arc<Mutex<LabStore>>;
#[derive(Default)]
struct Status {
    minute:Option<u16>, ticks:u64, matched:u64, dropped:u64, error:Option<String>,
}
#[derive(Default)]
pub struct TimeObserver {
    status:Arc<Mutex<Status>>,
    worker:Option<Worker>,
}
struct Worker { stop:Sender<()>, thread:JoinHandle<()> }

/// Encode a lexicographically ordered calendar day, not elapsed days.
/// DST fall-back and other backward adjustments are suppressed by EventGate.
fn sample(year:u16,month:u16,day:u16,hour:u16,minute:u16,second:u16,millis:u16)->Result<(i32,u16,Duration),String>{
    if year==0 || !(1..=12).contains(&month) || !(1..=31).contains(&day)
        || hour>=24 || minute>=60 || second>=60 || millis>=1000 {
        return Err("Invalid local clock sample".into());
    }
    let day_key=i32::from(year)*512+i32::from(month)*32+i32::from(day);
    let elapsed=u64::from(second)*1000+u64::from(millis);
    Ok((day_key,hour*60+minute,Duration::from_millis(60_000-elapsed)))
}
#[cfg(windows)]
fn local_clock()->Result<(i32,u16,Duration),String>{
    use windows_sys::Win32::{Foundation::SYSTEMTIME,System::SystemInformation::GetLocalTime};
    let mut t:SYSTEMTIME=unsafe{std::mem::zeroed()};
    unsafe{GetLocalTime(&mut t);}
    sample(t.wYear,t.wMonth,t.wDay,t.wHour,t.wMinute,t.wSecond,t.wMilliseconds)
}
struct ClockGate { minutes: EventGate, epoch: u64 }
impl ClockGate {
    fn new(epoch:u64) -> Self { Self { minutes:EventGate::default(), epoch } }
    fn observe(&mut self, epoch:u64, day:i32, minute:u16) -> Option<Event> {
        // Consume the first stable sample in the new power generation as a
        // baseline, while keeping the no-replay floor across clock changes.
        let baseline = self.epoch != epoch;
        self.epoch = epoch;
        let event = self.minutes.minute(day,minute);
        if baseline { None } else { event }
    }
}
fn observe(gate:&mut ClockGate,lab:&SharedLab,status:&Arc<Mutex<Status>>,epoch:u64,day:i32,minute:u16){
    if !crate::lifecycle::unchanged(epoch) { return; }
    if let Ok(mut s)=status.lock(){s.minute=Some(minute);}
    let Some(Event::Minute(value))=gate.observe(epoch,day,minute) else{return};
    // Do not wait behind a slow configuration save or queue a late event.
    let result=match lab.try_lock(){
        Ok(mut lab) if crate::lifecycle::unchanged(epoch) => Some(lab.dispatch_event(Trigger::Minute(value))),
        _=>None,
    };
    if let Ok(mut s)=status.lock(){
        s.ticks=s.ticks.saturating_add(1);
        match result{
            Some(Ok(n))=>s.matched=s.matched.saturating_add(n as u64),
            Some(Err(e))=>{s.dropped=s.dropped.saturating_add(1);s.error=Some(e);}
            None=>s.dropped=s.dropped.saturating_add(1),
        }
    }
}
impl TimeObserver {
    pub fn status(&self)->Result<Value,String>{
        let active=self.worker.as_ref().is_some_and(|w|!w.thread.is_finished());
        let s=self.status.lock().map_err(|_|"Time status lock failed")?;
        Ok(json!({"supported":cfg!(windows),"active":active,"minute":s.minute,
            "ticks":s.ticks,"matched":s.matched,"dropped":s.dropped,"error":s.error}))
    }
    pub fn set_enabled(&mut self,enabled:bool,lab:SharedLab)->Result<Value,String>{
        if self.worker.as_ref().is_some_and(|w|w.thread.is_finished()){self.stop()?;}
        if !enabled{self.stop()?;return self.status()}
        #[cfg(not(windows))]
        {let _=lab;return Err("Local time automation requires Windows".into())}
        #[cfg(windows)]
        {
            if self.worker.is_none(){
                // Read baseline before starting; enabling does not dispatch it.
                let epoch=crate::lifecycle::epoch();
                let (day,minute,_)=local_clock()?;
                if !crate::lifecycle::unchanged(epoch) { return Err("电源状态已变化，请重新启用监听".into()); }
                let status=Arc::new(Mutex::new(Status{minute:Some(minute),..Status::default()}));
                let shared=Arc::clone(&status);
                let (stop,rx)=mpsc::channel::<()>();
                let thread=thread::Builder::new().name("time-events".into()).spawn(move||{
                    let mut gate=ClockGate::new(epoch);
                    let _=gate.observe(epoch,day,minute);
                    loop{
                        let sample_epoch=crate::lifecycle::epoch();
                        let (day,minute,wait)=match local_clock(){
                            Ok(v)=>v,
                            Err(e)=>{if let Ok(mut s)=shared.lock(){s.error=Some(e);}break;}
                        };
                        // A stop sent while sampling takes precedence.
                        match rx.try_recv(){
                            Ok(())|Err(mpsc::TryRecvError::Disconnected)=>break,
                            Err(mpsc::TryRecvError::Empty)=>{}
                        }
                        if !crate::lifecycle::unchanged(sample_epoch) { continue; }
                        observe(&mut gate,&lab,&shared,sample_epoch,day,minute);
                        match rx.recv_timeout(wait){
                            Err(RecvTimeoutError::Timeout)=>{},
                            _=>break,
                        }
                    }
                }).map_err(|e|e.to_string())?;
                self.status=status;
                self.worker=Some(Worker{stop,thread});
            }
            self.status()
        }
    }
    fn stop(&mut self)->Result<(),String>{
        if let Some(w)=self.worker.take(){
            let _=w.stop.send(());
            w.thread.join().map_err(|_|"Time observer thread failed")?;
        }
        Ok(())
    }
}
impl Drop for TimeObserver{fn drop(&mut self){let _=self.stop();}}

#[cfg(test)]
mod tests{
    use super::*;
    use redmi_wire_core::lab::Request;
    #[test]
    fn minute_boundary_and_calendar_order(){
        let (a,m,w)=sample(2026,12,31,23,59,59,900).unwrap();
        let (b,n,x)=sample(2027,1,1,0,0,0,0).unwrap();
        assert!(b>a);assert_eq!(m,1439);assert_eq!(n,0);
        assert_eq!(w,Duration::from_millis(100));assert_eq!(x,Duration::from_secs(60));
        assert!(sample(2026,1,1,24,0,0,0).is_err());
        assert!(sample(2026,1,1,0,0,60,0).is_err());
    }
    #[test]
    fn no_baseline_catchup_or_duplicate_and_busy_drops(){
        let dir=std::env::temp_dir().join(format!("rms-clock-test-{}",std::process::id()));
        let lab=Arc::new(Mutex::new(LabStore::open(dir.join("rules.json"))));
        let status=Arc::new(Mutex::new(Status::default()));
        let epoch=crate::lifecycle::epoch();
        let mut gate=ClockGate::new(epoch);
        observe(&mut gate,&lab,&status,epoch,1,100);
        assert_eq!(status.lock().unwrap().ticks,0);
        observe(&mut gate,&lab,&status,epoch,1,103);
        observe(&mut gate,&lab,&status,epoch,1,101);
        observe(&mut gate,&lab,&status,epoch,1,103);
        assert_eq!(status.lock().unwrap().ticks,1);
        let locked=lab.lock().unwrap();
        observe(&mut gate,&lab,&status,epoch,1,104);
        drop(locked);
        observe(&mut gate,&lab,&status,epoch,1,104);
        assert_eq!(status.lock().unwrap().ticks,2);
        assert_eq!(status.lock().unwrap().dropped,1);
        assert!(lab.lock().unwrap().execute(Request::Snapshot{}).unwrap()["journal"].as_array().unwrap().is_empty());
    }
    #[test]
    fn first_sample_after_power_change_is_not_dispatched() {
        let mut gate=ClockGate::new(7);
        assert_eq!(gate.observe(7,1,100),None);
        assert_eq!(gate.observe(7,1,101),Some(Event::Minute(101)));
        assert_eq!(gate.observe(8,1,128),None);
        assert_eq!(gate.observe(8,1,128),None);
        assert_eq!(gate.observe(8,1,129),Some(Event::Minute(129)));
        assert_eq!(gate.observe(9,1,120),None);
        assert_eq!(gate.observe(9,1,129),None);
        assert_eq!(gate.observe(9,1,130),Some(Event::Minute(130)));
    }

}
