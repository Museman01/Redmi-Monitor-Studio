use redmi_wire_core::{
    agent_identity::{
        AgentDeviceId, DeviceScope, Endpoint, IdentityError, KnownDeviceStore, ProvisionedDevices,
        SavedCredential, StoreError,
    },
    agent_read::ReadError,
    agent_trusted_session::{
        Authenticated, AuthenticatedChannel, AuthenticatedProvider, OrdinaryRead, ProviderError,
        SessionBridge, SessionError,
    },
};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::io::Cursor;
use std::rc::Rc;

const ID: &str = "0123456789abcdef0123456789abcdef";
const OTHER: &str = "abcdef0123456789abcdef0123456789";

fn scope(host: &str, id: &str) -> DeviceScope {
    DeviceScope {
        endpoint: Endpoint::new(host, 9911).unwrap(),
        device_id: AgentDeviceId::new(id).unwrap(),
    }
}

fn hello(id: &str, caps: Option<Value>) -> Vec<u8> {
    let mut frame = json!({"v":3,"deviceId":id,"nonce":"00".repeat(32)});
    if let Some(caps) = caps { frame["caps"] = caps; }
    let mut wire = serde_json::to_vec(&frame).unwrap();
    wire.push(b'\n');
    wire
}

struct FakeHandle;

struct Store {
    scope: DeviceScope,
    loads: usize,
    found: bool,
}

impl KnownDeviceStore for Store {
    type Handle = FakeHandle;
    fn load(&mut self, id: &AgentDeviceId) -> Result<Option<SavedCredential<FakeHandle>>, StoreError> {
        self.loads += 1;
        assert_eq!(id, &self.scope.device_id);
        Ok(self.found.then(|| SavedCredential::from_store(self.scope.clone(), FakeHandle)))
    }
}

type Sends = Rc<RefCell<Vec<(Value, u64)>>>;

struct Channel {
    input: Cursor<Vec<u8>>,
    sends: Sends,
    drops: Rc<Cell<usize>>,
    time: Rc<Cell<u64>>,
    send_time: Option<u64>,
    send_err: Option<ProviderError>,
}

impl Drop for Channel {
    fn drop(&mut self) { self.drops.set(self.drops.get() + 1); }
}

impl AuthenticatedChannel for Channel {
    type Input = Cursor<Vec<u8>>;
    fn send_line(&mut self, bytes: &[u8], deadline_ms: u64) -> Result<(), ProviderError> {
        assert_eq!(bytes.last(), Some(&b'\n'));
        assert_eq!(bytes.iter().filter(|&&b| b == b'\n').count(), 1);
        self.sends.borrow_mut().push((serde_json::from_slice(bytes).unwrap(), deadline_ms));
        if let Some(time) = self.send_time { self.time.set(time); }
        self.send_err.map_or(Ok(()), Err)
    }
    fn input(&mut self) -> &mut Self::Input { &mut self.input }
}

struct Provider {
    expected: DeviceScope,
    wanted_generation: u64,
    attempts: usize,
    proof: Option<Authenticated<Channel>>,
    time: Rc<Cell<u64>>,
    establish_time: Option<u64>,
}

impl AuthenticatedProvider<FakeHandle> for Provider {
    type Channel = Channel;

    fn establish(
        &mut self, scope: &DeviceScope, generation: u64, _: FakeHandle, deadline_ms: u64,
    ) -> Result<Authenticated<Channel>, ProviderError> {
        assert_eq!(scope, &self.expected);
        assert_eq!(generation, self.wanted_generation);
        assert_eq!(deadline_ms, self.time.get() + 2_000);
        self.attempts += 1;
        if let Some(time) = self.establish_time { self.time.set(time); }
        self.proof.take().ok_or(ProviderError::AuthenticationFailed)
    }
}

struct Fixture {
    scope: DeviceScope,
    allow: ProvisionedDevices,
    provider: Provider,
    store: Store,
    sends: Sends,
    drops: Rc<Cell<usize>>,
    clock: Rc<Cell<u64>>,
}

impl Fixture {
    fn new(reply: &[u8]) -> Self {
        let selected = scope("monitor.example", ID);
        let clock = Rc::new(Cell::new(10));
        let sends = Rc::new(RefCell::new(Vec::new()));
        let drops = Rc::new(Cell::new(0));
        Self {
            scope: selected.clone(),
            allow: ProvisionedDevices::new([selected.clone()]).unwrap(),
            provider: Provider {
                expected: selected.clone(),
                wanted_generation: 3,
                attempts: 0,
                time: clock.clone(),
                establish_time: None,
                proof: Some(Authenticated {
                    verified_scope: selected.clone(),
                    verified_generation: 3,
                    expires_at_ms: 5_000,
                    verified_hello: hello(ID, Some(json!({"videoSignal":true, "soundEffect":false}))),
                    channel: Channel {
                        input: Cursor::new(reply.to_vec()),
                        sends: sends.clone(),
                        drops: drops.clone(),
                        time: clock.clone(),
                        send_time: None,
                        send_err: None,
                    },
                }),
            },
            store: Store { scope: selected, loads: 0, found: true },
            sends, drops, clock,
        }
    }

    fn bridge(&self) -> SessionBridge<Channel, impl FnMut() -> u64 + use<>> {
        let time = self.clock.clone();
        let mut bridge = SessionBridge::new(move || time.get()).unwrap();
        bridge.select(3, Some(self.scope.clone())).unwrap();
        bridge
    }

    fn establish(&mut self, bridge: &mut SessionBridge<Channel, impl FnMut() -> u64>) -> Result<(), SessionError> {
        bridge.establish(3, &self.allow, &mut self.store, &mut self.provider)
    }
}

#[test]
fn exact_provisioned_auth_then_bounded_negotiated_reads() {
    let mut f = Fixture::new(b"{\"t\":\"ev\"}\r\n{\"t\":\"res\",\"id\":99,\"ok\":true}\n{\"t\":\"res\",\"id\":1,\"ok\":true,\"b\":{\"volume\":40}}\r\n{\"t\":\"res\",\"id\":2,\"ok\":true,\"b\":{\"hdr\":true}}\n");
    let mut bridge = f.bridge();
    assert_eq!(bridge.read(3, OrdinaryRead::Ping).unwrap_err(), SessionError::NotReady);
    assert!(f.sends.borrow().is_empty());
    f.establish(&mut bridge).unwrap();
    assert_eq!(f.provider.attempts, 1);
    assert_eq!(f.establish(&mut bridge), Err(SessionError::AlreadyAttempted));
    assert_eq!(bridge.read(3, OrdinaryRead::SoundEffect).unwrap_err(),
        SessionError::Read(ReadError::Unsupported));
    assert_eq!(bridge.read(3, OrdinaryRead::State { include_desktop: true }).unwrap().body().get(), "{\"volume\":40}");
    assert_eq!(bridge.read(3, OrdinaryRead::VideoInfo).unwrap().body().get(), "{\"hdr\":true}");
    assert_eq!(*f.sends.borrow(), vec![
        (json!({"t":"req","id":1,"cmd":"state","p":{"desktop":true}}), 2010),
        (json!({"t":"req","id":2,"cmd":"video.info","p":{}}), 2010),
    ]);
}

#[test]
fn exact_allowlist_and_record_required_no_retry_on_denial() {
    for kind in 0..3 {
        let mut f = Fixture::new(b"");
        let mut bridge = f.bridge();
        let expected = match kind {
            0 => {
                f.allow = ProvisionedDevices::new([scope("other.example", ID)]).unwrap();
                IdentityError::OutsideProvisionedScope
            }
            1 => {
                f.store.found = false;
                IdentityError::MissingRecord
            }
            _ => {
                f.store.scope = scope("other.example", ID);
                IdentityError::InvalidRecord
            }
        };
        assert_eq!(f.establish(&mut bridge), Err(SessionError::Identity(expected)));
        assert_eq!(f.establish(&mut bridge), Err(SessionError::AlreadyAttempted));
        assert_eq!(f.provider.attempts, 0);
        assert_eq!(f.store.loads, usize::from(kind != 0));
        assert!(f.sends.borrow().is_empty());
    }
}

#[test]
fn wrong_attestation_or_malformed_verified_hello_never_enables_read() {
    use SessionError::{Expired, Read, WrongPeer};
    for case in 0..9 {
        let mut f = Fixture::new(b"");
        let proof = f.provider.proof.as_mut().unwrap();
        let expected = match case {
            0 => { proof.verified_scope = scope("other.example", ID); WrongPeer }
            1 => { proof.verified_scope = scope("monitor.example", OTHER); WrongPeer }
            2 => { proof.verified_generation = 2; WrongPeer }
            3 => { proof.verified_hello = hello(OTHER, None); Read(ReadError::WrongVersionOrDevice) }
            4 => { proof.verified_hello = b"{\"v\":2}\n".to_vec(); Read(ReadError::WrongVersionOrDevice) }
            5 => { proof.verified_hello = b"{\"v\":3,\"v\":3}\n".to_vec(); Read(ReadError::Malformed) }
            6 => { proof.verified_hello = hello(ID, Some(json!([]))); Read(ReadError::Malformed) }
            7 => { proof.verified_hello = b"{\"error\":\"unpaired\"}\n".to_vec(); Read(ReadError::Unpaired) }
            _ => { proof.expires_at_ms = 10; Expired }
        };
        let mut bridge = f.bridge();
        assert_eq!(f.establish(&mut bridge), Err(expected), "case {case}");
        assert_eq!(bridge.read(3, OrdinaryRead::Ping).unwrap_err(), SessionError::NotReady);
        assert_eq!(f.drops.get(), 1);
        assert!(f.sends.borrow().is_empty());
    }
}

#[test]
fn provider_failure_and_late_attestation_rejected() {
    let mut f = Fixture::new(b"");
    let mut bridge = f.bridge();
    f.provider.proof = None;
    assert_eq!(f.establish(&mut bridge), Err(SessionError::Provider(ProviderError::AuthenticationFailed)));
    assert_eq!(f.establish(&mut bridge), Err(SessionError::AlreadyAttempted));
    let mut f = Fixture::new(b"");
    let mut bridge = f.bridge();
    f.provider.establish_time = Some(2010);
    assert_eq!(f.establish(&mut bridge), Err(SessionError::Deadline));
    assert_eq!(f.drops.get(), 1);
}

#[test]
fn obsolete_owner_requests_do_not_retire_current_but_new_selection_drops_it() {
    let mut f = Fixture::new(b"{\"t\":\"res\",\"id\":1,\"ok\":true}\n");
    let mut bridge = f.bridge();
    f.establish(&mut bridge).unwrap();
    assert_eq!(bridge.select(2, None), Err(SessionError::StaleSelection));
    assert_eq!(bridge.read(2, OrdinaryRead::Ping).unwrap_err(), SessionError::StaleSelection);
    assert_eq!(f.drops.get(), 0);
    assert!(bridge.read(3, OrdinaryRead::Ping).is_ok());
    bridge.select(4, Some(f.scope.clone())).unwrap();
    assert_eq!(f.drops.get(), 1);
    assert_eq!(bridge.read(4, OrdinaryRead::Ping).unwrap_err(), SessionError::NotReady);
    assert_eq!(f.establish(&mut bridge), Err(SessionError::StaleSelection));
    bridge.select(5, None).unwrap();
    assert_eq!(bridge.read(5, OrdinaryRead::Ping).unwrap_err(), SessionError::NotReady);
}

#[test]
fn expired_or_regressed_clock_drops_transport_before_sending() {
    for (new_time, expected) in [(5000, SessionError::Expired), (9, SessionError::Clock)] {
        let mut f = Fixture::new(b"");
        let mut bridge = f.bridge();
        f.establish(&mut bridge).unwrap();
        f.clock.set(new_time);
        assert_eq!(bridge.read(3, OrdinaryRead::Ping).unwrap_err(), expected);
        assert!(f.sends.borrow().is_empty());
        assert_eq!(f.drops.get(), 1);
    }
}

#[test]
fn expiry_deadline_and_io_failure_cannot_publish_preloaded_reply() {
    for (expires, send_time, send_err, expected) in [
        (50, Some(50), None, SessionError::Expired),
        (5000, Some(2010), None, SessionError::Deadline),
        (50, None, Some(ProviderError::Unavailable), SessionError::Provider(ProviderError::Unavailable)),
    ] {
        let mut f = Fixture::new(b"{\"t\":\"res\",\"id\":1,\"ok\":true}\n");
        let mut bridge = f.bridge();
        let proof = f.provider.proof.as_mut().unwrap();
        proof.expires_at_ms = expires;
        proof.channel.send_time = send_time;
        proof.channel.send_err = send_err;
        f.establish(&mut bridge).unwrap();
        assert_eq!(bridge.read(3, OrdinaryRead::Ping).unwrap_err(), expected);
        assert_eq!(bridge.read(3, OrdinaryRead::Ping).unwrap_err(), SessionError::NotReady);
        assert_eq!(f.sends.borrow()[0].1, expires.min(2010));
        assert_eq!(f.drops.get(), 1);
    }
}

#[test]
fn nonmatching_and_bad_input_terminal_except_matching_negative_is_local() {
    for (wire, error) in [
        (b"not an envelope\n".to_vec(), SessionError::Frame),
        (b"{\"t\":\"res\"".to_vec(), SessionError::Frame),
        (b"{\"t\":\"ev\"}\n".repeat(17), SessionError::NoMatchingReply),
        (vec![], SessionError::NoMatchingReply),
    ] {
        let mut f = Fixture::new(&wire);
        let mut bridge = f.bridge();
        f.establish(&mut bridge).unwrap();
        assert_eq!(bridge.read(3, OrdinaryRead::Ping).unwrap_err(), error);
        assert_eq!(bridge.read(3, OrdinaryRead::Ping).unwrap_err(), SessionError::NotReady);
        assert_eq!(f.drops.get(), 1);
    }

    let mut f = Fixture::new(b"{\"t\":\"res\",\"id\":1,\"ok\":false}\n{\"t\":\"res\",\"id\":2,\"ok\":true}\n");
    let mut bridge = f.bridge();
    f.provider.proof.as_mut().unwrap().verified_hello = hello(ID, None);
    f.establish(&mut bridge).unwrap();
    assert_eq!(bridge.read(3, OrdinaryRead::VideoInfo).unwrap_err(), SessionError::Read(ReadError::Unsupported));
    assert_eq!(bridge.read(3, OrdinaryRead::Ping).unwrap_err(), SessionError::Read(ReadError::Rejected));
    assert!(bridge.read(3, OrdinaryRead::Ping).is_ok());
    assert_eq!(f.sends.borrow().len(), 2);
}

#[test]
fn corresponding_observations_have_nontransferable_instance_ownership() {
    let wire = b"{\"t\":\"res\",\"id\":1,\"ok\":true,\"b\":{\"volume\":40}}\n";
    let mut left = Fixture::new(wire);
    let mut right = Fixture::new(wire);
    let mut first = left.bridge();
    let mut second = right.bridge();
    left.establish(&mut first).unwrap();
    right.establish(&mut second).unwrap();
    let observed = first.read(3, OrdinaryRead::Ping).unwrap();
    assert_eq!(observed.generation(), 3);
    assert_eq!(observed.request_id(), 1);
    assert_eq!(observed.scope(), &left.scope);
    assert_eq!(observed.observed_at_ms(), 10);
    assert_eq!(format!("{observed:?}"), "ReadObservation([redacted])");
    assert!(first.owns_current_observation(&observed));
    assert!(!second.owns_current_observation(&observed));
    let second_observed = second.read(3, OrdinaryRead::Ping).unwrap();
    assert!(second.owns_current_observation(&second_observed));
    first.select(4, None).unwrap();
    assert!(!first.owns_current_observation(&observed));
}
