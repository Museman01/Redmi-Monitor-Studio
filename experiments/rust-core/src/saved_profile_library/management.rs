//! Explicit in-memory preset and schedule edits, activation previews, and scoped file export.
//!
//! References: Python gpro_profile_store, gpro_profiles_cli,
//! gpro_automation_view and gpro_profile_plan_cli at
//! 46e01939865c12c9ce733152e87494bf2f5403b5; Swift ProfileCoordinator and
//! DisplayProfileStore and ProfileScheduleWindow at 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d.
//! Adapted from GProCopilot, copyright (c) 2026 silenceLee, MIT;
//! see third_party/gprocopilot/LICENSE.

use std::{
    collections::{BTreeMap, HashSet},
    ffi::OsStr,
    fmt, fs, io,
    path::Path,
    sync::Arc,
};

use serde::Serialize;
use serde_json::value::{to_raw_value, RawValue};

use super::{
    bounded_text, decode, parse_document, settings, DecodeError, Profile, SavedProfileLibrary, Window,
    DATE_LIMIT, MAX_BYTES, PORTABLE,
};
use crate::{local_file, picture::DynamicRange, saved_profile_plan, Source};

const BASELINE_ID: &str = "__baseline__";
const EXPORT_DRAFT_PREFIX: &str = ".gpro-library-";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    InvalidDocument(DecodeError),
    StaleOrForeignRevision,
    DuplicateProfileId,
    DuplicateRuleId,
    NameInUse,
    InvalidName,
    MissingProfile,
    MissingRule,
    InvalidWindow,
    InvalidPriority,
    EmptyRuleUpdate,
    InvalidId,
    IdAlreadyExists,
    IdReferenced,
    ApplicationIncomplete,
    InvalidDate,
    NonPortableSettings,
    InvalidAssignments,
    Encoding,
    Plan(saved_profile_plan::PlanError),
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDocument(error) => write!(f, "{error}"),
            Self::StaleOrForeignRevision => f.write_str("preset revision is stale or belongs to another editor"),
            Self::DuplicateProfileId => f.write_str("saved profile identifiers are ambiguous"),
            Self::DuplicateRuleId => f.write_str("saved rule identifiers are ambiguous"),
            Self::NameInUse => f.write_str("preset name is already used"),
            Self::InvalidName => f.write_str("invalid preset name"),
            Self::MissingProfile => f.write_str("no such saved profile"),
            Self::MissingRule => f.write_str("no such saved schedule rule"),
            Self::InvalidWindow => f.write_str("schedule minutes must be distinct and less than 1440"),
            Self::InvalidPriority => f.write_str("schedule move is outside the rule list"),
            Self::EmptyRuleUpdate => f.write_str("at least one schedule field must be supplied"),
            Self::InvalidId => f.write_str("invalid or reserved identifier"),
            Self::IdAlreadyExists => f.write_str("existing identifier cannot be overwritten"),
            Self::IdReferenced => f.write_str("identifier is referenced by saved state"),
            Self::ApplicationIncomplete => f.write_str("saved state reports an incomplete application"),
            Self::InvalidDate => f.write_str("invalid preset timestamp"),
            Self::NonPortableSettings => f.write_str("import must contain portable settings only"),
            Self::InvalidAssignments => f.write_str("unsupported, duplicate or invalid setting assignment"),
            Self::Encoding => f.write_str("could not encode preset draft"),
            Self::Plan(error) => write!(f, "could not explain selected preset: {error:?}"),
        }
    }
}

impl std::error::Error for EditError {}

impl From<DecodeError> for EditError {
    fn from(error: DecodeError) -> Self {
        Self::InvalidDocument(error)
    }
}

/// Export either rejected the snapshot or could not publish the selected name.
#[derive(Debug)]
pub enum ExportError {
    Snapshot(EditError),
    InvalidDestination,
    Io(io::Error),
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Snapshot(error) => write!(f, "{error}"),
            Self::InvalidDestination => f.write_str("expected a new ordinary file directly inside the selected export directory"),
            Self::Io(error) => write!(f, "could not publish preset library: {error}"),
        }
    }
}

impl std::error::Error for ExportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Snapshot(error) => Some(error),
            Self::Io(error) => Some(error),
            Self::InvalidDestination => None,
        }
    }
}

/// An opaque handle to one particular snapshot of one editor.
#[derive(Clone)]
pub struct Revision(Arc<()>);

type RawObject = BTreeMap<String, Box<RawValue>>;

/// Decoded read model and its complete admitted document, including extensions.
/// Admission does not attest provenance or infer an empty library on error.
pub struct Editor {
    revision: Revision,
    data: Vec<u8>,
    library: SavedProfileLibrary,
}

/// A proposed edit. There is no way to construct or modify its candidate
/// externally, and preparing/inspecting one does not modify the editor.
pub struct Draft {
    revision: Revision,
    data: Vec<u8>,
    library: SavedProfileLibrary,
    changed: bool,
}

impl Draft {
    pub fn preview(&self) -> &SavedProfileLibrary {
        &self.library
    }

    pub fn changed(&self) -> bool {
        self.changed
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Edit<'a> {
    /// Accept only the settings allowlist, e.g. a capture or settings export.
    Insert { id: &'a str, name: &'a str, settings_json: &'a [u8], updated_at: f64 },
    /// Copy one saved settings object, including its extensions; no rules or binding.
    ClonePreset { source_id: &'a str, id: &'a str, name: &'a str, updated_at: f64 },
    Rename { id: &'a str, name: &'a str, updated_at: f64 },
    /// Apply an explicit atomic batch of scalar assignments, never a blanket overwrite.
    SetSettings { id: &'a str, assignments: &'a [Assignment<'a>], updated_at: f64 },
    /// Delete only an unreferenced preset; never cascade into schedule or device state.
    Delete { id: &'a str },
    /// Edit the saved rule list without running, starting or resetting a scheduler.
    Schedule(RuleEdit<'a>),
}

/// A rule's stable ID never changes. The list is ordered from lowest to highest priority.
#[derive(Debug, Clone, Copy)]
pub enum RuleEdit<'a> {
    /// Add a new rule at highest priority. Never overwrite or implicitly enable one.
    Insert { id: &'a str, profile_id: &'a str, window: Window, enabled: bool },
    /// Replace only explicitly supplied fields of a rule. The window is one atomic field.
    Update {
        id: &'a str,
        profile_id: Option<&'a str>,
        window: Option<Window>,
        enabled: Option<bool>,
    },
    /// Move toward higher priority with a positive offset, lower with a negative one.
    Move { id: &'a str, offset: isize },
    /// Remove the rule, but never a saved session or its target.
    Delete { id: &'a str },
}

#[derive(Debug, Clone, Copy)]
pub struct Assignment<'a> {
    pub field: &'a str,
    pub value: Value,
}

#[derive(Debug, Clone, Copy)]
pub enum Value {
    Integer(i64),
    Boolean(bool),
    /// Explicit null (distinct on the wire from removal or leaving as-is).
    Null,
    Omit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivationPreview {
    pub target_id: String,
    pub saved_application_incomplete: bool,
    pub report: saved_profile_plan::Report,
}

impl Editor {
    pub fn admit(data: &[u8]) -> Result<Self, EditError> {
        let library = decode(data)?;
        Ok(Self { revision: Revision(Arc::new(())), data: data.to_vec(), library })
    }

    pub fn current(&self) -> &SavedProfileLibrary {
        &self.library
    }

    /// Current admitted bytes. On a changed edit the edited containers are
    /// reserialized as UTF-8; untouched JSON values retain their original tokens.
    pub fn bytes(&self) -> &[u8] {
        &self.data
    }

    pub fn revision(&self) -> Revision {
        self.revision.clone()
    }

    fn require_revision(&self, revision: &Revision) -> Result<(), EditError> {
        if Arc::ptr_eq(&self.revision.0, &revision.0) {
            Ok(())
        } else {
            Err(EditError::StaleOrForeignRevision)
        }
    }

    pub fn selected(&self, id: &str) -> Result<&Profile, EditError> {
        Ok(&self.library.profiles[self.index(id)?])
    }

    fn index(&self, id: &str) -> Result<usize, EditError> {
        check_id(id)?;
        let mut matching = self.library.profiles.iter().enumerate().filter(|(_, p)| p.id == id);
        let (index, _) = matching.next().ok_or(EditError::MissingProfile)?;
        if matching.next().is_some() {
            return Err(EditError::DuplicateProfileId);
        }
        Ok(index)
    }

    fn live_reference(&self, id: &str) -> bool {
        self.library.active_profile_id.as_deref() == Some(id)
            || self.library.session.as_ref().is_some_and(|session| {
                session.applied_target_id == id || session.previous_profile_id.as_deref() == Some(id)
            })
    }

    fn referenced(&self, id: &str) -> bool {
        self.live_reference(id) || self.library.rules.iter().any(|rule| rule.profile_id == id)
    }

    fn check_uniqueness(&self) -> Result<(), EditError> {
        let mut ids = HashSet::new();
        if self.library.profiles.iter().any(|row| !ids.insert(row.id.as_str())) {
            return Err(EditError::DuplicateProfileId);
        }
        ids.clear();
        if self.library.rules.iter().any(|row| !ids.insert(row.id.as_str())) {
            return Err(EditError::DuplicateRuleId);
        }
        Ok(())
    }

    pub fn prepare(&self, expected: &Revision, edit: Edit<'_>) -> Result<Draft, EditError> {
        self.require_revision(expected)?;
        self.check_uniqueness()?;
        let text = bounded_text(&self.data)?;
        let mut root: RawObject = parse_raw(&text)?;
        if let Edit::Schedule(edit) = edit {
            return self.prepare_rule(expected, root, edit);
        }
        let mut rows: Vec<Box<RawValue>> = parse_raw(root["profiles"].get())?;
        match edit {
            Edit::Insert { id, name, settings_json, updated_at } => {
                let mut row = self.new_row(id, name, updated_at)?;
                row.insert("settings".into(), import_settings(settings_json)?);
                rows.push(raw(&row)?);
            }
            Edit::ClonePreset { source_id, id, name, updated_at } => {
                let mut row = self.new_row(id, name, updated_at)?;
                let source: RawObject = parse_raw(rows[self.index(source_id)?].get())?;
                row.insert("settings".into(), source["settings"].clone());
                rows.push(raw(&row)?);
            }
            Edit::Rename { id, name, updated_at } => {
                let index = self.index(id)?;
                let name = self.check_name(name, Some(id))?;
                let date = date(updated_at)?;
                if self.library.profiles[index].name == name {
                    return Ok(self.unchanged());
                }
                let mut row: RawObject = parse_raw(rows[index].get())?;
                row.insert("name".into(), raw(name)?);
                row.insert("updatedAt".into(), date);
                rows[index] = raw(&row)?;
            }
            Edit::SetSettings { id, assignments, updated_at } => {
                let index = self.index(id)?;
                if self.library.application_incomplete {
                    return Err(EditError::ApplicationIncomplete);
                }
                if self.live_reference(id) {
                    return Err(EditError::IdReferenced);
                }
                let mut row: RawObject = parse_raw(rows[index].get())?;
                let mut saved: RawObject = parse_raw(row["settings"].get())?;
                let date = date(updated_at)?;
                if !apply_assignments(&mut saved, assignments)? {
                    return Ok(self.unchanged());
                }
                row.insert("settings".into(), raw(&saved)?);
                row.insert("updatedAt".into(), date);
                rows[index] = raw(&row)?;
            }
            Edit::Delete { id } => {
                let index = self.index(id)?;
                if self.referenced(id) {
                    return Err(EditError::IdReferenced);
                }
                rows.remove(index);
            }
            Edit::Schedule(_) => unreachable!("schedule edits use their own rule list"),
        }
        root.insert("profiles".into(), raw(&rows)?);
        Self::candidate(expected, root)
    }

    fn rule_index(&self, id: &str) -> Result<usize, EditError> {
        check_id(id)?;
        self.library.rules.iter().position(|row| row.id == id).ok_or(EditError::MissingRule)
    }

    fn session_references_rule(&self, id: &str) -> bool {
        self.library.session.as_ref().is_some_and(|session| session.rule_id == id)
    }

    // Called only after the common revision and uniqueness gates.
    fn prepare_rule(&self, expected: &Revision, mut root: RawObject, edit: RuleEdit<'_>) -> Result<Draft, EditError> {
        let mut rows: Vec<Box<RawValue>> = parse_raw(root["rules"].get())?;
        match edit {
            RuleEdit::Insert { id, profile_id, window, enabled } => {
                check_id(id)?;
                if self.library.rules.iter().any(|rule| rule.id == id) {
                    return Err(EditError::IdAlreadyExists);
                }
                // Do not silently adopt an existing dangling session reference.
                if self.session_references_rule(id) {
                    return Err(EditError::IdReferenced);
                }
                self.index(profile_id)?;
                check_window(window)?;
                let row = BTreeMap::from([
                    ("id", raw(id)?),
                    ("profileID", raw(profile_id)?),
                    ("window", updated_window(RawObject::new(), window, None)?),
                    ("enabled", raw(&enabled)?),
                ]);
                rows.push(raw(&row)?);
            }
            RuleEdit::Update { id, profile_id, window, enabled } => {
                let at = self.rule_index(id)?;
                if profile_id.is_none() && window.is_none() && enabled.is_none() {
                    return Err(EditError::EmptyRuleUpdate);
                }
                let existing = &self.library.rules[at];
                self.index(profile_id.unwrap_or(&existing.profile_id))?;
                if let Some(window) = window {
                    check_window(window)?;
                }
                let profile_id = profile_id.filter(|id| *id != existing.profile_id);
                let window = window.filter(|window| *window != existing.window);
                let enabled = enabled.filter(|enabled| *enabled != existing.enabled);
                if profile_id.is_none() && window.is_none() && enabled.is_none() {
                    return Ok(self.unchanged());
                }
                // The saved session is custody evidence, never implicit mutable state.
                if self.session_references_rule(id) {
                    return Err(EditError::IdReferenced);
                }
                let mut row: RawObject = parse_raw(rows[at].get())?;
                if let Some(profile_id) = profile_id {
                    row.insert("profileID".into(), raw(profile_id)?);
                }
                if let Some(window) = window {
                    row.insert("window".into(), updated_window(parse_raw(row["window"].get())?, window, Some(existing.window))?);
                }
                if let Some(enabled) = enabled {
                    row.insert("enabled".into(), raw(&enabled)?);
                }
                rows[at] = raw(&row)?;
            }
            RuleEdit::Move { id, offset } => {
                let at = self.rule_index(id)?;
                self.index(&self.library.rules[at].profile_id)?;
                let to = at.checked_add_signed(offset).filter(|&to| to < rows.len())
                    .ok_or(EditError::InvalidPriority)?;
                if at == to {
                    return Ok(self.unchanged());
                }
                let row = rows.remove(at);
                rows.insert(to, row);
            }
            RuleEdit::Delete { id } => {
                let at = self.rule_index(id)?;
                if self.session_references_rule(id) {
                    return Err(EditError::IdReferenced);
                }
                // An explicit deletion can remove a dangling target without a cascade.
                rows.remove(at);
            }
        }
        root.insert("rules".into(), raw(&rows)?);
        Self::candidate(expected, root)
    }

    fn candidate(expected: &Revision, root: RawObject) -> Result<Draft, EditError> {
        let data = serde_json::to_vec(&root).map_err(|_| EditError::Encoding)?;
        let library = decode(&data)?;
        Ok(Draft { revision: expected.clone(), data, library, changed: true })
    }

    fn unchanged(&self) -> Draft {
        Draft {
            revision: self.revision(),
            data: self.data.clone(),
            library: self.library.clone(),
            changed: false,
        }
    }

    /// Consume a draft only against its original, still-current snapshot.
    /// This replaces data in this Rust value, not a file or any shared store.
    pub fn commit(&mut self, draft: Draft) -> Result<bool, EditError> {
        self.require_revision(&draft.revision)?;
        if !draft.changed {
            return Ok(false);
        }
        self.data = draft.data;
        self.library = draft.library;
        self.revision = Revision(Arc::new(()));
        Ok(true)
    }

    /// Publish the exact committed bytes at one explicitly selected new file.
    ///
    /// Both paths must be absolute, with native separators and no redundant
    /// separators or dot components. A non-root scope cannot end with a
    /// separator. The destination must be a direct child of the supplied,
    /// already-existing ordinary directory; private staging names are reserved.
    /// Symlinks/reparse
    /// points and existing destination entries (including dangling links) are
    /// refused. There is no default path, alternate name, or archive projection.
    /// This full snapshot can contain local device state as well as presets.
    ///
    /// Use a trusted stationary directory (including its ancestors) not subject
    /// to concurrent renames/replacement. Like the shared local-file writer,
    /// this operation does not detect mounts or promise crash durability.
    pub fn export_new(
        &self,
        expected: &Revision,
        scope: &Path,
        destination: &Path,
    ) -> Result<(), ExportError> {
        self.require_revision(expected).map_err(ExportError::Snapshot)?;
        self.check_uniqueness().map_err(ExportError::Snapshot)?;
        let filename = destination.file_name().ok_or(ExportError::InvalidDestination)?;
        if !canonical_scope_spelling(scope)
            || !local_file::is_explicit_local_path(destination.as_os_str())
            || destination.parent().map(Path::as_os_str) != Some(scope.as_os_str())
            || destination.as_os_str() != scope.join(filename).as_os_str()
            || !ordinary_name(filename)
            || filename.as_encoded_bytes().get(..EXPORT_DRAFT_PREFIX.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(EXPORT_DRAFT_PREFIX.as_bytes()))
        {
            return Err(ExportError::InvalidDestination);
        }

        // Inspect top-down, refusing even symlink/reparse aliases that would
        // canonicalize back into the scope. Then use the selected spelling
        // only (Windows canonicalization would introduce a device prefix).
        let ancestors: Vec<_> = scope.ancestors().collect();
        for parent in ancestors.into_iter().rev() {
            let info = fs::symlink_metadata(parent).map_err(ExportError::Io)?;
            if !info.is_dir() || info.file_type().is_symlink() {
                return Err(ExportError::InvalidDestination);
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
                if info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    return Err(ExportError::InvalidDestination);
                }
            }
        }
        local_file::write_new(destination, self.bytes(), MAX_BYTES, EXPORT_DRAFT_PREFIX)
            .map_err(ExportError::Io)
    }

    /// Hypothetical application only. The baseline is an explicitly selected
    /// saved profile, not the current device or a guessed active baseline.
    /// This report cannot mark a preset active or authorize a later operation.
    pub fn preview_activation(
        &self,
        expected: &Revision,
        target_id: &str,
        baseline_id: Option<&str>,
        source: Source,
        signal: DynamicRange,
        include_backlight: bool,
    ) -> Result<ActivationPreview, EditError> {
        self.require_revision(expected)?;
        self.index(target_id)?;
        if let Some(id) = baseline_id {
            self.index(id)?;
        }
        let report = saved_profile_plan::explain_saved(
            &self.library, target_id, baseline_id, source, signal, include_backlight,
        ).map_err(EditError::Plan)?;
        Ok(ActivationPreview {
            target_id: target_id.to_owned(),
            saved_application_incomplete: self.library.application_incomplete,
            report,
        })
    }

    fn new_row(&self, id: &str, name: &str, updated_at: f64) -> Result<RawObject, EditError> {
        check_id(id)?;
        if self.library.application_incomplete {
            return Err(EditError::ApplicationIncomplete);
        }
        if self.library.profiles.iter().any(|p| p.id == id) {
            return Err(EditError::IdAlreadyExists);
        }
        // Do not silently heal a dangling rule or a stale active/session binding.
        if self.referenced(id) {
            return Err(EditError::IdReferenced);
        }
        let name = self.check_name(name, None)?;
        Ok(BTreeMap::from([
            ("id".into(), raw(id)?),
            ("name".into(), raw(name)?),
            ("updatedAt".into(), date(updated_at)?),
        ]))
    }

    fn check_name<'a>(&self, name: &'a str, except: Option<&str>) -> Result<&'a str, EditError> {
        let name = trim(name);
        if name.is_empty() || name.len() > MAX_BYTES {
            return Err(EditError::InvalidName);
        }
        let key = name.to_uppercase();
        if self.library.profiles.iter().any(|p| {
            Some(p.id.as_str()) != except && trim(&p.name).to_uppercase() == key
        }) {
            return Err(EditError::NameInUse);
        }
        Ok(name)
    }
}

// Validate the raw spelling before Path can normalize repeated separators
// or interior "." components. Root is the only valid trailing separator;
// Windows additionally requires an ordinary absolute drive path (not UNC,
// verbatim, device namespace, root-relative, or drive-relative).
fn canonical_scope_spelling(scope: &Path) -> bool {
    let raw = scope.as_os_str().as_encoded_bytes();
    #[cfg(windows)]
    let prefix_len = match raw {
        [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic() => 3,
        _ => return false,
    };
    #[cfg(not(windows))]
    let prefix_len = match raw {
        [b'/', ..] => 1,
        _ => return false,
    };
    let rest = &raw[prefix_len..];
    #[cfg(windows)]
    if rest.contains(&b'/') {
        return false;
    }
    // Use ordinary_name on OS strings (not decoded path bytes), preserving
    // non-Unicode native names while rejecting incompatible characters.
    rest.is_empty()
        || (rest.split(|&byte| byte == std::path::MAIN_SEPARATOR as u8)
            .all(|part| !part.is_empty() && part != b"." && part != b"..")
            && scope.components().all(|part| match part {
                std::path::Component::Normal(name) => ordinary_name(name),
                _ => true,
            }))
}

// Refuse stream/device syntax, alternate separators, and trailing-dot/space
// aliases across hosts rather than silently exporting under a different name.
fn ordinary_name(name: &OsStr) -> bool {
    let bytes = name.as_encoded_bytes();
    if bytes.last().is_none_or(|b| matches!(b, b'.' | b' '))
        || bytes.iter().any(|b| *b < 32 || b"\\/:*?\"<>|".contains(b))
    {
        return false;
    }
    let stem = name.to_string_lossy();
    let stem = stem.split('.').next().unwrap_or("").trim_end_matches(' ').to_ascii_uppercase();
    !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        && !["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(prefix).is_some_and(|suffix| {
                matches!(suffix, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
            })
        })
}

fn trim(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
}

fn check_id(id: &str) -> Result<(), EditError> {
    if trim(id).is_empty() || trim(id) == BASELINE_ID || id.len() > MAX_BYTES {
        return Err(EditError::InvalidId);
    }
    Ok(())
}

fn check_window(window: Window) -> Result<(), EditError> {
    if window.start_minute >= 1440 || window.end_minute >= 1440 || window.start_minute == window.end_minute {
        return Err(EditError::InvalidWindow);
    }
    Ok(())
}

fn updated_window(mut fields: RawObject, window: Window, previous: Option<Window>) -> Result<Box<RawValue>, EditError> {
    if previous.is_none_or(|old| old.start_minute != window.start_minute) {
        fields.insert("startMinute".into(), raw(&window.start_minute)?);
    }
    if previous.is_none_or(|old| old.end_minute != window.end_minute) {
        fields.insert("endMinute".into(), raw(&window.end_minute)?);
    }
    raw(&fields)
}

fn date(date: f64) -> Result<Box<RawValue>, EditError> {
    if !(-DATE_LIMIT..=DATE_LIMIT).contains(&date) {
        return Err(EditError::InvalidDate);
    }
    raw(&date)
}

fn raw(value: &(impl Serialize + ?Sized)) -> Result<Box<RawValue>, EditError> {
    to_raw_value(value).map_err(|_| EditError::Encoding)
}

fn parse_raw<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, EditError> {
    serde_json::from_str(text).map_err(|_| EditError::Encoding)
}

fn import_settings(bytes: &[u8]) -> Result<Box<RawValue>, EditError> {
    let text = bounded_text(bytes)?;
    let document = parse_document(&text)?;
    settings(&document)?;
    let members = document.object("settings")?;
    if members.keys().any(|key| !PORTABLE.contains(&key.as_str()))
        || matches!(members.get("rgbGains"), Some(super::Json::Object(rgb))
            if rgb.keys().any(|key| !matches!(key.as_str(), "red" | "green" | "blue")))
    {
        return Err(EditError::NonPortableSettings);
    }
    RawValue::from_string(text.into_owned()).map_err(|_| EditError::Encoding)
}

fn apply_assignments(saved: &mut RawObject, assignments: &[Assignment<'_>]) -> Result<bool, EditError> {
    let mut distinct = HashSet::new();
    let mut changed = false;
    for &Assignment { field, value } in assignments {
        let optional = match field {
            "backlight" | "lowBlueLight" | "gamma" | "gammaOffset" | "blackStretch"
            | "hdmiRgbRange" => true,
            "brightness" | "contrast" | "saturation" | "hue" | "sharpness" | "localDimming"
            | "dynamicDefinition" | "responseTime" | "colorSpace" | "lightSensor" => false,
            _ => return Err(EditError::InvalidAssignments),
        };
        if !distinct.insert(field) {
            return Err(EditError::InvalidAssignments);
        }
        let replacement = match value {
            Value::Integer(value) if field != "lightSensor" => Some(raw(&value)?),
            Value::Boolean(value) if field == "lightSensor" => Some(raw(&value)?),
            Value::Null if optional => Some(raw(&())?),
            Value::Omit if optional => None,
            _ => return Err(EditError::InvalidAssignments),
        };
        if let Some(replacement) = replacement {
            if saved.get(field).is_none_or(|old| old.get() != replacement.get()) {
                saved.insert(field.into(), replacement);
                changed = true;
            }
        } else {
            changed |= saved.remove(field).is_some();
        }
    }
    if distinct.is_empty() {
        return Err(EditError::InvalidAssignments);
    }
    Ok(changed)
}
