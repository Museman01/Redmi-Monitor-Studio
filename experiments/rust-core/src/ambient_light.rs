//! Fixture-only ambient-light planning and intended readback validation.
//! Source: GProCopilot 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d,
//! Copyright (c) 2026 silenceLee (MIT); AmbientLightView, ControlOptionCatalog, ControlPipeline and MonitorSession;
//! corresponding Python gpro_lighting_plan, gpro_light_sim and gpro_light_preview.
//! No scheduling, transport, settings update, or physical verification.

use serde::Serialize;
use serde_json::{Map, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Mode,
    Illumination,
    ColorTemp,
    ColorValue,
}

impl Field {
    pub fn setting(self) -> &'static str {
        match self {
            Self::Mode => "atmosphere_light_switcher_pm2",
            Self::Illumination => "atmosphere_light_illumination",
            Self::ColorTemp => "atmosphere_light_color_temp",
            Self::ColorValue => "atmosphere_light_color_value",
        }
    }
}

pub const MODE_OPTIONS: [(i32, &str); 5] = [
    (4, "关闭"), (0, "照明"), (2, "纯色"), (1, "屏幕同色"), (3, "七彩梦境"),
];
pub const COLOR_TEMP_OPTIONS: [(i32, &str); 3] = [(0, "2700K"), (1, "4000K"), (2, "6500K")];
pub const COLOR_OPTIONS: [(i32, &str); 5] = [
    (0, "冰蓝"), (1, "流金"), (2, "天青"), (3, "草地"), (4, "日落"),
];
pub const ILLUMINATION_UI_RANGE: std::ops::RangeInclusive<i32> = 1..=15;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Gate {
    pub monitor_control_allowed: bool,
    pub preset_busy: bool,
    /// Already-negotiated capability, e.g. FixtureSession::capability(ColorfulLed).
    pub colorful_led: bool,
}

impl Gate {
    pub fn enabled_fields(self, mode: Option<i32>) -> &'static [Field] {
        use Field::*;
        if !self.monitor_control_allowed || self.preset_busy || !self.colorful_led {
            return &[];
        }
        match mode {
            Some(0) => &[Mode, Illumination, ColorTemp],
            Some(2) => &[Mode, Illumination, ColorValue],
            _ => &[Mode],
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Settings {
    pub mode: Option<i32>,
    /// Device levels 0..=14, not screen backlight.
    pub illumination: Option<i32>,
    pub color_temp: Option<i32>,
    pub color_value: Option<i32>,
}

fn label<const N: usize>(options: &[(i32, &'static str); N], value: i32) -> Option<&'static str> {
    options.iter().find(|(id, _)| *id == value).map(|(_, name)| *name)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Preview {
    pub mode_label: String,
    pub illumination_visible: bool,
    pub illumination_ui: Option<i32>,
    pub color_temp_label: Option<&'static str>,
    pub color_label: Option<&'static str>,
}

impl Settings {
    pub fn preview(self) -> Preview {
        let illumination_visible = matches!(self.mode, Some(0 | 2));
        Preview {
            mode_label: match self.mode {
                None => "未知模式".into(),
                Some(mode) => label(&MODE_OPTIONS, mode).map(str::to_owned)
                    .unwrap_or_else(|| format!("模式 {mode}")),
            },
            illumination_visible,
            illumination_ui: self.illumination
                .filter(|value| illumination_visible && (0..=14).contains(value))
                .and_then(|value| value.checked_add(1)),
            color_temp_label: self.color_temp.filter(|_| self.mode == Some(0))
                .and_then(|value| label(&COLOR_TEMP_OPTIONS, value)),
            color_label: self.color_value.filter(|_| self.mode == Some(2))
                .and_then(|value| label(&COLOR_OPTIONS, value)),
        }
    }

    /// Decode only pinned settings, omitting invalid values instead of clamping.
    /// This is always an echo source, never independent confirmation.
    fn decode_mirror(settings: &Map<String, Value>) -> Self {
        let read = |field: Field, hi: i32| {
            let value = settings.get(field.setting())?;
            let n = if let Some(s) = value.as_str() {
                s.trim().parse::<i32>().ok()
            } else {
                value.as_i64().and_then(|n| i32::try_from(n).ok())
            }?;
            (0..=hi).contains(&n).then_some(n)
        };
        Self {
            mode: read(Field::Mode, 4),
            illumination: read(Field::Illumination, 14),
            color_temp: read(Field::ColorTemp, 2),
            color_value: read(Field::ColorValue, 4),
        }
    }

    fn update(self, field: Field, value: i32) -> Self {
        match field {
            Field::Mode => Self { mode: Some(value), ..self },
            Field::Illumination => Self { illumination: Some(value), ..self },
            Field::ColorTemp => Self { color_temp: Some(value), ..self },
            Field::ColorValue => Self { color_value: Some(value), ..self },
        }
    }
}

const PROTOCOL_MODES: [&str; 5] = ["lighting", "ambient", "solid", "cycle", "off"];

/// Payload interpretation only; this value is not a dispatchable request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Intent {
    pub mode: &'static str,
    pub illumination: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_temp: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_value: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    field: Field,
    value: i32,
    mode: i32,
    intent: Intent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanError {
    Disabled,
    UnknownMode,
    InvalidBaseline,
}

impl Plan {
    pub fn new(gate: Gate, baseline: Settings, current_mode: Option<i32>, field: Field, value: i32)
        -> Result<Self, PlanError>
    {
        if !gate.enabled_fields(current_mode).contains(&field) {
            return Err(PlanError::Disabled);
        }
        let illumination = baseline.illumination.unwrap_or(9);
        let temp = Some(baseline.color_temp.unwrap_or(1));
        let color = Some(baseline.color_value.unwrap_or(0));
        let (value, mode, illumination, color_temp, color_value) = match field {
            Field::Mode if (0..=4).contains(&value) => (value, value, illumination, temp, color),
            Field::Mode => return Err(PlanError::UnknownMode),
            Field::Illumination => {
                let raw = value.clamp(1, 15) - 1;
                // Field was enabled only when the observed mode was 0 or 2.
                (raw, current_mode.ok_or(PlanError::Disabled)?, raw, temp, color)
            }
            Field::ColorTemp => {
                let raw = value.clamp(0, 2);
                (raw, 0, illumination, Some(raw), None)
            }
            Field::ColorValue => {
                let raw = value.clamp(0, 4);
                (raw, 2, illumination, None, Some(raw))
            }
        };
        // Missing dependencies use the pinned fallbacks; malformed fixture
        // values are not a reason to invent more device-supported levels.
        if !(0..=14).contains(&illumination)
            || color_temp.is_some_and(|n| !(0..=2).contains(&n))
            || color_value.is_some_and(|n| !(0..=4).contains(&n))
        {
            return Err(PlanError::InvalidBaseline);
        }
        Ok(Self { field, value, mode, intent: Intent {
            mode: PROTOCOL_MODES[mode as usize], illumination, color_temp, color_value,
        }})
    }

    pub fn field(self) -> Field { self.field }
    pub fn raw_value(self) -> i32 { self.value }
    pub fn intent(self) -> Intent { self.intent }
    pub fn debounce_ms(self) -> u64 { if self.field == Field::Illumination { 60 } else { 0 } }

    /// Re-evaluate snapshot dependencies before admitting the synthetic result.
    pub fn still_eligible(self, gate: Gate, current_mode: Option<i32>) -> bool {
        gate.enabled_fields(current_mode).contains(&self.field)
            && (self.field == Field::Mode || current_mode == Some(self.mode))
    }

    /// None is not required for this active mode, not a demand that it be absent.
    pub fn expected(self) -> Settings {
        Settings {
            mode: Some(self.mode),
            illumination: matches!(self.mode, 0 | 2).then_some(self.intent.illumination),
            color_temp: self.intent.color_temp.filter(|_| self.mode == 0),
            color_value: self.intent.color_value.filter(|_| self.mode == 2),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestKey {
    pub session: u64,
    pub revision: u64,
}

/// Settings echo, with inseparable source and request identity. Decoded
/// fields are deliberately not exposed as input for independent verification.
///
/// ```compile_fail
/// use redmi_wire_core::ambient_light::{IndependentCapture, MirrorReadback, RequestKey};
/// fn relabel(key: RequestKey, echo: MirrorReadback) -> IndependentCapture {
///     IndependentCapture::from_trusted_fixture(key, echo.settings)
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MirrorReadback {
    key: RequestKey,
    settings: Settings,
}

impl MirrorReadback {
    pub fn decode(key: RequestKey, settings: &Map<String, Value>) -> Self {
        Self { key, settings: Settings::decode_mirror(settings) }
    }
}

/// Trusted synthetic fixture capture; not an authentication mechanism.
/// Only the fixture producer should construct this from an independently
/// supplied capture, using its original key, never from an echo or a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndependentCapture {
    key: RequestKey,
    settings: Settings,
}

impl IndependentCapture {
    pub fn from_trusted_fixture(key: RequestKey, settings: Settings) -> Self {
        Self { key, settings }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Evidence {
    Pending,
    AcknowledgedOnly,
    Rejected,
    Suspended,
    Stale,
    Unavailable,
    Mismatch,
    VerifiedOffline,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trial {
    key: RequestKey,
    plan: Plan,
    baseline: Settings,
    evidence: Evidence,
    acknowledged: Option<Settings>,
    mirror_proposal: Option<(&'static str, i32)>,
    confirmed: Option<Settings>,
}

impl Trial {
    pub fn begin(key: RequestKey, gate: Gate, baseline: Settings, current_mode: Option<i32>,
                 field: Field, value: i32) -> Result<Self, PlanError> {
        let plan = Plan::new(gate, baseline, current_mode, field, value)?;
        Ok(Self { key, plan, baseline, evidence: Evidence::Pending,
                  acknowledged: None, mirror_proposal: None, confirmed: None })
    }

    pub fn plan(&self) -> Plan { self.plan }
    pub fn evidence(&self) -> Evidence { self.evidence }
    /// Historical acknowledgment, retained for diagnostics even after staleness.
    /// Not a current observation; see independently_confirmed for fixture evidence.
    pub fn acknowledged(&self) -> Option<Settings> { self.acknowledged }
    pub fn mirror_proposal(&self) -> Option<(&'static str, String)> {
        self.mirror_proposal.map(|(key, value)| (key, value.to_string()))
    }
    pub fn independently_confirmed(&self) -> Option<Settings> { self.confirmed }

    // Deliberately match pinned Python: either an invalidated current key
    // or a foreign event retires this trial; a later match cannot revive it.
    fn stale(&mut self, current: RequestKey, event: RequestKey) -> bool {
        if self.key == current && self.key == event {
            return self.evidence == Evidence::Stale;
        }
        self.evidence = Evidence::Stale;
        self.mirror_proposal = None;
        self.confirmed = None;
        true
    }

    pub fn acknowledge(&mut self, current: RequestKey, event: RequestKey, accepted: bool,
                       gate: Gate, current_mode: Option<i32>) {
        if self.stale(current, event) || self.evidence != Evidence::Pending { return; }
        if !self.plan.still_eligible(gate, current_mode) {
            self.evidence = Evidence::Suspended;
        } else if !accepted {
            self.evidence = Evidence::Rejected;
        } else {
            self.evidence = Evidence::AcknowledgedOnly;
            self.acknowledged = Some(self.baseline.update(self.plan.field, self.plan.value));
            self.mirror_proposal = Some((self.plan.field.setting(), self.plan.value));
        }
    }

    pub fn observe_mirror(&mut self, current: RequestKey, echo: MirrorReadback) {
        // Even an exact echo cannot certify; only correlation can affect state.
        self.stale(current, echo.key);
    }

    pub fn observe_independent(&mut self, current: RequestKey, capture: IndependentCapture) {
        if self.stale(current, capture.key) || self.acknowledged.is_none() { return; }
        let snapshot = capture.settings;
        let expected = self.plan.expected();
        let fields = [
            (Field::Mode, expected.mode, snapshot.mode),
            (Field::Illumination, expected.illumination, snapshot.illumination),
            (Field::ColorTemp, expected.color_temp, snapshot.color_temp),
            (Field::ColorValue, expected.color_value, snapshot.color_value),
        ];
        self.confirmed = None;
        if fields.iter().any(|(_, target, actual)| target.is_some() && actual.is_none()) {
            self.evidence = Evidence::Unavailable;
        } else if fields.iter().any(|(_, target, actual)| target.is_some() && target != actual) {
            self.evidence = Evidence::Mismatch;
        } else {
            self.evidence = Evidence::VerifiedOffline;
            self.confirmed = Some(fields.into_iter().fold(self.baseline, |state, (field, value, _)| {
                match value {
                    Some(value) => state.update(field, value),
                    None => state,
                }
            }));
        }
    }
}
