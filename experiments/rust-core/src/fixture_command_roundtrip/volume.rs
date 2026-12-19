//! Closed volume drill. Request bytes are never dispatched. The scripted
//! v3 ACK and state reply are independent from the UI's explicit request.
use super::{DrillError, Outcome, Report, Scenario};
use crate::{
    agent_audio::parse_basic,
    agent_control_request as request,
    agent_identity::AgentDeviceId,
    agent_read::{parse_hello, read_request, reply_with_shape, Read, ReadError},
    offline_control::{Ack, ContextKey, Coordinator, Intent, Progress, Start, Surface},
    Source,
};
use serde_json::json;
use std::num::NonZeroU64;

const REQUEST_ID: i64 = 7;
const STATE_ID: i64 = 8;
const TARGET_VOLUME: u8 = 48;
const BASELINE: &[u8] = br#"{"t":"res","id":6,"ok":true,"b":{"volume":26,"max":100,"muted":true}}
"#;
// An ACK deliberately echoes the requested value; never feed this into readback.
const ACCEPTED: &[u8] = br#"{"t":"res","id":7,"ok":true,"b":{"volume":48,"max":100,"muted":false}}
"#;
const MATCHING: &[u8] = br#"{"t":"res","id":8,"ok":true,"b":{"volume":48,"max":100,"muted":false}}
"#;
const MISMATCHED: &[u8] = br#"{"t":"res","id":8,"ok":true,"b":{"volume":39,"max":100,"muted":false}}
"#;
const UNCHANGED: &[u8] = br#"{"t":"res","id":8,"ok":true,"b":{"volume":26,"max":100,"muted":true}}
"#;
const FOREIGN: &[u8] = br#"{"t":"res","id":9,"ok":true,"b":{"volume":48,"max":100,"muted":false}}
"#;
const WRONG_ACK: &[u8] = br#"{"t":"res","id":9,"ok":true,"b":{"volume":48}}
"#;
const REJECTED: &[u8] = br#"{"t":"res","id":7,"ok":false,"b":{}}
"#;

const DEVICE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const HELLO: &[u8] = br#"{"v":3,"deviceId":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","nonce":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}
"#;

fn parse_state(wire: &[u8], id: i64) -> Option<(u8, Option<bool>)> {
    let caps = parse_hello(Some(DEVICE), HELLO, true).ok()?;
    let read = read_request(Read::State { include_desktop: false }, id, &caps).ok()?;
    if read != json!({"t":"req","id":id,"cmd":"state","p":{}}) { return None; }
    let (body, object) = reply_with_shape(wire, id).ok()??;
    if !object { return None; }
    let state = parse_basic(body.get().as_bytes()).ok()?;
    // The drill uses native steps with a fixed 100-step fixture. This is not
    // a normalization rule for models with another maximum.
    (state.volume_max == Some(100)).then_some((state.volume?, state.muted))
}

pub fn run(scenario: Scenario) -> Result<Report, DrillError> {
    let (ack_wire, state_wire) = match scenario {
        Scenario::Confirmed => (ACCEPTED, Some(MATCHING)),
        Scenario::AckOnly => (ACCEPTED, None),
        Scenario::MismatchedValue => (ACCEPTED, Some(MISMATCHED)),
        Scenario::UnchangedReadback => (ACCEPTED, Some(UNCHANGED)),
        Scenario::ForeignReadback => (ACCEPTED, Some(FOREIGN)),
        Scenario::WrongAckId => (WRONG_ACK, None),
        Scenario::RejectedAck => (REJECTED, None),
        _ => return Err(DrillError::InvalidBuiltIn),
    };
    let (baseline, baseline_muted) = parse_state(BASELINE, 6).ok_or(DrillError::InvalidBuiltIn)?;
    let mut reducer = Coordinator::new(ContextKey { target: 1, context: 1 });
    let scope = reducer.scope();
    reducer.synthesize(&scope, Intent::Volume(baseline), true)?;
    reducer.enqueue(&scope, Surface::Audio, Intent::Volume(TARGET_VOLUME))?;
    let Start::Attempt { intent: Intent::Volume(value), receipt, .. } = reducer.start_next(&scope)?
    else { return Err(DrillError::InvalidBuiltIn); };
    let device_id = AgentDeviceId::new(DEVICE)
        .map_err(|_| DrillError::InvalidBuiltIn)?;
    let selected = request::FixtureScope {
        device_id: &device_id, edid: "XMI3009", firmware: "1.0.1.33",
        instance: NonZeroU64::MIN, generation: NonZeroU64::MIN,
        source: Source::Dp, signal_hdr: Some(false),
    };
    let context = request::FixtureContext {
        use_class: request::UseClass::SyntheticFixture, scope: selected, connected: true,
        identity_verified: true, reported_profile_verified: true, protocol_version: 3,
        operations: request::NegotiatedOperations { volume: true, ..Default::default() },
        preset_exclusive: false, baseline_muted,
    };
    let prepared = request::prepare_fixture_request(
        &selected, &context, REQUEST_ID, request::Intent::Volume(i64::from(value)),
    ).map_err(|_| DrillError::InvalidBuiltIn)?;

    let mut observed_after_ack = None;
    let outcome = match reply_with_shape(ack_wire, REQUEST_ID) {
        Ok(None) => Outcome::WrongAckId,
        Err(ReadError::Rejected | ReadError::NotExecuted) =>
            Outcome::Ack(reducer.acknowledge(&receipt, Ack::Rejected)),
        Err(_) => return Err(DrillError::InvalidBuiltIn),
        Ok(Some(_)) => {
            let pending = reducer.acknowledge(&receipt, Ack::Accepted);
            if pending != Progress::AwaitingObservation { return Err(DrillError::InvalidBuiltIn); }
            observed_after_ack = reducer.view().volume.observed;
            if let Some(wire) = state_wire {
                let read = parse_state(wire, STATE_ID).map(|(volume, _)| volume);
                // A missing/malformed/wrong-ID reply is not a reading, even
                // when it happens to contain the expected number.
                reducer.synthesize(&scope, Intent::Volume(read.unwrap_or(0)), read.is_some())?;
                let sample = reducer.capture(&scope)?;
                Outcome::Readback(reducer.reconcile(&receipt, sample))
            } else {
                Outcome::Ack(pending)
            }
        }
    };
    Ok(Report { prepared: Some(prepared), baseline, requested: value, observed_after_ack,
        final_observed: reducer.view().volume.observed, outcome })
}
