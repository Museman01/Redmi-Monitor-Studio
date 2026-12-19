//! Owner-side control authorization. The renderer, provisioned catalog,
//! peer hello and fixtures cannot create an installed write policy.

use super::control::Control;
use crate::agent_identity::DeviceScope;
use std::time::Duration;

/// A backend-owned check, re-evaluated immediately before a write.
/// An implementation must apply locally granted exact target, model, firmware,
/// operation, revocation and lifetime policy. Transport support is separate.
pub trait ControlAuthority {
    fn permits(&mut self, request: &Dispatch<'_>) -> bool;
}

/// Complete selection and intended operation for the backend policy. This
/// view is not a receipt; the session binds it before querying authority.
pub struct Dispatch<'a> {
    pub(crate) scope: &'a DeviceScope,
    pub(crate) generation: u64,
    pub(crate) control: Control,
}

impl Dispatch<'_> {
    pub fn scope(&self) -> &DeviceScope { self.scope }
    pub fn generation(&self) -> u64 { self.generation }
    pub fn control(&self) -> Control { self.control }
}

/// Backend-supplied wait for the documented input switch settle interval.
/// The implementation must use the same deadline domain and must not
/// reconnect, retry, or perform device I/O. Use no wait for brightness/volume.
pub trait SourceSettle {
    fn wait_for_source(&mut self, minimum: Duration, deadline_ms: u64) -> bool;
}
