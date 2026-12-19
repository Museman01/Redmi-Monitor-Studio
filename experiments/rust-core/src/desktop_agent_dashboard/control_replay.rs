//! An isolated in-memory Agent v3 display. It cannot open a channel, read
//! files, or emit hardware traffic. It responds to separately encoded writes
//! and state/setting reads; ACK data is never a readback.

use super::{
    control::{Ack, Allowed, Control, Outcome, Plan},
    worker::ReadSnapshot,
    ActiveInput,
};
use crate::{
    agent_audio::parse_basic,
    agent_control_request as request,
    agent_identity::AgentDeviceId,
    agent_read::{parse_hello, read_request, reply_with_shape, ReadError},
    agent_trusted_session::{OrdinaryRead, LAST_EXTERNAL_SOURCE_KEY},
    source_switch::{self as switch, Picker, Planner},
    Source,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::num::NonZeroU64;

const DEVICE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const HELLO: &[u8] = br#"{"v":3,"deviceId":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","nonce":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}
"#;
const WRITE_ID: i64 = 7;
const STATE_ID: i64 = 8;
const SETTINGS_ID: i64 = 9;

#[derive(Debug, Copy, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scenario { Apply, Ignore, LoseReadback, Reject }

#[derive(Debug, Serialize)]
pub struct Report {
    pub target: Control,
    pub baseline: super::control::Observed,
    pub outcome: Outcome,
    pub readback: Option<ReadSnapshot>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error { Invalid, Blocked(super::control::Blocked) }

struct Display {
    backlight: u8,
    volume: u8,
    muted: bool,
    input: Source,
}

impl Display {
    fn new() -> Self { Self { backlight: 26, volume: 15, muted: true, input: Source::Dp } }

    fn write(&mut self, wire: &[u8], scenario: Scenario) -> Result<Value, Error> {
        let q: Value = serde_json::from_slice(wire).map_err(|_| Error::Invalid)?;
        if q.get("t").and_then(Value::as_str) != Some("req") || q.get("id").and_then(Value::as_i64) != Some(WRITE_ID) {
            return Err(Error::Invalid);
        }
        let p = &q["p"];
        let reply = match q["cmd"].as_str() {
            Some("backlight.set") => {
                let value = byte(&p["value"], 1, 100)?;
                if matches!(scenario, Scenario::Apply | Scenario::LoseReadback) { self.backlight = value; }
                json!({"backlight":value})
            }
            Some("volume.set") => {
                let value = byte(&p["value"], 0, 60)?;
                let unmute = p["unmute"].as_bool().ok_or(Error::Invalid)?;
                if matches!(scenario, Scenario::Apply | Scenario::LoseReadback) {
                    self.volume = value;
                    if unmute { self.muted = false; }
                }
                json!({"volume":value})
            }
            Some("source.switch") => {
                let source = Source::try_from(byte(&p["input"], 0, u8::MAX)?).map_err(|_| Error::Invalid)?;
                if matches!(scenario, Scenario::Apply | Scenario::LoseReadback) { self.input = source; }
                json!({"input":source as u8})
            }
            _ => return Err(Error::Invalid),
        };
        Ok(json!({"t":"res","id":WRITE_ID,"ok":!matches!(scenario, Scenario::Reject),"b":reply}))
    }

    fn read(&self, id: i64, read: OrdinaryRead) -> Result<Value, Error> {
        let caps = parse_hello(Some(DEVICE), HELLO, true).map_err(|_| Error::Invalid)?;
        let query = read_request(read.into(), id, &caps).map_err(|_| Error::Invalid)?;
        let body = match (query["cmd"].as_str(), &query["p"]) {
            (Some("state"), params) if *params == json!({"desktop":true}) => {
                json!({"backlight":self.backlight,"max":60,"volume":self.volume,"muted":self.muted,"desktopActive":false})
            }
            (Some("setting.getBatch"), params) if *params == json!({"keys":[LAST_EXTERNAL_SOURCE_KEY],"ns":"global"}) => {
                json!({(LAST_EXTERNAL_SOURCE_KEY):(self.input as u8).to_string()})
            }
            _ => return Err(Error::Invalid),
        };
        Ok(json!({"t":"res","id":id,"ok":true,"b":body}))
    }

    fn snapshot(&self, baseline: bool) -> Result<ReadSnapshot, Error> {
        let (state_id, setting_id) = if baseline { (5, 6) } else { (STATE_ID, SETTINGS_ID) };
        let wire = frame(self.read(state_id, OrdinaryRead::State { include_desktop: true })?);
        let (body, true) = reply_with_shape(&wire, state_id).map_err(|_| Error::Invalid)?.ok_or(Error::Invalid)?
            else { return Err(Error::Invalid); };
        let audio = parse_basic(body.get().as_bytes()).map_err(|_| Error::Invalid)?;
        let wire = frame(self.read(setting_id, OrdinaryRead::LastExternalSource)?);
        let (settings, true) = reply_with_shape(&wire, setting_id).map_err(|_| Error::Invalid)?.ok_or(Error::Invalid)?
            else { return Err(Error::Invalid); };
        Ok(ReadSnapshot {
            revision: 1, generation: 1, selected_id: 0, backlight: audio.backlight,
            volume: audio.volume, volume_max: audio.volume_max, muted: audio.muted, signal_hdr: Some(false),
            active_input: super::parse_external_port(settings.get().as_bytes()).map(ActiveInput::from),
            sound_effects: super::worker::SoundEffects::NotRead,
        })
    }
}

fn byte(value: &Value, min: u8, max: u8) -> Result<u8, Error> {
    value.as_u64().and_then(|raw| u8::try_from(raw).ok())
        .filter(|v| (min..=max).contains(v)).ok_or(Error::Invalid)
}

fn frame(value: Value) -> Vec<u8> { format!("{value}\n").into_bytes() }

pub fn run(target: Control, scenario: Scenario) -> Result<Report, Error> {
    let mut display = Display::new();
    let baseline_state = display.snapshot(true)?;
    let plan = Plan::prepare(&baseline_state, target, Allowed { backlight: true, volume: true, input: true })
        .map_err(Error::Blocked)?;
    let id = AgentDeviceId::new(DEVICE).map_err(|_| Error::Invalid)?;
    let scope = request::FixtureScope {
        device_id: &id, edid: "XMI3009", firmware: "1.0.1.33", instance: NonZeroU64::MIN,
        generation: NonZeroU64::MIN, source: display.input, signal_hdr: baseline_state.signal_hdr,
    };
    let fixture = request::FixtureContext {
        use_class: request::UseClass::SyntheticFixture, scope, connected: true, identity_verified: true,
        reported_profile_verified: true, protocol_version: 3, preset_exclusive: false,
        operations: request::NegotiatedOperations { backlight: true, volume: true, source_switch: true, mute: false },
        baseline_muted: plan.unmute(),
    };
    let wire = match target {
        Control::Backlight(value) => request::prepare_fixture_request(&scope, &fixture, WRITE_ID, request::Intent::Backlight(value.into())),
        Control::Volume(value) => request::prepare_fixture_request(&scope, &fixture, WRITE_ID, request::Intent::Volume(value.into())),
        Control::Input(input) => {
            let mut planner = Planner::default();
            let session = switch::Session { id: 1, generation: 1 };
            if !planner.attach(session, switch::Policy { model: switch::Model::Xmi3009, reference_revision_verified: true, read_only: false, source_switch: Some(true) }) {
                return Err(Error::Invalid);
            }
            let Some(ActiveInput::Dp) = baseline_state.active_input else { return Err(Error::Invalid); };
            if !planner.observe(switch::Observation { session, revision: 1, last_source_raw: Some(scope.source as i32), desktop: Some(false) }) {
                return Err(Error::Invalid);
            }
            let ticket = request::select_fixture_source(&scope, &fixture, &mut planner, Picker::Page, input.as_source()).map_err(|_| Error::Invalid)?;
            request::prepare_fixture_source_request(&scope, &fixture, &planner, WRITE_ID, ticket)
        }
    }.map_err(|_| Error::Invalid)?;
    let ack = match reply_with_shape(&frame(display.write(&wire, scenario)?), WRITE_ID) {
        Ok(Some(_)) => Ack::Accepted,
        Err(ReadError::Rejected | ReadError::NotExecuted) => Ack::Rejected,
        _ => Ack::Uncertain,
    };
    let readback = if ack == Ack::Accepted && !matches!(scenario, Scenario::LoseReadback) {
        Some(display.snapshot(false)?)
    } else { None };
    let outcome = plan.reconcile(ack, readback.as_ref());
    Ok(Report { target, baseline: plan.baseline(), outcome, readback })
}
