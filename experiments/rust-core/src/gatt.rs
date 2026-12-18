//! Bounded GATT notification framing and fail-closed controls.
use crate::{MAX_RESPONSE, Source, control::{Backend, Controller, ControlError, Profile, Setting, State}, session::{Exchange, Session, SessionError}};

#[derive(Debug, PartialEq, Eq)]
pub enum FrameError { Oversize, Empty, ExtraData, Completed }
#[derive(Default)]
pub struct ReplyFrame { bytes: Vec<u8>, complete: bool }

impl ReplyFrame {
    /// Exactly one newline-terminated reply per transaction. Do not silently
    /// accept a second reply or trailing partial frame.
    pub fn push(&mut self, fragment: &[u8]) -> Result<Option<Vec<u8>>, FrameError> {
        if self.complete { return Err(FrameError::Completed); }
        let end = fragment.iter().position(|&b| b == b'\n');
        let size = end.unwrap_or(fragment.len());
        if size > MAX_RESPONSE - self.bytes.len() { return Err(FrameError::Oversize); }
        if end.is_some() && size + 1 != fragment.len() { return Err(FrameError::ExtraData); }
        self.bytes.extend_from_slice(&fragment[..size]);
        if end.is_some() {
            self.complete = true;
            if self.bytes.is_empty() { return Err(FrameError::Empty); }
            return Ok(Some(std::mem::take(&mut self.bytes)));
        }
        Ok(None)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum GattError<E> {
    Closed, Authentication(SessionError<E>), Control(ControlError<SessionError<E>>),
}

/// A verified-control boundary. The profile must be selected independently
/// by the caller; authentication alone does not identify a physical monitor.
/// Any control/readback failure permanently closes this session.
pub struct VerifiedGatt<T> { profile: Profile, session: Option<Session<T>> }

impl<T: Exchange> VerifiedGatt<T> {
    pub fn authenticate(profile: Profile, transport: T, token: &str) -> Result<Self, GattError<T::Error>> {
        let mut session = Session::new(transport);
        session.authenticate(token).map_err(GattError::Authentication)?;
        Ok(Self { profile, session: Some(session) })
    }
    pub fn read(&mut self) -> Result<State, GattError<T::Error>> {
        let mut session = self.session.take().ok_or(GattError::Closed)?;
        let state = session.read_state().map_err(|e| GattError::Control(ControlError::Backend(e)))?;
        self.session = Some(session);
        Ok(state)
    }
    pub fn set(&mut self, setting: Setting) -> Result<State, GattError<T::Error>> {
        let session = self.session.take().ok_or(GattError::Closed)?;
        let mut control = Controller::new(self.profile, session);
        let state = control.set(setting).map_err(GattError::Control)?;
        self.session = Some(control.into_backend());
        Ok(state)
    }
    pub fn is_open(&self) -> bool { self.session.is_some() }
}

/// Common HDMI/DP inputs supported by the companion protocol. USB-C can be
/// observed but is not writable without model-specific evidence.
pub const BLE_SOURCE_TARGETS:[u8;3]=[Source::Dp as u8,Source::Hdmi1 as u8,Source::Hdmi2 as u8];

/// Explicit change against a previously observed companion value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(tag="kind",rename_all="snake_case",deny_unknown_fields)]
pub enum NumericChange {
    Backlight { expected:u8, value:u8 },
    Volume { expected:u8, value:u8 },
    Mute { expected:bool, value:bool },
    Source { expected:u8, value:u8 },
}
/// Evidence provided by the compatible MonitorSwitch STATE implementation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all="snake_case")]
pub enum ReadbackOrigin { FirmwareSaved, AndroidAudio }
pub fn readback_origins(state:State)->serde_json::Value {
    serde_json::json!({
        "backlight":state.backlight.map(|_|ReadbackOrigin::FirmwareSaved),
        "source":state.source.map(|_|ReadbackOrigin::FirmwareSaved),
        "volume":state.volume.map(|_|ReadbackOrigin::AndroidAudio),
        "mute":state.muted.map(|_|ReadbackOrigin::AndroidAudio),
    })
}
enum Operation { Set(Setting), ToggleMute, SelectSource(u8) }
impl Operation {
    fn send<T:Exchange>(self,session:&mut Session<T>)->Result<(),SessionError<T::Error>> {
        match self {
            Self::Set(setting)=>session.write(setting),
            Self::ToggleMute=>session.toggle_mute(),
            Self::SelectSource(value)=>session.write(Setting::Source(Source::try_from(value).map_err(SessionError::Encode)?)),
        }
    }
}
impl NumericChange {
    pub fn valid(self)->bool {
        match self {
            Self::Backlight{expected,value} => (1..=100).contains(&expected)&&(1..=100).contains(&value),
            Self::Volume{expected,value} => expected<=100&&value<=100,
            Self::Mute{..} => true,
            Self::Source{expected,value} => Source::try_from(expected).is_ok()&&BLE_SOURCE_TARGETS.contains(&value),
        }
    }
    fn observed(self,state:State)->Option<u8>{
        match self {Self::Backlight{..}=>state.backlight,Self::Volume{..}=>state.volume,
            Self::Mute{..}=>state.muted.map(u8::from),Self::Source{..}=>state.source.map(|s|s as u8)}
    }
    fn parts(self)->(u8,u8,Operation){
        match self {
            Self::Backlight{expected,value}=>(expected,value,Operation::Set(Setting::Backlight(value))),
            Self::Volume{expected,value}=>(expected,value,Operation::Set(Setting::Volume(value))),
            Self::Mute{expected,value}=>(expected.into(),value.into(),Operation::ToggleMute),
            Self::Source{expected,value}=>(expected,value,Operation::SelectSource(value)),
        }
    }
}
#[derive(Debug,PartialEq,Eq)]
pub enum NumericError<E>{
    Invalid, Unsupported, Stale{actual:u8}, Session(SessionError<E>), NotConfirmed
}
/// Consume the authenticated session after one numeric operation, successful
/// or not. The companion protocol has no atomic compare-and-set: the pre-read
/// prevents common stale UI writes, but not a race after the read.
pub fn apply_numeric<T:Exchange>(mut session:Session<T>,change:NumericChange)->Result<State,NumericError<T::Error>>{
    if !change.valid(){return Err(NumericError::Invalid)}
    let (expected,value,setting)=change.parts();
    let before=session.read_state().map_err(NumericError::Session)?;
    let actual=change.observed(before).ok_or(NumericError::Unsupported)?;
    if actual!=expected{return Err(NumericError::Stale{actual})}
    if actual==value{return Ok(before)}
    setting.send(&mut session).map_err(NumericError::Session)?;
    let after=session.read_state().map_err(NumericError::Session)?;
    if change.observed(after)!=Some(value){return Err(NumericError::NotConfirmed)}
    Ok(after)
}

/// At most one per parameter. Mute alone avoids coupling to volume; a source
/// switch runs alone because an input transition may change other settings.
pub fn valid_batch(changes:&[NumericChange])->bool {
    !changes.is_empty() && changes.len()<=2 && changes.iter().all(|c|c.valid())
        && (changes.len()==1 || !changes.iter().any(|c|matches!(c,NumericChange::Mute{..}|NumericChange::Source{..})))
        && !(changes.len()==2 && std::mem::discriminant(&changes[0])==std::mem::discriminant(&changes[1]))
}
#[derive(Debug,PartialEq,Eq)]
pub struct BatchError<E>{
    /// Earlier companion values matched at individual reads. Neither a panel check nor a rollback guarantee.
    pub completed:usize,
    pub failed:Option<usize>,
    pub reason:NumericError<E>,
}
/// Reuse one authenticated connection for a bounded group. Preflight all expected
/// values, then reuse each matching companion STATE as the next precondition. A partial
/// failure stops the batch; the session is consumed and never retried.
pub fn apply_numeric_batch<T:Exchange>(mut session:Session<T>,changes:&[NumericChange])->Result<State,BatchError<T::Error>>{
    let fail=|completed,failed,reason|BatchError{completed,failed,reason};
    if !valid_batch(changes){return Err(fail(0,None,NumericError::Invalid))}
    let mut state=session.read_state().map_err(|e|fail(0,None,NumericError::Session(e)))?;
    let check=|change:NumericChange,state:State|{
        let (expected,_,_)=change.parts();
        let actual=change.observed(state).ok_or(NumericError::Unsupported)?;
        if actual!=expected{return Err(NumericError::Stale{actual})}
        Ok::<u8,NumericError<T::Error>>(actual)
    };
    for (i,&change) in changes.iter().enumerate(){
        check(change,state).map_err(|e|fail(0,Some(i),e))?;
    }
    for (i,&change) in changes.iter().enumerate(){
        let (_,value,setting)=change.parts();
        let actual=check(change,state).map_err(|e|fail(i,Some(i),e))?;
        if actual!=value{
            setting.send(&mut session).map_err(|e|fail(i,Some(i),NumericError::Session(e)))?;
            state=session.read_state().map_err(|e|fail(i,Some(i),NumericError::Session(e)))?;
        }
        // Validate the current and all earlier targets at each readback, including
        // possible coupling between backlight and volume or concurrent changes.
        for (j,&done) in changes[..=i].iter().enumerate(){
            let (_,target,_)=done.parts();
            if done.observed(state)!=Some(target){return Err(fail(i,Some(j),NumericError::NotConfirmed))}
        }
    }
    Ok(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, collections::VecDeque, rc::Rc};
    #[test]
    fn compatible_companion_origins_do_not_upgrade_saved_values(){
        let observed=State{backlight:Some(75),source:Some(Source::Hdmi1),volume:Some(0),muted:Some(false),..State::default()};
        assert_eq!(readback_origins(observed),serde_json::json!({
          "backlight":"firmware_saved","source":"firmware_saved","volume":"android_audio","mute":"android_audio"
        }));
        assert_eq!(readback_origins(State::default()),serde_json::json!({
          "backlight":null,"source":null,"volume":null,"mute":null
        }));
    }
    #[test]
    fn notification_splits_and_limits() {
        let wire = b"{\"ok\":true,\"cmd\":\"STATE\"}\n";
        for i in 0..wire.len() {
            let mut f = ReplyFrame::default();
            assert_eq!(f.push(&wire[..i]),Ok(None));
            assert_eq!(f.push(&wire[i..]),Ok(Some(wire[..wire.len()-1].to_vec())));
            assert_eq!(f.push(b"x"),Err(FrameError::Completed));
        }
        let mut f=ReplyFrame::default();
        assert_eq!(f.push(&vec![b'a';MAX_RESPONSE]),Ok(None));
        assert_eq!(f.push(b"\n").unwrap().unwrap().len(),MAX_RESPONSE);
        assert_eq!(ReplyFrame::default().push(&vec![b'a';MAX_RESPONSE+1]),Err(FrameError::Oversize));
        assert_eq!(ReplyFrame::default().push(b"\n"),Err(FrameError::Empty));
        assert_eq!(ReplyFrame::default().push(b"{}\n{}\n"),Err(FrameError::ExtraData));
        assert_eq!(ReplyFrame::default().push(b"{}\nx"),Err(FrameError::ExtraData));
    }
    struct Fake { replies: VecDeque<&'static [u8]>, sent: Rc<RefCell<Vec<Vec<u8>>>> }
    impl Exchange for Fake {
        type Error = &'static str;
        fn exchange(&mut self, command: &[u8]) -> Result<Vec<u8>,Self::Error> {
            self.sent.borrow_mut().push(command.to_vec());
            let wire = self.replies.pop_front().ok_or("timeout")?;
            let mut frame=ReplyFrame::default();
            let mut reply=None;
            for chunk in wire.chunks(7) {
                if let Some(v)=frame.push(chunk).map_err(|_|"frame")? { reply=Some(v); }
            }
            reply.ok_or("missing newline")
        }
    }
    const AUTH:&[u8]=b"{\"ok\":true,\"cmd\":\"AUTH\"}\n";
    const OLD:&[u8]=b"{\"ok\":true,\"cmd\":\"STATE\",\"volume\":40,\"backlight\":65}\n";
    const BRIGHT:&[u8]=b"{\"ok\":true,\"cmd\":\"BACKLIGHT\"}\n";
    const NEW:&[u8]=b"{\"ok\":true,\"cmd\":\"STATE\",\"volume\":40,\"backlight\":85}\n";
    const VOL:&[u8]=b"{\"ok\":true,\"cmd\":\"VOLUME\"}\n";
    const FINAL:&[u8]=b"{\"ok\":true,\"cmd\":\"STATE\",\"volume\":20,\"backlight\":85}\n";
    #[test]
    fn fragmented_brightness_volume_and_dedup() {
        let sent=Rc::new(RefCell::new(Vec::new()));
        let transport=Fake{replies:[AUTH,OLD,BRIGHT,NEW,NEW,VOL,FINAL,FINAL].into(),sent:sent.clone()};
        let mut g=VerifiedGatt::authenticate(Profile::GPro2025,transport,"token").unwrap();
        assert_eq!(g.set(Setting::Backlight(85)).unwrap().backlight,Some(85));
        assert_eq!(g.set(Setting::Volume(20)).unwrap().volume,Some(20));
        assert_eq!(g.set(Setting::Volume(20)).unwrap().volume,Some(20));
        assert_eq!(sent.borrow().iter().filter(|v| v.starts_with(b"BACKLIGHT")).count(),1);
        assert_eq!(sent.borrow().iter().filter(|v| v.starts_with(b"VOLUME")).count(),1);
    }
    fn authenticated(replies:Vec<&'static [u8]>)->(Session<Fake>,Rc<RefCell<Vec<Vec<u8>>>>){
        let sent=Rc::new(RefCell::new(Vec::new()));
        let mut session=Session::new(Fake{replies:replies.into(),sent:sent.clone()});
        session.authenticate("token").unwrap();
        (session,sent)
    }
    #[test]
    fn mute_round_trip_requires_fresh_state_and_never_retries(){
        const OFF:&[u8]=b"{\"ok\":true,\"cmd\":\"STATE\",\"muted\":false}\n";
        const ON:&[u8]=b"{\"ok\":true,\"cmd\":\"STATE\",\"muted\":true}\n";
        const MUTE:&[u8]=b"{\"ok\":true,\"cmd\":\"MUTE\"}\n";
        for (before,after,expected,value) in [(OFF,ON,false,true),(ON,OFF,true,false)] {
            let change=NumericChange::Mute{expected,value};
            let (s,sent)=authenticated(vec![AUTH,before,MUTE,after]);
            assert_eq!(apply_numeric_batch(s,&[change]).unwrap().muted,Some(value));
            assert_eq!(*sent.borrow(),vec![b"AUTH token\n".to_vec(),b"STATE\n".to_vec(),b"MUTE\n".to_vec(),b"STATE\n".to_vec()]);
        }
        let change=NumericChange::Mute{expected:false,value:true};
        for (state,reason) in [(ON,NumericError::Stale{actual:1}),(OLD,NumericError::Unsupported)] {
            let (s,sent)=authenticated(vec![AUTH,state]);
            assert_eq!(apply_numeric_batch(s,&[change]).unwrap_err().reason,reason);
            assert_eq!(sent.borrow().len(),2);
        }
        let (s,sent)=authenticated(vec![AUTH,OFF,MUTE,OFF]);
        assert_eq!(apply_numeric_batch(s,&[change]).unwrap_err().reason,NumericError::NotConfirmed);
        assert_eq!(sent.borrow().iter().filter(|v|v.as_slice()==b"MUTE\n").count(),1);
        let (s,sent)=authenticated(vec![AUTH,OFF]);
        assert!(apply_numeric_batch(s,&[change]).is_err());
        assert_eq!(sent.borrow().iter().filter(|v|v.as_slice()==b"MUTE\n").count(),1);
        let (s,sent)=authenticated(vec![AUTH,OFF]);
        assert_eq!(apply_numeric_batch(s,&[NumericChange::Mute{expected:false,value:false}]).unwrap().muted,Some(false));
        assert_eq!(sent.borrow().len(),2);
        let (s,sent)=authenticated(vec![AUTH]);
        assert_eq!(apply_numeric_batch(s,&[NumericChange::Volume{expected:40,value:20},change]).unwrap_err().reason,NumericError::Invalid);
        assert_eq!(sent.borrow().len(),1);
    }
    #[test]
    fn source_selects_only_allowlisted_input_with_fresh_readback(){
        const DP:&[u8]=b"{\"ok\":true,\"cmd\":\"STATE\",\"source\":29}\n";
        const HDMI:&[u8]=b"{\"ok\":true,\"cmd\":\"STATE\",\"source\":24}\n";
        const USB:&[u8]=b"{\"ok\":true,\"cmd\":\"STATE\",\"source\":30}\n";
        const ACK:&[u8]=b"{\"ok\":true,\"cmd\":\"SOURCE\"}\n";
        let change=NumericChange::Source{expected:29,value:24};
        let (s,sent)=authenticated(vec![AUTH,DP,ACK,HDMI]);
        assert_eq!(apply_numeric_batch(s,&[change]).unwrap().source,Some(Source::Hdmi2));
        assert_eq!(*sent.borrow(),[b"AUTH token\n".to_vec(),b"STATE\n".to_vec(),b"SOURCE 24\n".to_vec(),b"STATE\n".to_vec()]);
        let (s,sent)=authenticated(vec![AUTH,USB,ACK,DP]);
        assert_eq!(apply_numeric_batch(s,&[NumericChange::Source{expected:30,value:29}]).unwrap().source,Some(Source::Dp));
        assert_eq!(sent.borrow()[2],b"SOURCE 29\n");
        for (before,reason) in [(HDMI,NumericError::Stale{actual:24}),(OLD,NumericError::Unsupported)]{
            let (s,sent)=authenticated(vec![AUTH,before]);
            assert_eq!(apply_numeric_batch(s,&[change]).unwrap_err().reason,reason);
            assert_eq!(sent.borrow().len(),2);
        }
        let (s,sent)=authenticated(vec![AUTH,DP,ACK,DP]);
        assert_eq!(apply_numeric_batch(s,&[change]).unwrap_err().reason,NumericError::NotConfirmed);
        assert_eq!(sent.borrow().iter().filter(|v|v.starts_with(b"SOURCE")).count(),1);
        let (s,sent)=authenticated(vec![AUTH,DP,ACK]);
        assert!(apply_numeric_batch(s,&[change]).is_err());
        assert_eq!(sent.borrow().iter().filter(|v|v.starts_with(b"SOURCE")).count(),1);
        let (s,sent)=authenticated(vec![AUTH,DP]);
        assert_eq!(apply_numeric_batch(s,&[NumericChange::Source{expected:29,value:29}]).unwrap().source,Some(Source::Dp));
        assert_eq!(sent.borrow().len(),2);
        for changes in [
            vec![NumericChange::Source{expected:29,value:30}],
            vec![NumericChange::Source{expected:0,value:29}],
            vec![change,NumericChange::Volume{expected:40,value:20}],
            vec![change,NumericChange::Mute{expected:false,value:true}],
        ]{
            let (s,sent)=authenticated(vec![AUTH]);
            assert_eq!(apply_numeric_batch(s,&changes).unwrap_err().reason,NumericError::Invalid);
            assert_eq!(sent.borrow().len(),1);
        }
    }
    #[test]
    fn explicit_numeric_readback(){
        let (s,sent)=authenticated(vec![AUTH,OLD,BRIGHT,NEW]);
        assert_eq!(apply_numeric(s,NumericChange::Backlight{expected:65,value:85}).unwrap().backlight,Some(85));
        assert_eq!(sent.borrow().iter().filter(|v|v.starts_with(b"BACKLIGHT")).count(),1);
        let (s,sent)=authenticated(vec![AUTH,NEW,VOL,FINAL]);
        assert_eq!(apply_numeric(s,NumericChange::Volume{expected:40,value:20}).unwrap().volume,Some(20));
        assert_eq!(sent.borrow().iter().filter(|v|v.starts_with(b"VOLUME")).count(),1);
    }
    #[test]
    fn stale_unknown_invalid_and_unchanged_do_not_write(){
        let unknown=b"{\"ok\":true,\"cmd\":\"STATE\"}\n";
        for (reply,change,expected) in [
            (OLD,NumericChange::Backlight{expected:80,value:85},Err(NumericError::Stale{actual:65})),
            (unknown.as_slice(),NumericChange::Volume{expected:40,value:20},Err(NumericError::Unsupported)),
            (OLD,NumericChange::Backlight{expected:65,value:0},Err(NumericError::Invalid)),
        ]{
            let (s,sent)=authenticated(vec![AUTH,reply]);
            assert_eq!(apply_numeric(s,change),expected);
            assert!(!sent.borrow().iter().any(|v|v.starts_with(b"BACKLIGHT")||v.starts_with(b"VOLUME")));
        }
        let (s,sent)=authenticated(vec![AUTH,OLD]);
        assert_eq!(apply_numeric(s,NumericChange::Backlight{expected:65,value:65}).unwrap().backlight,Some(65));
        assert_eq!(sent.borrow().len(),2);
    }
    #[test]
    fn numeric_failure_never_replays(){
        for replies in [vec![AUTH,OLD,BRIGHT,OLD],vec![AUTH,OLD,BRIGHT],vec![AUTH,OLD]]{
            let (s,sent)=authenticated(replies);
            assert!(apply_numeric(s,NumericChange::Backlight{expected:65,value:85}).is_err());
            assert_eq!(sent.borrow().iter().filter(|v|v.starts_with(b"BACKLIGHT")).count(),1);
        }
    }
    #[test]
    fn batch_uses_one_auth_and_three_reads(){
        let (s,sent)=authenticated(vec![AUTH,OLD,BRIGHT,NEW,VOL,FINAL]);
        let changes=[NumericChange::Backlight{expected:65,value:85},NumericChange::Volume{expected:40,value:20}];
        let state=apply_numeric_batch(s,&changes).unwrap();
        assert_eq!(state.backlight,Some(85));assert_eq!(state.volume,Some(20));
        assert_eq!(*sent.borrow(),vec![b"AUTH token\n".to_vec(),b"STATE\n".to_vec(),b"BACKLIGHT 85\n".to_vec(),b"STATE\n".to_vec(),b"VOLUME 20\n".to_vec(),b"STATE\n".to_vec()]);
    }
    #[test]
    fn batch_preflight_prevents_all_writes(){
        let (s,sent)=authenticated(vec![AUTH,OLD]);
        let changes=[NumericChange::Backlight{expected:65,value:85},NumericChange::Volume{expected:30,value:20}];
        let e=apply_numeric_batch(s,&changes).unwrap_err();
        assert_eq!(e.completed,0);assert_eq!(e.failed,Some(1));
        assert_eq!(e.reason,NumericError::Stale{actual:40});assert_eq!(sent.borrow().len(),2);
        for bad in [vec![],vec![changes[0],changes[0]],vec![changes[0],changes[1],changes[0]]]{
            let (s,sent)=authenticated(vec![AUTH]);
            assert_eq!(apply_numeric_batch(s,&bad).unwrap_err().reason,NumericError::Invalid);
            assert_eq!(sent.borrow().len(),1);
        }
    }
    #[test]
    fn batch_stops_after_partial_failure_or_coupled_change(){
        let changes=[NumericChange::Backlight{expected:65,value:85},NumericChange::Volume{expected:40,value:20}];
        let (s,sent)=authenticated(vec![AUTH,OLD,BRIGHT,NEW,VOL]);
        let e=apply_numeric_batch(s,&changes).unwrap_err();
        assert_eq!(e.completed,1);assert_eq!(e.failed,Some(1));
        assert_eq!(sent.borrow().iter().filter(|v|v.starts_with(b"VOLUME")).count(),1);
        let coupled=b"{\"ok\":true,\"cmd\":\"STATE\",\"volume\":41,\"backlight\":85}\n";
        let (s,sent)=authenticated(vec![AUTH,OLD,BRIGHT,coupled]);
        let e=apply_numeric_batch(s,&changes).unwrap_err();
        assert_eq!(e.completed,1);assert_eq!(e.reason,NumericError::Stale{actual:41});
        assert!(!sent.borrow().iter().any(|v|v.starts_with(b"VOLUME")));
        let drift=b"{\"ok\":true,\"cmd\":\"STATE\",\"volume\":20,\"backlight\":65}\n";
        let (s,_)=authenticated(vec![AUTH,OLD,BRIGHT,NEW,VOL,drift]);
        let e=apply_numeric_batch(s,&changes).unwrap_err();
        assert_eq!(e.reason,NumericError::NotConfirmed);assert_eq!(e.failed,Some(0));
    }
    #[test]
    fn batch_noop_uses_only_state(){
        let (s,sent)=authenticated(vec![AUTH,OLD]);
        let changes=[NumericChange::Backlight{expected:65,value:65},NumericChange::Volume{expected:40,value:40}];
        assert!(apply_numeric_batch(s,&changes).is_ok());assert_eq!(sent.borrow().len(),2);
    }
    #[test]
    fn strict_numeric_wire(){
        assert!(serde_json::from_str::<NumericChange>(r#"{"kind":"volume","expected":40,"value":20}"#).unwrap().valid());
        assert!(serde_json::from_str::<NumericChange>(r#"{"kind":"source","expected":29,"value":23}"#).unwrap().valid());
        assert!(!serde_json::from_str::<NumericChange>(r#"{"kind":"source","expected":29,"value":30}"#).unwrap().valid());
        for bad in [r#"{"kind":"source","expected":29,"value":"HDMI 1"}"#,
            r#"{"kind":"source","expected":29,"value":23,"extra":true}"#,
            r#"{"kind":"volume","expected":40,"value":20,"extra":true}"#,
            r#"{"kind":"volume","expected":40,"value":-1}"#]{
            assert!(serde_json::from_str::<NumericChange>(bad).is_err());
        }
    }
    #[test]
    fn mismatch_and_lost_readback_never_replay() {
        for replies in [vec![AUTH,OLD,BRIGHT,OLD],vec![AUTH,OLD,BRIGHT]] {
            let sent=Rc::new(RefCell::new(Vec::new()));
            let mut g=VerifiedGatt::authenticate(Profile::GPro2025,Fake{replies:replies.into(),sent:sent.clone()},"token").unwrap();
            assert!(g.set(Setting::Backlight(85)).is_err());
            assert!(!g.is_open());
            assert_eq!(g.set(Setting::Backlight(85)),Err(GattError::Closed));
            assert_eq!(sent.borrow().iter().filter(|v| v.starts_with(b"BACKLIGHT")).count(),1);
        }
    }
}
