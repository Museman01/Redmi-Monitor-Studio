use redmi_wire_core::{
    agent_deadline_channel::{
        ExactDeadlineChannel, ExactDeadlineClock, ExactDeadlineDriver, OperationBudget,
    },
    agent_identity::{
        AgentDeviceId, DeviceScope, Endpoint, KnownDeviceStore, ProvisionedDevices,
        SavedCredential, StoreError,
    },
    agent_trusted_session::{
        Authenticated, AuthenticatedProvider, OrdinaryRead, ProviderError, SessionBridge,
        SessionError,
    },
};
use std::cell::{Cell, RefCell};
use std::io::{self, Cursor, Read};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Write,
    Flush,
    Read,
}

struct State {
    time: Cell<Option<u64>>,
    trace: RefCell<Vec<(Op, u64, u64)>>,
    drops: Cell<usize>,
    fail: Option<(Op, io::ErrorKind)>,
    change_at: Option<(Op, Option<u64>)>,
}

struct Driver {
    state: Rc<State>,
    input: Cursor<&'static [u8]>,
}

impl Driver {
    fn step(&self, op: Op, budget: &OperationBudget<'_>) -> io::Result<()> {
        let remaining = budget.remaining()?.as_millis() as u64;
        self.state.trace.borrow_mut().push((op, budget.deadline_ms(), remaining));
        if let Some((event, value)) = self.state.change_at {
            if event == op {
                self.state.time.set(value);
            }
        }
        if let Some((event, kind)) = self.state.fail {
            if event == op {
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

impl ExactDeadlineDriver for Driver {
    fn read_before(&mut self, buf: &mut [u8], budget: &OperationBudget<'_>) -> io::Result<usize> {
        self.step(Op::Read, budget)?;
        self.input.read(buf)
    }

    fn write_before(&mut self, buf: &[u8], budget: &OperationBudget<'_>) -> io::Result<usize> {
        self.step(Op::Write, budget)?;
        Ok(buf.len().min(7))
    }

    fn flush_before(&mut self, budget: &OperationBudget<'_>) -> io::Result<()> {
        self.step(Op::Flush, budget)
    }
}

type Channel = ExactDeadlineChannel<Driver>;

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
        &mut self,
        _: &DeviceScope,
        _: u64,
        _: (),
        _: u64,
    ) -> Result<Authenticated<Channel>, ProviderError> {
        self.0.take().ok_or(ProviderError::Unavailable)
    }
}

fn fixture(
    fail: Option<(Op, io::ErrorKind)>,
    change_at: Option<(Op, Option<u64>)>,
) -> (Rc<State>, ExactDeadlineClock, DeviceScope, Provider) {
    let state = Rc::new(State {
        time: Cell::new(Some(10)),
        trace: RefCell::new(Vec::new()),
        drops: Cell::new(0),
        fail,
        change_at,
    });
    let sample = state.clone();
    let clock = ExactDeadlineClock::new(move || sample.time.get());
    let device = DeviceScope {
        endpoint: Endpoint::new("fixture.example", 9911).unwrap(),
        device_id: AgentDeviceId::new("0123456789abcdef0123456789abcdef").unwrap(),
    };
    let provider = Provider(Some(clock.wrap(Authenticated {
        verified_scope: device.clone(),
        verified_generation: 1,
        expires_at_ms: 50,
        verified_hello: format!(
            "{{\"v\":3,\"deviceId\":\"0123456789abcdef0123456789abcdef\",\"nonce\":\"{}\"}}\n",
            "00".repeat(32)
        )
        .into_bytes(),
        channel: Driver {
            state: state.clone(),
            input: Cursor::new(
                b"{\"t\":\"res\",\"id\":1,\"ok\":true,\"b\":{}}\n{\"t\":\"res\",\"id\":2,\"ok\":true,\"b\":{}}\n",
            ),
        },
    })));
    (state, clock, device, provider)
}

fn establish(
    bridge: &mut SessionBridge<Channel, impl FnMut() -> u64>,
    device: DeviceScope,
    provider: &mut Provider,
) -> Result<(), SessionError> {
    bridge.select(1, Some(device.clone())).unwrap();
    let allowed = ProvisionedDevices::new([device.clone()]).unwrap();
    bridge.establish(1, &allowed, &mut Store(device), provider)
}

#[test]
fn absolute_budget_shrinks_and_remains_fixed_across_partial_ops_and_prefetch() {
    let (state, clock, device, mut provider) = fixture(None, Some((Op::Flush, Some(21))));
    let mut bridge = clock.bridge().unwrap();
    establish(&mut bridge, device, &mut provider).unwrap();
    assert_eq!(bridge.read(1, OrdinaryRead::Ping).unwrap().request_id(), 1);
    assert_eq!(bridge.read(1, OrdinaryRead::Ping).unwrap().request_id(), 2);
    let trace = state.trace.borrow();
    assert!(trace.iter().all(|(_, deadline, _)| *deadline == 50));
    assert_eq!(trace.iter().filter(|(op, _, _)| *op == Op::Read).count(), 1);
    assert!(trace.iter().filter(|(op, _, _)| *op == Op::Write).count() > 2);
    assert!(trace.contains(&(Op::Write, 50, 40)));
    assert!(trace.contains(&(Op::Read, 50, 29)));
    assert!(trace.contains(&(Op::Write, 50, 29)));
    bridge.select(2, None).unwrap();
    assert_eq!(state.drops.get(), 1);
}

#[test]
fn unrelated_but_numerically_equal_clocks_and_legacy_bridge_refuse_handoff() {
    for legacy in [true, false] {
        let (state, _, device, mut provider) = fixture(None, None);
        let err = if legacy {
            establish(&mut SessionBridge::new(|| 10).unwrap(), device, &mut provider)
        } else {
            let detached = ExactDeadlineClock::new(|| Some(10));
            establish(&mut detached.bridge().unwrap(), device, &mut provider)
        };
        assert_eq!(err, Err(SessionError::Provider(ProviderError::Unavailable)));
        assert!(state.trace.borrow().is_empty());
        assert_eq!(state.drops.get(), 1);
    }
}

#[test]
fn expired_or_bad_clock_retires_without_dispatch() {
    for (now, expected) in [
        (Some(50), SessionError::Expired),
        (Some(9), SessionError::Clock),
        (Some(u64::MAX), SessionError::Clock),
        (None, SessionError::Clock),
    ] {
        let (state, clock, device, mut provider) = fixture(None, None);
        let mut bridge = clock.bridge().unwrap();
        establish(&mut bridge, device, &mut provider).unwrap();
        state.time.set(now);
        assert_eq!(bridge.read(1, OrdinaryRead::Ping).unwrap_err(), expected);
        state.time.set(Some(30));
        assert_eq!(bridge.read(1, OrdinaryRead::Ping).unwrap_err(), SessionError::NotReady);
        assert!(state.trace.borrow().is_empty());
        assert_eq!(state.drops.get(), 1);
    }
}

#[test]
fn late_clock_samples_and_unsupported_driver_never_allow_further_operations() {
    for (fail, change, expected) in [
        (
            Some((Op::Write, io::ErrorKind::Unsupported)),
            None,
            ProviderError::Unavailable,
        ),
        (None, Some((Op::Write, Some(50))), ProviderError::Deadline),
        (None, Some((Op::Write, None)), ProviderError::Unavailable),
    ] {
        let (state, clock, device, mut provider) = fixture(fail, change);
        let mut bridge = clock.bridge().unwrap();
        establish(&mut bridge, device, &mut provider).unwrap();
        assert_eq!(
            bridge.read(1, OrdinaryRead::Ping).unwrap_err(),
            SessionError::Provider(expected)
        );
        assert_eq!(bridge.read(1, OrdinaryRead::Ping).unwrap_err(), SessionError::NotReady);
        assert_eq!(state.trace.borrow().as_slice(), &[(Op::Write, 50, 40)]);
        assert_eq!(state.drops.get(), 1);
    }
}
