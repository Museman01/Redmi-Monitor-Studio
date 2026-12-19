//! Validate a complete, already selected saved profile library without I/O.
//! Python reference: 46e01939865c12c9ce733152e87494bf2f5403b5,
//! redmi_monitor/gpro_profile_store.py and gpro_profiles.py.
//! Adapted from GProCopilot v1.0.6, copyright (c) 2026 silenceLee, MIT;
//! see third_party/gprocopilot/LICENSE.
//!
//! This is an offline, typed projection, not a round-trip editor. It validates
//! extension JSON but drops unknown fields. It does not validate references or
//! ID uniqueness (a separate requirement for computing a rule-day projection).
//! See `management` for explicit in-memory edits retaining the original JSON.

pub mod archive;
pub mod management;

use std::{borrow::Cow, collections::HashMap, fmt};

pub const MAX_BYTES: usize = 1024 * 1024;
const MAX_DEPTH: usize = 128;
const MAX_INTEGER_DIGITS: usize = 4300; // CPython's default integer JSON limit.
const DATE_LIMIT: f64 = 1e13;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    TooLarge,
    Encoding,
    TooDeep,
    InvalidJson,
    DuplicateKey,
    NonFinite,
    IntegerTooLong,
    InvalidField(&'static str),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => f.write_str("saved profile JSON exceeds 1 MiB"),
            Self::Encoding => f.write_str("invalid saved profile JSON text encoding"),
            Self::TooDeep => f.write_str("saved profile JSON nesting limit exceeded"),
            Self::InvalidJson => f.write_str("invalid saved profile JSON"),
            Self::DuplicateKey => f.write_str("duplicate saved profile JSON key"),
            Self::NonFinite => f.write_str("nonfinite saved profile JSON number"),
            Self::IntegerTooLong => f.write_str("saved profile JSON integer digit limit exceeded"),
            Self::InvalidField(field) => write!(f, "invalid saved profile field: {field}"),
        }
    }
}
impl std::error::Error for DecodeError {}

#[derive(Debug, Clone, PartialEq)]
pub struct SavedProfileLibrary {
    pub profiles: Vec<Profile>,
    pub rules: Vec<Rule>,
    pub application_incomplete: bool,
    pub active_profile_id: Option<String>,
    pub active_device_identity: Option<String>,
    pub baseline: Option<Baseline>,
    pub session: Option<Session>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub id: String,
    pub name: String,
    /// Codable seconds since 2001, not Unix seconds.
    pub updated_at: f64,
    pub settings: Settings,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub id: String,
    pub profile_id: String,
    pub window: Window,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub start_minute: u16,
    pub end_minute: u16,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Baseline {
    pub device_identity: String,
    pub captured_at: f64,
    pub settings: Settings,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub rule_id: String,
    pub applied_target_id: String,
    pub previous_profile_id: Option<String>,
    pub started_at: f64,
}

/// Python does not range-check SDR tone mapping or non-custom RGB gain
/// integers. Preserve these as exact decimal integers, not lossy floats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedInteger(Box<str>);

impl SavedInteger {
    pub fn as_decimal(&self) -> &str {
        &self.0
    }

    pub fn as_i64(&self) -> Option<i64> {
        self.0.parse().ok()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbGains {
    pub red: SavedInteger,
    pub green: SavedInteger,
    pub blue: SavedInteger,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub picture_mode: u8,
    pub light_sensor: bool,
    pub backlight: Option<u8>,
    pub brightness: u8,
    pub contrast: u8,
    pub saturation: u8,
    pub hue: u8,
    pub sharpness: u8,
    pub color_temp: u8,
    pub rgb_gains: Option<RgbGains>,
    pub local_dimming: u8,
    pub dynamic_definition: u8,
    pub response_time: u8,
    pub color_space: u8,
    pub hdr_tone_mapping: Option<SavedInteger>,
    pub freesync: Option<bool>,
    pub low_blue_light: Option<u8>,
    pub gamma: Option<u8>,
    pub gamma_offset: Option<i8>,
    pub black_stretch: Option<u8>,
    pub hdmi_rgb_range: Option<u8>,
}

/// Decode selected bytes. A missing document must be handled by the caller;
/// empty bytes (and JSON null) are not a valid empty library.
pub fn decode(data: &[u8]) -> Result<SavedProfileLibrary, DecodeError> {
    let text = bounded_text(data)?;
    config(&parse_document(&text)?)
}

fn bounded_text(data: &[u8]) -> Result<Cow<'_, str>, DecodeError> {
    if data.len() > MAX_BYTES {
        return Err(DecodeError::TooLarge);
    }
    decode_text(data)
}

fn parse_document(text: &str) -> Result<Json<'_>, DecodeError> {
    parse_with_float_policy(text, true)
}

// Python's archive reader blocks NaN/Infinity tokens but allows an exponent to
// overflow in excluded extensions. Schema checks still require finite dates;
// this exception does not apply to the regular saved-library decoder.
fn parse_with_float_policy(text: &str, require_finite: bool) -> Result<Json<'_>, DecodeError> {
    let mut parser = Parser(text, require_finite);
    let value = parser.value(0)?;
    if parser.peek().is_some() {
        return Err(DecodeError::InvalidJson);
    }
    Ok(value)
}

/// Export a settings-only JSON document for exactly one selected profile.
/// The full library is validated before selection. As in Python, extensions
/// are excluded, but explicit nulls and exact integer values are preserved.
pub fn export_settings(data: &[u8], id: &str) -> Result<Vec<u8>, DecodeError> {
    let text = bounded_text(data)?;
    let document = parse_document(&text)?;
    let validated = config(&document)?;
    let mut selected = validated.profiles.iter().enumerate().filter(|(_, p)| p.id == id);
    let (index, _) = selected.next().ok_or(DecodeError::InvalidField("profile ID"))?;
    if selected.next().is_some() {
        return Err(DecodeError::InvalidField("profile ID"));
    }
    let rows = required(document.object("profile config")?, "profiles")?.array("profiles")?;
    let settings = required(rows[index].object("profile")?, "settings")?.object("settings")?;

    let mut out = String::new();
    push_settings(&mut out, settings)?;
    out.push('\n');
    if out.len() > MAX_BYTES {
        return Err(DecodeError::TooLarge);
    }
    Ok(out.into_bytes())
}

// Sorted allowlist from pinned redmi_monitor/gpro_profile_backup.py.
const PORTABLE: &[&str] = &[
    "backlight", "blackStretch", "brightness", "colorSpace", "colorTemp",
    "contrast", "dynamicDefinition", "freesync", "gamma", "gammaOffset",
    "hdmiRgbRange", "hdrToneMapping", "hue", "lightSensor", "localDimming",
    "lowBlueLight", "pictureMode", "responseTime", "rgbGains", "saturation",
    "sharpness",
];

fn push_settings(out: &mut String, settings: &Object<'_>) -> Result<(), DecodeError> {
    // The approved values are all scalars except RGB gains. Serialize from
    // the validated JSON tokens to retain presence and avoid a lossy f64 or
    // i64 conversion for Python's arbitrary precision integer settings.
    out.push('{');
    for &key in PORTABLE {
        let Some(value) = settings.get(key) else { continue };
        push_key(out, key);
        match value {
            Json::Object(rgb) if key == "rgbGains" => {
                out.push('{');
                for channel in ["blue", "green", "red"] {
                    push_key(out, channel);
                    push_scalar(out, required(rgb, channel)?)?;
                }
                out.push('}');
            }
            value => push_scalar(out, value)?,
        }
    }
    out.push('}');
    Ok(())
}

// The keys are code-owned ASCII literals, never raw input.
fn push_key(out: &mut String, key: &str) {
    if !out.ends_with('{') {
        out.push_str(", ");
    }
    out.push('"');
    out.push_str(key);
    out.push_str("\": ");
}

fn push_scalar(out: &mut String, value: &Json<'_>) -> Result<(), DecodeError> {
    out.push_str(match value {
        Json::Integer(raw) => raw,
        Json::Bool(true) => "true",
        Json::Bool(false) => "false",
        Json::Null => "null",
        _ => return Err(DecodeError::InvalidField("exported setting")),
    });
    Ok(())
}

// Python's json.loads(bytes) accepts UTF-8, UTF-16, and UTF-32. Invalid
// Unicode and lone surrogates are rejected here rather than entering Rust text.
fn decode_text(data: &[u8]) -> Result<Cow<'_, str>, DecodeError> {
    let (data, width, le) = if data.starts_with(b"\xff\xfe\0\0") {
        (&data[4..], 4, true)
    } else if data.starts_with(b"\0\0\xfe\xff") {
        (&data[4..], 4, false)
    } else if data.starts_with(b"\xff\xfe") {
        (&data[2..], 2, true)
    } else if data.starts_with(b"\xfe\xff") {
        (&data[2..], 2, false)
    } else {
        match data {
            [0, 0, ..] if data.len() >= 4 => (data, 4, false),
            [_, 0, 0, 0, ..] => (data, 4, true),
            [0, _, ..] => (data, 2, false),
            [_, 0, ..] => (data, 2, true),
            _ => {
                let utf8 = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
                return std::str::from_utf8(utf8).map(Cow::Borrowed).map_err(|_| DecodeError::Encoding);
            }
        }
    };
    if data.len() % width != 0 {
        return Err(DecodeError::Encoding);
    }
    let invalid = |_| DecodeError::Encoding;
    if width == 2 {
        let units = data.chunks_exact(2).map(|b| {
            if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) }
        });
        char::decode_utf16(units)
            .collect::<Result<String, _>>()
            .map(Cow::Owned)
            .map_err(invalid)
    } else {
        data.chunks_exact(4).map(|b| {
            let bytes = [b[0], b[1], b[2], b[3]];
            let unit = if le { u32::from_le_bytes(bytes) } else { u32::from_be_bytes(bytes) };
            char::from_u32(unit).ok_or(DecodeError::Encoding)
        }).collect::<Result<String, _>>().map(Cow::Owned)
    }
}

// Keep integers lexically separate from floats. serde_json::Value by itself
// loses this distinction for -0/large integers and overwrites duplicate keys.
// Delegate JSON string decoding to serde_json (including escaped keys).
type Object<'a> = HashMap<String, Json<'a>>;
#[derive(Clone)]
enum Json<'a> {
    Object(Object<'a>),
    Array(Vec<Json<'a>>),
    Text(String),
    Integer(&'a str),
    Float(f64),
    Bool(bool),
    Null,
}

struct Parser<'a>(&'a str, bool);

impl<'a> Parser<'a> {
    fn peek(&mut self) -> Option<u8> {
        self.0 = self.0.trim_start_matches([' ', '\t', '\r', '\n']);
        self.0.as_bytes().first().copied()
    }

    fn eat(&mut self, token: &str) -> bool {
        if let Some(rest) = self.0.strip_prefix(token) {
            self.0 = rest;
            true
        } else {
            false
        }
    }

    fn string(&mut self) -> Result<String, DecodeError> {
        if self.peek() != Some(b'"') {
            return Err(DecodeError::InvalidJson);
        }
        let mut stream = serde_json::Deserializer::from_str(self.0).into_iter::<String>();
        let decoded = stream.next().ok_or(DecodeError::InvalidJson)?
            .map_err(|_| DecodeError::InvalidJson)?;
        self.0 = &self.0[stream.byte_offset()..];
        Ok(decoded)
    }

    fn digits(&mut self) -> usize {
        let len = self.0.bytes().take_while(u8::is_ascii_digit).count();
        self.0 = &self.0[len..];
        len
    }

    fn number(&mut self) -> Result<Json<'a>, DecodeError> {
        let start = self.0;
        self.eat("-");
        let digits = if self.eat("0") { 1 } else { self.digits() };
        if digits == 0 {
            return Err(DecodeError::InvalidJson);
        }
        let mut float = self.eat(".");
        if float && self.digits() == 0 {
            return Err(DecodeError::InvalidJson);
        }
        if self.eat("e") || self.eat("E") {
            float = true;
            if !self.eat("+") {
                self.eat("-");
            }
            if self.digits() == 0 {
                return Err(DecodeError::InvalidJson);
            }
        }
        let raw = &start[..start.len() - self.0.len()];
        if float {
            let number = raw.parse::<f64>().map_err(|_| DecodeError::InvalidJson)?;
            if self.1 && !number.is_finite() {
                return Err(DecodeError::NonFinite);
            }
            Ok(Json::Float(number))
        } else if digits > MAX_INTEGER_DIGITS {
            Err(DecodeError::IntegerTooLong)
        } else {
            Ok(Json::Integer(if raw == "-0" { "0" } else { raw }))
        }
    }

    /// Parse an array or object body, with no trailing-comma allowance.
    fn body(&mut self, closing: &str, mut item: impl FnMut(&mut Self) -> Result<(), DecodeError>)
        -> Result<(), DecodeError>
    {
        self.peek();
        if self.eat(closing) {
            return Ok(());
        }
        loop {
            item(self)?;
            self.peek();
            if self.eat(closing) {
                return Ok(());
            }
            if !self.eat(",") {
                return Err(DecodeError::InvalidJson);
            }
        }
    }

    fn value(&mut self, depth: usize) -> Result<Json<'a>, DecodeError> {
        let peek = self.peek();
        if depth >= MAX_DEPTH {
            return Err(DecodeError::TooDeep);
        }
        match peek {
            Some(b'{') => {
                self.eat("{");
                let mut object = Object::new();
                self.body("}", |parser| {
                    let key = parser.string()?;
                    parser.peek();
                    if !parser.eat(":") {
                        return Err(DecodeError::InvalidJson);
                    }
                    if object.contains_key(&key) {
                        return Err(DecodeError::DuplicateKey);
                    }
                    object.insert(key, parser.value(depth + 1)?);
                    Ok(())
                })?;
                Ok(Json::Object(object))
            }
            Some(b'[') => {
                self.eat("[");
                let mut array = Vec::new();
                self.body("]", |parser| {
                    array.push(parser.value(depth + 1)?);
                    Ok(())
                })?;
                Ok(Json::Array(array))
            }
            Some(b'"') => self.string().map(Json::Text),
            Some(b't') if self.eat("true") => Ok(Json::Bool(true)),
            Some(b'f') if self.eat("false") => Ok(Json::Bool(false)),
            Some(b'n') if self.eat("null") => Ok(Json::Null),
            Some(b'I' | b'N' | b'-') if self.0.starts_with("NaN")
                || self.0.starts_with("Infinity") || self.0.starts_with("-Infinity")
                => Err(DecodeError::NonFinite),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => Err(DecodeError::InvalidJson),
        }
    }
}

impl<'a> Json<'a> {
    fn object(&self, field: &'static str) -> Result<&Object<'a>, DecodeError> {
        match self {
            Self::Object(object) => Ok(object),
            _ => Err(DecodeError::InvalidField(field)),
        }
    }

    fn array(&self, field: &'static str) -> Result<&[Self], DecodeError> {
        match self {
            Self::Array(array) => Ok(array),
            _ => Err(DecodeError::InvalidField(field)),
        }
    }

    fn text(&self, field: &'static str) -> Result<String, DecodeError> {
        match self {
            // Python str.strip also recognizes ASCII FS, GS, RS and US.
            Self::Text(text) if text.chars().any(|c| {
                !c.is_whitespace() && !('\u{1c}'..='\u{1f}').contains(&c)
            }) => Ok(text.clone()),
            _ => Err(DecodeError::InvalidField(field)),
        }
    }

    fn boolean(&self, field: &'static str) -> Result<bool, DecodeError> {
        match self {
            Self::Bool(value) => Ok(*value),
            _ => Err(DecodeError::InvalidField(field)),
        }
    }

    fn date(&self, field: &'static str) -> Result<f64, DecodeError> {
        let number = match self {
            Self::Float(value) => Some(*value),
            Self::Integer(raw) => raw.parse::<i64>().ok().map(|v| v as f64),
            _ => None,
        };
        number.filter(|n| (-DATE_LIMIT..=DATE_LIMIT).contains(n))
            .ok_or(DecodeError::InvalidField(field))
    }

    fn integer(&self, field: &'static str) -> Result<SavedInteger, DecodeError> {
        match self {
            Self::Integer(raw) => Ok(SavedInteger((*raw).into())),
            _ => Err(DecodeError::InvalidField(field)),
        }
    }

    fn bounded<T: Copy + Ord + std::str::FromStr>(
        &self, field: &'static str, min: T, max: T,
    ) -> Result<T, DecodeError> {
        let Self::Integer(raw) = self else {
            return Err(DecodeError::InvalidField(field));
        };
        raw.parse::<T>().ok().filter(|n| (min..=max).contains(n))
            .ok_or(DecodeError::InvalidField(field))
    }
}

fn required<'o, 'a>(obj: &'o Object<'a>, field: &'static str)
    -> Result<&'o Json<'a>, DecodeError>
{
    obj.get(field).ok_or(DecodeError::InvalidField(field))
}

fn optional<'a, T>(
    obj: &Object<'a>, field: &'static str,
    decode: impl FnOnce(&Json<'a>, &'static str) -> Result<T, DecodeError>,
) -> Result<Option<T>, DecodeError> {
    match obj.get(field) {
        None | Some(Json::Null) => Ok(None),
        Some(value) => decode(value, field).map(Some),
    }
}

pub(crate) fn validate_capture_settings(data: &str) -> Result<(), DecodeError> {
    settings(&parse_document(data)?).map(|_| ())
}

pub(crate) fn is_hdr_picture_mode(mode: i64) -> bool {
    matches!(mode, 7 | 10..=20 | 22..=24)
}

fn settings(value: &Json<'_>) -> Result<Settings, DecodeError> {
    let obj = value.object("settings")?;
    let int = |field, lo, hi| required(obj, field)?.bounded(field, lo, hi);
    let opt = |field, lo, hi| optional(obj, field, |val, field| val.bounded(field, lo, hi));
    let picture_mode = int("pictureMode", 0u8, 100)?;
    let color_temp = int("colorTemp", 0, 8)?;
    if !matches!(color_temp, 0..=5 | 8) {
        return Err(DecodeError::InvalidField("colorTemp"));
    }
    let rgb_gains = optional(obj, "rgbGains", |value, field| {
        let obj = value.object(field)?;
        let channel = |key| required(obj, key)?.integer(key);
        Ok(RgbGains { red: channel("red")?, green: channel("green")?, blue: channel("blue")? })
    })?;
    if color_temp == 3 && !rgb_gains.as_ref().is_some_and(|rgb| {
        [&rgb.red, &rgb.green, &rgb.blue].into_iter().all(|v| {
            v.as_i64().is_some_and(|n| (524..=1524).contains(&n))
        })
    }) {
        return Err(DecodeError::InvalidField("rgbGains"));
    }
    let hdr_tone_mapping = optional(obj, "hdrToneMapping", Json::integer)?;
    if is_hdr_picture_mode(i64::from(picture_mode))
        && !matches!(hdr_tone_mapping.as_ref().and_then(SavedInteger::as_i64), Some(0..=3))
    {
        return Err(DecodeError::InvalidField("hdrToneMapping"));
    }
    Ok(Settings {
        picture_mode,
        light_sensor: required(obj, "lightSensor")?.boolean("lightSensor")?,
        backlight: opt("backlight", 1, 100)?,
        brightness: int("brightness", 0, 100)?,
        contrast: int("contrast", 0, 100)?,
        saturation: int("saturation", 0, 100)?,
        hue: int("hue", 0, 100)?,
        sharpness: int("sharpness", 0, 100)?,
        color_temp,
        rgb_gains,
        local_dimming: int("localDimming", 0, 3)?,
        dynamic_definition: int("dynamicDefinition", 0, 3)?,
        response_time: int("responseTime", 1, 3)?,
        color_space: int("colorSpace", 0, 7)?,
        hdr_tone_mapping,
        freesync: optional(obj, "freesync", Json::boolean)?,
        low_blue_light: opt("lowBlueLight", 0, 100)?,
        gamma: opt("gamma", 0, 1)?,
        gamma_offset: optional(obj, "gammaOffset", |v, key| v.bounded(key, -4i8, 4))?,
        black_stretch: opt("blackStretch", 0, 3)?,
        hdmi_rgb_range: opt("hdmiRgbRange", 0, 1)?,
    })
}

fn config(value: &Json<'_>) -> Result<SavedProfileLibrary, DecodeError> {
    let obj = value.object("profile config")?;
    let profiles = required(obj, "profiles")?.array("profiles")?.iter().map(|value| {
        let p = value.object("profile")?;
        Ok(Profile {
            id: required(p, "id")?.text("id")?,
            name: required(p, "name")?.text("name")?,
            updated_at: required(p, "updatedAt")?.date("updatedAt")?,
            settings: settings(required(p, "settings")?)?,
        })
    }).collect::<Result<_, _>>()?;
    let rules = required(obj, "rules")?.array("rules")?.iter().map(|value| {
        let rule = value.object("rule")?;
        let window = required(rule, "window")?.object("window")?;
        let start_minute = required(window, "startMinute")?.bounded("startMinute", 0u16, 1439)?;
        let end_minute = required(window, "endMinute")?.bounded("endMinute", 0u16, 1439)?;
        if start_minute == end_minute {
            return Err(DecodeError::InvalidField("window"));
        }
        Ok(Rule {
            id: required(rule, "id")?.text("id")?,
            profile_id: required(rule, "profileID")?.text("profileID")?,
            window: Window { start_minute, end_minute },
            enabled: required(rule, "enabled")?.boolean("enabled")?,
        })
    }).collect::<Result<_, _>>()?;
    Ok(SavedProfileLibrary {
        profiles,
        rules,
        application_incomplete: required(obj, "applicationIncomplete")?.boolean("applicationIncomplete")?,
        active_profile_id: optional(obj, "activeProfileID", Json::text)?,
        active_device_identity: optional(obj, "activeDeviceIdentity", Json::text)?,
        baseline: optional(obj, "baseline", |value, field| {
            let base = value.object(field)?;
            Ok(Baseline {
                device_identity: required(base, "deviceIdentity")?.text("deviceIdentity")?,
                captured_at: required(base, "capturedAt")?.date("capturedAt")?,
                settings: settings(required(base, "settings")?)?,
            })
        })?,
        session: optional(obj, "session", |value, field| {
            let session = value.object(field)?;
            Ok(Session {
                rule_id: required(session, "ruleID")?.text("ruleID")?,
                applied_target_id: required(session, "appliedTargetID")?.text("appliedTargetID")?,
                previous_profile_id: optional(session, "previousProfileID", Json::text)?,
                started_at: required(session, "startedAt")?.date("startedAt")?,
            })
        })?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const EMPTY: &str = r#"{"profiles":[],"rules":[],"applicationIncomplete":false}"#;
    const SETTINGS: &str = r#"{"pictureMode":0,"lightSensor":true,"backlight":null,"brightness":0,
        "contrast":30,"saturation":40,"hue":50,"sharpness":100,"colorTemp":0,"localDimming":0,
        "dynamicDefinition":3,"responseTime":1,"colorSpace":7}"#;

    fn extended(extra: &str) -> String {
        format!("{{{},{}", &EMPTY[1..EMPTY.len() - 1], extra)
    }

    fn fixture(settings: &str) -> String {
        format!(r#"{{
            "profiles":[{{"id":"p","name":" Night 🌓 ","updatedAt":10000000000000,"settings":{settings}}}],
            "rules":[{{"id":"r","profileID":"p","window":{{"startMinute":1439,"endMinute":0}},"enabled":false}}],
            "applicationIncomplete":true,"activeProfileID":null,"activeDeviceIdentity":"dev",
            "baseline":{{"deviceIdentity":"dev","capturedAt":-1e13,"settings":{settings}}},
            "session":{{"ruleID":"r","appliedTargetID":"p","previousProfileID":null,"startedAt":0.25}},
            "extra":{{"a":[0,null,"ignored"]}}
        }}"#)
    }

    #[test]
    fn decodes_complete_typed_projection() {
        let settings = SETTINGS.replace("\"pictureMode\":0", "\"pictureMode\":7")
            .replace("\"colorTemp\":0", "\"colorTemp\":3");
        let settings = format!(r#"{{
            {},"rgbGains":{{"red":524,"green":1524,"blue":900}},
            "hdrToneMapping":3,"freesync":false,"lowBlueLight":100,
            "gamma":1,"gammaOffset":-4,"blackStretch":3,"hdmiRgbRange":0
        }}"#, &settings[1..settings.len() - 1]);
        let parsed = decode(fixture(&settings).as_bytes()).unwrap();
        let p = &parsed.profiles[0];
        let s = parsed.session.unwrap();
        let b = parsed.baseline.unwrap();
        assert_eq!((&*p.id, &*p.name, p.updated_at), ("p", " Night 🌓 ", 1e13));
        assert_eq!(p.settings.rgb_gains.as_ref().unwrap().green.as_i64(), Some(1524));
        assert_eq!(p.settings.hdr_tone_mapping.as_ref().unwrap().as_i64(), Some(3));
        assert_eq!(p.settings.freesync, Some(false));
        assert_eq!(p.settings.gamma_offset, Some(-4));
        assert_eq!(p.settings.backlight, None);
        assert_eq!(b.settings, p.settings);
        assert_eq!(b.captured_at, -1e13);
        assert_eq!(s.started_at, 0.25);
        assert_eq!(s.previous_profile_id, None);
        assert!(parsed.application_incomplete);
        assert_eq!(parsed.active_profile_id, None);
        assert_eq!(parsed.active_device_identity.as_deref(), Some("dev"));
        let rule = &parsed.rules[0];
        assert_eq!((&*rule.id, &*rule.profile_id, rule.enabled), ("r", "p", false));
        assert_eq!(rule.window, Window { start_minute: 1439, end_minute: 0 });
    }

    #[test]
    fn structural_and_value_constraints() {
        let source = fixture(SETTINGS);
        for (from, to, field) in [
            (r#""applicationIncomplete":true"#, r#""applicationIncomplete":1"#, "applicationIncomplete"),
            (r#""activeProfileID":null"#, r#""activeProfileID":"\u001c\u00a0""#, "activeProfileID"),
            (r#""activeDeviceIdentity":"dev""#, r#""activeDeviceIdentity":[] "#, "activeDeviceIdentity"),
            (r#""name":" Night 🌓 ""#, r#""name":"""#, "name"),
            (r#""updatedAt":10000000000000"#, r#""updatedAt":10000000000001"#, "updatedAt"),
            (r#""capturedAt":-1e13"#, r#""capturedAt":false"#, "capturedAt"),
            (r#""startedAt":0.25"#, r#""startedAt":"0.25""#, "startedAt"),
            (r#""previousProfileID":null"#, r#""previousProfileID":true"#, "previousProfileID"),
            (r#""session":{"ruleID""#, r#""session":{"notRuleID""#, "ruleID"),
            (r#""enabled":false"#, r#""enabled":null"#, "enabled"),
            (r#""startMinute":1439"#, r#""startMinute":1440"#, "startMinute"),
            (r#""startMinute":1439"#, r#""startMinute":0"#, "window"),
            (r#""endMinute":0"#, r#""endMinute":0e0"#, "endMinute"),
            (r#""endMinute":0"#, r#""endMinute":true"#, "endMinute"),
        ] {
            assert!(source.contains(from), "{from}");
            assert_eq!(decode(source.replace(from, to).as_bytes()), Err(DecodeError::InvalidField(field)));
        }
        for raw in ["", "null", "[]", "{}"] {
            assert!(decode(raw.as_bytes()).is_err());
        }
        assert!(decode(EMPTY.as_bytes()).unwrap().profiles.is_empty());
        // IDs and references are preserved exactly, even if not simulatable.
        let raw = source.replace(r#""profileID":"p""#, r#""profileID":"foreign""#);
        assert_eq!(decode(raw.as_bytes()).unwrap().rules[0].profile_id, "foreign");
        let raw = source.replace(r#""rules":["#, r#""rules":[{"id":"r","profileID":"p","window":{"startMinute":0,"endMinute":1},"enabled":true},"#);
        let rules = decode(raw.as_bytes()).unwrap().rules;
        assert_eq!(rules[0].id, rules[1].id);
        assert_eq!(rules[0].window.start_minute, 0);
    }

    #[test]
    fn settings_bounds_types_and_conditions() {
        for (field, old, new) in [
            ("pictureMode", "0", "101"), ("pictureMode", "0", "7"),
            ("lightSensor", "true", "1"), ("backlight", "null", "0"),
            ("brightness", "0", "-1"), ("contrast", "30", "100.0"),
            ("saturation", "40", "\"40\""), ("hue", "50", "100.001"),
            ("sharpness", "100", "true"), ("colorTemp", "0", "6"),
            ("colorTemp", "0", "3"), ("localDimming", "0", "4"),
            ("dynamicDefinition", "3", "-1"), ("responseTime", "1", "0"),
            ("colorSpace", "7", "8"),
        ] {
            let changed = SETTINGS.replace(&format!("\"{field}\":{old}"), &format!("\"{field}\":{new}"));
            assert_ne!(changed, SETTINGS);
            assert!(decode(fixture(&changed).as_bytes()).is_err(), "{field}: {new}");
        }
        for (field, token) in [
            ("hdrToneMapping", "1e0"), ("freesync", "0"), ("lowBlueLight", "101"),
            ("gamma", "-1"), ("gammaOffset", "5"), ("gammaOffset", "false"),
            ("blackStretch", "4"), ("hdmiRgbRange", "2"),
            ("rgbGains", r#"{"red":1,"green":1.0,"blue":1}"#),
            ("rgbGains", r#"{"red":1,"green":1}"#),
        ] {
            let changed = format!(r#"{},"{field}":{token}}}"#, &SETTINGS[..SETTINGS.len() - 1]);
            assert!(decode(fixture(&changed).as_bytes()).is_err(), "{field}: {token}");
        }
        let huge = "9".repeat(MAX_INTEGER_DIGITS);
        let loose = format!(
            r#"{},"rgbGains":{{"red":{huge},"green":-1,"blue":-0}},"hdrToneMapping":{huge}}}"#,
            &SETTINGS[..SETTINGS.len() - 1],
        );
        let parsed = decode(fixture(&loose).as_bytes()).unwrap();
        let set = &parsed.profiles[0].settings;
        assert_eq!(set.hdr_tone_mapping.as_ref().unwrap().as_decimal(), huge);
        let gains = set.rgb_gains.as_ref().unwrap();
        assert_eq!(gains.red.as_decimal(), huge);
        assert_eq!(gains.blue.as_decimal(), "0");
        for change in [("\"colorTemp\":0", "\"colorTemp\":3"), ("\"pictureMode\":0", "\"pictureMode\":24")] {
            assert!(decode(fixture(&loose.replace(change.0, change.1)).as_bytes()).is_err());
        }
        let no_backlight = SETTINGS.replace(r#""backlight":null,"#, "");
        assert_eq!(decode(fixture(&no_backlight).as_bytes()).unwrap().profiles[0].settings.backlight, None);
        let negative_zero = SETTINGS.replace("\"brightness\":0", "\"brightness\":-0");
        assert_eq!(decode(fixture(&negative_zero).as_bytes()).unwrap().profiles[0].settings.brightness, 0);
    }

    #[test]
    fn extensions_still_require_strict_json() {
        for (extra, err) in [
            (r#""profi\u006ces":[]}"#, DecodeError::DuplicateKey),
            (r#""ext":{"a":1,"\u0061":2}}"#, DecodeError::DuplicateKey),
            (r#""ext":[{"🌙":1,"\ud83c\udf19":2}]}"#, DecodeError::DuplicateKey),
            (r#""ext":{"x":NaN}}"#, DecodeError::NonFinite),
            (r#""ext":{"x":-Infinity}}"#, DecodeError::NonFinite),
            (r#""ext":{"x":Infinity}}"#, DecodeError::NonFinite),
            (r#""ext":{"x":1e999}}"#, DecodeError::NonFinite),
            (r#""ext":[01]}"#, DecodeError::InvalidJson),
            (r#""ext":[1.]}"#, DecodeError::InvalidJson),
            (r#""ext":[1e+]}"#, DecodeError::InvalidJson),
            (r#""ext":[-]}"#, DecodeError::InvalidJson),
            (r#""ext":[true,]}"#, DecodeError::InvalidJson),
            (r#""ext":{"x":true,}}"#, DecodeError::InvalidJson),
            (r#""ext":{"x":"\ud800"}}"#, DecodeError::InvalidJson),
        ] {
            assert_eq!(decode(extended(extra).as_bytes()), Err(err), "{extra}");
        }
        assert!(decode(format!("{EMPTY}{{}}").as_bytes()).is_err());
        let accepted = extended(r#""ext":[1e-999,"1e999","NaN",1.0,-1,0.5e+3,{}]}"#);
        assert!(decode(accepted.as_bytes()).is_ok());
    }

    #[test]
    fn byte_depth_and_integer_limits_and_text_encodings() {
        let padded = format!("{EMPTY}{}", " ".repeat(MAX_BYTES - EMPTY.len()));
        assert!(decode(padded.as_bytes()).is_ok());
        assert_eq!(decode(format!("{padded} ").as_bytes()), Err(DecodeError::TooLarge));
        let nested = extended(&format!(r#""ext":{}0{}}}"#, "[".repeat(MAX_DEPTH), "]".repeat(MAX_DEPTH)));
        assert_eq!(decode(nested.as_bytes()), Err(DecodeError::TooDeep));
        let long = extended(&format!(r#""ext":-{} }}"#, "1".repeat(MAX_INTEGER_DIGITS + 1)));
        assert_eq!(decode(long.as_bytes()), Err(DecodeError::IntegerTooLong));
        assert_eq!(decode(b"\xfffterr"), Err(DecodeError::Encoding));
        assert_eq!(decode(b"\xff\xfe{"), Err(DecodeError::Encoding));
        let raw = fixture(SETTINGS);
        let expected = decode(raw.as_bytes()).unwrap();
        let mut utf8 = b"\xef\xbb\xbf".to_vec();
        utf8.extend(raw.as_bytes());
        assert_eq!(decode(&utf8).unwrap(), expected);
        for le in [true, false] {
            for bom in [true, false] {
                let mut utf16 = if bom { if le { vec![255, 254] } else { vec![254, 255] } } else { vec![] };
                let mut utf32 = if bom { if le { vec![255, 254, 0, 0] } else { vec![0, 0, 254, 255] } } else { vec![] };
                for c in raw.encode_utf16() {
                    utf16.extend(if le { c.to_le_bytes() } else { c.to_be_bytes() });
                }
                for c in raw.chars().map(u32::from) {
                    utf32.extend(if le { c.to_le_bytes() } else { c.to_be_bytes() });
                }
                assert_eq!(decode(&utf16).unwrap(), expected);
                assert_eq!(decode(&utf32).unwrap(), expected);
            }
        }
    }
}
