//! Closed, opt-in preparation/ACK/readback drill. It cannot dispatch anything.
//! Synthetic identities, capabilities and observations are not device evidence.

use crate::{
    agent_control_request::{self as request, PrepareError},
    agent_identity::AgentDeviceId,
    offline_control::{Ack, ContextKey, Coordinator, GateError, Intent, Progress, Start, Surface},
    Source,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scenario {
    Confirmed,
    AckOnly,
    UnchangedReadback,
    MismatchedValue,
    WrongAckId,
    RejectedAck,
    PreAckReadback,
    ForeignReadback,
    StaleGeneration,
    WrongRequestScope,
    UnknownCapability,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    PreparationBlocked(PrepareError),
    WrongAckId,
    Ack(Progress),
    Readback(Progress),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Report {
    /// Prepared bytes for inspection only. They are never sent or evaluated as code.
    pub prepared: Option<Vec<u8>>,
    pub baseline: u8,
    pub requested: u8,
    /// Only recorded after a correlated accepted ACK, before any readback.
    pub observed_after_ack: Option<u8>,
    /// The D11 projection, not a claim about a real device.
    pub final_observed: Option<u8>,
    pub outcome: Outcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrillError {
    Gate(GateError),
    InvalidBuiltIn,
}

impl From<GateError> for DrillError {
    fn from(error: GateError) -> Self {
        Self::Gate(error)
    }
}

const KEY: ContextKey = ContextKey { target: 1, context: 1 };
const REQUEST_ID: i64 = 7;
const BASELINE: u8 = 26;
const REQUESTED: u8 = 48;

// Deliberately scripted separately from the intent and prepared bytes. Nothing
// reads a requested value or ACK and assigns it to a fixture field.
const MATCHING_READBACK: u8 = 48;
const MISMATCHED_READBACK: u8 = 39;

pub fn run(scenario: Scenario) -> Result<Report, DrillError> {
    let mut reducer = Coordinator::new(KEY);
    let scope = reducer.scope();
    reducer.synthesize(&scope, Intent::Backlight(BASELINE), true)?;
    reducer.enqueue(&scope, Surface::Picture, Intent::Backlight(REQUESTED))?;
    let Start::Attempt { intent: Intent::Backlight(value), receipt, .. } =
        reducer.start_next(&scope)?
    else {
        return Err(DrillError::InvalidBuiltIn);
    };

    let id = AgentDeviceId::new("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
        .map_err(|_| DrillError::InvalidBuiltIn)?;
    let selected = request::FixtureScope {
        device_id: &id,
        edid: "XMI3009",
        firmware: "1.0.1.33",
        instance: std::num::NonZeroU64::MIN,
        generation: std::num::NonZeroU64::MIN,
        source: Source::Dp,
        signal_hdr: Some(false),
    };
    let fixture_generation = if scenario == Scenario::WrongRequestScope { 2 } else { 1 };
    let supplied_backlight = if scenario == Scenario::UnknownCapability { None } else { Some(true) };
    let context = request::FixtureContext {
        use_class: request::UseClass::SyntheticFixture,
        scope: request::FixtureScope {
            generation: fixture_generation.try_into().map_err(|_| DrillError::InvalidBuiltIn)?,
            ..selected
        },
        connected: true,
        identity_verified: true,
        reported_profile_verified: true,
        protocol_version: 3,
        operations: request::NegotiatedOperations {
            backlight: supplied_backlight == Some(true),
            ..Default::default()
        },
        preset_exclusive: false,
        baseline_muted: None,
    };

    let mut report = Report {
        prepared: None,
        baseline: BASELINE,
        requested: value,
        observed_after_ack: None,
        final_observed: None,
        outcome: Outcome::WrongAckId,
    };
    let prepared = request::prepare_fixture_request(
        &selected, &context, REQUEST_ID, request::Intent::Backlight(i64::from(value)),
    );
    report.outcome = match prepared {
        Err(error) => {
            // No ACK can be processed if preparation failed.
            reducer.cancel(&receipt);
            Outcome::PreparationBlocked(error)
        }
        Ok(bytes) => {
            report.prepared = Some(bytes);
            let (ack_id, ack) = match scenario {
                Scenario::WrongAckId => (8, Ack::Accepted),
                Scenario::RejectedAck => (7, Ack::Rejected),
                _ => (7, Ack::Accepted),
            };
            if ack_id != REQUEST_ID {
                Outcome::WrongAckId
            } else {
                let pre_ack = if scenario == Scenario::PreAckReadback {
                    reducer.synthesize(&scope, Intent::Backlight(MATCHING_READBACK), true)?;
                    Some(reducer.capture(&scope)?)
                } else {
                    None
                };
                let ack_progress = reducer.acknowledge(&receipt, ack);
                if ack_progress != Progress::AwaitingObservation {
                    Outcome::Ack(ack_progress)
                } else {
                    report.observed_after_ack = reducer.view().backlight.observed;
                    match scenario {
                        Scenario::AckOnly => Outcome::Ack(ack_progress),
                        _ => {
                            let sample = match scenario {
                                Scenario::PreAckReadback => pre_ack.ok_or(DrillError::InvalidBuiltIn)?,
                                Scenario::ForeignReadback => {
                                    let mut foreign = Coordinator::new(KEY);
                                    let foreign_scope = foreign.scope();
                                    foreign.synthesize(&foreign_scope, Intent::Backlight(MATCHING_READBACK), true)?;
                                    foreign.capture(&foreign_scope)?
                                }
                                Scenario::StaleGeneration => {
                                    reducer.synthesize(&scope, Intent::Backlight(MATCHING_READBACK), true)?;
                                    let old_sample = reducer.capture(&scope)?;
                                    reducer.reset(KEY);
                                    old_sample
                                }
                                Scenario::UnchangedReadback => reducer.capture(&scope)?,
                                Scenario::Confirmed | Scenario::MismatchedValue => {
                                    let value = if scenario == Scenario::Confirmed {
                                        MATCHING_READBACK
                                    } else {
                                        MISMATCHED_READBACK
                                    };
                                    reducer.synthesize(&scope, Intent::Backlight(value), true)?;
                                    reducer.capture(&scope)?
                                }
                                _ => return Err(DrillError::InvalidBuiltIn),
                            };
                            Outcome::Readback(reducer.reconcile(&receipt, sample))
                        }
                    }
                }
            }
        }
    };
    report.final_observed = reducer.view().backlight.observed;
    Ok(report)
}

pub mod volume;
