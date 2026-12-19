//! Offline portable library archives: `backup`, `inspect`, `restore`, `merge-profile`, and `merge-rule`.
//! Python reference: redmi_monitor/gpro_profile_backup.py at 46e01939865c12c9ce733152e87494bf2f5403b5.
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RulePriority {
    Higher,
    Lower,
}

impl RulePriority {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Higher => "higher",
            Self::Lower => "lower",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum MergeError {
    NonportableBase,
    Invalid(DecodeError),
}

impl From<DecodeError> for MergeError {
    fn from(error: DecodeError) -> Self {
        Self::Invalid(error)
    }
}

const RUNTIME_FIELDS: [&str; 4] = ["activeProfileID", "activeDeviceIdentity", "baseline", "session"];

/// Copy one exact archived profile and its linked rules. Load the archive only
/// after checking the base, so invalid base data retains diagnostic precedence.
pub fn merge_profile(
    base_data: &[u8],
    load_archive: impl FnOnce() -> Option<Vec<u8>>,
    profile_id: &str,
    priority: RulePriority,
) -> Result<(Vec<u8>, Counts, usize), MergeError> {
    merge(base_data, load_archive, Selection::Profile(profile_id), priority)
}

/// Copy one exact archived rule, retargeting it to an existing base profile.
/// The source profile and its settings are not part of the transfer.
pub fn merge_rule(
    base_data: &[u8],
    load_archive: impl FnOnce() -> Option<Vec<u8>>,
    rule_id: &str,
    target_profile_id: &str,
    priority: RulePriority,
) -> Result<(Vec<u8>, Counts, usize), MergeError> {
    merge(base_data, load_archive, Selection::Rule { rule_id, target_profile_id }, priority)
}

enum Selection<'a> {
    Profile(&'a str),
    Rule { rule_id: &'a str, target_profile_id: &'a str },
}

fn merge(
    base_data: &[u8],
    load_archive: impl FnOnce() -> Option<Vec<u8>>,
    selection: Selection<'_>,
    priority: RulePriority,
) -> Result<(Vec<u8>, Counts, usize), MergeError> {
    let base_text = bounded_text(base_data)?;
    let mut base = parse_with_float_policy(&base_text, false)?;
    // Validate all fields whose shape is known, including runtime state that is
    // stripped. Projection also checks canonical IDs and cross-references.
    portable(&base, false, None)?;
    let Json::Object(library) = &mut base else { unreachable!("validated base") };
    for key in RUNTIME_FIELDS {
        library.remove(key);
    }
    library.insert("applicationIncomplete".into(), Json::Bool(false));
    // After stripping documented state, reject anything else the portable
    // serializer would discard or normalize, rather than silently losing it.
    if portable_shape(&base).is_err() {
        return Err(MergeError::NonportableBase);
    }

    let data = load_archive().ok_or(DecodeError::InvalidField("archive"))?;
    let text = bounded_text(&data)?;
    let archive = parse_with_float_policy(&text, false)?;
    let incoming = unpack(&archive)?;
    portable(incoming, true, None)?;
    let Json::Object(library) = &mut base else { unreachable!("validated base") };
    let incoming = incoming.object("portable library")?;
    let incoming_rules = required(incoming, "rules")?.array("rules")?;
    let Some(Json::Array(profiles)) = library.get_mut("profiles") else { unreachable!("validated base") };
    let added: Vec<_> = match selection {
        Selection::Profile(profile_id) => {
            let selected = required(incoming, "profiles")?.array("profiles")?.iter()
                .find(|row| row_matches(row, "id", profile_id))
                .ok_or(DecodeError::InvalidField("selected profile not found in archive"))?;
            profiles.push(selected.clone());
            incoming_rules.iter().filter(|row| row_matches(row, "profileID", profile_id))
                .cloned().collect()
        }
        Selection::Rule { rule_id, target_profile_id } => {
            let error = DecodeError::InvalidField("select an archived rule and an existing base profile");
            let selected = incoming_rules.iter().find(|row| row_matches(row, "id", rule_id))
                .ok_or_else(|| error.clone())?;
            if !profiles.iter().any(|row| row_matches(row, "id", target_profile_id)) {
                return Err(error.into());
            }
            let Json::Object(mut rule) = selected.clone() else { unreachable!("validated archive") };
            rule.insert("profileID".into(), Json::Text(target_profile_id.into()));
            vec![Json::Object(rule)]
        }
    };
    let added_count = added.len();
    let Some(Json::Array(rules)) = library.get_mut("rules") else { unreachable!("validated base") };
    // Last matching rule wins. Imported rows keep their relative order.
    match priority {
        RulePriority::Higher => rules.extend(added),
        RulePriority::Lower => { rules.splice(..0, added); }
    }
    // Revalidate the combination: catches IDs and Unicode casefolded names
    // that were unique within each library but now collide.
    let mut out = String::new();
    let counts = portable(&base, true, Some(&mut out))?;
    out.push('\n');
    if out.len() > MAX_BYTES {
        return Err(DecodeError::TooLarge.into());
    }
    Ok((out.into_bytes(), counts, added_count))
}

fn row_matches(row: &Json<'_>, key: &str, id: &str) -> bool {
    matches!(row, Json::Object(obj) if matches!(obj.get(key), Some(Json::Text(text)) if text == id))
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

fn portable_shape(doc: &Json<'_>) -> Result<(), DecodeError> {
    let library = doc.object("profile config")?;
    exactly(library, &["applicationIncomplete", "profiles", "rules"], "portable library")?;
    if !matches!(required(library, "applicationIncomplete")?, Json::Bool(false)) {
        return Err(DecodeError::InvalidField("portable library"));
    }
    for row in required(library, "profiles")?.array("profiles")? {
        let row = row.object("profile")?;
        exactly(row, &["id", "name", "settings", "updatedAt"], "portable profile")?;
        let name = required(row, "name")?.text("name")?;
        let settings = required(row, "settings")?.object("settings")?;
        if trim(&name) != name || settings.keys().any(|key| !PORTABLE.contains(&key.as_str())) {
            return Err(DecodeError::InvalidField("portable profile"));
        }
        if let Some(Json::Object(rgb)) = settings.get("rgbGains") {
            exactly(rgb, &["blue", "green", "red"], "portable rgbGains")?;
        }
    }
    for row in required(library, "rules")?.array("rules")? {
        let row = row.object("rule")?;
        exactly(row, &["enabled", "id", "profileID", "window"], "portable rule")?;
        exactly(required(row, "window")?.object("window")?,
            &["endMinute", "startMinute"], "portable rule window")?;
    }
    Ok(())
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
        portable_shape(doc)?;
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
    for (i, rule) in typed.rules.iter().enumerate() {
        let id = rule.id.as_str();
        if id != trim(id) || !rule_ids.insert(id) {
            return Err(DecodeError::InvalidField("duplicate or non-canonical rule id"));
        }
        if !profile_ids.contains(rule.profile_id.as_str()) {
            return Err(DecodeError::InvalidField("missing rule target profile"));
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
