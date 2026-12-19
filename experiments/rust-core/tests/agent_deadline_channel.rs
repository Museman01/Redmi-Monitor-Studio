use redmi_wire_core::{
    agent_deadline_channel::{DeadlineChannel, TransportDeadline},
    agent_identity::{
        AgentDeviceId, DeviceScope, Endpoint, KnownDeviceStore, ProvisionedDevices,
        SavedCredential, StoreError,
    },
    agent_trusted_session::{
        Authenticated, AuthenticatedChannel, AuthenticatedProvider, OrdinaryRead, ProviderError,
        SessionBridge, SessionError,
    },
};
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::io::{self, Cursor, Read, Write};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Event {
    Arm(u64),
    Write,
    Flush,
    Read,
}
#[derive(Default)]
struct State {
    time: Cell<u64>,
    clock_failure: Cell<bool>,
    adapter_first: Cell<Option<u64>>,
    bridge_after_flush: Cell<Option<u64>>,
    bridge_after_read: Cell<Option<u64>>,
    adapter_after_read: Cell<Option<u64>>,
    advance: Cell<Option<Event>>,
    regress: Cell<Option<Event>>,
    fail: Cell<Option<(Event, io::ErrorKind)>>,
    expiry: Cell<u64>,
    trace: RefCell<Vec<Event>>,
    sent: RefCell<Vec<u8>>,
    drops: Cell<usize>,
}
struct Driver {
    state: Rc<State>,
    input: Cursor<Vec<u8>>,
    chunk: usize,
}
impl Driver {
    fn record(&self, event: Event) -> io::Result<()> {
        self.state.trace.borrow_mut().push(event);
        if self.state.advance.get() == Some(event) {
            self.state.time.set(self.state.expiry.get());
        }
        if self.state.regress.get() == Some(event) {
            self.state.time.set(self.state.time.get() - 1);
        }
        if let Some((target, kind)) = self.state.fail.get() {
            if event == target {
                return Err(kind.into());
            }
        }
        Ok(())
    }
}
impl Drop for Driver {
    fn drop(&mut self) {
        self.state.drops.set(self.state.drops.get() + 1);
    }
}
impl TransportDeadline for Driver {
    fn arm_deadline(&mut self, deadline_ms: u64) -> io::Result<()> {
        self.record(Event::Arm(deadline_ms))
    }
}
impl Read for Driver {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.record(Event::Read)?;
        let n = self.chunk.min(buf.len());
        self.input.read(&mut buf[..n])
    }
}
impl Write for Driver {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.record(Event::Write)?;
        let n = self.chunk.min(bytes.len());
        self.state.sent.borrow_mut().extend_from_slice(&bytes[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.record(Event::Flush)
    }
}
type Channel = DeadlineChannel<Driver, Box<dyn FnMut() -> Option<u64>>>;
struct Store(DeviceScope);
impl KnownDeviceStore for Store {
    type Handle = ();
    fn load(&mut self, _: &AgentDeviceId) -> Result<Option<SavedCredential<()>>, StoreError> {
        Ok(Some(SavedCredential::from_store(self.0.clone(), ())))
    }
}
struct Provider(Option<Authenticated<Channel>>);
impl AuthenticatedProvider<()> for Provider {
    type Channel = Channel;
    fn establish(
        &mut self, _: &DeviceScope, _: u64, _: (), _: u64,
    ) -> Result<Authenticated<Channel>, ProviderError> {
        self.0.take().ok_or(ProviderError::Unavailable)
    }
}
type Bridge = SessionBridge<Channel, Box<dyn FnMut() -> u64>>;
const DEADLINE: u64 = 50;
fn fixture(chunk: usize) -> (Bridge, Rc<State>) {
    fixture_with_expiry(chunk, DEADLINE)
}
fn fixture_with_expiry(chunk: usize, expiry: u64) -> (Bridge, Rc<State>) {
    let state = Rc::new(State { time: Cell::new(10), expiry: Cell::new(expiry), ..State::default() });
    let scope = DeviceScope {
        endpoint: Endpoint::new("fixture.example", 9911).unwrap(),
        device_id: AgentDeviceId::new("0123456789abcdef0123456789abcdef").unwrap(),
    };
    let allow = ProvisionedDevices::new([scope.clone()]).unwrap();
    let clock = state.clone();
    let clock: Box<dyn FnMut() -> Option<u64>> =
        Box::new(move || (!clock.clock_failure.get()).then(|| {
            if clock.trace.borrow().last() == Some(&Event::Read) {
                if let Some(sample) = clock.adapter_after_read.get() {
                    return sample;
                }
            }
            clock.adapter_first.take().unwrap_or_else(|| clock.time.get())
        }));
    let channel = DeadlineChannel::new(Driver {
        state: state.clone(),
        input: Cursor::new(b"{\"t\":\"res\",\"id\":1,\"ok\":true,\"b\":{}}\n{\"t\":\"res\",\"id\":2,\"ok\":true,\"b\":{}}\n".to_vec()),
        chunk,
    }, clock);
    let mut provider = Provider(Some(Authenticated {
        verified_scope: scope.clone(), verified_generation: 1, expires_at_ms: expiry,
        verified_hello: format!("{{\"v\":3,\"deviceId\":\"0123456789abcdef0123456789abcdef\",\"nonce\":\"{}\"}}\n", "00".repeat(32)).into_bytes(),
        channel,
    }));
    let sample = state.clone();
    let clock: Box<dyn FnMut() -> u64> = Box::new(move || {
        if sample.trace.borrow().last() == Some(&Event::Read) {
            if let Some(time) = sample.bridge_after_read.get() {
                return time;
            }
        }
        if sample.trace.borrow().contains(&Event::Flush) {
            sample.bridge_after_flush.get().unwrap_or_else(|| sample.time.get())
        } else {
            sample.time.get()
        }
    });
    let mut bridge = SessionBridge::new(clock).unwrap();
    bridge.select(1, Some(scope.clone())).unwrap();
    bridge.establish(1, &allow, &mut Store(scope), &mut provider).unwrap();
    (bridge, state)
}
fn ping(bridge: &mut Bridge) -> Result<(), SessionError> {
    bridge.read(1, OrdinaryRead::Ping).map(|_| ())
}
fn retired(bridge: &mut Bridge, state: &State) {
    assert_eq!(state.drops.get(), 1);
    let count = state.trace.borrow().len();
    assert_eq!(ping(bridge), Err(SessionError::NotReady));
    assert_eq!(state.trace.borrow().len(), count);
}

#[test]
fn partial_read_write_and_flush_share_session_expiry() {
    let (mut bridge, state) = fixture(3);
    ping(&mut bridge).unwrap();
    assert!(state.sent.borrow().ends_with(b"\n"));
    let sent: serde_json::Value = serde_json::from_slice(&state.sent.borrow()).unwrap();
    assert_eq!(sent["id"], json!(1));
    let trace = state.trace.borrow();
    assert!(trace.iter().filter(|e| **e == Event::Write).count() > 1);
    assert!(trace.iter().filter(|e| **e == Event::Read).count() > 1);
    assert!(trace.contains(&Event::Flush));
    assert_eq!(trace.chunks_exact(2).remainder(), []);
    for pair in trace.chunks_exact(2) {
        assert_eq!(pair[0], Event::Arm(DEADLINE));
        assert_ne!(pair[0], pair[1]);
    }
}

#[test]
fn prefetch_survives_reply_boundaries_without_extra_stream_read() {
    let (mut bridge, state) = fixture(4096);
    ping(&mut bridge).unwrap();
    ping(&mut bridge).unwrap();
    assert_eq!(state.trace.borrow().iter().filter(|e| **e == Event::Read).count(), 1);
}

#[test]
fn deadline_crossed_during_arm_causes_no_io_and_retires() {
    let (mut bridge, state) = fixture(3);
    state.advance.set(Some(Event::Arm(DEADLINE)));
    assert_eq!(ping(&mut bridge), Err(SessionError::Provider(ProviderError::Deadline)));
    assert_eq!(*state.trace.borrow(), [Event::Arm(DEADLINE)]);
    retired(&mut bridge, &state);
}

#[test]
fn deadline_crossed_during_partial_write_causes_no_flush_or_read() {
    let (mut bridge, state) = fixture(3);
    state.advance.set(Some(Event::Write));
    assert_eq!(ping(&mut bridge), Err(SessionError::Provider(ProviderError::Deadline)));
    assert_eq!(*state.trace.borrow(), [Event::Arm(DEADLINE), Event::Write]);
    assert_eq!(state.sent.borrow().len(), 3);
    retired(&mut bridge, &state);
}
#[test]
fn successful_late_read_is_discarded_and_session_retired() {
    let (mut bridge, state) = fixture(4096);
    state.advance.set(Some(Event::Read));
    assert_eq!(ping(&mut bridge), Err(SessionError::Expired));
    assert_eq!(&state.trace.borrow()[4..], &[Event::Arm(DEADLINE), Event::Read]);
    retired(&mut bridge, &state);
}
#[test]
fn missing_deadline_capability_and_clock_failure_never_send() {
    for kind in [Some(io::ErrorKind::Unsupported), Some(io::ErrorKind::Interrupted), None] {
        let (mut bridge, state) = fixture(4096);
        if let Some(kind) = kind {
            state.fail.set(Some((Event::Arm(DEADLINE), kind)));
        } else {
            state.clock_failure.set(true);
        }
        assert_eq!(ping(&mut bridge), Err(SessionError::Provider(ProviderError::Unavailable)));
        assert!(state.sent.borrow().is_empty());
        assert_eq!(*state.trace.borrow(), kind.map(|_| Event::Arm(DEADLINE)).into_iter().collect::<Vec<_>>());
        retired(&mut bridge, &state);
    }
}
#[test]
fn interrupted_read_is_not_retried() {
    let (mut bridge, state) = fixture(4096);
    state.fail.set(Some((Event::Read, io::ErrorKind::Interrupted)));
    assert_eq!(ping(&mut bridge), Err(SessionError::Frame));
    assert_eq!(&state.trace.borrow()[4..], &[Event::Arm(DEADLINE), Event::Read]);
    retired(&mut bridge, &state);
}
#[test]
fn raw_send_rejected_without_io() {
    let state = Rc::new(State::default());
    let driver = Driver { state: state.clone(), input: Cursor::new(vec![]), chunk: 3 };
    let mut channel = DeadlineChannel::new(driver, || Some(10));
    assert_eq!(channel.send_line(b"not an ordinary request", DEADLINE), Err(ProviderError::Unavailable));
    assert!(state.trace.borrow().is_empty());
}

#[test]
fn regression_after_arming_retires_without_starting_io() {
    let (mut bridge, state) = fixture(4096);
    state.regress.set(Some(Event::Arm(DEADLINE)));
    assert_eq!(ping(&mut bridge), Err(SessionError::Provider(ProviderError::Unavailable)));
    assert_eq!(*state.trace.borrow(), [Event::Arm(DEADLINE)]);
    retired(&mut bridge, &state);
}

#[test]
fn normal_budget_is_absolute_and_precedes_longer_session_expiry() {
    let (mut bridge, state) = fixture_with_expiry(4096, 4000);
    ping(&mut bridge).unwrap();
    assert!(state.trace.borrow().chunks_exact(2).all(|p| p[0] == Event::Arm(2010)));
}

#[test]
fn initial_clock_below_bridge_sample_never_arms_or_writes() {
    let (mut bridge, state) = fixture(4096);
    state.adapter_first.set(Some(9));
    assert_eq!(ping(&mut bridge), Err(SessionError::Provider(ProviderError::Unavailable)));
    assert!(state.trace.borrow().is_empty());
    assert!(state.sent.borrow().is_empty());
    retired(&mut bridge, &state);
}

#[test]
fn clock_below_bridge_reply_sample_never_arms_or_reads() {
    let (mut bridge, state) = fixture(4096);
    state.bridge_after_flush.set(Some(11));
    assert_eq!(ping(&mut bridge), Err(SessionError::Provider(ProviderError::Unavailable)));
    assert_eq!(*state.trace.borrow(), [Event::Arm(DEADLINE), Event::Write, Event::Arm(DEADLINE), Event::Flush]);
    retired(&mut bridge, &state);
}

#[test]
fn bridge_observation_behind_adapter_watermark_is_never_published() {
    let (mut bridge, state) = fixture(4096);
    state.adapter_after_read.set(Some(20));
    state.bridge_after_read.set(Some(11));
    assert_eq!(ping(&mut bridge), Err(SessionError::Provider(ProviderError::Unavailable)));
    assert_eq!(*state.trace.borrow(), [
        Event::Arm(DEADLINE), Event::Write, Event::Arm(DEADLINE), Event::Flush,
        Event::Arm(DEADLINE), Event::Read,
    ]);
    retired(&mut bridge, &state);
}

#[test]
fn agreeing_post_read_samples_publish_normally() {
    let (mut bridge, state) = fixture(4096);
    state.adapter_after_read.set(Some(20));
    state.bridge_after_read.set(Some(20));
    let observation = bridge.read(1, OrdinaryRead::Ping).unwrap();
    assert!(bridge.owns_current_observation(&observation));
    assert_eq!(state.drops.get(), 0);
}
