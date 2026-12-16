//! Bounded GATT notification framing and fail-closed controls.
use crate::{MAX_RESPONSE, control::{Backend, Controller, ControlError, Profile, Setting, State}, session::{Exchange, Session, SessionError}};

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

/// Explicit numeric change against a previously observed companion value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(tag="kind",rename_all="snake_case",deny_unknown_fields)]
pub enum NumericChange {
    Backlight { expected:u8, value:u8 },
    Volume { expected:u8, value:u8 },
}
impl NumericChange {
    pub fn valid(self)->bool {
        match self {
            Self::Backlight{expected,value} => (1..=100).contains(&expected)&&(1..=100).contains(&value),
            Self::Volume{expected,value} => expected<=100&&value<=100,
        }
    }
    fn observed(self,state:State)->Option<u8>{
        match self {Self::Backlight{..}=>state.backlight,Self::Volume{..}=>state.volume}
    }
    fn parts(self)->(u8,u8,Setting){
        match self {
            Self::Backlight{expected,value}=>(expected,value,Setting::Backlight(value)),
            Self::Volume{expected,value}=>(expected,value,Setting::Volume(value)),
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
    session.write(setting).map_err(NumericError::Session)?;
    let after=session.read_state().map_err(NumericError::Session)?;
    if change.observed(after)!=Some(value){return Err(NumericError::NotConfirmed)}
    Ok(after)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, collections::VecDeque, rc::Rc};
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
    fn strict_numeric_wire(){
        assert!(serde_json::from_str::<NumericChange>(r#"{"kind":"volume","expected":40,"value":20}"#).unwrap().valid());
        for bad in [r#"{"kind":"source","expected":29,"value":23}"#,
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
