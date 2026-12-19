#![cfg(feature = "agent-client-proof")]
use redmi_wire_core::{
    agent_client_proof::ClientToken,
    agent_deadline_channel::{ExactDeadlineClock, ExactDeadlineDriver, OperationBudget},
    agent_identity::{AgentDeviceId, DeviceScope, Endpoint, KnownDeviceStore, ProvisionedDevices, SavedCredential, StoreError},
    agent_provider::{AgentProvider, ScopedClientCredential, VerifiedConnector, VerifiedOpening},
    agent_trusted_session::{OrdinaryRead, ProviderError, SessionError},
};
use std::{cell::{Cell, RefCell}, io::{self, Cursor, Read}, rc::Rc};

const ID: &str = "0123456789abcdef0123456789abcdef";
const HELLO: &str = r#"{"v":3,"deviceId":"0123456789abcdef0123456789abcdef","nonce":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}"#;
fn scope(host: &str) -> DeviceScope {
    DeviceScope { endpoint: Endpoint::new(host, 9911).unwrap(), device_id: AgentDeviceId::new(ID).unwrap() }
}

#[derive(Default)]
struct Trace { release: Cell<usize>, written: RefCell<Vec<u8>>, time: Cell<u64> }
struct Driver { bytes: Cursor<Vec<u8>>, trace: Rc<Trace> }
impl ExactDeadlineDriver for Driver {
    fn read_before(&mut self, out: &mut [u8], budget: &OperationBudget<'_>) -> io::Result<usize> {
        budget.remaining()?;
        self.bytes.read(out)
    }
    fn write_before(&mut self, bytes: &[u8], budget: &OperationBudget<'_>) -> io::Result<usize> {
        budget.remaining()?;
        let n = bytes.len().min(9);
        self.trace.written.borrow_mut().extend_from_slice(&bytes[..n]);
        Ok(n)
    }
    fn flush_before(&mut self, budget: &OperationBudget<'_>) -> io::Result<()> { budget.remaining().map(|_| ()) }
}

struct Connector { peer: DeviceScope, trace: Rc<Trace>, reply: &'static str }
impl VerifiedConnector for Connector {
    type Driver = Driver;
    fn open_verified(&mut self, _: &DeviceScope, generation: u64, budget: &OperationBudget<'_>)
        -> Result<VerifiedOpening<Self::Driver>, ProviderError>
    {
        assert_eq!(budget.remaining().unwrap().as_millis(), 2000);
        let bytes = format!("{HELLO}\n{}\n{{\"t\":\"res\",\"id\":1,\"ok\":true,\"b\":{{\"volume\":23}}}}\n", self.reply);
        Ok(VerifiedOpening { peer: self.peer.clone(), generation, expires_at_ms: 4000,
            driver: Driver { bytes: Cursor::new(bytes.into_bytes()), trace: Rc::clone(&self.trace) } })
    }
}

struct Handle(DeviceScope, Rc<Trace>);
impl ScopedClientCredential for Handle {
    fn release(self, selected: &DeviceScope, generation: u64) -> Result<ClientToken, ProviderError> {
        assert_eq!(&self.0, selected);
        self.1.release.set(self.1.release.get() + 1);
        Ok(ClientToken::from_owned_bytes(self.0, generation, [9;32]))
    }
}
struct Store(DeviceScope, Rc<Trace>);
impl KnownDeviceStore for Store {
    type Handle = Handle;
    fn load(&mut self, id: &AgentDeviceId) -> Result<Option<SavedCredential<Handle>>, StoreError> {
        assert_eq!(&self.0.device_id, id);
        Ok(Some(SavedCredential::from_store(self.0.clone(), Handle(self.0.clone(), Rc::clone(&self.1)))))
    }
}

#[test]
fn ordered_client_exchange_and_read_use_one_verified_channel() {
    let selected=scope("chosen.invalid");
    let trace=Rc::new(Trace::default());
    let sampled=Rc::clone(&trace);
    let clock=ExactDeadlineClock::new(move || Some(sampled.time.get()));
    let connector=Connector {peer:selected.clone(), trace:Rc::clone(&trace), reply:r#"{"ok":true}"# };
    let mut provider=AgentProvider::new(connector, clock.clone());
    let mut bridge=clock.bridge::<Driver>().unwrap();
    let allowed=ProvisionedDevices::new([selected.clone()]).unwrap();
    bridge.select(1,Some(selected.clone())).unwrap();
    bridge.establish(1,&allowed,&mut Store(selected,Rc::clone(&trace)),&mut provider).unwrap();
    let observed=bridge.read(1,OrdinaryRead::State {include_desktop:false}).unwrap();
    assert_eq!(observed.body().get(), r#"{"volume":23}"#);
    assert_eq!(trace.release.get(),1);
    let bytes=trace.written.borrow();
    let frames:Vec<_>=bytes.split(|b| *b==b'\n').filter(|x| !x.is_empty()).map(|x| serde_json::from_slice::<serde_json::Value>(x).unwrap()).collect();
    assert_eq!(frames.len(),2);
    assert_eq!(frames[0]["t"],"auth");
    assert_eq!(frames[1],serde_json::json!({"t":"req","id":1,"cmd":"state","p":{}}));
}

#[test]
fn wrong_transport_peer_cannot_release_credentials_or_send_a_client_proof() {
    let selected=scope("chosen.invalid");
    let trace=Rc::new(Trace::default());
    let clock=ExactDeadlineClock::new(||Some(0));
    let connector=Connector {peer:scope("different.invalid"),trace:Rc::clone(&trace),reply:r#"{"ok":true}"#};
    let mut provider=AgentProvider::new(connector, clock.clone());
    let mut bridge=clock.bridge::<Driver>().unwrap();
    let allowed=ProvisionedDevices::new([selected.clone()]).unwrap();
    bridge.select(1,Some(selected.clone())).unwrap();
    assert_eq!(bridge.establish(1,&allowed,&mut Store(selected,Rc::clone(&trace)),&mut provider),Err(SessionError::Provider(ProviderError::AuthenticationFailed)));
    assert_eq!(trace.release.get(),0);
    assert!(trace.written.borrow().is_empty());
}
