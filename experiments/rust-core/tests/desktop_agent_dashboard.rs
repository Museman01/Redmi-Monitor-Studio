use redmi_wire_core::{
    agent_deadline_channel::{ExactDeadlineChannel, ExactDeadlineClock, ExactDeadlineDriver, OperationBudget},
    agent_identity::{AgentDeviceId, DeviceScope, Endpoint, KnownDeviceStore, SavedCredential, StoreError},
    agent_trusted_session::{Authenticated, AuthenticatedProvider, ProviderError, SessionError},
    connection_controller::{Authorization, AuthorizationError, Blocked, Origin, Phase},
    desktop_agent_dashboard::{with_exact_clock, Card, DashboardError},
};
use serde_json::{json, Value};
use std::{cell::{Cell, RefCell}, io::{self, Cursor, Read}, rc::Rc};

const ID: &str = "0123456789abcdef0123456789abcdef";

fn scope(host: &str) -> DeviceScope {
    DeviceScope { endpoint: Endpoint::new(host, 9911).unwrap(), device_id: AgentDeviceId::new(ID).unwrap() }
}

#[derive(Default)]
struct Trace {
    ms: Cell<u64>,
    requests: RefCell<Vec<Value>>,
    dropped: Cell<usize>,
    write_qualified: Cell<bool>,
    advance_at_request: Cell<Option<(usize, u64)>>,
}
struct Driver {
    trace: Rc<Trace>,
    bytes: Cursor<Vec<u8>>,
    pending: Vec<u8>,
}

impl Drop for Driver {
    fn drop(&mut self) { self.trace.dropped.set(self.trace.dropped.get() + 1); }
}

impl ExactDeadlineDriver for Driver {
    fn write_transport_supported(&self) -> bool { self.trace.write_qualified.get() }
    fn read_before(&mut self, buf: &mut [u8], budget: &OperationBudget<'_>) -> io::Result<usize> {
        let delay = budget.remaining()?.as_millis();
        assert!(delay == 2_000 || (self.trace.write_qualified.get() && delay == 4_000));
        self.bytes.read(buf)
    }
    fn write_before(&mut self, buf: &[u8], budget: &OperationBudget<'_>) -> io::Result<usize> {
        let delay = budget.remaining()?.as_millis();
        assert!(delay == 2_000 || (self.trace.write_qualified.get() && delay == 4_000));
        self.pending.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush_before(&mut self, _: &OperationBudget<'_>) -> io::Result<()> {
        let mut requests = self.trace.requests.borrow_mut();
        requests.push(serde_json::from_slice(&self.pending).unwrap());
        if let Some((request, time)) = self.trace.advance_at_request.get() {
            if requests.len() == request { self.trace.ms.set(time); }
        }
        self.pending.clear();
        Ok(())
    }
}

struct Store {
    saved: Option<DeviceScope>,
    loads: usize,
}

impl KnownDeviceStore for Store {
    type Handle = ();
    fn load(&mut self, id: &AgentDeviceId) -> Result<Option<SavedCredential<()>>, StoreError> {
        self.loads += 1;
        assert_eq!(id.as_str(), ID);
        Ok(self.saved.clone().map(|scope| SavedCredential::from_store(scope, ())))
    }
}

struct Provider {
    clock: ExactDeadlineClock,
    trace: Rc<Trace>,
    selected: DeviceScope,
    peer: Option<DeviceScope>,
    retired_generation: bool,
    caps: Value,
    lines: Vec<u8>,
    attempts: usize,
}

impl AuthenticatedProvider<()> for Provider {
    type Channel = ExactDeadlineChannel<Driver>;

    fn establish(&mut self, selected: &DeviceScope, generation: u64, _: (), deadline: u64)
        -> Result<Authenticated<Self::Channel>, ProviderError>
    {
        assert_eq!(&self.selected, selected);
        assert_eq!(deadline, self.trace.ms.get() + 2_000);
        self.attempts += 1;
        let peer = self.peer.clone().ok_or(ProviderError::AuthenticationFailed)?;
        let hello = json!({"v":3,"deviceId":peer.device_id.as_str(),"nonce":"00".repeat(32),"caps":self.caps});
        let verified_hello = format!("{hello}\n").into_bytes();
        Ok(self.clock.wrap(Authenticated {
            verified_scope: peer,
            verified_generation: if self.retired_generation { generation - 1 } else { generation },
            expires_at_ms: self.trace.ms.get() + 10_000,
            verified_hello,
            channel: Driver { trace: self.trace.clone(), bytes: Cursor::new(self.lines.clone()), pending: Vec::new() },
        }))
    }
}

struct Rig {
    clock: ExactDeadlineClock,
    trace: Rc<Trace>,
    store: Store,
    provider: Provider,
    selected: DeviceScope,
}

impl Rig {
    fn new(lines: &[u8]) -> Self {
        let trace = Rc::new(Trace::default());
        let source = trace.clone();
        let clock = ExactDeadlineClock::new(move || Some(source.ms.get()));
        let selected = scope("monitor.example");
        Self {
            clock: clock.clone(),
            trace: trace.clone(),
            store: Store { saved: Some(selected.clone()), loads: 0 },
            provider: Provider {
                clock, trace, selected: selected.clone(), peer: Some(selected.clone()),
                retired_generation: false, caps: json!({"videoSignal":true,"soundEffect":true}),
                lines: lines.to_vec(), attempts: 0,
            },
            selected,
        }
    }
    fn provision(&self) -> Authorization { Authorization::Provisioned(vec![self.selected.clone()]) }
}

#[test]
fn explicit_authenticated_group_publishes_fresh_typed_cards_only() {
    let mut f = Rig::new(br#"{"t":"res","id":1,"ok":true,"b":{"volume":0,"max":60,"muted":false,"backlight":26}}
{"t":"res","id":2,"ok":true,"b":{"hdrType":0,"isHDR":false}}
{"t":"res","id":3,"ok":true,"b":{"activeModeId":3,"outputDevice":4,"dapSurround":5,"dapDialogueEnhance":6,"dapBassEnhance":7,"eqLevels":[0,1,-1,2,-2]}}
"#);
    let mut dash = with_exact_clock(&f.clock).unwrap();
    dash.replace_provisioning(1, f.provision()).unwrap();
    assert_eq!(f.store.loads, 0);
    assert_eq!(f.provider.attempts, 0);
    assert!(f.trace.requests.borrow().is_empty());
    let receipt = dash.connect(f.selected.clone(), Origin::Saved, &mut f.store, Some(&mut f.provider)).unwrap();
    assert_eq!(dash.latest(receipt), Ok(None));
    assert!(f.trace.requests.borrow().is_empty());
    let report = dash.refresh(receipt).unwrap();
    assert_eq!(report.basic.volume, Some(0));
    assert_eq!(report.basic.muted, Some(false));
    assert_eq!(report.basic.backlight, Some(26));
    assert_eq!(report.signal_hdr, Card::Observed(false));
    assert!(matches!(report.sound_effect, Card::Observed(_)));
    assert_eq!(*f.trace.requests.borrow(), vec![
        json!({"t":"req","id":1,"cmd":"state","p":{"desktop":true}}),
        json!({"t":"req","id":2,"cmd":"video.info","p":{}}),
        json!({"t":"req","id":3,"cmd":"soundEffectGet","p":{}}),
    ]);
    assert!(dash.latest(receipt).unwrap().is_some());
}

#[test]
fn no_provider_invalid_scope_and_no_auth_never_fall_back() {
    let mut f = Rig::new(b"");
    let mut dash = with_exact_clock::<Driver>(&f.clock).unwrap();
    let no_auth = dash.connect(f.selected.clone(), Origin::Saved, &mut f.store, Some(&mut f.provider));
    assert_eq!(no_auth, Err(DashboardError::Blocked(Phase::Blocked(Blocked::MissingAuthorization))));
    dash.replace_provisioning(1, f.provision()).unwrap();
    assert_eq!(
        dash.connect::<_, Provider>(f.selected.clone(), Origin::Saved, &mut f.store, None),
        Err(DashboardError::NoProvider)
    );
    assert_eq!(
        dash.connect(scope("other.example"), Origin::Manual, &mut f.store, Some(&mut f.provider)),
        Err(DashboardError::Blocked(Phase::Blocked(Blocked::OutsideProvisionedScope)))
    );
    assert_eq!(f.store.loads, 0);
    assert_eq!(f.provider.attempts, 0);
    f.provider.peer = None;
    assert_eq!(
        dash.connect(f.selected.clone(), Origin::Manual, &mut f.store, Some(&mut f.provider)),
        Err(DashboardError::Session(SessionError::Provider(ProviderError::AuthenticationFailed)))
    );
    assert_eq!(f.provider.attempts, 1);
    assert!(f.trace.requests.borrow().is_empty());
}

#[test]
fn wrong_peer_stale_attestation_and_foreign_clock_fail_closed() {
    let mut f = Rig::new(b"");
    let mut dash = with_exact_clock(&f.clock).unwrap();
    dash.replace_provisioning(1, f.provision()).unwrap();
    f.provider.peer = Some(scope("foreign.example"));
    assert_eq!(dash.connect(f.selected.clone(), Origin::Manual, &mut f.store, Some(&mut f.provider)),
        Err(DashboardError::Session(SessionError::WrongPeer)));
    f.provider.peer = Some(f.selected.clone());
    f.provider.retired_generation = true;
    assert_eq!(dash.connect(f.selected.clone(), Origin::Manual, &mut f.store, Some(&mut f.provider)),
        Err(DashboardError::Session(SessionError::WrongPeer)));
    f.provider.retired_generation = false;
    f.provider.clock = ExactDeadlineClock::new(|| Some(0));
    assert_eq!(dash.connect(f.selected.clone(), Origin::Manual, &mut f.store, Some(&mut f.provider)),
        Err(DashboardError::Session(SessionError::Provider(ProviderError::Unavailable))));
    assert!(f.trace.requests.borrow().is_empty());
    assert_eq!(f.trace.dropped.get(), 3);
}

#[test]
fn obsolete_authorization_cannot_clear_a_current_session_but_new_snapshot_retires_it() {
    let mut f = Rig::new(b"");
    let mut dash = with_exact_clock(&f.clock).unwrap();
    dash.replace_provisioning(2, f.provision()).unwrap();
    let first = dash.connect(f.selected.clone(), Origin::Manual, &mut f.store, Some(&mut f.provider)).unwrap();
    assert_eq!(dash.replace_provisioning(1, Authorization::Missing),
        Err(DashboardError::Authorization(AuthorizationError::NonIncreasingRevision)));
    assert_eq!(dash.latest(first), Ok(None));
    dash.replace_provisioning(3, f.provision()).unwrap();
    assert_eq!(dash.refresh(first), Err(DashboardError::Retired));
    let second = dash.connect(f.selected.clone(), Origin::Manual, &mut f.store, Some(&mut f.provider)).unwrap();
    assert_ne!(first, second);
    assert_eq!(dash.latest(first), Err(DashboardError::Retired));
    assert_eq!(dash.latest(second), Ok(None));
    let mut foreign = with_exact_clock::<Driver>(&f.clock).unwrap();
    assert_eq!(foreign.latest(second), Err(DashboardError::Retired));
    dash.cancel().unwrap();
    assert_eq!(dash.refresh(second), Err(DashboardError::Retired));
    assert_eq!(f.trace.dropped.get(), 2);
    assert!(f.trace.requests.borrow().is_empty());
}

#[test]
fn unsupported_cards_do_not_send_and_terminal_failure_erases_old_report() {
    let mut f = Rig::new(br#"{"t":"res","id":1,"ok":true,"b":{"backlight":49}}
"#);
    f.provider.caps = json!({});
    let mut dash = with_exact_clock(&f.clock).unwrap();
    dash.replace_provisioning(1, f.provision()).unwrap();
    let receipt = dash.connect(f.selected.clone(), Origin::Manual, &mut f.store, Some(&mut f.provider)).unwrap();
    let report = dash.refresh(receipt).unwrap();
    assert_eq!(report.signal_hdr, Card::Unsupported);
    assert_eq!(report.sound_effect, Card::Unsupported);
    assert_eq!(f.trace.requests.borrow().len(), 1);
    assert_eq!(dash.refresh(receipt), Err(DashboardError::Session(SessionError::NoMatchingReply)));
    assert_eq!(dash.latest(receipt), Err(DashboardError::Retired));
    assert_eq!(f.trace.requests.borrow().len(), 2);
    assert_eq!(f.provider.attempts, 1);
}

#[test]
fn expiration_without_io_retires_selection_and_cache() {
    let mut f = Rig::new(b"{\"t\":\"res\",\"id\":1,\"ok\":true,\"b\":{\"volume\":0}}\n");
    f.provider.caps = json!({});
    let mut dash = with_exact_clock(&f.clock).unwrap();
    dash.replace_provisioning(1, f.provision()).unwrap();
    let receipt = dash.connect(f.selected.clone(), Origin::Manual, &mut f.store, Some(&mut f.provider)).unwrap();
    assert!(dash.refresh(receipt).is_ok());
    assert!(dash.latest(receipt).unwrap().is_some());
    f.trace.ms.set(10_000);
    assert_eq!(dash.latest(receipt), Err(DashboardError::Session(SessionError::Expired)));
    assert_eq!(dash.refresh(receipt), Err(DashboardError::Retired));
    assert_eq!(f.trace.requests.borrow().len(), 1);
    assert_eq!(f.trace.dropped.get(), 1);
}

#[test]
fn terminal_optional_read_does_not_publish_a_partial_group() {
    let mut f = Rig::new(br#"{"t":"res","id":1,"ok":true,"b":{"backlight":37}}
{"t":"res","id":2,"ok":true,"b":{"hdrType":3,"isHDR":true}}
"#);
    let mut dash = with_exact_clock(&f.clock).unwrap();
    dash.replace_provisioning(1, f.provision()).unwrap();
    let receipt = dash.connect(f.selected.clone(), Origin::Manual, &mut f.store, Some(&mut f.provider)).unwrap();
    assert_eq!(dash.refresh(receipt), Err(DashboardError::Session(SessionError::NoMatchingReply)));
    assert_eq!(dash.latest(receipt), Err(DashboardError::Retired));
    assert_eq!(f.trace.requests.borrow().len(), 3);
    assert_eq!(f.trace.dropped.get(), 1);
}

#[test]
fn malformed_and_matching_negative_optional_responses_do_not_leak_old_values() {
    let mut f = Rig::new(br#"{"t":"res","id":1,"ok":true,"b":{"backlight":49}}
{"t":"res","id":2,"ok":true,"b":{"hdrType":3,"isHDR":true}}
{"t":"res","id":3,"ok":false}
{"t":"res","id":4,"ok":true,"b":{"volume":5}}
{"t":"res","id":5,"ok":true,"b":{"hdrType":"0"}}
{"t":"res","id":6,"ok":false}
"#);
    let mut dash = with_exact_clock(&f.clock).unwrap();
    dash.replace_provisioning(1, f.provision()).unwrap();
    let receipt = dash.connect(f.selected.clone(), Origin::Manual, &mut f.store, Some(&mut f.provider)).unwrap();
    let first = dash.refresh(receipt).unwrap();
    assert_eq!(first.basic.backlight, Some(49));
    assert_eq!(first.signal_hdr, Card::Observed(true));
    assert_eq!(first.sound_effect, Card::Rejected);
    let second = dash.refresh(receipt).unwrap();
    assert_eq!(second.basic.backlight, None);
    assert_eq!(second.basic.volume, Some(5));
    assert_eq!(second.signal_hdr, Card::Malformed);
    assert_eq!(second.sound_effect, Card::Rejected);
}

#[test]
fn malformed_newer_authorization_revokes_the_previous_binding() {
    let mut f = Rig::new(b"");
    let mut dash = with_exact_clock(&f.clock).unwrap();
    dash.replace_provisioning(1, f.provision()).unwrap();
    let receipt = dash.connect(f.selected.clone(), Origin::Manual, &mut f.store, Some(&mut f.provider)).unwrap();
    let duplicate = Authorization::Provisioned(vec![f.selected.clone(), scope("another.example")]);
    assert!(matches!(dash.replace_provisioning(2, duplicate), Err(DashboardError::InvalidProvisioning(_))));
    assert_eq!(dash.latest(receipt), Err(DashboardError::Retired));
    assert_eq!(dash.connect(f.selected.clone(), Origin::Manual, &mut f.store, Some(&mut f.provider)),
        Err(DashboardError::Blocked(Phase::Blocked(Blocked::InvalidAuthorization))));
    assert_eq!(f.trace.dropped.get(), 1);
    assert_eq!(f.provider.attempts, 1);
    assert!(f.trace.requests.borrow().is_empty());
}

#[test]
fn mandatory_state_requires_an_explicit_object_and_drops_an_existing_snapshot() {
    for response in [
        json!({"t":"res","id":2,"ok":true}),
        json!({"t":"res","id":2,"ok":true,"b":null}),
        json!({"t":"res","id":2,"ok":true,"b":[]}),
        json!({"t":"res","id":2,"ok":true,"b":37}),
    ] {
        let lines = format!("{}\n{response}\n", json!({"t":"res","id":1,"ok":true,"b":{}}));
        let mut f = Rig::new(lines.as_bytes());
        f.provider.caps = json!({});
        let mut dash = with_exact_clock(&f.clock).unwrap();
        dash.replace_provisioning(1, f.provision()).unwrap();
        let receipt = dash.connect(f.selected.clone(), Origin::Manual, &mut f.store, Some(&mut f.provider)).unwrap();
        assert_eq!(dash.refresh(receipt).unwrap().basic.backlight, None);
        assert_eq!(dash.refresh(receipt), Err(DashboardError::InvalidState));
        assert_eq!(dash.latest(receipt), Err(DashboardError::Retired));
        assert_eq!(f.trace.requests.borrow().len(), 2);
        assert_eq!(f.trace.dropped.get(), 1);
    }
}

#[test]
fn optional_shape_and_pinned_video_contract_do_not_abort_other_cards() {
    for (body, expected) in [
        (None, Card::Malformed),
        (Some(json!(null)), Card::Malformed),
        (Some(json!([])), Card::Malformed),
        (Some(json!({"hdrType":0,"isHDR":false})), Card::Observed(false)),
        (Some(json!({"hdrType":3,"isHDR":true})), Card::Observed(true)),
        (Some(json!({"hdrType":0,"isHDR":1})), Card::Observed(true)),
        (Some(json!({"hdrType":3,"isHDR":2})), Card::Observed(false)),
        (Some(json!({"hdrType":3,"isHDR":"unknown"})), Card::Observed(true)),
        (Some(json!({"hdrType":-2})), Card::Observed(true)),
        (Some(json!({"hdrType":0})), Card::Observed(false)),
        (Some(json!({"hdrType":false,"isHDR":true})), Card::Malformed),
        (Some(json!({"hdrType":1.0})), Card::Malformed),
        (Some(json!({"hdr":true})), Card::Malformed),
    ] {
        let mut video = json!({"t":"res","id":2,"ok":true});
        if let Some(body) = body { video["b"] = body; }
        let lines = format!(
            "{}\n{video}\n{}\n",
            json!({"t":"res","id":1,"ok":true,"b":{"volume":0}}),
            json!({"t":"res","id":3,"ok":true,"b":{"activeModeId":3,"outputDevice":4,
                "dapSurround":5,"dapDialogueEnhance":6,"dapBassEnhance":7,"eqLevels":[0,1,-1,2,-2]}})
        );
        let mut f = Rig::new(lines.as_bytes());
        let mut dash = with_exact_clock(&f.clock).unwrap();
        dash.replace_provisioning(1, f.provision()).unwrap();
        let receipt = dash.connect(f.selected.clone(), Origin::Manual, &mut f.store, Some(&mut f.provider)).unwrap();
        let report = dash.refresh(receipt).unwrap();
        assert_eq!(report.basic.volume, Some(0));
        assert_eq!(report.signal_hdr, expected, "{video}");
        assert!(matches!(report.sound_effect, Card::Observed(_)));
        assert_eq!(f.trace.requests.borrow().len(), 3);
    }
}

#[test]
fn two_ready_same_generation_owners_do_not_accept_each_others_receipts() {
    let mut f = Rig::new(b"");
    let mut first = with_exact_clock(&f.clock).unwrap();
    let mut second = with_exact_clock(&f.clock).unwrap();
    first.replace_provisioning(1, f.provision()).unwrap();
    second.replace_provisioning(1, f.provision()).unwrap();
    let first_receipt = first.connect(f.selected.clone(), Origin::Manual, &mut f.store, Some(&mut f.provider)).unwrap();
    let second_receipt = second.connect(f.selected.clone(), Origin::Manual, &mut f.store, Some(&mut f.provider)).unwrap();
    assert_eq!(first.refresh(second_receipt), Err(DashboardError::Retired));
    assert_eq!(second.refresh(first_receipt), Err(DashboardError::Retired));
    assert_eq!(first.latest(first_receipt), Ok(None));
    assert_eq!(second.latest(second_receipt), Ok(None));
    assert!(f.trace.requests.borrow().is_empty());
}

#[test]
fn deadline_crossing_during_an_optional_read_discards_the_entire_group() {
    let mut f = Rig::new(br#"{"t":"res","id":1,"ok":true,"b":{"backlight":37}}
{"t":"res","id":2,"ok":true,"b":{"hdrType":0}}
"#);
    f.trace.advance_at_request.set(Some((2, 10_000)));
    let mut dash = with_exact_clock(&f.clock).unwrap();
    dash.replace_provisioning(1, f.provision()).unwrap();
    let receipt = dash.connect(f.selected.clone(), Origin::Manual, &mut f.store, Some(&mut f.provider)).unwrap();
    assert!(matches!(dash.refresh(receipt), Err(DashboardError::Session(_))));
    assert_eq!(dash.latest(receipt), Err(DashboardError::Retired));
    assert_eq!(f.trace.requests.borrow().len(), 2);
    assert_eq!(f.trace.dropped.get(), 1);
}

#[test]
fn desktop_owner_selects_only_provisioned_row_and_worker_verifies_once() {
    use redmi_wire_core::desktop_agent_dashboard::owner::{Error, Phase, SelectionOwner};
    let owner = SelectionOwner::default();
    let mut rig = Rig::new(b"");
    assert_eq!(owner.select(0, 0, 0).err(), Some(Error::ProviderUnavailable));
    assert_eq!(owner.status().unwrap().phase, Phase::Disconnected);
    owner.replace_catalog(1, Some(vec![rig.selected.clone()])).unwrap();
    let catalog = owner.status().unwrap();
    assert_eq!(owner.select(0, catalog.generation, 0).err(), Some(Error::StaleRevision));
    assert_eq!(owner.select(1, catalog.generation, 1).err(), Some(Error::InvalidCandidate));
    let picked = owner.select(1, catalog.generation, 0).unwrap();
    assert_eq!(picked.phase, Phase::Pending);
    assert_eq!(rig.provider.attempts, 0);
    let mut dashboard = with_exact_clock(&rig.clock).unwrap();
    let receipt = owner.establish(picked.generation, &mut dashboard, &mut rig.store, &mut rig.provider)
        .ok().unwrap();
    assert_eq!(rig.provider.attempts, 1);
    assert_eq!(owner.status().unwrap().phase, Phase::ProviderVerified);
    assert_eq!(owner.establish(picked.generation, &mut dashboard, &mut rig.store, &mut rig.provider).err(), Some(Error::NotPending));
    assert_eq!(rig.provider.attempts, 1);
    assert!(owner.is_current(&receipt));
    let foreign = SelectionOwner::default();
    assert_eq!(foreign.retired(&receipt), Err(Error::StaleGeneration));
    assert!(owner.is_current(&receipt));
    assert_eq!(owner.status().unwrap().phase, Phase::ProviderVerified);
    assert_eq!(foreign.status().unwrap().phase, Phase::Disconnected);
    let changed = owner.select(1, picked.generation, 0).unwrap();
    assert!(!owner.is_current(&receipt));
    assert_eq!(owner.refresh(&receipt, &mut dashboard), Err(Error::StaleGeneration));
    assert_eq!(owner.retired(&receipt), Err(Error::StaleGeneration));
    drop(receipt);
    assert_eq!(owner.status().unwrap().generation, changed.generation);
    assert_eq!(owner.status().unwrap().phase, Phase::Pending);
    let receipt = owner.establish(changed.generation, &mut dashboard, &mut rig.store, &mut rig.provider)
        .ok().unwrap();
    dashboard.cancel().unwrap();
    drop(receipt);
    assert_eq!(owner.status().unwrap().phase, Phase::Disconnected);
}

#[test]
fn desktop_owner_never_publishes_wrong_peer_or_late_provider_result() {
    use redmi_wire_core::desktop_agent_dashboard::owner::{Error, Phase, SelectionOwner};
    struct Replacing<'a> { inner: &'a mut Provider, owner: SelectionOwner }
    impl AuthenticatedProvider<()> for Replacing<'_> {
        type Channel = ExactDeadlineChannel<Driver>;
        fn establish(&mut self, scope: &DeviceScope, generation: u64, handle: (), deadline: u64)
            -> Result<Authenticated<Self::Channel>, ProviderError>
        {
            self.owner.replace_catalog(2, None).unwrap();
            self.inner.establish(scope, generation, handle, deadline)
        }
    }
    for wrong_peer in [false, true] {
        let owner = SelectionOwner::default();
        let mut rig = Rig::new(b"");
        owner.replace_catalog(1, Some(vec![rig.selected.clone()])).unwrap();
        let pending = owner.select(1, owner.status().unwrap().generation, 0).unwrap();
        let mut dashboard = with_exact_clock(&rig.clock).unwrap();
        if wrong_peer {
            rig.provider.peer = Some(scope("other.example"));
            assert!(matches!(owner.establish(pending.generation, &mut dashboard, &mut rig.store, &mut rig.provider),
                Err(Error::Dashboard(DashboardError::Session(SessionError::WrongPeer)))));
            assert_eq!(owner.status().unwrap().phase, Phase::Failed);
        } else {
            let mut provider = Replacing { inner: &mut rig.provider, owner: owner.clone() };
            assert_eq!(owner.establish(pending.generation, &mut dashboard, &mut rig.store, &mut provider).err(),
                Some(Error::StaleGeneration));
            assert_eq!(owner.status().unwrap().phase, Phase::Disconnected);
            assert!(!owner.status().unwrap().provider_configured);
            assert_eq!(rig.trace.dropped.get(), 1);
        }
    }
}

#[test]
fn desktop_worker_connects_then_reads_only_the_current_explicit_selection() {
    use redmi_wire_core::desktop_agent_dashboard::{
        owner::{Error, Phase, SelectionOwner},
        worker::{ReadWorker, Worker},
    };
    let rig = Rig::new(br#"{"t":"res","id":1,"ok":true,"b":{"volume":0,"max":60,"muted":false,"backlight":26}}
{"t":"res","id":2,"ok":true,"b":{"hdrType":0,"isHDR":false}}
{"t":"res","id":3,"ok":true,"b":{"activeModeId":3,"outputDevice":4,"dapSurround":5,"dapDialogueEnhance":6,"dapBassEnhance":7,"eqLevels":[0,1,-1,2,-2]}}
"#);
    let dashboard = with_exact_clock(&rig.clock).unwrap();
    let mut worker = Worker::new(dashboard, rig.store, rig.provider);
    let owner = SelectionOwner::default();
    owner.replace_catalog(1, Some(vec![rig.selected])).unwrap();
    let picked = owner.select(1, owner.status().unwrap().generation, 0).unwrap();
    assert!(matches!(worker.read(&owner, 1, picked.generation), Err(Error::NotPending)));
    assert!(rig.trace.requests.borrow().is_empty());

    let connected = worker.connect(&owner, 1, picked.generation).unwrap();
    assert_eq!(connected.phase, Phase::ProviderVerified);
    assert!(rig.trace.requests.borrow().is_empty());
    let observation = worker.read(&owner, connected.revision, connected.generation).unwrap();
    assert_eq!((observation.selected_id, observation.generation), (0, connected.generation));
    assert_eq!((observation.volume, observation.volume_max, observation.muted), (Some(0), Some(60), Some(false)));
    assert_eq!((observation.backlight, observation.signal_hdr), (Some(26), Some(false)));
    assert_eq!(serde_json::to_value(&observation.sound_effects).unwrap(),
        json!({"status":"observed","mode_id":"3","output_id":"4","dap":[5,6,7],"eq":[0,1,-1,2,-2]}));
    assert_eq!(rig.trace.requests.borrow().iter().map(|v| v["cmd"].as_str().unwrap()).collect::<Vec<_>>(),
        vec!["state", "video.info", "soundEffectGet"]);

    owner.cancel(1, connected.generation).unwrap();
    worker.retire_if_obsolete(&owner);
    assert_eq!(rig.trace.dropped.get(), 1);
    assert!(matches!(worker.read(&owner, 1, connected.generation), Err(Error::StaleGeneration)));
    assert_eq!(rig.trace.requests.borrow().len(), 3);
}

#[test]
fn desktop_worker_distinguishes_active_input_from_a_retained_setting() {
    use redmi_wire_core::desktop_agent_dashboard::{
        owner::SelectionOwner,
        worker::{ReadWorker, Worker},
        ActiveInput,
    };
    for (before, setting, after, result, reads) in [
        (json!({"desktopActive":true}), json!({}), json!({}), Some(ActiveInput::Desktop), 1),
        (json!({}), json!({}), json!({}), None, 1),
        (json!({"desktopActive":1}), json!({}), json!({}), None, 1),
        (json!({"desktopActive":false}), json!({"mitv.tvplayer.hdmi.last.source":"29"}), json!({"desktopActive":false}), Some(ActiveInput::Dp), 3),
        (json!({"desktopActive":false}), json!({"mitv.tvplayer.hdmi.last.source":24}), json!({"desktopActive":true}), Some(ActiveInput::Desktop), 3),
        (json!({"desktopActive":false}), json!({"mitv.tvplayer.hdmi.last.source":"30"}), json!({}), None, 3),
        (json!({"desktopActive":false}), json!({"mitv.tvplayer.hdmi.last.source":"99"}), json!({}), None, 2),
    ] {
        let mut lines = String::new();
        for (idx, body) in [before, setting, after].into_iter().take(reads).enumerate() {
            lines.push_str(&json!({"t":"res","id":idx + 1,"ok":true,"b":body}).to_string());
            lines.push('\n');
        }
        let mut rig = Rig::new(lines.as_bytes());
        rig.provider.caps = json!({"videoSignal":false,"soundEffect":false});
        let dash = with_exact_clock(&rig.clock).unwrap();
        let owner = SelectionOwner::default();
        owner.replace_catalog(1, Some(vec![rig.selected])).unwrap();
        let picked = owner.select(1, owner.status().unwrap().generation, 0).unwrap();
        let mut worker = Worker::new(dash, rig.store, rig.provider);
        let connected = worker.connect(&owner, 1, picked.generation).unwrap();
        let observed = worker.read(&owner, 1, connected.generation).unwrap();
        assert_eq!(observed.active_input, result);
        let sent = rig.trace.requests.borrow();
        assert_eq!(sent.len(), reads);
        assert_eq!(sent[0], json!({"t":"req","id":1,"cmd":"state","p":{"desktop":true}}));
        if reads > 1 {
            assert_eq!(sent[1], json!({"t":"req","id":2,"cmd":"setting.getBatch","p":{"keys":["mitv.tvplayer.hdmi.last.source"],"ns":"global"}}));
        }
        if reads > 2 {
            assert_eq!(sent[2], json!({"t":"req","id":3,"cmd":"state","p":{"desktop":true}}));
        }
    }
}

#[cfg(feature = "windows-agent-credential-source")]
#[test]
fn mailbox_uses_thread_local_provider_and_full_scope_credential_without_background_io() {
    use redmi_wire_core::{
        desktop_agent_dashboard::{owner::{Phase, SelectionOwner}, worker::{thread::Mailbox, Worker}},
        windows_agent_credential_source::{
            GProAgentCredentialKey, GProAgentCredentialRecord, NamedGProAgentCredentialSource, WindowsAgentCredentialStore,
        },
    };
    use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};

    struct Named(Arc<AtomicUsize>);
    impl NamedGProAgentCredentialSource for Named {
        type Handle = ();
        fn read_gpro_agent_entry(
            &mut self, key: &GProAgentCredentialKey,
        ) -> Result<Option<GProAgentCredentialRecord<()>>, StoreError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            assert_eq!(key.scope(), &scope("monitor.example"));
            let saved = GProAgentCredentialRecord::from_verified_entry("monitor.example", 9911, ID, ())?;
            Ok(Some(saved))
        }
    }

    let owner = SelectionOwner::default();
    let count = Arc::new(AtomicUsize::new(0));
    let for_thread = Arc::clone(&count);
    let started_on = std::thread::current().id();
    let mailbox = Mailbox::spawn(owner.clone(), move || {
        assert_ne!(started_on, std::thread::current().id());
        let mut rig = Rig::new(br#"{"t":"res","id":1,"ok":true,"b":{"backlight":26,"desktopActive":true}}
"#);
        rig.provider.caps = json!({"videoSignal":false,"soundEffect":false});
        let store = WindowsAgentCredentialStore::new(rig.selected, Named(for_thread));
        Ok(Worker::with_scoped_source(with_exact_clock(&rig.clock).unwrap(), store, rig.provider))
    }).unwrap();

    assert_eq!(count.load(Ordering::SeqCst), 0);
    assert!(mailbox.connect(0, 0).is_err());
    assert_eq!(count.load(Ordering::SeqCst), 0);
    owner.replace_catalog(1, Some(vec![scope("monitor.example")])).unwrap();
    let picked = owner.select(1, owner.status().unwrap().generation, 0).unwrap();
    assert_eq!(count.load(Ordering::SeqCst), 0);
    let connected = mailbox.connect(1, picked.generation).unwrap();
    assert_eq!(connected.phase, Phase::ProviderVerified);
    assert_eq!(count.load(Ordering::SeqCst), 1);
    let reading = mailbox.read(1, picked.generation).unwrap();
    assert_eq!(reading.backlight, Some(26));
    assert_eq!(count.load(Ordering::SeqCst), 1);

    owner.cancel(1, picked.generation).unwrap();
    mailbox.notify_retire();
    assert!(mailbox.read(1, picked.generation).is_err());
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

#[test]
fn dashboard_write_requires_live_scope_and_transport_permission_then_reads_a_new_frame() {
    use redmi_wire_core::desktop_agent_dashboard::{
        control::{Allowed, Control, Observed, Outcome},
        control_authority::{ControlAuthority, Dispatch},
        owner::SelectionOwner,
        worker::{ReadWorker, Worker},
    };
    struct Authority { generation: u64, approve: bool }
    impl ControlAuthority for Authority {
        fn permits(&mut self, d: &Dispatch<'_>) -> bool {
            assert_eq!(d.scope(), &scope("monitor.example"));
            assert_eq!(d.generation(), self.generation);
            assert_eq!(d.control(), Control::Volume(28));
            self.approve
        }
    }

    for (approved, driver, expected, sent) in [
        (true, true, Some(Outcome::Mismatch(Observed::Volume(16))), 3),
        (true, false, Some(Outcome::Unknown), 1),
        (false, true, None, 1),
    ] {
        let mut rig = Rig::new(br#"{"t":"res","id":1,"ok":true,"b":{"volume":15,"max":60,"muted":true,"desktopActive":true}}
{"t":"res","id":2,"ok":true,"b":{"volume":28,"max":60,"muted":false}}
{"t":"res","id":3,"ok":true,"b":{"volume":16,"max":60,"muted":false,"desktopActive":true}}
"#);
        rig.trace.write_qualified.set(driver);
        rig.provider.caps = json!({"videoSignal":false,"soundEffect":false});
        let owner = SelectionOwner::default();
        owner.replace_catalog(1, Some(vec![rig.selected])).unwrap();
        let picked = owner.select(1, owner.status().unwrap().generation, 0).unwrap();
        let mut worker = Worker::new(with_exact_clock(&rig.clock).unwrap(), rig.store, rig.provider);
        let connected = worker.connect(&owner, 1, picked.generation).unwrap();
        let mut authority = Authority { generation: connected.generation, approve: approved };
        let result = worker.apply(&owner, 1, connected.generation, Control::Volume(28),
            Allowed { volume: true, ..Default::default() }, &mut authority, None);
        assert_eq!(result.ok(), expected);
        let queries = rig.trace.requests.borrow();
        assert_eq!(queries.len(), sent);
        if sent == 3 {
            assert_eq!(queries[1], json!({"t":"req","id":2,"cmd":"volume.set","p":{"value":28,"unmute":true}}));
            assert_eq!(queries[2], json!({"t":"req","id":3,"cmd":"state","p":{"desktop":true}}));
        }
    }
}

#[test]
fn source_control_observes_external_input_only_after_the_ack_and_settle_barrier() {
    use redmi_wire_core::desktop_agent_dashboard::{
        control::{Allowed, Control, ExternalInput, Observed, Outcome},
        control_authority::{ControlAuthority, Dispatch, SourceSettle},
        owner::SelectionOwner,
        worker::{ReadWorker, Worker},
        ActiveInput,
    };
    struct Allow;
    impl ControlAuthority for Allow {
        fn permits(&mut self, d: &Dispatch<'_>) -> bool { d.control() == Control::Input(ExternalInput::Hdmi1) }
    }
    struct Settle(Rc<Trace>);
    impl SourceSettle for Settle {
        fn wait_for_source(&mut self, minimum: std::time::Duration, _: u64) -> bool {
            assert_eq!(self.0.requests.borrow().last().unwrap()["cmd"], "source.switch");
            self.0.ms.set(self.0.ms.get() + minimum.as_millis() as u64);
            true
        }
    }
    let mut rig = Rig::new(br#"{"t":"res","id":1,"ok":true,"b":{"desktopActive":false}}
{"t":"res","id":2,"ok":true,"b":{"mitv.tvplayer.hdmi.last.source":"29"}}
{"t":"res","id":3,"ok":true,"b":{"desktopActive":false}}
{"t":"res","id":4,"ok":true,"b":{"input":23}}
{"t":"res","id":5,"ok":true,"b":{"desktopActive":false}}
{"t":"res","id":6,"ok":true,"b":{"mitv.tvplayer.hdmi.last.source":"23"}}
{"t":"res","id":7,"ok":true,"b":{"desktopActive":false}}
"#);
    rig.trace.write_qualified.set(true);
    rig.provider.caps = json!({"videoSignal":false,"soundEffect":false,"sourceSwitch":true});
    let owner = SelectionOwner::default();
    owner.replace_catalog(1, Some(vec![rig.selected])).unwrap();
    let picked = owner.select(1, owner.status().unwrap().generation, 0).unwrap();
    let mut worker = Worker::new(with_exact_clock(&rig.clock).unwrap(), rig.store, rig.provider);
    worker.connect(&owner, 1, picked.generation).unwrap();
    let outcome = worker.apply(&owner, 1, picked.generation, Control::Input(ExternalInput::Hdmi1),
        Allowed { input: true, ..Default::default() }, &mut Allow, Some(&mut Settle(rig.trace.clone()))).unwrap();
    assert_eq!(outcome, Outcome::Confirmed(Observed::Input(ActiveInput::Hdmi1)));
    let sent = rig.trace.requests.borrow();
    assert_eq!(sent.len(), 7);
    assert_eq!(sent[3], json!({"t":"req","id":4,"cmd":"source.switch","p":{"input":23}}));
}

#[test]
fn dashboard_picture_levels_read_is_fixed_and_never_guesses_missing_values() {
    use redmi_wire_core::desktop_agent_dashboard::{
        owner::SelectionOwner,
        worker::{ReadWorker, Worker},
    };
    let rig = Rig::new(br#"{"t":"res","id":1,"ok":true,"b":{"picture_brightness":"0","picture_contrast":70,"picture_saturation":"101","picture_sharpness":false}}
"#);
    let owner = SelectionOwner::default();
    owner.replace_catalog(1, Some(vec![rig.selected])).unwrap();
    let picked = owner.select(1, owner.status().unwrap().generation, 0).unwrap();
    let mut worker = Worker::new(with_exact_clock(&rig.clock).unwrap(), rig.store, rig.provider);
    assert!(worker.read_picture(&owner, 1, picked.generation).is_err());
    assert!(rig.trace.requests.borrow().is_empty());
    worker.connect(&owner, 1, picked.generation).unwrap();
    let picture = worker.read_picture(&owner, 1, picked.generation).unwrap().levels;
    assert_eq!((picture.brightness, picture.contrast, picture.saturation, picture.sharpness), (Some(0), Some(70), None, None));
    assert_eq!(*rig.trace.requests.borrow(), vec![json!({"t":"req","id":1,"cmd":"setting.getBatch","p":{"keys":["picture_brightness","picture_contrast","picture_saturation","picture_sharpness"],"ns":"global"}})]);
    owner.cancel(1, picked.generation).unwrap();
    assert!(worker.read_picture(&owner, 1, picked.generation).is_err());
    assert_eq!(rig.trace.requests.borrow().len(), 1);
}
