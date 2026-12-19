//! Pure app preferences and reconnect-restore projection. No I/O or command generation.
//! See docs/preferences-policy.md for pinned sources and conservative differences.

use serde::{
    de::{value::MapAccessDeserializer, MapAccess, Visitor},
    Deserialize, Deserializer,
};
use serde_json::{Map, Value};

pub const APPEARANCE_KEY: &str = "gpro.ui.appearance";
pub const CLOSE_KEY: &str = "gpro.ui.closeBehavior";
pub const RESTORE_KEY: &str = "gpro.monitor.restoreOnConnect";
pub const LOGIN_DESIRED_KEY: &str = "gpro.autostart.desired";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CloseBehavior {
    #[default]
    CloseWindow,
    QuitApp,
}

impl CloseBehavior {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CloseWindow => "closeWindow",
            Self::QuitApp => "quitApp",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppPreferences {
    pub appearance: Appearance,
    pub close_behavior: CloseBehavior,
    pub restore_on_connect: bool,
    pub autostart_desired: Option<bool>,
}

impl Default for AppPreferences {
    fn default() -> Self {
        Self {
            appearance: Appearance::System,
            close_behavior: CloseBehavior::CloseWindow,
            restore_on_connect: true,
            autostart_desired: None,
        }
    }
}

impl AppPreferences {
    /// Compatibility projection for reading: wrong types/defaults do not turn
    /// an unset login intent into an explicit opt-out.
    pub fn from_values(values: &Map<String, Value>) -> Self {
        Self {
            appearance: match values.get(APPEARANCE_KEY).and_then(Value::as_str) {
                Some("light") => Appearance::Light,
                Some("dark") => Appearance::Dark,
                _ => Appearance::System,
            },
            close_behavior: match values.get(CLOSE_KEY).and_then(Value::as_str) {
                Some("quitApp") => CloseBehavior::QuitApp,
                _ => CloseBehavior::CloseWindow,
            },
            restore_on_connect: values.get(RESTORE_KEY).and_then(Value::as_bool).unwrap_or(true),
            autostart_desired: values.get(LOGIN_DESIRED_KEY).and_then(Value::as_bool),
        }
    }

    /// Validated allowlist projection, not a complete settings document or a
    /// replacement for one. Unknown settings never enter this output.
    pub fn allowed_values(self) -> Map<String, Value> {
        let mut values = Map::new();
        values.insert(APPEARANCE_KEY.into(), self.appearance.as_str().into());
        values.insert(CLOSE_KEY.into(), self.close_behavior.as_str().into());
        values.insert(RESTORE_KEY.into(), self.restore_on_connect.into());
        if let Some(desired) = self.autostart_desired {
            values.insert(LOGIN_DESIRED_KEY.into(), desired.into());
        }
        values
    }
}

/// Fresh evidence missing vs a known unsupported/unavailable value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Evidence<T> {
    #[default]
    Unknown,
    Unavailable,
    Known(T),
}

#[derive(Debug)]
pub struct SavedState {
    pub device_id: String,
    pub backlight: Option<u8>,
    pub volume: Option<u8>,
    pub muted: Option<bool>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ObservedState {
    pub backlight: Evidence<u8>,
    pub volume: Evidence<u8>,
    pub muted: Evidence<bool>,
}

#[derive(Debug)]
pub struct AttachedSnapshot {
    pub device_id: String,
    pub generation: u64,
    pub connected: bool,
    pub attached: bool,
    pub state: ObservedState,
}

/// The request identifies the presently selected device/session independently
/// from the snapshot; a saved state belongs to a device across generations.
/// Raw JSON callers should use [Self::from_json] for byte and domain checks.
/// There is no alternate inherent deserializer that accepts positional data:
///
/// ```compile_fail,E0599
/// use redmi_wire_core::preferences_policy::RestoreFixture;
/// let mut parser = serde_json::Deserializer::from_str("[]");
/// let _ = RestoreFixture::deserialize(&mut parser);
/// ```
#[derive(Debug)]
pub struct RestoreFixture {
    pub device_id: String,
    pub generation: u64,
    pub restore_on_connect: bool,
    pub brightness_follow_active: bool,
    pub profile_owns_backlight: bool,
    pub volume_set_may_unmute: bool,
    pub attached: AttachedSnapshot,
    pub saved: Option<SavedState>,
}

// Keep the generated field decoders private. Serde's remote derive emits an
// inherent deserializer; declaring it on a public fixture type would expose
// a second decoder that bypasses the shape check.
#[derive(Deserialize)]
#[serde(remote = "SavedState", deny_unknown_fields)]
struct SavedStateFields {
    device_id: String,
    backlight: Option<u8>,
    volume: Option<u8>,
    muted: Option<bool>,
}

#[derive(Deserialize)]
#[serde(remote = "ObservedState", deny_unknown_fields)]
struct ObservedStateFields {
    #[serde(default)]
    backlight: Evidence<u8>,
    #[serde(default)]
    volume: Evidence<u8>,
    #[serde(default)]
    muted: Evidence<bool>,
}

#[derive(Deserialize)]
#[serde(remote = "AttachedSnapshot", deny_unknown_fields)]
struct AttachedSnapshotFields {
    device_id: String,
    generation: u64,
    connected: bool,
    attached: bool,
    state: ObservedState,
}

#[derive(Deserialize)]
#[serde(remote = "RestoreFixture", deny_unknown_fields)]
struct RestoreFixtureFields {
    device_id: String,
    generation: u64,
    restore_on_connect: bool,
    brightness_follow_active: bool,
    profile_owns_backlight: bool,
    volume_set_may_unmute: bool,
    attached: AttachedSnapshot,
    saved: Option<SavedState>,
}

// A derived struct visitor accepts positional sequences as well as maps.
// Require a map at every fixture object node before delegating to its derived
// field decoder. Streaming keys preserve duplicate detection, including
// equivalent JSON spellings of the same key.
macro_rules! deserialize_object {
    ($ty:ident, $fields:ident) => {
        impl<'de> Deserialize<'de> for $ty {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                struct ObjectVisitor;

                impl<'de> Visitor<'de> for ObjectVisitor {
                    type Value = $ty;

                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.write_str("a fixture object")
                    }

                    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                        $fields::deserialize(MapAccessDeserializer::new(map))
                    }
                }

                deserializer.deserialize_map(ObjectVisitor)
            }
        }
    };
}

deserialize_object!(RestoreFixture, RestoreFixtureFields);
deserialize_object!(AttachedSnapshot, AttachedSnapshotFields);
deserialize_object!(ObservedState, ObservedStateFields);
deserialize_object!(SavedState, SavedStateFields);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreError {
    Malformed,
    WrongDevice,
    StaleSnapshot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldDecision<T> {
    NoSavedValue,
    Unknown,
    Unavailable,
    Unchanged,
    FollowOwns,
    ProfileOwns,
    MuteSafety,
    Target(T),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestorePreview {
    Disabled,
    Disconnected,
    NotAttached,
    NoSavedState,
    Fields {
        backlight: FieldDecision<u8>,
        volume: FieldDecision<u8>,
        mute: FieldDecision<bool>,
    },
}

impl RestoreFixture {
    /// Decode a bounded synthetic fixture. No path, no acquisition of live
    /// state, no timer, and no replayable transport commands.
    pub fn from_json(bytes: &[u8]) -> Result<Self, RestoreError> {
        if bytes.len() > 64 * 1024 {
            return Err(RestoreError::Malformed);
        }
        let fixture: Self = serde_json::from_slice(bytes).map_err(|_| RestoreError::Malformed)?;
        fixture.validate()?;
        Ok(fixture)
    }

    fn validate(&self) -> Result<(), RestoreError> {
        fn valid_id(id: &str) -> bool {
            !id.is_empty() && id.len() <= 128 && id.trim() == id && !id.chars().any(char::is_control)
        }
        fn levels(backlight: Option<u8>, volume: Option<u8>) -> bool {
            !backlight.is_some_and(|n| !(1..=100).contains(&n))
                && !volume.is_some_and(|n| n > 100)
        }
        fn known<T>(evidence: Evidence<T>) -> Option<T> {
            match evidence {
                Evidence::Known(value) => Some(value),
                _ => None,
            }
        }

        let state = self.attached.state;
        if self.generation == 0 || self.attached.generation == 0
            || !valid_id(&self.device_id) || !valid_id(&self.attached.device_id)
            || !levels(known(state.backlight), known(state.volume))
            || self.saved.as_ref().is_some_and(|saved| {
                !valid_id(&saved.device_id) || !levels(saved.backlight, saved.volume)
            })
        {
            return Err(RestoreError::Malformed);
        }

        if self.device_id != self.attached.device_id
            || self.saved.as_ref().is_some_and(|saved| self.device_id != saved.device_id)
        {
            return Err(RestoreError::WrongDevice);
        }
        if self.generation != self.attached.generation {
            return Err(RestoreError::StaleSnapshot);
        }
        Ok(())
    }

    pub fn preview(&self) -> Result<RestorePreview, RestoreError> {
        // Validate here too for fixtures constructed or changed programmatically.
        self.validate()?;
        if !self.restore_on_connect {
            return Ok(RestorePreview::Disabled);
        }
        if !self.attached.connected {
            return Ok(RestorePreview::Disconnected);
        }
        if !self.attached.attached {
            return Ok(RestorePreview::NotAttached);
        }
        let Some(saved) = self.saved.as_ref() else { return Ok(RestorePreview::NoSavedState) };
        if saved.backlight.is_none() && saved.volume.is_none() && saved.muted.is_none() {
            return Ok(RestorePreview::NoSavedState);
        }

        let current = self.attached.state;
        use FieldDecision::*;
        let backlight = match difference(saved.backlight, current.backlight) {
            // A policy owner suppresses a would-be restore; preserve absence,
            // unknown/unavailable and already-matching readings as such.
            Target(_) if self.brightness_follow_active => FollowOwns,
            Target(_) if self.profile_owns_backlight => ProfileOwns,
            decision => decision,
        };
        let volume = match difference(saved.volume, current.volume) {
            // Upstream avoids volume transitions when saved muted=true.
            // Also refuse an incidental unmute if saved/current evidence
            // cannot establish safety or the current mute should be preserved.
            Target(_) if self.volume_set_may_unmute && (
                saved.muted == Some(true)
                    || !matches!(current.muted, Evidence::Known(_))
                    || (saved.muted.is_none() && current.muted == Evidence::Known(true))
            ) => MuteSafety,
            decision => decision,
        };
        Ok(RestorePreview::Fields {
            backlight,
            volume,
            mute: difference(saved.muted, current.muted),
        })
    }
}

fn difference<T: Eq>(saved: Option<T>, current: Evidence<T>) -> FieldDecision<T> {
    use FieldDecision::*;
    match (saved, current) {
        (None, _) => NoSavedValue,
        (Some(_), Evidence::Unknown) => Unknown,
        (Some(_), Evidence::Unavailable) => Unavailable,
        (Some(target), Evidence::Known(value)) if target == value => Unchanged,
        (Some(target), Evidence::Known(_)) => Target(target),
    }
}
