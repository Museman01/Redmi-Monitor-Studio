//! Offline portable library archives. Implements `backup`, `inspect`, and `restore` from
//! redmi_monitor/gpro_profile_backup.py at 46e01939865c12c9ce733152e87494bf2f5403b5.
//! Never edits a saved library or applies a profile, device state, or schedule.
mod casefold;

use super::{
    bounded_text, config, parse_with_float_policy, push_key, push_scalar, push_settings, required,
    DecodeError, Json, Object, MAX_BYTES, PORTABLE,
};
use std::collections::HashSet;

const FORMAT: &str = "redmi-monitor-studio.profile-library";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub profiles: usize,
    pub rules: usize,
}

pub fn backup(data: &[u8]) -> Result<(Vec<u8>, Counts), DecodeError> {
    let text = bounded_text(data)?;
    let doc = parse_with_float_policy(&text, false)?;
    let mut out = format!(r#"{{"format": "{FORMAT}", "library": "#);
    let counts = portable(&doc, false, Some(&mut out))?;
    out.push_str(", \"version\": 1}\n");
    if out.len() > MAX_BYTES {
        return Err(DecodeError::TooLarge);
    }
    Ok((out.into_bytes(), counts))
}

pub fn inspect(data: &[u8]) -> Result<Counts, DecodeError> {
    let text = bounded_text(data)?;
    let doc = parse_with_float_policy(&text, false)?;
    portable(unpack(&doc)?, true, None)
}

/// Decode a strict v1 portable archive into a standalone saved library, not
/// another envelope. I/O and no-clobber publication are the caller's job.
pub fn restore(data: &[u8]) -> Result<(Vec<u8>, Counts), DecodeError> {
    let text = bounded_text(data)?;
    let doc = parse_with_float_policy(&text, false)?;
    let mut out = String::new();
    let counts = portable(unpack(&doc)?, true, Some(&mut out))?;
    out.push('\n');
    if out.len() > MAX_BYTES {
        return Err(DecodeError::TooLarge);
    }
    Ok((out.into_bytes(), counts))
}

fn unpack<'doc, 'input>(doc: &'doc Json<'input>) -> Result<&'doc Json<'input>, DecodeError> {
    let archive = doc.object("archive")?;
    exactly(archive, &["format", "version", "library"], "archive")?;
    if !matches!(required(archive, "format")?, Json::Text(s) if s == FORMAT)
        || !matches!(required(archive, "version")?, Json::Integer("1"))
    {
        return Err(DecodeError::InvalidField("archive"));
    }
    required(archive, "library")
}

fn exactly(obj: &Object<'_>, keys: &[&str], field: &'static str) -> Result<(), DecodeError> {
    if obj.len() != keys.len() || keys.iter().any(|k| !obj.contains_key(*k)) {
        return Err(DecodeError::InvalidField(field));
    }
    Ok(())
}

fn trim(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
}

fn push_text(out: &mut String, key: &str, value: &str) {
    push_key(out, key);
    // JSON serialization of UTF-8 strings is infallible with serde_json.
    out.push_str(&serde_json::to_string(value).expect("serialize string"));
}

fn push_date(out: &mut String, value: &Json<'_>) -> Result<(), DecodeError> {
    match value {
        Json::Float(value) => {
            // Keep a float a float (including signed zero). Python and Rust
            // may pick different spellings of the same binary64 value.
            out.push_str(&serde_json::to_string(value).expect("serialize finite date"));
            Ok(())
        }
        value => push_scalar(out, value),
    }
}

/// Strict archives must already be portable, even when serializing a restore.
fn portable(
    doc: &Json<'_>,
    strict: bool,
    mut out: Option<&mut String>,
) -> Result<Counts, DecodeError> {
    let typed = config(doc)?;
    let library = doc.object("profile config")?;
    if strict {
        exactly(library, &["applicationIncomplete", "profiles", "rules"], "portable library")?;
        if typed.application_incomplete {
            return Err(DecodeError::InvalidField("portable library"));
        }
    }
    let profiles = required(library, "profiles")?.array("profiles")?;
    let rules = required(library, "rules")?.array("rules")?;
    let mut names = HashSet::new();
    let mut profile_ids = HashSet::new();
    let mut rule_ids = HashSet::new();
    if let Some(out) = out.as_deref_mut() {
        out.push_str(r#"{"applicationIncomplete": false, "profiles": ["#);
    }
    for (i, (row, profile)) in profiles.iter().zip(&typed.profiles).enumerate() {
        let row = row.object("profile")?;
        let id = profile.id.as_str();
        let name = trim(&profile.name);
        if id != trim(id) || !profile_ids.insert(id) || !names.insert(casefold::fold(name)) {
            return Err(DecodeError::InvalidField("duplicate or non-canonical profile id/name"));
        }
        let settings = required(row, "settings")?.object("settings")?;
        if strict {
            exactly(row, &["id", "name", "settings", "updatedAt"], "portable profile")?;
            if name != profile.name || settings.keys().any(|key| !PORTABLE.contains(&key.as_str())) {
                return Err(DecodeError::InvalidField("portable profile"));
            }
            if let Some(Json::Object(rgb)) = settings.get("rgbGains") {
                exactly(rgb, &["blue", "green", "red"], "portable rgbGains")?;
            }
        }
        if let Some(out) = out.as_deref_mut() {
            if i != 0 {
                out.push_str(", ");
            }
            out.push('{');
            push_text(out, "id", id);
            push_text(out, "name", name);
            push_key(out, "settings");
            push_settings(out, settings)?;
            push_key(out, "updatedAt");
            push_date(out, required(row, "updatedAt")?)?;
            out.push('}');
            if out.len() > MAX_BYTES {
                return Err(DecodeError::TooLarge);
            }
        }
    }
    if let Some(out) = out.as_deref_mut() {
        out.push_str(r#"], "rules": ["#);
    }
    for (i, (row, rule)) in rules.iter().zip(&typed.rules).enumerate() {
        let id = rule.id.as_str();
        if id != trim(id) || !rule_ids.insert(id) {
            return Err(DecodeError::InvalidField("duplicate or non-canonical rule id"));
        }
        if !profile_ids.contains(rule.profile_id.as_str()) {
            return Err(DecodeError::InvalidField("missing rule target profile"));
        }
        if strict {
            let row = row.object("rule")?;
            exactly(row, &["enabled", "id", "profileID", "window"], "portable rule")?;
            exactly(required(row, "window")?.object("window")?,
                &["endMinute", "startMinute"], "portable rule window")?;
        }
        if let Some(out) = out.as_deref_mut() {
            if i != 0 {
                out.push_str(", ");
            }
            out.push('{');
            push_key(out, "enabled");
            out.push_str(if rule.enabled { "true" } else { "false" });
            push_text(out, "id", id);
            push_text(out, "profileID", &rule.profile_id);
            push_key(out, "window");
            use std::fmt::Write;
            write!(out, r#"{{"endMinute": {}, "startMinute": {}}}}}"#,
                rule.window.end_minute, rule.window.start_minute).expect("write to string");
            if out.len() > MAX_BYTES {
                return Err(DecodeError::TooLarge);
            }
        }
    }
    if let Some(out) = out {
        out.push_str("]}");
    }
    Ok(Counts { profiles: profiles.len(), rules: rules.len() })
}
