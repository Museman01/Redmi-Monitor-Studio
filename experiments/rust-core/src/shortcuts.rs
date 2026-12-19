//! Offline shortcut state and command-intent planning. No keyboard or transport adapter.
//! GProCopilot 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d (MIT, Copyright (c) 2026
//! silenceLee): KeyboardShortcutsCard, ShortcutCaptureButton, GlobalShortcutRegistrar,
//! InputCoordinator and AppState. Compared with Python gpro_shortcut_policy at 46e0193.

use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const PREFERENCE_KEY: &str = "gpro.input.shortcuts";
const NONE: &str = "无";
const MODIFIERS: [&str; 4] = ["Cmd", "Ctrl", "Option", "Shift"];

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    LocalDimmingToggle,
    LocalDimmingCycle,
    AmbientLightToggle,
    AmbientLightCycle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidId,
    InvalidChord,
    MalformedSave,
    DuplicateId,
    Conflict(BindingId),
    MissingBinding,
    WrongState,
    StaleCapture,
    StaleRegistration,
    ControlUnavailable,
    PresetBusy,
    UnsupportedControl,
    InvalidLightMode,
}

/// A Codable UUID value. Parsing does not generate an ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BindingId([u8; 36]);

impl BindingId {
    pub fn parse(value: &str) -> Result<Self, Error> {
        let mut bytes: [u8; 36] = value.as_bytes().try_into().map_err(|_| Error::InvalidId)?;
        for (i, byte) in bytes.iter_mut().enumerate() {
            if if matches!(i, 8 | 13 | 18 | 23) { *byte != b'-' } else { !byte.is_ascii_hexdigit() } {
                return Err(Error::InvalidId);
            }
            byte.make_ascii_uppercase();
        }
        Ok(Self(bytes))
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).expect("UUID validated as ASCII")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chord {
    modifiers: u8,
    key: String,
}

impl Chord {
    /// The precedence is Cmd, Ctrl, Option, Shift. Win and Alt are aliases;
    /// match complete tokens, never substrings of an unsupported modifier.
    pub fn parse(modifier: &str, key: &str) -> Result<Self, Error> {
        let mut modifiers = 0;
        if modifier != NONE {
            for part in modifier.split('+').map(str::trim) {
                let bit = match part {
                    "Cmd" | "Win" => 1,
                    "Ctrl" => 2,
                    "Option" | "Alt" => 4,
                    "Shift" => 8,
                    _ => return Err(Error::InvalidChord),
                };
                if modifiers & bit != 0 {
                    return Err(Error::InvalidChord);
                }
                modifiers |= bit;
            }
        }
        let function = key.strip_prefix('F').and_then(|number| {
            let digits = number.strip_prefix('+').unwrap_or(number).trim_start_matches('0');
            match digits {
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "10" | "11" | "12" => Some(digits),
                _ => None,
            }
        });
        let key = if let Some(function) = function {
            format!("F{function}")
        } else if modifiers != 0 {
            if key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric() {
                key.to_ascii_uppercase()
            } else if matches!(key, "+" | "-" | "PageUp" | "PageDown" | "↑" | "↓" | "←" | "→") {
                key.into()
            } else {
                return Err(Error::InvalidChord);
            }
        } else {
            return Err(Error::InvalidChord);
        };
        Ok(Self { modifiers, key })
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn modifier(&self) -> String {
        if self.modifiers == 0 {
            return NONE.into();
        }
        MODIFIERS.iter().enumerate().filter_map(|(i, &name)| {
            (self.modifiers & (1 << i) != 0).then_some(name)
        }).collect::<Vec<_>>().join(" + ")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub id: BindingId,
    pub action: Action,
    pub chord: Option<Chord>,
}

#[derive(Deserialize, Serialize)]
struct Entry {
    id: String,
    action: Action,
    modifier: String,
    key: String,
}

/// Opaque in-process identities; two independent batches/captures cannot
/// accept each other's token even if every binding and chord is identical.
#[derive(Clone, Debug)]
struct Epoch(Arc<()>);

impl Epoch {
    fn new() -> Self {
        Self(Arc::new(()))
    }
    fn matches(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone, Debug)]
pub struct CaptureToken(Epoch);

#[derive(Clone, Debug)]
pub struct RegistrationToken {
    epoch: Epoch,
    index: usize,
}

#[derive(Clone, Debug)]
pub struct RegistrationCandidate {
    pub binding: Binding,
    pub token: RegistrationToken,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegistrationStatus {
    Pending,
    Registered,
    Unavailable,
}

struct RegistrationBatch {
    epoch: Epoch,
    candidates: Vec<Binding>,
    states: Vec<RegistrationStatus>,
}

#[derive(Default)]
pub struct ShortcutModel {
    saved: Vec<Binding>,
    editor_focused: bool,
    capture: Option<(CaptureToken, BindingId)>,
    registration: Option<RegistrationBatch>,
}

impl ShortcutModel {
    /// Transactional load: an invalid entry, unknown action, duplicate ID or
    /// equivalent chord rejects the entire fixture instead of activating a prefix.
    pub fn from_saved_json(json: &str) -> Result<Self, Error> {
        let mut model = Self::default();
        let entries: Vec<Entry> = serde_json::from_str(json).map_err(|_| Error::MalformedSave)?;
        for entry in entries {
            let id = BindingId::parse(&entry.id)?;
            let chord = if entry.key == NONE {
                None
            } else {
                Some(Chord::parse(&entry.modifier, &entry.key)?)
            };
            model.add(Binding { id, action: entry.action, chord })?;
        }
        Ok(model)
    }

    /// Serialize portable saved state only, never focus or registration results.
    pub fn saved_json(&self) -> Result<String, serde_json::Error> {
        let entries: Vec<_> = self.saved.iter().map(|b| Entry {
            id: b.id.as_str().into(),
            action: b.action,
            modifier: b.chord.as_ref().map_or_else(|| NONE.into(), Chord::modifier),
            key: b.chord.as_ref().map_or(NONE, Chord::key).into(),
        }).collect();
        serde_json::to_string(&entries)
    }

    pub fn saved(&self) -> &[Binding] {
        &self.saved
    }

    pub fn set_editor_focused(&mut self, focused: bool) {
        self.editor_focused = focused;
        if !focused {
            self.capture = None;
        }
    }

    fn check_chord(&self, id: BindingId, chord: Option<&Chord>) -> Result<(), Error> {
        if let Some(chord) = chord {
            if let Some(other) = self.saved.iter().find(|b| b.id != id && b.chord.as_ref() == Some(chord)) {
                return Err(Error::Conflict(other.id));
            }
        }
        Ok(())
    }

    fn locate(&self, id: BindingId) -> Result<usize, Error> {
        self.saved.iter().position(|b| b.id == id).ok_or(Error::MissingBinding)
    }

    pub fn add(&mut self, binding: Binding) -> Result<(), Error> {
        if self.saved.iter().any(|b| b.id == binding.id) {
            return Err(Error::DuplicateId);
        }
        self.check_chord(binding.id, binding.chord.as_ref())?;
        self.saved.push(binding);
        self.registration = None;
        Ok(())
    }

    pub fn remove(&mut self, id: BindingId) -> Result<(), Error> {
        let index = self.locate(id)?;
        self.saved.remove(index);
        self.registration = None;
        if self.capture.as_ref().is_some_and(|(_, row)| *row == id) {
            self.capture = None;
        }
        Ok(())
    }

    pub fn set_action(&mut self, id: BindingId, action: Action) -> Result<(), Error> {
        let index = self.locate(id)?;
        if self.saved[index].action != action {
            self.saved[index].action = action;
            self.registration = None;
        }
        Ok(())
    }

    fn set_chord(&mut self, id: BindingId, chord: Option<Chord>) -> Result<(), Error> {
        let index = self.locate(id)?;
        self.check_chord(id, chord.as_ref())?;
        if self.saved[index].chord != chord {
            self.saved[index].chord = chord;
            self.registration = None;
        }
        Ok(())
    }

    pub fn clear(&mut self, id: BindingId) -> Result<(), Error> {
        self.set_chord(id, None)?;
        if self.capture.as_ref().is_some_and(|(_, row)| *row == id) {
            self.capture = None;
        }
        Ok(())
    }

    pub fn begin_capture(&mut self, id: BindingId) -> Result<CaptureToken, Error> {
        if !self.editor_focused || self.capture.is_some() {
            return Err(Error::WrongState);
        }
        self.locate(id)?;
        let token = CaptureToken(Epoch::new());
        self.capture = Some((token.clone(), id));
        Ok(token)
    }

    fn capture_row(&self, token: &CaptureToken) -> Result<BindingId, Error> {
        match &self.capture {
            Some((active, row)) if active.0.matches(&token.0) => Ok(*row),
            _ => Err(Error::StaleCapture),
        }
    }

    pub fn cancel_capture(&mut self, token: &CaptureToken) -> Result<(), Error> {
        self.capture_row(token)?;
        self.capture = None;
        Ok(())
    }

    /// A rejected chord leaves the prior saved binding and capture intact.
    pub fn record(&mut self, token: &CaptureToken, modifier: &str, key: &str) -> Result<(), Error> {
        let id = self.capture_row(token)?;
        self.set_chord(id, Some(Chord::parse(modifier, key)?))?;
        self.capture = None;
        Ok(())
    }

    /// Replace only the synthetic desired registration batch. No OS operation.
    pub fn begin_registration(&mut self) -> Vec<RegistrationCandidate> {
        let epoch = Epoch::new();
        let candidates: Vec<_> = self.saved.iter().filter(|b| b.chord.is_some()).cloned().collect();
        self.registration = Some(RegistrationBatch {
            epoch: epoch.clone(),
            states: vec![RegistrationStatus::Pending; candidates.len()],
            candidates: candidates.clone(),
        });
        candidates.into_iter().enumerate().map(|(index, binding)| RegistrationCandidate {
            binding,
            token: RegistrationToken { epoch: epoch.clone(), index },
        }).collect()
    }

    pub fn invalidate_registration(&mut self) {
        self.registration = None;
    }

    fn batch(&self, token: &RegistrationToken) -> Result<&RegistrationBatch, Error> {
        self.registration.as_ref().filter(|batch| batch.epoch.matches(&token.epoch))
            .ok_or(Error::StaleRegistration)
    }

    pub fn registration_status(&self, token: &RegistrationToken) -> Result<RegistrationStatus, Error> {
        self.batch(token)?.states.get(token.index).copied().ok_or(Error::StaleRegistration)
    }

    /// A result belongs to exactly one candidate in one batch and is accepted once.
    pub fn finish_registration(&mut self, token: &RegistrationToken, accepted: bool) -> Result<(), Error> {
        if self.registration_status(token)? != RegistrationStatus::Pending {
            return Err(Error::WrongState);
        }
        let state = self.registration.as_mut().and_then(|batch| batch.states.get_mut(token.index))
            .ok_or(Error::StaleRegistration)?;
        *state = if accepted { RegistrationStatus::Registered } else { RegistrationStatus::Unavailable };
        Ok(())
    }

    /// Inactive editor/app focus does not block a global activation, but active
    /// chord recording does. The token must be for a currently accepted candidate.
    pub fn plan_activation(&self, token: &RegistrationToken, context: ControlContext)
        -> Result<Decision, Error>
    {
        if self.capture.is_some() || self.registration_status(token)? != RegistrationStatus::Registered {
            return Err(Error::WrongState);
        }
        let binding = self.batch(token)?.candidates.get(token.index).ok_or(Error::StaleRegistration)?;
        plan_action(binding.action, context)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ControlContext {
    pub can_control: bool,
    pub preset_busy: bool,
    pub local_dimming_supported: bool,
    pub colorful_led_supported: bool,
    pub dimming: Option<i32>,
    pub light_mode: Option<i32>,
    pub confirmed_light: Option<i32>,
    pub last_non_off: Option<i32>,
}

/// No arbitrary settings keys, OS actions, process commands or payloads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandIntent {
    LocalDimming(u8),
    AmbientLightMode(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decision {
    intent: CommandIntent,
    last_non_off: u8,
    hud: (&'static str, &'static str),
}

impl Decision {
    pub fn intent(self) -> CommandIntent { self.intent }

    pub fn memory_after_result(self, success: bool) -> u8 {
        match (success, self.intent) {
            (true, CommandIntent::AmbientLightMode(value @ 0..=3)) => value,
            _ => self.last_non_off,
        }
    }

    pub fn hud_after_result(self, success: bool) -> Option<(&'static str, &'static str)> {
        success.then_some(self.hud)
    }
}

/// Matches the pinned shortcut routes for recognized fixtures. Refuse invalid
/// ambient modes rather than interpreting them as additional device modes.
pub fn plan_action(action: Action, context: ControlContext) -> Result<Decision, Error> {
    use Action::*;
    if !context.can_control {
        return Err(Error::ControlUnavailable);
    }
    if context.preset_busy {
        return Err(Error::PresetBusy);
    }
    let remember = context.confirmed_light.filter(|value| (0..=3).contains(value))
        .or_else(|| context.last_non_off.filter(|value| (0..=3).contains(value)))
        .unwrap_or(0) as u8;
    let (intent, hud) = match action {
        LocalDimmingToggle | LocalDimmingCycle => {
            if !context.local_dimming_supported {
                return Err(Error::UnsupportedControl);
            }
            let current = context.dimming.unwrap_or(0).clamp(0, 3) as u8;
            let target = if action == LocalDimmingCycle { (current + 1) % 4 }
                else if current == 0 { 3 } else { 0 };
            (CommandIntent::LocalDimming(target), ("精密控光", ["关", "低", "中", "高"][target as usize]))
        }
        AmbientLightToggle | AmbientLightCycle => {
            if !context.colorful_led_supported {
                return Err(Error::UnsupportedControl);
            }
            let current = context.light_mode.unwrap_or(4);
            if !(0..=4).contains(&current) {
                return Err(Error::InvalidLightMode);
            }
            let target = if action == AmbientLightCycle { ((current + 1) % 5) as u8 }
                else if current == 4 { remember } else { 4 };
            let labels = ["照明", "屏幕同色", "纯色", "七彩梦境", "关闭"];
            (CommandIntent::AmbientLightMode(target), ("氛围灯", labels[target as usize]))
        }
    };
    Ok(Decision { intent, last_non_off: remember, hud })
}
