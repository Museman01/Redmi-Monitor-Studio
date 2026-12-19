//! Desktop port for an installed, independently trusted provider. The default
//! app has none; the renderer cannot install one or supply endpoint trust.
use redmi_wire_core::desktop_agent_dashboard::{
    owner::{SelectionOwner, Status},
    worker::{ReadSnapshot, ReadWorker},
};
use std::sync::{Arc, Mutex};

type Installed = Box<dyn ReadWorker + Send>;
#[derive(Clone, Default)]
pub struct AgentWorker(Arc<Mutex<Option<Installed>>>);

impl AgentWorker {
    /// Backend composition only. Not IPC and never called from startup in
    /// the default build. Install the worker before publishing its catalog.
    #[allow(dead_code)]
    pub fn with_provider(worker: Installed) -> Self {
        Self(Arc::new(Mutex::new(Some(worker))))
    }

    fn call<T>(&self, action: impl FnOnce(&mut dyn ReadWorker) -> Result<T, String>) -> Result<T, String> {
        let mut slot = self.0.lock().map_err(|_| "Agent 服务不可用")?;
        action(slot.as_deref_mut().ok_or("没有配置可信的 Agent 服务")?)
    }

    pub fn connect(&self, owner: &SelectionOwner, revision: u64, generation: u64) -> Result<Status, String> {
        self.call(|worker| worker.connect(owner, revision, generation).map_err(|_| "Agent 连接未建立或选择已失效".into()))
    }

    pub fn read(&self, owner: &SelectionOwner, revision: u64, generation: u64) -> Result<ReadSnapshot, String> {
        self.call(|worker| worker.read(owner, revision, generation).map_err(|_| "Agent 状态未取得或选择已失效".into()))
    }

    pub fn retire_if_obsolete(&self, owner: &SelectionOwner) {
        if let Ok(mut slot) = self.0.lock() {
            if let Some(worker) = slot.as_deref_mut() { worker.retire_if_obsolete(owner); }
        }
    }
}
