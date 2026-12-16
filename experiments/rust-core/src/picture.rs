//! Firmware-scoped picture control contract. No vendor execution or register writes.
use crate::{control::Profile, Source};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_PARAMETERS: usize = 24;
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Parameter { Backlight, LocalDimming, Contrast, Brightness, Saturation, Sharpness, ColorTemperature,
    ColorGamut, HdrToneMapping, RedGain, GreenGain, BlueGain, Vrr, Memc }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DynamicRange { Sdr, Hdr }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Context { pub source: Source, pub range: DynamicRange, pub slot: u16 }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub profile: Profile,
    pub firmware: String,
    /// Backend-provided device binding. Not inferred from IP, EDID or fingerprint.
    pub binding: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capability { pub min: i32, pub max: i32, pub step: u32, pub writable: bool }
impl Capability {
    fn valid(self) -> bool { self.min <= self.max && self.step > 0 }
    fn accepts(self, value:i32) -> bool {
        self.valid() && value >= self.min && value <= self.max
            && (i64::from(value)-i64::from(self.min)) % i64::from(self.step) == 0
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change { pub parameter: Parameter, pub value: i32 }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultKind { AlreadySet, Confirmed }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Completed { pub change: Change, pub result: ResultKind }
#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> { Closed, IdentityMismatch, ContextChanged, InvalidIdentity, InvalidCapabilities,
    InvalidBatch, Unsupported(Parameter), ReadOnly(Parameter), InvalidValue(Parameter),
    Backend(E), InvalidReadback(Parameter), NotConfirmed { parameter: Parameter, actual: i32 } }
#[derive(Debug, PartialEq, Eq)]
pub struct Failure<E> { pub completed: Vec<Completed>, pub failed: Option<Change>, pub error: Error<E> }

/// Implementations must scope queries to a single authorized target; callers
/// must verify device binding independently. Context-aware writes must reject
/// a mismatching context at the point of execution (not merely on the host).
/// A failed write may have changed the device; no implicit retry or rollback.
pub trait PictureBackend {
    type Error;
    fn identity(&mut self) -> Result<Identity, Self::Error>;
    fn context(&mut self) -> Result<Context, Self::Error>;
    fn capabilities(&mut self, context: Context) -> Result<BTreeMap<Parameter,Capability>,Self::Error>;
    fn read(&mut self, context: Context, parameter: Parameter) -> Result<i32, Self::Error>;
    fn write(&mut self, context: Context, change: Change) -> Result<(), Self::Error>;
}
pub struct PictureSession<B> {
    backend:B,
    identity:Identity,
    context:Context,
    capabilities:BTreeMap<Parameter,Capability>,
    open:bool,
}
fn valid_text(s:&str) -> bool { !s.trim().is_empty() && s.len() <= 512 && !s.chars().any(char::is_control) }
impl<B:PictureBackend> PictureSession<B> {
    pub fn connect(mut backend:B, expected:Identity) -> Result<Self,Error<B::Error>> {
        if !valid_text(&expected.firmware) || !valid_text(&expected.binding) { return Err(Error::InvalidIdentity); }
        if backend.identity().map_err(Error::Backend)? != expected { return Err(Error::IdentityMismatch); }
        let context=backend.context().map_err(Error::Backend)?;
        if !expected.profile.supports(context.source) { return Err(Error::ContextChanged); }
        let capabilities=backend.capabilities(context).map_err(Error::Backend)?;
        if capabilities.len()>MAX_PARAMETERS || capabilities.values().any(|c|!c.valid()) {
            return Err(Error::InvalidCapabilities);
        }
        let mut session=Self{backend,identity:expected,context,capabilities,open:true};
        session.check()?;
        Ok(session)
    }
    pub fn is_open(&self)->bool {self.open}
    pub fn context(&self)->Context {self.context}
    pub fn capabilities(&self)->&BTreeMap<Parameter,Capability>{&self.capabilities}
    fn check(&mut self)->Result<(),Error<B::Error>> {
        if !self.open {return Err(Error::Closed);}
        if self.backend.identity().map_err(Error::Backend)? != self.identity {return Err(Error::IdentityMismatch);}
        if self.backend.context().map_err(Error::Backend)? != self.context {return Err(Error::ContextChanged);}
        Ok(())
    }
    fn read_checked(&mut self, change:Change, cap:Capability)->Result<i32,Error<B::Error>>{
        self.check()?;
        let value=self.backend.read(self.context,change.parameter).map_err(Error::Backend)?;
        self.check()?;
        if !cap.accepts(value){return Err(Error::InvalidReadback(change.parameter))}
        Ok(value)
    }
    /// Read every supported parameter in the bound context, without writes.
    /// Any failed read invalidates the session; partial snapshots are not returned.
    pub fn snapshot(&mut self)->Result<BTreeMap<Parameter,i32>,Error<B::Error>>{
        let result=(||{
            self.check()?;
            let caps=self.capabilities.clone();
            let mut out=BTreeMap::new();
            for (parameter,cap) in caps {
                let value=self.read_checked(Change{parameter,value:0},cap)?;
                out.insert(parameter,value);
            }
            Ok(out)
        })();
        if result.is_err(){self.open=false;}
        result
    }
    fn validate(&self,changes:&[Change])->Result<(),Error<B::Error>>{
        if !self.open{return Err(Error::Closed)}
        if changes.is_empty()||changes.len()>MAX_PARAMETERS{return Err(Error::InvalidBatch)}
        let mut seen=BTreeSet::new();
        for change in changes{
            if !seen.insert(change.parameter){return Err(Error::InvalidBatch)}
            let cap=self.capabilities.get(&change.parameter).ok_or(Error::Unsupported(change.parameter))?;
            if !cap.writable{return Err(Error::ReadOnly(change.parameter))}
            if !cap.accepts(change.value){return Err(Error::InvalidValue(change.parameter))}
        }
        Ok(())
    }
    /// Validate the entire plan before I/O. Preserve completed actions on failure;
    /// no rollback or automatic retry across firmware/transport boundaries.
    pub fn apply(&mut self, changes:&[Change])->Result<Vec<Completed>,Failure<B::Error>>{
        if let Err(error)=self.validate(changes){return Err(Failure{completed:vec![],failed:None,error})}
        let mut completed=Vec::with_capacity(changes.len());
        for &change in changes{
            let cap=self.capabilities[&change.parameter];
            let result=(||{
                let before=self.read_checked(change,cap)?;
                if before==change.value{return Ok(ResultKind::AlreadySet)}
                self.backend.write(self.context,change).map_err(Error::Backend)?;
                let actual=self.read_checked(change,cap)?;
                if actual!=change.value{return Err(Error::NotConfirmed{parameter:change.parameter,actual})}
                Ok(ResultKind::Confirmed)
            })();
            match result{
                Ok(result)=>completed.push(Completed{change,result}),
                Err(error)=>{self.open=false;return Err(Failure{completed,failed:Some(change),error})}
            }
        }
        Ok(completed)
    }
    pub fn into_backend(self)->B{self.backend}
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell,rc::Rc};
    #[derive(Clone)]
    struct Fake(Rc<RefCell<Fixture>>);
    struct Fixture {
        id:Identity, context:Context, caps:BTreeMap<Parameter,Capability>,
        values:BTreeMap<(u16,Parameter),i32>, writes:Vec<Change>, reads:usize,
        ignore:Option<Parameter>, fail:Option<Parameter>, switch_after_write:bool,
    }
    impl PictureBackend for Fake {
        type Error=&'static str;
        fn identity(&mut self)->Result<Identity,Self::Error>{Ok(self.0.borrow().id.clone())}
        fn context(&mut self)->Result<Context,Self::Error>{Ok(self.0.borrow().context)}
        fn capabilities(&mut self,_:Context)->Result<BTreeMap<Parameter,Capability>,Self::Error>{Ok(self.0.borrow().caps.clone())}
        fn read(&mut self,c:Context,p:Parameter)->Result<i32,Self::Error>{
            let mut f=self.0.borrow_mut();f.reads+=1;
            if c!=f.context{return Err("context mismatch")}
            f.values.get(&(c.slot,p)).copied().ok_or("missing")
        }
        fn write(&mut self,c:Context,v:Change)->Result<(),Self::Error>{
            let mut f=self.0.borrow_mut();
            if c!=f.context{return Err("context mismatch")}
            f.writes.push(v);
            if f.fail==Some(v.parameter){return Err("write failed")}
            if f.ignore!=Some(v.parameter){f.values.insert((c.slot,v.parameter),v.value);}
            if f.switch_after_write{f.context.range=DynamicRange::Hdr;f.context.slot=20;}
            Ok(())
        }
    }
    fn fake()->Fake{
        let cap=Capability{min:1,max:100,step:1,writable:true};
        let id=Identity{profile:Profile::GPro2025,firmware:"fixture-fw".into(),binding:"fixture-device".into()};
        let context=Context{source:Source::Dp,range:DynamicRange::Sdr,slot:10};
        Fake(Rc::new(RefCell::new(Fixture{id,context,
            caps:BTreeMap::from([(Parameter::Backlight,cap),(Parameter::Contrast,cap),
                (Parameter::LocalDimming,Capability{min:0,max:3,step:1,writable:true}),
                (Parameter::ColorGamut,Capability{min:0,max:3,step:1,writable:false}),
                (Parameter::RedGain,Capability{min:-20,max:20,step:5,writable:true})]),
            values:BTreeMap::from([((10,Parameter::Backlight),65),((10,Parameter::Contrast),50),
                ((10,Parameter::LocalDimming),3),((10,Parameter::ColorGamut),1),((10,Parameter::RedGain),0),
                ((20,Parameter::Backlight),90),((20,Parameter::Contrast),70)]),
            writes:vec![],reads:0,ignore:None,fail:None,switch_after_write:false})))
    }
    fn session(f:&Fake)->PictureSession<Fake>{
        let id=f.0.borrow().id.clone(); PictureSession::connect(f.clone(),id).unwrap()
    }
    fn change(parameter:Parameter,value:i32)->Change{Change{parameter,value}}
    #[test]
    fn scoped_snapshot_and_dedup(){
        let f=fake();let mut s=session(&f);
        assert_eq!(s.snapshot().unwrap()[&Parameter::Backlight],65);
        let results=s.apply(&[change(Parameter::Backlight,85),change(Parameter::Contrast,50),change(Parameter::RedGain,-5)]).unwrap();
        assert_eq!(results.iter().map(|v|v.result).collect::<Vec<_>>(),[ResultKind::Confirmed,ResultKind::AlreadySet,ResultKind::Confirmed]);
        assert_eq!(f.0.borrow().writes.len(),2);
        assert_eq!(f.0.borrow().values[&(20,Parameter::Backlight)],90);
    }
    #[test]
    fn full_preflight_prevents_partial_invalid_batch(){
        let f=fake();let mut s=session(&f);
        for bad in [change(Parameter::Backlight,0),change(Parameter::RedGain,3),
            change(Parameter::ColorGamut,2),change(Parameter::HdrToneMapping,1),
            change(Parameter::Backlight,90)] {
            assert!(s.apply(&[change(Parameter::Backlight,85),bad]).is_err());
        }
        assert_eq!(f.0.borrow().reads,0);assert!(f.0.borrow().writes.is_empty());assert!(s.is_open());
    }
    #[test]
    fn mismatch_invalidates_no_replay(){
        let f=fake();let mut s=session(&f);f.0.borrow_mut().ignore=Some(Parameter::Backlight);
        let e=s.apply(&[change(Parameter::Backlight,85)]).unwrap_err();
        assert_eq!(e.error,Error::NotConfirmed{parameter:Parameter::Backlight,actual:65});
        assert!(!s.is_open());assert!(s.apply(&[change(Parameter::Backlight,85)]).is_err());
        assert_eq!(f.0.borrow().writes.len(),1);
    }
    #[test]
    fn partial_completion_no_rollback(){
        let f=fake();let mut s=session(&f);f.0.borrow_mut().fail=Some(Parameter::Contrast);
        let e=s.apply(&[change(Parameter::Backlight,85),change(Parameter::Contrast,70),change(Parameter::LocalDimming,1)]).unwrap_err();
        assert_eq!(e.completed.len(),1);assert_eq!(e.failed,Some(change(Parameter::Contrast,70)));
        assert_eq!(f.0.borrow().writes.len(),2);assert_eq!(f.0.borrow().values[&(10,Parameter::Backlight)],85);
        assert!(!s.is_open());
    }
    #[test]
    fn context_change_before_and_after_write(){
        let f=fake();let mut s=session(&f);
        f.0.borrow_mut().context.slot=20;
        assert_eq!(s.apply(&[change(Parameter::Backlight,85)]).unwrap_err().error,Error::ContextChanged);
        assert!(f.0.borrow().writes.is_empty());
        let f=fake();let mut s=session(&f);f.0.borrow_mut().switch_after_write=true;
        assert_eq!(s.apply(&[change(Parameter::Backlight,85)]).unwrap_err().error,Error::ContextChanged);
        assert_eq!(f.0.borrow().writes.len(),1);assert_eq!(f.0.borrow().values[&(20,Parameter::Backlight)],90);
    }
    #[test]
    fn identity_and_invalid_capability(){
        let f=fake();let mut id=f.0.borrow().id.clone();id.binding="other-device".into();
        assert!(matches!(PictureSession::connect(f.clone(),id),Err(Error::IdentityMismatch)));
        let mut s=session(&f);f.0.borrow_mut().id.firmware="updated".into();
        assert_eq!(s.snapshot().unwrap_err(),Error::IdentityMismatch);assert!(!s.is_open());
        f.0.borrow_mut().caps.get_mut(&Parameter::Backlight).unwrap().step=0;
        let id=f.0.borrow().id.clone();
        assert!(matches!(PictureSession::connect(f,id),Err(Error::InvalidCapabilities)));
    }
    #[test]
    fn invalid_readback_never_written(){
        let f=fake();let mut s=session(&f);f.0.borrow_mut().values.insert((10,Parameter::Backlight),101);
        assert_eq!(s.apply(&[change(Parameter::Backlight,85)]).unwrap_err().error,Error::InvalidReadback(Parameter::Backlight));
        assert!(f.0.borrow().writes.is_empty());
    }
}
