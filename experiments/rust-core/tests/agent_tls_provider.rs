#![cfg(feature = "agent-verified-tls")]
use redmi_wire_core::{
    agent_client_proof::ClientToken,
    agent_deadline_channel::ExactDeadlineClock,
    agent_identity::{AgentDeviceId, DeviceScope, Endpoint, KnownDeviceStore, ProvisionedDevices, SavedCredential, StoreError},
    agent_provider::{tls::Connector, AgentProvider, ScopedClientCredential},
    agent_trusted_session::{OrdinaryRead, ProviderError, SessionError},
};
use rustls::{
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer},
    ServerConfig, ServerConnection, StreamOwned,
};
use std::{io::{BufRead, BufReader, Write}, net::TcpListener, sync::{atomic::{AtomicUsize,Ordering},Arc}, thread, time::Duration};

const ID: &str = "0123456789abcdef0123456789abcdef";
const ROOT: &[u8] = include_bytes!("fixtures/agent-tls/root.der");
const LEAF: &[u8] = include_bytes!("fixtures/agent-tls/leaf.der");
const KEY: &[u8] = include_bytes!("fixtures/agent-tls/fixture-key.der");

struct Handle(DeviceScope, Arc<AtomicUsize>);
impl ScopedClientCredential for Handle {
    fn release(self, selected: &DeviceScope, generation: u64) -> Result<ClientToken, ProviderError> {
        assert_eq!(&self.0, selected);
        self.1.fetch_add(1, Ordering::SeqCst);
        Ok(ClientToken::from_owned_bytes(self.0, generation, [7;32]))
    }
}
struct Store(DeviceScope, Arc<AtomicUsize>);
impl KnownDeviceStore for Store {
    type Handle = Handle;
    fn load(&mut self, id: &AgentDeviceId) -> Result<Option<SavedCredential<Handle>>, StoreError> {
        assert_eq!(&self.0.device_id, id);
        Ok(Some(SavedCredential::from_store(self.0.clone(), Handle(self.0.clone(), self.1.clone()))))
    }
}

#[test]
fn localhost_tls_checks_the_provisioned_name_before_accepting_agent_credentials() {
    for name in ["agent-bridge.invalid", "unrelated.invalid"] {
        let approved = name == "agent-bridge.invalid";
        let root = ROOT.to_vec();
        let scope = DeviceScope { endpoint: Endpoint::new("monitor.invalid", 9911).unwrap(), device_id: AgentDeviceId::new(ID).unwrap() };
        let accepted = TcpListener::bind(("127.0.0.1",0)).unwrap();
        let addr = accepted.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (tcp, _) = accepted.accept().unwrap();
            tcp.set_write_timeout(Some(Duration::from_secs(3))).unwrap();
            tcp.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let config = ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions().unwrap().with_no_client_auth()
                .with_single_cert(vec![CertificateDer::from(LEAF.to_vec())],
                    PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(KEY.to_vec()))).unwrap();
            let tls = StreamOwned::new(ServerConnection::new(Arc::new(config)).unwrap(), tcp);
            let mut peer = BufReader::new(tls);
            if !approved {
                assert!(peer.get_mut().write_all(b"rejected-behind-tls\n").is_err());
                return;
            }
            writeln!(peer.get_mut(), "{}",serde_json::json!({"v":3,"deviceId":ID,"nonce":"ab".repeat(32)})).unwrap();
            peer.get_mut().flush().unwrap();
            let mut line = String::new();
            peer.read_line(&mut line).unwrap();
            let auth: serde_json::Value = serde_json::from_str(&line).unwrap();
            assert_eq!(auth["t"], "auth");
            writeln!(peer.get_mut(), "{{\"ok\":true}}").unwrap();
            peer.get_mut().flush().unwrap();
            line.clear();
            peer.read_line(&mut line).unwrap();
            assert_eq!(serde_json::from_str::<serde_json::Value>(&line).unwrap()["cmd"],"state");
            writeln!(peer.get_mut(), "{{\"t\":\"res\",\"id\":1,\"ok\":true,\"b\":{{\"volume\":41}}}}").unwrap();
            peer.get_mut().flush().unwrap();
        });
        let released=Arc::new(AtomicUsize::new(0));
        let clock=ExactDeadlineClock::monotonic();
        let connector=Connector::new(scope.clone(),addr,name.to_string(),root).unwrap();
        let mut provider=AgentProvider::new(connector,clock.clone());
        let mut bridge=clock.bridge().unwrap();
        let registry=ProvisionedDevices::new([scope.clone()]).unwrap();
        bridge.select(1,Some(scope.clone())).unwrap();
        let status=bridge.establish(1,&registry,&mut Store(scope,released.clone()),&mut provider);
        if approved {
            status.unwrap();
            assert_eq!(bridge.read(1,OrdinaryRead::State {include_desktop:false}).unwrap().body().get(),r#"{"volume":41}"#);
            assert_eq!(released.load(Ordering::SeqCst),1);
        } else {
            assert_eq!(status, Err(SessionError::Provider(ProviderError::AuthenticationFailed)));
            assert_eq!(released.load(Ordering::SeqCst),0);
        }
        server.join().unwrap();
    }
}

#[test]
fn deployment_admits_only_a_bounded_non_secret_versioned_record() {
    use redmi_wire_core::agent_provider::deployment::Deployment;
    let valid = serde_json::json!({
        "version":1,"agentHost":"monitor.invalid","agentPort":9911,"deviceId":ID,
        "socket":"127.0.0.1:9911","tlsName":"agent-bridge.invalid",
        "privateCaDerHex":ROOT.iter().map(|b|format!("{b:02x}")).collect::<String>()
    });
    let selected = Deployment::parse(&serde_json::to_vec(&valid).unwrap()).unwrap();
    assert_eq!(selected.scope.device_id.as_str(),ID);
    assert_eq!(selected.private_ca_der,ROOT);
    for (key,value) in [
        ("version",serde_json::json!(2)), ("socket",serde_json::json!("host.invalid:9911")),
        ("tlsName",serde_json::json!("127.0.0.1")), ("privateCaDerHex",serde_json::json!("303")),
        ("token",serde_json::json!("not permitted")),
    ] {
        let mut candidate=valid.clone();
        candidate[key]=value;
        assert!(Deployment::parse(&serde_json::to_vec(&candidate).unwrap()).is_err());
    }
    let with_duplicate=serde_json::to_string(&valid).unwrap().replacen('{',"{\"version\":1,",1);
    assert!(Deployment::parse(with_duplicate.as_bytes()).is_err());
}
