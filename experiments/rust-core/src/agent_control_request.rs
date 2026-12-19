//! Pure, fixture-only preparation of three ordinary Agent v3 requests.
//! This does not send, authenticate, reserve IDs, or report device state.
//! Neither a matching fixture identity nor a negotiated set grants write access.

use crate::{agent_identity::AgentDeviceId, Source};
use std::num::NonZeroU64;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum UseClass {
    #[default]
    Disabled,
    ReadOnly,
    Live,
    SyntheticFixture,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Backlight(i64),
    Volume(i64),
    Mute(bool),
}

/// An explicit per-operation allowlist supplied by the fixture harness. This
/// is not inferred from a hello, the monitor model, or read capabilities.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NegotiatedOperations {
    pub backlight: bool,
    pub volume: bool,
    pub mute: bool,
}

/// Caller-owned synthetic selection. Instance and generation have no wire
/// meaning and must both match the supplied fixture context.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FixtureScope<'a> {
    pub device_id: &'a AgentDeviceId,
    pub edid: &'a str,
    pub firmware: &'a str,
    pub instance: NonZeroU64,
    pub generation: NonZeroU64,
    pub source: Source,
    pub signal_hdr: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FixtureContext<'a> {
    pub use_class: UseClass,
    pub scope: FixtureScope<'a>,
    pub connected: bool,
    pub identity_verified: bool,
    pub reported_profile_verified: bool,
    pub protocol_version: u8,
    pub operations: NegotiatedOperations,
    pub preset_exclusive: bool,
    /// Fixture's pre-edit mute sample. No default or optimistic inference.
    pub baseline_muted: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrepareError {
    NonFixtureUse,
    ScopeMismatch,
    IneligibleFixture,
    UnsupportedProtocol,
    Exclusive,
    OperationNotNegotiated,
    UnknownSignal,
    InvalidRequestId,
    InvalidValue,
    MissingMuteBaseline,
}

/// Prepare one bounded newline-terminated JSON request from supplied synthetic
/// facts. The caller owns freshness, ID assignment and any session policy;
/// none are asserted by the resulting bytes. No identity fields enter the frame.
pub fn prepare_fixture_request(
    selected: &FixtureScope<'_>,
    fixture: &FixtureContext<'_>,
    id: i64,
    intent: Intent,
) -> Result<Vec<u8>, PrepareError> {
    use PrepareError::*;

    if fixture.use_class != UseClass::SyntheticFixture {
        return Err(NonFixtureUse);
    }
    if *selected != fixture.scope {
        return Err(ScopeMismatch);
    }
    if !fixture.connected
        || !fixture.identity_verified
        || !fixture.reported_profile_verified
        || selected.edid != "XMI3009"
        || selected.firmware != "1.0.1.33"
    {
        return Err(IneligibleFixture);
    }
    if fixture.protocol_version != 3 {
        return Err(UnsupportedProtocol);
    }
    if fixture.preset_exclusive {
        return Err(Exclusive);
    }
    if !(1..i64::MAX).contains(&id) {
        return Err(InvalidRequestId);
    }

    // Only canonical integer and bool Display values are interpolated, never
    // caller-provided strings. Longest frame is volume.set at a 19-digit ID.
    let wire = match intent {
        Intent::Backlight(value) => {
            if !fixture.operations.backlight {
                return Err(OperationNotNegotiated);
            }
            if selected.signal_hdr.is_none() {
                return Err(UnknownSignal);
            }
            if !(1..=100).contains(&value) {
                return Err(InvalidValue);
            }
            format!("{{\"t\":\"req\",\"id\":{id},\"cmd\":\"backlight.set\",\"p\":{{\"value\":{value}}}}}\n")
        }
        Intent::Volume(value) => {
            if !fixture.operations.volume {
                return Err(OperationNotNegotiated);
            }
            if !(0..=100).contains(&value) {
                return Err(InvalidValue);
            }
            let unmute = fixture.baseline_muted.ok_or(MissingMuteBaseline)?;
            format!("{{\"t\":\"req\",\"id\":{id},\"cmd\":\"volume.set\",\"p\":{{\"value\":{value},\"unmute\":{unmute}}}}}\n")
        }
        Intent::Mute(muted) => {
            if !fixture.operations.mute {
                return Err(OperationNotNegotiated);
            }
            format!("{{\"t\":\"req\",\"id\":{id},\"cmd\":\"volume.mute\",\"p\":{{\"muted\":{muted}}}}}\n")
        }
    };

    Ok(wire.into_bytes())
}
