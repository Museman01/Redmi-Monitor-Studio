//! Desktop port for an installed, independently trusted provider. The default
//! app has none; the renderer cannot install one or supply endpoint trust.
use redmi_wire_core::{
    agent_deadline_channel::{ExactDeadlineChannel, ExactDeadlineClock, ExactDeadlineDriver},
    agent_identity::{DeviceScope, ScopedCredentialSource},
    agent_trusted_session::AuthenticatedProvider,
    desktop_agent_dashboard::{
        owner::{SelectionOwner, Status},
        with_exact_clock,
        worker::{thread::Mailbox, PictureSnapshot, ReadSnapshot, Worker},
    },
};
use std::io;

#[derive(Clone, Default)]
pub struct AgentWorker(Option<Mailbox>);

impl AgentWorker {
    /// Backend composition only, with the same selection owner used by IPC.
    /// App startup may call this after loading independently trusted policy and
    /// installing a provider. Caller-supplied catalog is routing, not proof.
    /// Neither constructing the worker nor publishing the scope connects.
    #[allow(dead_code)]
    pub fn install<D, S, P, F>(
        owner: &SelectionOwner, revision: u64, scope: DeviceScope, factory: F,
    ) -> io::Result<Self>
    where
        D: ExactDeadlineDriver + 'static,
        S: ScopedCredentialSource + 'static,
        P: AuthenticatedProvider<S::Handle, Channel = ExactDeadlineChannel<D>> + 'static,
        F: FnOnce(ExactDeadlineClock, DeviceScope) -> io::Result<(S, P)> + Send + 'static,
    {
        let approved = scope.clone();
        let mailbox = Mailbox::spawn(owner.clone(), move || {
            let clock = ExactDeadlineClock::monotonic();
            let dashboard = with_exact_clock::<D>(&clock).map_err(|_| io::Error::other("Agent clock unavailable"))?;
            let (store, provider) = factory(clock, approved)?;
            Ok(Worker::with_scoped_source(dashboard, store, provider))
        })?;
        owner.replace_catalog(revision, Some(vec![scope])).map_err(|_| io::Error::other("Agent catalog rejected"))?;
        Ok(Self(Some(mailbox)))
    }

    /// Compose native Credential Manager storage with the existing Agent
    /// client handshake. No default connector is installed; the trusted
    /// platform owner must supply a same-stream peer-verifying connector.
    #[cfg(windows)]
    #[allow(dead_code)]
    pub fn install_native<C, F>(
        owner: &SelectionOwner, revision: u64, scope: DeviceScope, connector: F,
    ) -> io::Result<Self>
    where C: redmi_wire_core::agent_provider::VerifiedConnector + 'static,
        C::Driver: 'static,
        F: FnOnce() -> io::Result<C> + Send + 'static,
    {
        use redmi_wire_core::{
            agent_provider::AgentProvider,
            windows_agent_credential_source::bind_windows_credential_manager,
        };
        Self::install(owner, revision, scope, move |clock, exact_scope| {
            Ok((bind_windows_credential_manager(exact_scope), AgentProvider::new(connector()?, clock)))
        })
    }

    /// Install an explicitly owner-provisioned TLS endpoint or dedicated
    /// relay. No config is read by the default app, and the UI cannot alter
    /// the route, DNS identity or private trust anchor.
    #[cfg(windows)]
    #[allow(dead_code)]
    pub fn install_tls(
        owner: &SelectionOwner, revision: u64, scope: DeviceScope, route: std::net::SocketAddr,
        name: String, private_ca_der: Vec<u8>,
    ) -> io::Result<Self> {
        let authorized_scope = scope.clone();
        Self::install_native(owner, revision, scope, move || {
            redmi_wire_core::agent_provider::tls::Connector::new(authorized_scope, route, name, private_ca_der)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "Agent TLS provisioning rejected"))
        })
    }

    fn mailbox(&self) -> Result<&Mailbox, String> {
        self.0.as_ref().ok_or_else(|| "没有配置可信的 Agent 服务".into())
    }

    pub fn connect(&self, revision: u64, generation: u64) -> Result<Status, String> {
        self.mailbox()?.connect(revision, generation).map_err(|_| "Agent 连接未建立或选择已失效".into())
    }

    pub fn read(&self, revision: u64, generation: u64) -> Result<ReadSnapshot, String> {
        self.mailbox()?.read(revision, generation).map_err(|_| "Agent 状态未取得或选择已失效".into())
    }

    pub fn read_picture(&self, revision: u64, generation: u64) -> Result<PictureSnapshot, String> {
        self.mailbox()?.read_picture(revision, generation).map_err(|_| "Agent 图像设置未取得或选择已失效".into())
    }

    pub fn notify_retire(&self) {
        if let Some(mailbox) = self.0.as_ref() { mailbox.notify_retire(); }
    }
}
