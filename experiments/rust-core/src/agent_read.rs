//! Offline Agent v3 wire envelopes (upstream app v1.0.6,
//! 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d, copyright (c) 2026 silenceLee,
//! MIT; see third_party/gprocopilot/LICENSE).
//! Pinned Python 46e01939865c12c9ce733152e87494bf2f5403b5 supplies strict
//! type, duplicate-key, capability defaults and rejection behavior. Swift
//! AgentClient, AgentTransport and MonitorSession cross-check the ordinary
//! v3 hello, 1 MiB line limit, request and response shapes. Swift scheduler,
//! event delivery, peer error text, and platform JSON coercions are not ported.
//! A scripted exchange only: no endpoint, authentication, credentials, or I/O.
//! "Bound" here means matched to a synthetic fixture, never an authenticated connection.

use crate::response::strict_json;
use serde_json::{json, value::RawValue, Value};
use std::collections::{BTreeMap, VecDeque};

pub(crate) const MAX_LINE: usize = 1024 * 1024;
const MAX_ID: i64 = i64::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadError {
    Malformed,
    Unpaired,
    WrongVersionOrDevice,
    Unsupported,
    Exhausted,
    Closed,
    Rejected,
    NotExecuted,
    NoMatchingReply,
    FixtureMismatch,
}

type RawObject<'a> = BTreeMap<String, &'a RawValue>;

fn object(raw: &RawValue) -> Option<RawObject<'_>> {
    raw.get().starts_with('{').then(|| serde_json::from_str(raw.get()).ok()).flatten()
}

fn line(wire: &[u8]) -> Result<RawObject<'_>, ReadError> {
    let wire = wire.strip_suffix(b"\n").ok_or(ReadError::Malformed)?;
    let wire = wire.strip_suffix(b"\r").unwrap_or(wire);
    if wire.len() > MAX_LINE || wire.contains(&b'\n') {
        return Err(ReadError::Malformed);
    }
    let raw: &RawValue = serde_json::from_slice(wire).map_err(|_| ReadError::Malformed)?;
    // Recursively reject duplicate decoded keys without coercing opaque reply numbers.
    strict_json(&normalize_numbers_for_validation(raw.get().as_bytes()))
        .map_err(|_| ReadError::Malformed)?;
    object(raw).ok_or(ReadError::Malformed)
}

fn string(value: Option<&&RawValue>) -> Option<String> {
    serde_json::from_str(value?.get()).ok()
}

fn hex_width(value: Option<&&RawValue>, n: usize) -> Option<String> {
    string(value).filter(|s| {
        s.len() == n && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

fn integer(value: Option<&&RawValue>) -> Option<i64> {
    let token = value?.get();
    if token.starts_with('+') { return None; }
    token.parse().ok()
}

fn empty_body() -> Box<RawValue> {
    RawValue::from_string("{}".into()).expect("literal object is valid JSON")
}

/// Only call for already lexically validated JSON. Number length/value is
/// immaterial to shape and duplicate checks; strings must remain unchanged.
fn normalize_numbers_for_validation(bytes: &[u8]) -> Vec<u8> {
    let mut normalized = Vec::with_capacity(bytes.len());
    let mut pos = 0;
    while pos < bytes.len() {
        let start = pos;
        match bytes[pos] {
            b'"' => {
                pos += 1;
                while pos < bytes.len() {
                    match bytes[pos] {
                        b'\\' => pos += 2,
                        b'"' => {
                            pos += 1;
                            break;
                        }
                        _ => pos += 1,
                    }
                }
                normalized.extend_from_slice(&bytes[start..pos]);
            }
            b'-' | b'0'..=b'9' => {
                pos += 1;
                while pos < bytes.len()
                    && matches!(bytes[pos], b'0'..=b'9' | b'e' | b'E' | b'.' | b'+' | b'-')
                {
                    pos += 1;
                }
                normalized.push(b'0');
            }
            byte => {
                normalized.push(byte);
                pos += 1;
            }
        }
    }
    normalized
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Namespace {
    Global,
    System,
}

impl Namespace {
    fn wire(self) -> &'static str {
        match self { Self::Global => "global", Self::System => "system" }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Read<'a> {
    Ping,
    State { include_desktop: bool },
    SubscribeState,
    Setting { key: &'a str, namespace: Namespace },
    Settings { keys: &'a [&'a str], namespace: Namespace },
    JniSettings { keys: &'a [&'a str] },
    VideoInfo,
    SoundEffect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    StateEvents,
    SystemSettings,
    SourceSwitch,
    JniExec,
    VideoSignal,
    SoundEffect,
    ColorfulLed,
}

impl Capability {
    fn wire(self) -> (&'static str, bool) {
        match self {
            Self::StateEvents => ("stateEvents", true),
            Self::SystemSettings => ("systemSettings", false),
            Self::SourceSwitch => ("sourceSwitch", false),
            Self::JniExec => ("jniExec", true),
            Self::VideoSignal => ("videoSignal", false),
            Self::SoundEffect => ("soundEffect", false),
            Self::ColorfulLed => ("colorfulLed", true),
        }
    }
}

impl Read<'_> {
    fn parts(&self) -> (&'static str, Value, Option<Capability>) {
        use Capability as C;
        use Namespace::System;
        match self {
            Self::Ping => ("ping", json!({}), None),
            Self::State { include_desktop: true } => ("state", json!({"desktop":true}), None),
            Self::State { include_desktop: false } => ("state", json!({}), None),
            Self::SubscribeState => ("subscribe", json!({"keys":["volume","backlight"]}), Some(C::StateEvents)),
            Self::Setting {key, namespace} => ("setting.get", json!({"key":key,"ns":namespace.wire()}),
                (*namespace == System).then_some(C::SystemSettings)),
            Self::Settings {keys, namespace} => ("setting.getBatch", json!({"keys":keys,"ns":namespace.wire()}),
                (*namespace == System).then_some(C::SystemSettings)),
            Self::JniSettings {keys} => ("jni.batchGet", json!({"keys":keys}), Some(C::JniExec)),
            Self::VideoInfo => ("video.info", json!({}), Some(C::VideoSignal)),
            Self::SoundEffect => ("soundEffectGet", json!({}), Some(C::SoundEffect)),
        }
    }
}

/// Shared envelope validation, not proof that a peer is authenticated.
pub(crate) struct HelloCaps(Option<BTreeMap<String, bool>>);

impl HelloCaps {
    pub(crate) fn supports(&self, cap: Capability) -> bool {
        let Some(caps) = &self.0 else { return true; };
        let (name, default) = cap.wire();
        caps.get(name).copied().unwrap_or(default)
    }

    pub(crate) fn advertises(&self, cap: Capability) -> bool {
        self.0.as_ref().and_then(|caps| caps.get(cap.wire().0)).copied() == Some(true)
    }
}

pub(crate) fn parse_hello(
    expected_device: Option<&str>, wire: &[u8], require_caps_shape: bool,
) -> Result<HelloCaps, ReadError> {
    let hello = line(wire)?;
    if string(hello.get("error")).as_deref() == Some("unpaired") {
        return Err(ReadError::Unpaired);
    }
    if integer(hello.get("v")) != Some(3)
        || expected_device.is_none()
        || hex_width(hello.get("deviceId"), 32).as_deref() != expected_device
    {
        return Err(ReadError::WrongVersionOrDevice);
    }
    if hex_width(hello.get("nonce"), 64).is_none() {
        return Err(ReadError::Malformed);
    }
    let caps = hello.get("caps").and_then(|raw| object(raw));
    if require_caps_shape && hello.contains_key("caps") && caps.is_none() {
        return Err(ReadError::Malformed);
    }
    let caps = caps.map(|caps| {
        caps.into_iter().map(|(name, raw)| {
            (name, matches!(raw.get(), "true" | "1"))
        }).collect()
    });
    Ok(HelloCaps(caps))
}

pub(crate) fn read_request(
    read: Read<'_>, id: i64, caps: &HelloCaps,
) -> Result<Value, ReadError> {
    let (cmd, params, required) = read.parts();
    if required.is_some_and(|cap| !caps.supports(cap)) {
        return Err(ReadError::Unsupported);
    }
    if id <= 0 || id == MAX_ID { return Err(ReadError::Exhausted); }
    let request = json!({"t":"req","id":id,"cmd":cmd,"p":params});
    if serde_json::to_vec(&request).map_err(|_| ReadError::Malformed)?.len() > MAX_LINE {
        return Err(ReadError::Malformed);
    }
    Ok(request)
}

/// An expected outgoing request and explicitly tagged incoming lines. The tags
/// are local fixture metadata and are never parsed from the wire.
pub struct ScriptStep {
    pub expected_request: Value,
    pub incoming: Vec<ScriptLine>,
}

pub struct ScriptLine {
    pub generation: u64,
    pub wire: Vec<u8>,
}

pub struct FixtureSession {
    generation: u64,
    next_id: i64,
    caps: Option<HelloCaps>,
    open: bool,
    script: VecDeque<ScriptStep>,
}

impl FixtureSession {
    pub fn from_hello(
        generation: u64,
        expected_fixture_device: &str,
        wire: &[u8],
        script: Vec<ScriptStep>,
    ) -> Result<Self, ReadError> {
        let caps = parse_hello((generation != 0).then_some(expected_fixture_device), wire, false)?;
        Ok(Self { generation, next_id: 1, caps: Some(caps), open: true, script: script.into() })
    }

    pub fn capability(&self, cap: Capability) -> bool {
        self.open && self.caps.as_ref().is_some_and(|caps| caps.supports(cap))
    }

    pub fn remaining_steps(&self) -> usize { self.script.len() }

    pub fn close(&mut self) {
        self.open = false;
        self.caps = None;
        self.script.clear();
    }

    /// Synchronous simulation only. Every step is consumed once; stale
    /// generations and unknown request IDs cannot satisfy this request.
    pub fn read(&mut self, read: Read<'_>) -> Result<Box<RawValue>, ReadError> {
        if !self.open { return Err(ReadError::Closed); }
        match read {
            Read::Settings { keys: [], .. } | Read::JniSettings { keys: [] } => return Ok(empty_body()),
            _ => {}
        }
        let id = self.next_id;
        let request = read_request(read, id, self.caps.as_ref().ok_or(ReadError::Closed)?)?;
        let Some(step) = self.script.pop_front() else { return Err(ReadError::NoMatchingReply); };
        if step.expected_request != request {
            self.close();
            return Err(ReadError::FixtureMismatch);
        }
        self.next_id += 1;
        for frame in step.incoming {
            if frame.generation != self.generation { continue; }
            match reply(&frame.wire, id) {
                Ok(Some(body)) => return Ok(body),
                Ok(None) => continue,
                Err(error) => {
                    if error == ReadError::Malformed { self.close(); }
                    return Err(error);
                }
            }
        }
        Err(ReadError::NoMatchingReply)
    }
}

pub(crate) fn reply(wire: &[u8], expected_id: i64) -> Result<Option<Box<RawValue>>, ReadError> {
    reply_with_shape(wire, expected_id).map(|reply| reply.map(|(body, _)| body))
}

/// Carry explicit object shape alongside the legacy normalized business body.
pub(crate) fn reply_with_shape(
    wire: &[u8], expected_id: i64,
) -> Result<Option<(Box<RawValue>, bool)>, ReadError> {
    let frame = line(wire)?;
    let kind = string(frame.get("t")).ok_or(ReadError::Malformed)?;
    // Events are ignored by this synchronous boundary and never satisfy a request.
    if kind != "res" { return Ok(None); }
    let id = integer(frame.get("id")).filter(|v| *v > 0).ok_or(ReadError::Malformed)?;
    let ok = match frame.get("ok").map(|v| v.get()) {
        Some("true") => true,
        Some("false") => false,
        _ => return Err(ReadError::Malformed),
    };
    if id != expected_id { return Ok(None); }
    if !ok { return Err(ReadError::Rejected); }
    let Some(raw) = frame.get("b") else { return Ok(Some((empty_body(), false))); };
    let Some(body) = object(raw) else { return Ok(Some((empty_body(), false))); };
    if body.get("transact").is_some_and(|v| matches!(v.get(), "false" | "0" | "-0")) {
        return Err(ReadError::NotExecuted);
    }
    Ok(Some(((*raw).to_owned(), true)))
}
