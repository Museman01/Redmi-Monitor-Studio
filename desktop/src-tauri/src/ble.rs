//! User-initiated BLE discovery and bounded numeric transactions.
use redmi_wire_core::gatt::{NumericChange,valid_batch};
use serde_json::Value;

#[cfg(windows)]
pub async fn scan() -> Result<Value,String> { platform::scan().await }
#[cfg(not(windows))]
pub async fn scan() -> Result<Value,String> { Err("BLE diagnostic is Windows-only".into()) }
#[cfg(windows)]
pub async fn probe(address:String, token:String) -> Result<Value,String> { platform::probe(address,token).await }
#[cfg(windows)]
pub async fn apply(address:String,token:String,changes:Vec<NumericChange>,receipt:String)->Result<Value,String>{
    platform::apply(address,token,changes,receipt).await
}
#[cfg(not(windows))]
pub async fn apply(_address:String,_token:String,_changes:Vec<NumericChange>,_receipt:String)->Result<Value,String>{Err("BLE control is Windows-only".into())}
#[cfg(not(windows))]
pub async fn probe(_address:String,_token:String) -> Result<Value,String> { Err("BLE diagnostic is Windows-only".into()) }

#[cfg(windows)]
mod platform {
    use super::*;
    use btleplug::{api::{Central, Manager as _, Peripheral as _, ScanFilter, Characteristic, CharPropFlags, WriteType, ValueNotification},
        platform::{Manager, Adapter, Peripheral}};
    use futures_util::{Stream, StreamExt, FutureExt};
    use redmi_wire_core::{encode, Command, MAX_COMMAND, SERVICE_UUID, COMMAND_UUID, RESPONSE_UUID,
        control::{Backend, State}, gatt::{ReplyFrame,apply_numeric_batch,NumericError,BLE_SOURCE_TARGETS,readback_origins}, session::{Exchange, Session}};
    use serde_json::json;
    use std::{future::Future, pin::Pin, sync::{Mutex,OnceLock}, time::{Duration,Instant}};
    use tokio::time::{sleep,timeout};
    use uuid::Uuid;
    const STEP:Duration=Duration::from_secs(5);
    const SCAN:Duration=Duration::from_secs(4);
    const MAX_CANDIDATES:usize=64;
    const CACHE_TTL:Duration=Duration::from_secs(20);
    const RECEIPT_TTL:Duration=Duration::from_secs(120);
    // One in-memory observation, never a token or authenticated radio session.
    struct Receipt{number:u64,address:String,epoch:u64,at:Instant,state:Value}
    #[derive(Default)]
    struct Receipts{sequence:u64,current:Option<Receipt>}
    static RECEIPTS:OnceLock<Mutex<Receipts>>=OnceLock::new();
    fn receipts()->&'static Mutex<Receipts>{RECEIPTS.get_or_init(||Mutex::new(Receipts::default()))}
    fn clear_receipt()->Result<(),String>{
        receipts().lock().map_err(|_|"BLE observation lock failed")?.current.take();Ok(())
    }
    fn eligible(r:&Receipt,address:&str,number:&str,epoch:u64,age:Duration,changes:&[NumericChange])->bool{
        r.address==address&&r.number.to_string()==number&&r.epoch==epoch&&age<RECEIPT_TTL
            &&valid_batch(changes)&&changes.iter().all(|c|{
                match *c{
                    NumericChange::Backlight{expected,..}=>r.state["backlight"].as_u64()==Some(expected.into()),
                    NumericChange::Volume{expected,..}=>r.state["volume"].as_u64()==Some(expected.into()),
                    NumericChange::Mute{expected,..}=>r.state["muted"].as_bool()==Some(expected),
                    NumericChange::Source{expected,..}=>r.state["source"].as_u64()==Some(expected.into()),
                }
            })
    }
    fn issue(address:String,epoch:u64,mut state:Value)->Result<Value,String>{
        if !crate::lifecycle::unchanged(epoch){return Err("系统电源状态已变化，请重新读取".into())}
        let mut store=receipts().lock().map_err(|_|"BLE observation lock failed")?;
        store.sequence=store.sequence.checked_add(1).ok_or("BLE observation counter exhausted")?;
        let number=store.sequence;
        store.current=Some(Receipt{number,address,epoch,at:Instant::now(),state:state.clone()});
        state["receipt"]=json!(number.to_string());
        state["receiptTtlSeconds"]=json!(RECEIPT_TTL.as_secs());
        Ok(state)
    }
    pub async fn probe(address:String,token:String)->Result<Value,String>{
        clear_receipt()?;
        let epoch=crate::lifecycle::epoch();
        let state=transact(address.clone(),token,None,epoch).await?;
        issue(address,epoch,state)
    }
    pub async fn apply(address:String,token:String,changes:Vec<NumericChange>,number:String)->Result<Value,String>{
        // Consume even on mismatch or transport failure. Never replay a receipt.
        let receipt=receipts().lock().map_err(|_|"BLE observation lock failed")?.current.take()
            .ok_or("请先连接并读取设备状态")?;
        let epoch=crate::lifecycle::epoch();
        if !eligible(&receipt,&address,&number,epoch,receipt.at.elapsed(),&changes){
            return Err("设备读取凭证已失效或参数已变化，请重新读取".into())
        }
        let state=transact(address.clone(),token,Some(changes),epoch).await?;
        issue(address,epoch,state)
    }
    type Entries=Vec<(Peripheral,Value)>;
    struct Cached { at:Instant, epoch:u64, adapter:Adapter, entries:Entries }
    static CACHE:OnceLock<Mutex<Option<Cached>>>=OnceLock::new();
    fn cache()->&'static Mutex<Option<Cached>>{CACHE.get_or_init(||Mutex::new(None))}
    fn remember(adapter:Adapter,entries:Entries,epoch:u64){
        if !crate::lifecycle::unchanged(epoch){return}
        let at=Instant::now();
        if let Ok(mut slot)=cache().lock(){*slot=Some(Cached{at,epoch,adapter,entries});}
        // Single bounded expiry timer, not a scanner or persistent connection.
        tauri::async_runtime::spawn(async move{
            sleep(CACHE_TTL).await;
            if let Ok(mut slot)=cache().lock(){
                if slot.as_ref().is_some_and(|c|c.at==at){slot.take();}
            }
        });
    }
    fn take_cached(address:&str)->Option<(Adapter,Entries)>{
        let c=cache().lock().ok()?.take()?;
        if !cache_eligible(c.at.elapsed(),c.epoch,crate::lifecycle::epoch(),
            c.entries.iter().any(|(_,v)|v["address"].as_str()==Some(address))){return None}
        Some((c.adapter,c.entries))
    }
    fn cache_eligible(age:Duration,recorded_epoch:u64,current_epoch:u64,address_matches:bool)->bool{
        age<CACHE_TTL&&recorded_epoch==current_epoch&&address_matches
    }
    #[cfg(test)]
    mod cache_tests{
        use super::*;
        #[test]
        fn receipt_checks_observation_address_generation_epoch_and_age(){
            let r=Receipt{number:7,address:"fixture".into(),epoch:3,at:Instant::now(),state:state_json(State{volume:Some(40),backlight:None,..State::default()})};
            let change=[NumericChange::Volume{expected:40,value:20}];
            assert!(eligible(&r,"fixture","7",3,Duration::from_secs(119),&change));
            assert!(!eligible(&r,"fixture","7",3,RECEIPT_TTL,&change));
            assert!(!eligible(&r,"other","7",3,Duration::ZERO,&change));
            assert!(!eligible(&r,"fixture","6",3,Duration::ZERO,&change));
            assert!(!eligible(&r,"fixture","7",4,Duration::ZERO,&change));
            assert!(!eligible(&r,"fixture","7",3,Duration::ZERO,&[NumericChange::Volume{expected:41,value:20}]));
            assert!(!eligible(&r,"fixture","7",3,Duration::ZERO,&[NumericChange::Backlight{expected:65,value:85}]));
            assert!(r.state["capabilities"]["backlight"].is_null());
            assert_eq!(r.state["capabilities"]["volume"]["max"],100);
        }
        #[test]
        fn mute_receipt_requires_a_matching_boolean(){
            let mut r=Receipt{number:7,address:"fixture".into(),epoch:3,at:Instant::now(),state:state_json(State::default())};
            let change=[NumericChange::Mute{expected:false,value:true}];
            assert!(!eligible(&r,"fixture","7",3,Duration::ZERO,&change));
            r.state=state_json(State{muted:Some(true),..State::default()});
            assert!(!eligible(&r,"fixture","7",3,Duration::ZERO,&change));
            r.state=state_json(State{muted:Some(false),..State::default()});
            assert!(eligible(&r,"fixture","7",3,Duration::ZERO,&change));
        }
        #[test]
        fn source_receipt_requires_matching_source_and_supported_target(){
            let mut r=Receipt{number:7,address:"fixture".into(),epoch:3,at:Instant::now(),state:state_json(State::default())};
            let change=[NumericChange::Source{expected:29,value:24}];
            assert!(!eligible(&r,"fixture","7",3,Duration::ZERO,&change));
            assert_eq!(r.state["capabilities"]["sourceTargets"],json!([]));
            r.state=state_json(State{source:Some(redmi_wire_core::Source::Dp),..State::default()});
            assert!(eligible(&r,"fixture","7",3,Duration::ZERO,&change));
            assert_eq!(r.state["capabilities"]["sourceTargets"],json!([29,23,24]));
            assert!(!eligible(&r,"fixture","7",3,Duration::ZERO,&[NumericChange::Source{expected:29,value:30}]));
            assert!(!eligible(&r,"fixture","7",3,Duration::ZERO,&[NumericChange::Source{expected:23,value:24}]));
        }
        #[test]
        fn cache_is_bounded_to_address_epoch_and_age(){
            assert!(cache_eligible(Duration::from_secs(19),4,4,true));
            assert!(!cache_eligible(Duration::from_secs(20),4,4,true));
            assert!(!cache_eligible(Duration::ZERO,4,5,true));
            assert!(!cache_eligible(Duration::ZERO,4,4,false));
        }
    }
    type Notifications=Pin<Box<dyn Stream<Item=ValueNotification>+Send>>;
    fn service()->Uuid { SERVICE_UUID.parse().expect("constant UUID") }
    async fn step<T>(operation:&str, f:impl Future<Output=btleplug::Result<T>>) -> Result<T,String> {
        // Do not expose driver errors that might include authentication payloads.
        timeout(STEP,f).await.map_err(|_|format!("{operation}: timeout"))?
            .map_err(|_|format!("{operation}: Bluetooth operation failed"))
    }
    async fn candidates()->Result<(Adapter,Vec<(Peripheral,Value)>),String> {
        let manager=step("Bluetooth manager",Manager::new()).await?;
        let adapters=step("List adapters",manager.adapters()).await?;
        let adapter=adapters.into_iter().next().ok_or("No Bluetooth adapter")?;
        let start=step("Start scan",adapter.start_scan(ScanFilter{services:vec![service()]})).await;
        if let Err(e)=start { let _=step("Stop scan",adapter.stop_scan()).await; return Err(e); }
        sleep(SCAN).await;
        step("Stop scan",adapter.stop_scan()).await?;
        let peripherals=step("List peripherals",adapter.peripherals()).await?;
        let entries=timeout(STEP,async {
            let mut out=Vec::new();
            for p in peripherals.into_iter().take(256) {
                let Ok(Some(props))=p.properties().await else {continue};
                if !props.services.contains(&service()) {continue}
                let address=p.address().to_string();
                if out.iter().any(|(_,v):&(Peripheral,Value)|v["address"]==address) {continue}
                let name=props.local_name.unwrap_or_else(||"BLE companion".into()).chars().take(100).collect::<String>();
                let entry=json!({"address":address,"name":name,"rssi":props.rssi});
                out.push((p,entry));
                if out.len()>=MAX_CANDIDATES {break}
            }
            out
        }).await.map_err(|_|"BLE candidate query timed out")?;
        Ok((adapter,entries))
    }
    pub async fn scan()->Result<Value,String> {
        clear_receipt()?;
        if let Ok(mut slot)=cache().lock(){slot.take();}
        let epoch=crate::lifecycle::epoch();
        let (adapter,entries)=candidates().await?;
        if !crate::lifecycle::unchanged(epoch){return Err("系统电源状态已变化，请重新搜索".into())}
        let value=json!(entries.iter().map(|(_,v)|v).collect::<Vec<_>>());
        remember(adapter,entries,epoch);
        Ok(value)
    }

    struct Link {
        peripheral:Peripheral,
        command:Characteristic,
        response:Characteristic,
        notifications:Notifications,
        epoch:u64,
    }
    impl Exchange for Link {
        type Error=String;
        fn exchange(&mut self, command:&[u8])->Result<Vec<u8>,String> {
            // Called only inside spawn_blocking; use Tauri's existing async runtime.
            tauri::async_runtime::block_on(async {
                if !crate::lifecycle::unchanged(self.epoch){return Err("系统电源状态已变化".into())}
                if command.is_empty() || command.len()>MAX_COMMAND || command.last()!=Some(&b'\n') {
                    return Err("Invalid BLE command frame".into());
                }
                // No protocol transaction ID: reject queued stale replies instead
                // of draining and guessing which command they belong to.
                if self.notifications.next().now_or_never().is_some() {
                    return Err("Unexpected queued BLE notification; reconnect".into());
                }
                timeout(STEP,async {
                    self.peripheral.write(&self.command,command,WriteType::WithResponse).await
                        .map_err(|_|"BLE command write failed".to_string())?;
                    let mut frame=ReplyFrame::default();
                    for _ in 0..64 {
                        let n=self.notifications.next().await.ok_or("BLE notification stream ended")?;
                        if n.uuid!=self.response.uuid {continue}
                        if let Some(reply)=frame.push(&n.value).map_err(|_|"Invalid BLE reply framing")? {return Ok(reply);}
                    }
                    Err("BLE notification limit exceeded".into())
                }).await.map_err(|_|"BLE exchange timed out".to_string())?
            })
        }
    }

    async fn prepare(p:&Peripheral,epoch:u64)->Result<Link,String> {
        step("Discover GATT services",p.discover_services()).await?;
        let chars=p.characteristics();
        let command_uuid:Uuid=COMMAND_UUID.parse().expect("constant UUID");
        let response_uuid:Uuid=RESPONSE_UUID.parse().expect("constant UUID");
        let get=|uuid| {
            let mut matches=chars.iter().filter(|c|c.service_uuid==service() && c.uuid==uuid);
            let first=matches.next().cloned().ok_or("Required GATT characteristic missing")?;
            if matches.next().is_some(){return Err("Ambiguous GATT characteristic")}
            Ok(first)
        };
        let command=get(command_uuid)?;
        let response=get(response_uuid)?;
        if !command.properties.contains(CharPropFlags::WRITE) || !response.properties.intersects(CharPropFlags::NOTIFY|CharPropFlags::INDICATE){
            return Err("Companion does not support acknowledged writes and notifications".into());
        }
        let notifications=step("Notification stream",p.notifications()).await?;
        step("Subscribe",p.subscribe(&response)).await?;
        Ok(Link{peripheral:p.clone(),command,response,notifications,epoch})
    }

    fn state_json(state:State)->Value {
        json!({"source":state.source.map(|s|s as u8),"volume":state.volume,
            "backlight":state.backlight,"muted":state.muted,"evidence":readback_origins(state),
            "capabilities":{
                "backlight":state.backlight.map(|_|json!({"min":1,"max":100,"step":1,"unit":"percent"})),
                "volume":state.volume.map(|_|json!({"min":0,"max":100,"step":1,"unit":"percent"})),
                "mute":state.muted.is_some(),
                "sourceTargets":if state.source.is_some(){BLE_SOURCE_TARGETS.as_slice()}else{&[]}
            }})
    }
    async fn transact(address:String,token:String,changes:Option<Vec<NumericChange>>,epoch:u64)->Result<Value,String> {
        if changes.as_ref().is_some_and(|c|!valid_batch(c)){return Err("Invalid numeric control range".into())}
        if address.len()>64 || encode(Command::Auth(&token)).is_err() {
            return Err("Invalid address or companion authentication token".into());
        }
        if !crate::lifecycle::unchanged(epoch){return Err("系统电源状态已变化，请重新读取".into())}
        let (adapter,entries)=match take_cached(&address){Some(v)=>v,None=>candidates().await?};
        let mut matches=entries.into_iter().filter(|(_,v)|v["address"].as_str()==Some(address.as_str()));
        let (p,entry)=matches.next().ok_or("Selected companion is no longer advertised")?;
        if matches.next().is_some(){return Err("Ambiguous BLE address".into())}
        let props=step("Check companion properties",p.properties()).await?.ok_or("BLE device unavailable")?;
        if p.address().to_string()!=address||!props.services.contains(&service())||!crate::lifecycle::unchanged(epoch){
            return Err("BLE 设备已变化，请重新搜索".into())
        }
        if step("Check connection",p.is_connected()).await? {
            return Err("Companion is already connected; close the other client first".into());
        }
        let result=async {
            step("Connect",p.connect()).await?;
            let link=prepare(&p,epoch).await?;
            // Only explicit allowlisted changes, never arbitrary commands.
            tauri::async_runtime::spawn_blocking(move||{
                if !crate::lifecycle::unchanged(epoch){return Err("系统电源状态已变化，请重新连接".into())}
                let mut session=Session::new(link);
                session.authenticate(&token).map_err(|_|"Companion authentication failed")?;
                let state=match changes{
                    None=>session.read_state().map_err(|_|"Companion state read failed".to_string())?,
                    Some(changes)=>apply_numeric_batch(session,&changes).map_err(|e|{
                        let parameter=e.failed.and_then(|i|changes.get(i)).map(|c|match c{
                            NumericChange::Backlight{..}=>"背光",
                            NumericChange::Volume{..}=>"音量",
                            NumericChange::Mute{..}=>"静音",
                            NumericChange::Source{..}=>"信号源",
                        }).unwrap_or("参数");
                        let reason=match e.reason{
                            NumericError::Invalid=>"参数无效".into(),
                            NumericError::Unsupported=>"参数不可用".into(),
                            NumericError::Stale{actual} if parameter=="静音"=>if actual==0{"当前已取消静音".into()}else{"当前已静音".into()},
                            NumericError::Stale{..} if parameter=="信号源"=>"设备记录的信号源已变化".into(),
                            NumericError::Stale{actual}=>format!("当前值已变为 {actual}%"),
                            NumericError::NotConfirmed=>"回读不一致".into(),
                            NumericError::Session(_)=>"通信失败".into(),
                        };
                        format!("{parameter}：{reason}；此前有 {} 项设备回报匹配，不代表面板已生效；请重新读取。",e.completed)
                    })?,
                };
                Ok::<Value,String>(state_json(state))
            }).await.map_err(|_|"BLE diagnostic task failed".to_string())?
        }.await;
        let cleanup=step("Disconnect",p.disconnect()).await;
        match (result,cleanup) {
            (Ok(state),Ok(()))=>{
                if !crate::lifecycle::unchanged(epoch){return Err("系统电源状态已变化，请重新读取".into())}
                remember(adapter,vec![(p,entry)],epoch);
                Ok(state)
            },
            (Ok(_),Err(_))=>Err("Disconnect failed; refresh state.".into()),
            (Err(e),_)=>Err(e),
        }
    }
}
