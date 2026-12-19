use redmi_wire_core::agent_identity::{
    AgentDeviceId, DeviceScope, Endpoint, IdentityError, KnownDeviceStore, ProvisionedDevices,
    SavedCredential, StoreError,
};
use std::collections::HashMap;

const ALPHA: &str = "00000000000000000000000000000001";
const BETA: &str = "00000000000000000000000000000002";
const MARKER: &str = "FAKE-HANDLE-NOT-FOR-DEBUG";

fn scope(host: &str, port: u16, id: &str) -> DeviceScope {
    DeviceScope {
        endpoint: Endpoint::new(host, port).unwrap(),
        device_id: AgentDeviceId::new(id).unwrap(),
    }
}

#[derive(Default)]
struct FakeStore {
    records: HashMap<AgentDeviceId, (DeviceScope, &'static str)>,
    requested: Vec<AgentDeviceId>,
    fault: Option<StoreError>,
}

impl KnownDeviceStore for FakeStore {
    type Handle = &'static str;

    fn load(
        &mut self,
        device_id: &AgentDeviceId,
    ) -> Result<Option<SavedCredential<Self::Handle>>, StoreError> {
        self.requested.push(device_id.clone());
        if let Some(error) = self.fault {
            return Err(error);
        }
        Ok(self.records.get(device_id).map(|(scope, handle)| {
            SavedCredential::from_store(scope.clone(), *handle)
        }))
    }
}

#[test]
fn canonical_hosts_are_typed_and_do_not_resolve_aliases() {
    assert_eq!(Endpoint::new("Desk.Example.", 1), Endpoint::new("desk.example", 1));
    assert_eq!(Endpoint::new("2001:0DB8:0:0:0:0:0:A", 65535), Endpoint::new("2001:db8::a", 65535));
    assert_eq!(Endpoint::new("192.0.2.3", 1).unwrap().host(), "192.0.2.3");
    assert_ne!(Endpoint::new("192.0.2.3", 1), Endpoint::new("::ffff:192.0.2.3", 1));
    assert_ne!(Endpoint::new("desk.example", 1), Endpoint::new("desk", 1));
    assert_ne!(Endpoint::new("desk.example", 1), Endpoint::new("desk.example", 2));
    assert_eq!(Endpoint::new("desk.local", 0), Err(IdentityError::InvalidEndpoint));
    for host in ["", ".", " desk.local", "desk.local ", "desk..local", "desk.local..",
                 "http://desk.local", "desk.local:1", "desk@local", "desk/local",
                 "desk_local", "-desk.local", "desk-.local", "桌面.local",
                 "[::1]", "fe80::1%eth0", "127.0.0.01", "127.1", "0x7f.1",
                 "2130706433", "0x7f000001", "127.0.0.1."] {
        assert_eq!(Endpoint::new(host, 1), Err(IdentityError::InvalidEndpoint), "{host:?}");
    }
    assert!(Endpoint::new(&"a".repeat(63), 1).is_ok());
    assert!(Endpoint::new(&"a".repeat(64), 1).is_err());
    let max_name = ["a".repeat(63), "b".repeat(63), "c".repeat(63), "d".repeat(61)].join(".");
    assert!(Endpoint::new(&max_name, 1).is_ok());
    assert!(Endpoint::new(&format!("{max_name}d"), 1).is_err());
    for id in ["", "00", "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", "0000000000000000000000000000000g"] {
        assert_eq!(AgentDeviceId::new(id), Err(IdentityError::InvalidDeviceId));
    }
}

#[test]
fn ambiguous_allowlist_is_never_admitted() {
    let alpha = scope("one.example", 100, ALPHA);
    assert!(matches!(
        ProvisionedDevices::new([alpha.clone(), scope("ONE.Example.", 100, BETA)]),
        Err(IdentityError::AmbiguousProvisioning)
    ));
    assert!(matches!(
        ProvisionedDevices::new([alpha.clone(), scope("two.example", 100, ALPHA)]),
        Err(IdentityError::AmbiguousProvisioning)
    ));
    assert!(matches!(
        ProvisionedDevices::new([alpha.clone(), alpha]),
        Err(IdentityError::AmbiguousProvisioning)
    ));
}

#[test]
fn sibling_handles_are_isolated_and_wrong_targets_do_not_query_the_store() {
    let alpha = scope("one.example", 100, ALPHA);
    let beta = scope("two.example", 101, BETA);
    let allow = ProvisionedDevices::new([alpha.clone(), beta.clone()]).unwrap();
    let mut store = FakeStore::default();
    store.records.insert(alpha.device_id.clone(), (alpha.clone(), "fake-a"));
    store.records.insert(beta.device_id.clone(), (beta.clone(), "fake-b"));
    for wrong in [
        scope("two.example", 101, ALPHA),
        scope("one.example", 101, ALPHA),
        scope("one.example", 100, BETA),
        scope("one.example", 100, "00000000000000000000000000000003"),
    ] {
        assert_eq!(allow.lookup(&mut store, &wrong).unwrap_err(), IdentityError::OutsideProvisionedScope);
    }
    assert!(store.requested.is_empty());
    let alias = scope("ONE.example.", 100, ALPHA);
    assert_eq!(allow.lookup(&mut store, &alias).unwrap().into_handle_for(&alpha), Ok("fake-a"));
    assert_eq!(allow.lookup(&mut store, &beta).unwrap().into_handle_for(&beta), Ok("fake-b"));
    let saved = allow.lookup(&mut store, &alpha).unwrap();
    assert_eq!(saved.into_handle_for(&beta), Err(IdentityError::TargetChanged));
    let saved = allow.lookup(&mut store, &alpha).unwrap();
    assert_eq!(saved.into_handle_for(&scope("one.example", 102, ALPHA)), Err(IdentityError::TargetChanged));
    assert_eq!(store.requested, [alpha.device_id.clone(), beta.device_id, alpha.device_id.clone(), alpha.device_id]);
}

#[test]
fn absent_malformed_and_misbound_records_fail_closed_without_fallback() {
    let alpha = scope("one.example", 100, ALPHA);
    let beta = scope("two.example", 101, BETA);
    let allow = ProvisionedDevices::new([alpha.clone(), beta.clone()]).unwrap();
    let mut store = FakeStore::default();
    store.records.insert(beta.device_id.clone(), (beta.clone(), "fake-sibling"));
    assert_eq!(allow.lookup(&mut store, &alpha).unwrap_err(), IdentityError::MissingRecord);
    for bad in [beta, scope("elsewhere.example", 100, ALPHA)] {
        store.records.insert(alpha.device_id.clone(), (bad, MARKER));
        assert_eq!(allow.lookup(&mut store, &alpha).unwrap_err(), IdentityError::InvalidRecord);
    }
    for (fault, expected) in [
        (StoreError::InvalidRecord, IdentityError::InvalidRecord),
        (StoreError::Unavailable, IdentityError::StoreUnavailable),
    ] {
        store.fault = Some(fault);
        let error = allow.lookup(&mut store, &alpha).unwrap_err();
        assert_eq!(error, expected);
        assert!(!format!("{error:?} {error}").contains(MARKER));
        assert!(std::error::Error::source(&error).is_none());
    }
    assert_eq!(store.requested, vec![alpha.device_id; 5]);
}

#[test]
fn changed_provisioning_does_not_reassign_the_old_record() {
    let old = scope("old.example", 100, ALPHA);
    let new = scope("new.example", 100, ALPHA);
    let allow = ProvisionedDevices::new([new.clone()]).unwrap();
    let mut store = FakeStore::default();
    store.records.insert(old.device_id.clone(), (old.clone(), "old-handle"));
    assert_eq!(
        allow.lookup(&mut store, &old).unwrap_err(),
        IdentityError::OutsideProvisionedScope
    );
    assert!(store.requested.is_empty());
    assert_eq!(
        allow.lookup(&mut store, &new).unwrap_err(),
        IdentityError::InvalidRecord
    );
    store.records.insert(new.device_id.clone(), (new.clone(), "new-handle"));
    assert_eq!(
        allow.lookup(&mut store, &new).unwrap().into_handle_for(&new),
        Ok("new-handle")
    );
}

#[test]
fn backend_handle_is_redacted_before_and_after_scope_validation() {
    let alpha = scope("one.example", 100, ALPHA);
    let allow = ProvisionedDevices::new([alpha.clone()]).unwrap();
    let mut store = FakeStore::default();
    store.records.insert(alpha.device_id.clone(), (alpha.clone(), MARKER));
    let raw = store.load(&alpha.device_id).unwrap().unwrap();
    assert_eq!(format!("{raw:?}"), "SavedCredential([redacted])");
    let checked = allow.lookup(&mut store, &alpha).unwrap();
    assert_eq!(format!("{checked:?}"), "ScopedCredential([redacted])");
}
