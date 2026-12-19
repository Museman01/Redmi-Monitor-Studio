#![cfg(feature = "windows-agent-credential-source")]

use redmi_wire_core::agent_identity::{
    AgentDeviceId, DeviceScope, Endpoint, IdentityError, ProvisionedDevices, StoreError,
};
use redmi_wire_core::windows_agent_credential_source::{
    GProAgentCredentialKey, GProAgentCredentialRecord, NamedGProAgentCredentialSource,
    WindowsAgentCredentialStore,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const ID: &str = "0123456789abcdef0123456789abcdef";
const OTHER_ID: &str = "fedcba9876543210fedcba9876543210";
const HOST: &str = "gpro.test";
const PORT: u16 = 1234;

fn scope(host: &str, port: u16, id: &str) -> DeviceScope {
    DeviceScope {
        endpoint: Endpoint::new(host, port).unwrap(),
        device_id: AgentDeviceId::new(id).unwrap(),
    }
}

#[derive(Default)]
struct OwnedHandle(Rc<Cell<usize>>);

impl std::fmt::Debug for OwnedHandle {
    fn fmt(&self, _: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        panic!("opaque handle Debug must never be called");
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

type FakeResult = Result<Option<GProAgentCredentialRecord<OwnedHandle>>, StoreError>;
type Reads = Rc<RefCell<Vec<DeviceScope>>>;

struct FakeSource {
    calls: Reads,
    outcome: Option<FakeResult>,
}

impl NamedGProAgentCredentialSource for FakeSource {
    type Handle = OwnedHandle;

    fn read_gpro_agent_entry(
        &mut self,
        key: &GProAgentCredentialKey,
    ) -> FakeResult {
        assert_eq!(format!("{key:?}"), "GProAgentCredentialKey([redacted])");
        self.calls.borrow_mut().push(key.scope().clone());
        self.outcome.take().expect("unexpected retry")
    }
}

fn store(
    provisioned: &DeviceScope,
    outcome: FakeResult,
) -> (WindowsAgentCredentialStore<FakeSource>, Reads) {
    let calls = Reads::default();
    let source = FakeSource { calls: calls.clone(), outcome: Some(outcome) };
    (WindowsAgentCredentialStore::new(provisioned.clone(), source), calls)
}

#[test]
fn exact_lookup_redacts_and_only_releases_for_same_current_scope() {
    let provisioned = scope(HOST, PORT, ID);
    let registry = ProvisionedDevices::new([provisioned.clone()]).unwrap();
    let drops = Rc::new(Cell::new(0));
    let record = GProAgentCredentialRecord::from_verified_entry(
        "GPRO.test.", PORT, ID, OwnedHandle(drops.clone()),
    ).unwrap();
    assert_eq!(format!("{record:?}"), "GProAgentCredentialRecord([redacted])");
    let (mut store, calls) = store(&provisioned, Ok(Some(record)));
    assert_eq!(format!("{store:?}"), "WindowsAgentCredentialStore([redacted])");
    let saved = store.lookup(&registry, &provisioned).unwrap();
    assert_eq!(format!("{saved:?}"), "PendingWindowsAgentCredential([redacted])");
    assert_eq!(*calls.borrow(), [provisioned.clone()]);
    assert_eq!(drops.get(), 0);
    let handle = saved.release(&registry, &provisioned).unwrap();
    assert_eq!(drops.get(), 0);
    drop(handle);
    assert_eq!(drops.get(), 1);
}

#[test]
fn wrong_revoked_or_stale_pair_never_reads() {
    let provisioned = scope(HOST, PORT, ID);
    let wrong_id = scope(HOST, PORT, OTHER_ID);
    let wrong_port = scope(HOST, PORT + 1, ID);
    let (mut store, calls) = store(&provisioned, Ok(None));
    let registry = ProvisionedDevices::new([provisioned.clone()]).unwrap();
    let revoked = ProvisionedDevices::new([]).unwrap();

    for wrong in [wrong_id, wrong_port.clone()] {
        assert_eq!(
            store.lookup(&registry, &wrong).unwrap_err(),
            IdentityError::OutsideProvisionedScope,
        );
    }
    assert_eq!(
        store.lookup(&revoked, &provisioned).unwrap_err(),
        IdentityError::OutsideProvisionedScope,
    );
    let updated = ProvisionedDevices::new([wrong_port.clone()]).unwrap();
    assert_eq!(
        store.lookup(&updated, &wrong_port).unwrap_err(),
        IdentityError::TargetChanged,
    );
    assert!(calls.borrow().is_empty());
}

#[test]
fn supplied_record_with_other_scope_is_rejected_and_handle_dropped() {
    let provisioned = scope(HOST, PORT, ID);
    let registry = ProvisionedDevices::new([provisioned.clone()]).unwrap();
    for (host, port, id) in [
        ("other.test", PORT, ID),
        (HOST, PORT + 1, ID),
        (HOST, PORT, OTHER_ID),
    ] {
        let drops = Rc::new(Cell::new(0));
        let record = GProAgentCredentialRecord::from_verified_entry(
            host, port, id, OwnedHandle(drops.clone()),
        ).unwrap();
        let (mut store, calls) = store(&provisioned, Ok(Some(record)));
        assert_eq!(
            store.lookup(&registry, &provisioned).unwrap_err(),
            IdentityError::InvalidRecord,
        );
        assert_eq!(*calls.borrow(), [provisioned.clone()]);
        assert_eq!(drops.get(), 1);
    }
}

#[test]
fn changed_scope_drops_handle_without_second_read() {
    let provisioned = scope(HOST, PORT, ID);
    let registry = ProvisionedDevices::new([provisioned.clone()]).unwrap();
    let drops = Rc::new(Cell::new(0));
    let record = GProAgentCredentialRecord::from_verified_entry(
        HOST, PORT, ID, OwnedHandle(drops.clone()),
    ).unwrap();
    let (mut store, calls) = store(&provisioned, Ok(Some(record)));
    let saved = store.lookup(&registry, &provisioned).unwrap();
    let new_scope = scope(HOST, PORT + 1, ID);
    let updated_registry = ProvisionedDevices::new([new_scope.clone()]).unwrap();
    assert_eq!(
        saved.release(&updated_registry, &new_scope).unwrap_err(),
        IdentityError::TargetChanged,
    );
    assert_eq!(drops.get(), 1);
    assert_eq!(*calls.borrow(), [provisioned]);
}

#[test]
fn latest_registry_refuses_revoked_scope_before_release() {
    let provisioned = scope(HOST, PORT, ID);
    let original_registry = ProvisionedDevices::new([provisioned.clone()]).unwrap();
    let drops = Rc::new(Cell::new(0));
    let record = GProAgentCredentialRecord::from_verified_entry(
        HOST, PORT, ID, OwnedHandle(drops.clone()),
    ).unwrap();
    let (mut store, calls) = store(&provisioned, Ok(Some(record)));
    let saved = store.lookup(&original_registry, &provisioned).unwrap();
    let revoked = ProvisionedDevices::new([]).unwrap();
    assert_eq!(
        saved.release(&revoked, &provisioned).unwrap_err(),
        IdentityError::OutsideProvisionedScope,
    );
    assert_eq!(drops.get(), 1);
    assert_eq!(*calls.borrow(), [provisioned]);
}

#[test]
fn malformed_metadata_has_bounded_shape_and_cleans_up() {
    for (host, port, id) in [
        (HOST, 0, ID),
        ("gpro.test\0other", PORT, ID),
        ("https://gpro.test", PORT, ID),
        (&"x".repeat(255), PORT, ID),
        (HOST, PORT, "short"),
        (HOST, PORT, &ID.to_uppercase()),
    ] {
        let drops = Rc::new(Cell::new(0));
        assert_eq!(
            GProAgentCredentialRecord::from_verified_entry(
                host, port, id, OwnedHandle(drops.clone()),
            ).unwrap_err(),
            StoreError::InvalidRecord,
        );
        assert_eq!(drops.get(), 1);
    }
}

#[test]
fn absence_and_redacted_failure_are_distinct_without_fallback() {
    let provisioned = scope(HOST, PORT, ID);
    let registry = ProvisionedDevices::new([provisioned.clone()]).unwrap();
    for (outcome, expected) in [
        (Ok(None), IdentityError::MissingRecord),
        (Err(StoreError::InvalidRecord), IdentityError::InvalidRecord),
        (Err(StoreError::Unavailable), IdentityError::StoreUnavailable),
    ] {
        let (mut store, calls) = store(&provisioned, outcome);
        let error = store.lookup(&registry, &provisioned).unwrap_err();
        assert_eq!(error, expected);
        assert!(!format!("{error} {error:?}").contains(HOST));
        assert!(!format!("{error} {error:?}").contains(ID));
        assert_eq!(*calls.borrow(), [provisioned.clone()]);
    }
}
