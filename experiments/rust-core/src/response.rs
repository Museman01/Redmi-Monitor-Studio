//! Strict JSON responses, retaining extension fields for diagnostics.
use crate::{control::State, Source, MAX_RESPONSE};
use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandName { Auth, State, Source, Volume, Mute, Backlight, Ping }

impl CommandName {
    fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "AUTH" => Self::Auth, "STATE" => Self::State, "SOURCE" => Self::Source,
            "VOLUME" => Self::Volume, "MUTE" => Self::Mute,
            "BACKLIGHT" => Self::Backlight, "PING" => Self::Ping,
            _ => return None,
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum DecodeError { TooLong, Json, InvalidField(&'static str) }

#[derive(Debug, PartialEq)]
pub struct Response {
    pub command: CommandName,
    pub ok: bool,
    pub error: Option<String>,
    pub state: State,
    pub volume_max: Option<u8>,
    pub raw: Value,
}

// serde_json::Value alone accepts duplicate object keys. Reject duplicates at
// every depth, including extension fields, rather than silently overwriting.
struct Strict(Value);
struct StrictVisitor;

impl<'de> Deserialize<'de> for Strict {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(StrictVisitor)
    }
}

impl<'de> Visitor<'de> for StrictVisitor {
    type Value = Strict;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON without duplicate keys")
    }
    fn visit_unit<E: de::Error>(self) -> Result<Strict, E> { Ok(Strict(Value::Null)) }
    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Strict, E> { Ok(Strict(v.into())) }
    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Strict, E> { Ok(Strict(v.into())) }
    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Strict, E> { Ok(Strict(v.into())) }
    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Strict, E> {
        Number::from_f64(v).map(|n| Strict(Value::Number(n)))
            .ok_or_else(|| E::custom("non-finite number"))
    }
    fn visit_str<E: de::Error>(self, v: &str) -> Result<Strict, E> { Ok(Strict(v.into())) }
    fn visit_string<E: de::Error>(self, v: String) -> Result<Strict, E> { Ok(Strict(v.into())) }
    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Strict, A::Error> {
        let mut result = Vec::new();
        while let Some(Strict(v)) = a.next_element()? { result.push(v); }
        Ok(Strict(Value::Array(result)))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Strict, A::Error> {
        let mut result = Map::new();
        while let Some((key, Strict(v))) = a.next_entry::<String, Strict>()? {
            if result.insert(key, v).is_some() {
                return Err(de::Error::custom("duplicate object key"));
            }
        }
        Ok(Strict(Value::Object(result)))
    }
}

pub(crate) fn strict_json(line: &[u8]) -> Result<Value, serde_json::Error> {
    serde_json::from_slice::<Strict>(line).map(|Strict(value)| value)
}

fn number(obj: &Map<String, Value>, key: &'static str, lo: u8, hi: u8)
    -> Result<Option<u8>, DecodeError> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_u64().and_then(|n| u8::try_from(n).ok())
            .filter(|n| (lo..=hi).contains(n)).map(Some)
            .ok_or(DecodeError::InvalidField(key)),
    }
}

pub fn decode(line: &[u8]) -> Result<Response, DecodeError> {
    if line.len() > MAX_RESPONSE { return Err(DecodeError::TooLong); }
    let raw = strict_json(line).map_err(|_| DecodeError::Json)?;
    let obj = raw.as_object().ok_or(DecodeError::InvalidField("object"))?;
    let ok = obj.get("ok").and_then(Value::as_bool).ok_or(DecodeError::InvalidField("ok"))?;
    let command = obj.get("cmd").and_then(Value::as_str).and_then(CommandName::parse)
        .ok_or(DecodeError::InvalidField("cmd"))?;
    let error = match (ok, obj.get("err")) {
        (true, None | Some(Value::Null)) => None,
        (false, Some(Value::String(v))) if !v.is_empty() => Some(v.clone()),
        _ => return Err(DecodeError::InvalidField("err")),
    };
    let source = number(obj, "source", 0, 255)?.map(Source::try_from).transpose()
        .map_err(|_| DecodeError::InvalidField("source"))?;
    let muted = match obj.get("muted") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_bool().ok_or(DecodeError::InvalidField("muted"))?),
    };
    let state = State { source, muted, volume: number(obj, "volume", 0, 100)?,
                        backlight: number(obj, "backlight", 1, 100)? };
    let volume_max = number(obj, "volumeMax", 100, 100)?;
    Ok(Response { command, ok, error, state, volume_max, raw })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn valid_state_and_extensions() {
        let r = decode(br#"{"ok":true,"cmd":"STATE","source":29,"volume":70,"volumeMax":100,"muted":false,"backlight":1,"extra":{"a":[1,true,null]}}"#).unwrap();
        assert_eq!(r.state.source, Some(Source::Dp));
        assert_eq!(r.state.volume, Some(70));
        assert_eq!(r.state.backlight, Some(1));
        assert_eq!(r.state.muted, Some(false));
        assert_eq!(r.volume_max, Some(100));
        assert_eq!(r.raw["extra"]["a"][0], 1);
    }
    #[test]
    fn optional_and_error() {
        let r = decode(br#"{"ok":false,"cmd":"VOLUME","err":"not_applied"}"#).unwrap();
        assert_eq!(r.error.as_deref(), Some("not_applied"));
        assert_eq!(r.state, State::default());
        assert!(decode(br#"{"ok":true,"cmd":"STATE","source":null,"err":null}"#).is_ok());
    }
    #[test]
    fn strict_types_and_ranges() {
        for input in [
            r#"{"ok":1,"cmd":"STATE"}"#,
            r#"{"ok":true,"cmd":"bad"}"#,
            r#"{"ok":true,"cmd":"STATE","volume":true}"#,
            r#"{"ok":true,"cmd":"STATE","volume":1.0}"#,
            r#"{"ok":true,"cmd":"STATE","volume":-1}"#,
            r#"{"ok":true,"cmd":"STATE","volume":101}"#,
            r#"{"ok":true,"cmd":"STATE","volumeMax":99}"#,
            r#"{"ok":true,"cmd":"STATE","backlight":0}"#,
            r#"{"ok":true,"cmd":"STATE","source":25}"#,
            r#"{"ok":true,"cmd":"STATE","muted":0}"#,
            r#"{"ok":true,"cmd":"STATE","err":"fail"}"#,
            r#"{"ok":false,"cmd":"STATE"}"#,
            r#"{"ok":false,"cmd":"STATE","err":""}"#,
        ] { assert!(decode(input.as_bytes()).is_err(), "{input}"); }
    }
    #[test]
    fn malformed_duplicate_and_nonstandard_json() {
        for input in [
            r#"{"ok":false,"ok":true,"cmd":"STATE"}"#,
            r#"{"ok":true,"cmd":"STATE","x":{"a":1,"a":2}}"#,
            r#"{"ok":true,"cmd":"STATE","x":[{"a":1,"a":2}]}"#,
            r#"{"ok":true,"cmd":"STATE","x":NaN}"#,
            r#"{"ok":true,"cmd":"STATE"} {}"#,
            r#"{"ok":true,"cmd":"STATE""#,
        ] { assert_eq!(decode(input.as_bytes()), Err(DecodeError::Json), "{input}"); }
        assert_eq!(decode(&[255]), Err(DecodeError::Json));
        assert_eq!(decode(&[b' '; MAX_RESPONSE+1]), Err(DecodeError::TooLong));
    }
    #[test]
    fn exact_frame_limit() {
        let mut line = br#"{"ok":true,"cmd":"PING"}"#.to_vec();
        line.resize(MAX_RESPONSE, b' ');
        assert!(decode(&line).is_ok());
        line.push(b' ');
        assert_eq!(decode(&line), Err(DecodeError::TooLong));
    }
}
