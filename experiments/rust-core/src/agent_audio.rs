//! Offline projection of supplied GProCopilot Agent audio read bodies.
//!
//! Parity with Python gprocopilot, gpro_codec and the audio scope of
//! gpro_refresh / gpro_dashboard (commit 46e01939865c12c9ce733152e87494bf2f5403b5).
//! The input is an already-selected reply body (not a frame or envelope).
//! This does not connect, authenticate, or send requests.

use crate::response::strict_json;
use serde::Serialize;
use serde_json::{value::RawValue, Value};
use std::collections::BTreeMap;

const MAX_BODY_BYTES: usize = 1024 * 1024;
const EQ_FIELDS: [&str; 5] = [
    "eq_band120",
    "eq_band500",
    "eq_band1500",
    "eq_band4500",
    "eq_band10000",
];

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum BodyError {
    TooLong,
    Json,
    ExpectedObject,
    InvalidSoundEffect,
}

type RawObject<'a> = BTreeMap<String, &'a RawValue>;

fn body(bytes: &[u8]) -> Result<RawObject<'_>, BodyError> {
    if bytes.len() > MAX_BODY_BYTES {
        return Err(BodyError::TooLong);
    }
    // RawValue validates JSON token syntax without machine-sized numeric
    // coercion. The second pass uses the crate's existing strict validator
    // (including recursive duplicate-key checks), with only validated
    // non-string numeric tokens normalized to avoid float overflow.
    let raw = serde_json::from_slice::<&RawValue>(bytes).map_err(|_| BodyError::Json)?;
    let normalized = normalize_numbers_for_validation(raw.get().as_bytes());
    if !strict_json(&normalized).map_err(|_| BodyError::Json)?.is_object() {
        return Err(BodyError::ExpectedObject);
    }
    serde_json::from_str(raw.get()).map_err(|_| BodyError::Json)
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

fn integer(raw: &RawValue) -> Option<&str> {
    let token = raw.get();
    let digits = token.strip_prefix('-').unwrap_or(token);
    (!digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))
        .then_some(if token == "-0" { "0" } else { token })
}

fn bounded(token: &str, min: i64, max: i64) -> Option<i64> {
    token.parse::<i64>().ok().filter(|v| (min..=max).contains(v))
}

fn bounded_field(object: &RawObject<'_>, key: &str, min: i64, max: i64) -> Option<i64> {
    bounded(integer(object.get(key)?)?, min, max)
}

#[derive(Debug, Clone, Serialize)]
#[serde(transparent)]
pub struct IntegerId(Box<RawValue>);

impl PartialEq for IntegerId {
    fn eq(&self, other: &Self) -> bool {
        self.0.get() == other.0.get()
    }
}

impl Eq for IntegerId {}

impl IntegerId {
    /// Exact canonical decimal token of this intentionally open integer ID.
    pub fn as_str(&self) -> &str {
        self.0.get()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Observation {
    Integer(i64),
    Boolean(bool),
    OpenInteger(IntegerId),
}

/// Use a JSON writer/string to serialize maps losslessly. Converting to a
/// machine-number serde_json::Value may round open integer identifiers.
pub type Observations = BTreeMap<String, Observation>;

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq, Serialize)]
pub struct BasicAudio {
    pub volume: Option<u8>,
    pub muted: Option<bool>,
    /// Device-reported native maximum, not a volume percentage.
    pub volume_max: Option<u8>,
    pub backlight: Option<u8>,
    pub state_backlight: Option<u8>,
    pub xiaomi_backlight: Option<u8>,
}

/// Parse a supplied state body. Invalid individual fields disappear without
/// suppressing valid fields (including mute=false and volume=0).
pub fn parse_basic(bytes: &[u8]) -> Result<BasicAudio, BodyError> {
    let object = body(bytes)?;
    let volume = bounded_field(&object, "volume", 0, 100).map(|v| v as u8);
    let backlight = bounded_field(&object, "backlight", 1, 100).map(|v| v as u8);
    let raw_volume_is_integer = object.get("volume").and_then(|v| integer(v)).is_some();
    let volume_max = bounded_field(&object, "max", 1, 100)
        .map(|v| v as u8)
        .filter(|max| !raw_volume_is_integer || volume.is_some_and(|v| v <= *max));
    Ok(BasicAudio {
        volume,
        muted: match object.get("muted").map(|v| v.get()) {
            Some("true") => Some(true),
            Some("false") => Some(false),
            _ => None,
        },
        volume_max,
        backlight,
        state_backlight: backlight,
        xiaomi_backlight: bounded_field(&object, "xiaomi_backlight", 1, 100).map(|v| v as u8),
    })
}

/// The optional capability flag from an already supplied capability object.
/// Python treats an absent/non-object legacy caps member as provisional
/// support; a present object requires exactly true or integer 1.
pub fn supports_sound_effect(caps_member: Option<&Value>) -> bool {
    let Some(caps) = caps_member.and_then(Value::as_object) else {
        return true;
    };
    caps.get("soundEffect")
        .is_some_and(|value| value.as_bool() == Some(true) || value.as_i64() == Some(1))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoundEffectBody {
    sound_mode: IntegerId,
    audio_output_device: IntegerId,
    dap: [Option<i64>; 3],
    eq: [Option<i64>; 5],
}

/// The response is structurally all-or-nothing: every expected scalar and all
/// five EQ gains must be integers. Bounds are applied later, field by field.
pub fn parse_sound_effect(bytes: &[u8]) -> Result<SoundEffectBody, BodyError> {
    let object = body(bytes)?;
    let invalid = BodyError::InvalidSoundEffect;
    let field = |key| object.get(key).and_then(|v| integer(v)).ok_or(invalid);
    let id = |key| {
        RawValue::from_string(field(key)?.to_owned())
            .map(IntegerId)
            .map_err(|_| invalid)
    };
    let dap = |key| Ok(bounded(field(key)?, 0, 10));
    let eq: [&RawValue; 5] =
        serde_json::from_str(object.get("eqLevels").ok_or(invalid)?.get()).map_err(|_| invalid)?;
    let gain = |idx: usize| Ok(bounded(integer(eq[idx]).ok_or(invalid)?, -10, 10));
    Ok(SoundEffectBody {
        sound_mode: id("activeModeId")?,
        audio_output_device: id("outputDevice")?,
        dap: [dap("dapSurround")?, dap("dapDialogueEnhance")?, dap("dapBassEnhance")?],
        eq: [gain(0)?, gain(1)?, gain(2)?, gain(3)?, gain(4)?],
    })
}

impl SoundEffectBody {
    /// IDs are decimal tokens, not floats or captions; the desktop must not
    /// round an unrecognized value or guess a corresponding mode.
    pub(crate) fn desktop_values(&self) -> (&str, &str, [Option<i64>; 3], [Option<i64>; 5]) {
        (self.sound_mode.as_str(), self.audio_output_device.as_str(), self.dap, self.eq)
    }

    pub fn observations(&self) -> Observations {
        let mut values = Observations::from([
            ("sound_mode".into(), Observation::OpenInteger(self.sound_mode.clone())),
            ("audio_output_device".into(), Observation::OpenInteger(self.audio_output_device.clone())),
        ]);
        for (key, n) in ["dap_surround", "dap_dialogue_enhance", "dap_bass_enhance"]
            .into_iter().zip(self.dap)
            .chain(EQ_FIELDS.into_iter().zip(self.eq))
        {
            if let Some(v) = n {
                values.insert(key.into(), Observation::Integer(v));
            }
        }
        values
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundEffectStatus {
    NotAdvertised,
    Unavailable,
    Incomplete,
    Complete,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AudioInspection {
    /// Refresh observations, including state diagnostics. Not a page or evidence export.
    pub values: Observations,
    pub unavailable: Vec<&'static str>,
    pub sound_effect_status: SoundEffectStatus,
}

impl AudioInspection {
    /// Read-only audio page projection. State/backlight diagnostics are not
    /// audio-page observations; evidence export has a separate, narrower scope.
    pub fn page_values(&self) -> Observations {
        [
            "volume",
            "volume_max",
            "muted",
            "sound_mode",
            "audio_output_device",
            "dap_surround",
            "dap_dialogue_enhance",
            "dap_bass_enhance",
        ]
        .into_iter()
        .chain(EQ_FIELDS)
        .filter_map(|key| self.values.get(key).map(|v| (key.into(), v.clone())))
        .collect()
    }
}

/// Project a fresh audio report; omit unknown values instead of inheriting
/// stale data. None means there is no supplied successful reply body.
/// The caller provides an already-negotiated capability member or None for
/// legacy provisional support. A non-advertised body is never consumed.
pub fn inspect_audio(
    caps_member: Option<&Value>,
    state_body: Option<&[u8]>,
    sound_effect_body: Option<&[u8]>,
) -> AudioInspection {
    let mut unavailable = Vec::new();
    let mut values = Observations::new();
    if let Some(state) = state_body.and_then(|v| parse_basic(v).ok()) {
        for (field, value) in [
            ("volume", state.volume),
            ("volume_max", state.volume_max),
            ("backlight", state.backlight),
            ("state_backlight", state.state_backlight),
            ("xiaomi_backlight", state.xiaomi_backlight),
        ] {
            if let Some(v) = value {
                values.insert(field.into(), Observation::Integer(i64::from(v)));
            }
        }
        if let Some(v) = state.muted {
            values.insert("muted".into(), Observation::Boolean(v));
        }
    } else {
        unavailable.push("device_state");
    }

    let sound_effect_status = if !supports_sound_effect(caps_member) {
        unavailable.push("sound_effect_not_advertised");
        SoundEffectStatus::NotAdvertised
    } else if let Some(sound) = sound_effect_body.and_then(|v| parse_sound_effect(v).ok()) {
        let observations = sound.observations();
        let complete = observations.len() == EQ_FIELDS.len() + 5;
        values.extend(observations);
        if complete {
            SoundEffectStatus::Complete
        } else {
            unavailable.push("sound_effect");
            SoundEffectStatus::Incomplete
        }
    } else {
        unavailable.push("sound_effect");
        SoundEffectStatus::Unavailable
    };
    AudioInspection { values, unavailable, sound_effect_status }
}
