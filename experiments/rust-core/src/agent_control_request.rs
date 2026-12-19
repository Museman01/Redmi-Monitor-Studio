//! Pure, fixture-only preparation of ordinary Agent v3 requests.
//! This does not send, authenticate, reserve IDs, or report device state.
//! Neither a matching fixture identity nor a negotiated set grants write access.

use crate::{
    agent_identity::AgentDeviceId,
    source_switch::{Observation, Picker, Planner, RequestId, Selection, Session, SwitchIntent},
    Source,
};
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
    pub source_switch: bool,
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
    SourceBaselineMismatch,
    StaleSourceSelection,
}

fn check_scope(
    selected: &FixtureScope<'_>,
    fixture: &FixtureContext<'_>,
) -> Result<(), PrepareError> {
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
    Ok(())
}

fn check_id(id: i64) -> Result<(), PrepareError> {
    if !(1..i64::MAX).contains(&id) {
        return Err(PrepareError::InvalidRequestId);
    }

    Ok(())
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

    check_scope(selected, fixture)?;
    check_id(id)?;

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

/// Why a source picker action could not produce a fixture ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectSourceError {
    Fixture(PrepareError),
    Picker(Selection),
}

/// One synthetic picker decision bound to the exact fixture scope, planner
/// session, independent baseline sample and planner request. Not cloneable
/// or publicly constructible; it carries no execution authority.
pub struct SelectedFixtureSource<'a> {
    scope: FixtureScope<'a>,
    baseline: Observation,
    intent: SwitchIntent,
}

impl SelectedFixtureSource<'_> {
    /// Correlates the planner's synthetic ACK/readback or expiration only.
    pub fn request_id(&self) -> RequestId {
        self.intent.id
    }
}

fn check_source_scope(
    selected: &FixtureScope<'_>,
    fixture: &FixtureContext<'_>,
) -> Result<(), PrepareError> {
    check_scope(selected, fixture)?;
    if !fixture.operations.source_switch {
        return Err(PrepareError::OperationNotNegotiated);
    }
    Ok(())
}

fn source_baseline(
    selected: &FixtureScope<'_>,
    planner: &Planner,
) -> Result<Observation, PrepareError> {
    let session = Session {
        id: selected.instance.get(),
        generation: selected.generation.get(),
    };
    planner
        .fixture_source_baseline(session, selected.source)
        .ok_or(PrepareError::SourceBaselineMismatch)
}

/// Explicitly select an external target with a scoped, independently observed
/// external input baseline. No unknown/desktop baseline is promoted to a
/// direction. The D07 picker owns model/revision, capability and suppression.
pub fn select_fixture_source<'a>(
    selected: &FixtureScope<'a>,
    fixture: &FixtureContext<'_>,
    planner: &mut Planner,
    picker: Picker,
    target: Source,
) -> Result<SelectedFixtureSource<'a>, SelectSourceError> {
    use SelectSourceError::{Fixture, Picker as PickerError};
    check_source_scope(selected, fixture).map_err(Fixture)?;
    let baseline = source_baseline(selected, planner).map_err(Fixture)?;
    match planner.select(picker, target) {
        Selection::Planned(intent) => Ok(SelectedFixtureSource {
            scope: *selected,
            baseline,
            intent,
        }),
        other => Err(PickerError(other)),
    }
}

/// Prepare exactly one ordinary source.switch JSON line from a still-ready
/// ticket. No I/O, ACK, readback, renderer claim, retry or request ID reservation.
pub fn prepare_fixture_source_request(
    selected: &FixtureScope<'_>,
    fixture: &FixtureContext<'_>,
    planner: &Planner,
    id: i64,
    ticket: SelectedFixtureSource<'_>,
) -> Result<Vec<u8>, PrepareError> {
    check_source_scope(selected, fixture)?;
    check_id(id)?;
    if ticket.scope != *selected {
        return Err(PrepareError::ScopeMismatch);
    }
    if !planner.is_unacknowledged(ticket.intent)
        || source_baseline(selected, planner)? != ticket.baseline
    {
        return Err(PrepareError::StaleSourceSelection);
    }
    let input = ticket.intent.input_value();
    Ok(format!("{{\"t\":\"req\",\"id\":{id},\"cmd\":\"source.switch\",\"p\":{{\"input\":{input}}}}}\n").into_bytes())
}
