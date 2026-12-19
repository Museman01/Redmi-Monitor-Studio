//! Offline D06 projection; no backend, device I/O, or authorization.
//! Catalog adapted from GProCopilot v1.0.6 (6786a876…), copyright (c) 2026 silenceLee,
//! MIT; see third_party/gprocopilot/LICENSE at the repository root.

use crate::picture::Capability;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Field {
    PictureMode, Backlight, Brightness, Contrast, LocalDimming, HdrToneMapping,
    Saturation, Hue, ColorTemp, RedGain, GreenGain, BlueGain, Gamut,
    Sharpness, DynamicDefinition, ResponseTime,
}

use Field::*;
const ORDER: &[Field] = &[
    PictureMode, Backlight, Brightness, Contrast, LocalDimming, HdrToneMapping,
    Saturation, Hue, ColorTemp, RedGain, GreenGain, BlueGain, Gamut,
    Sharpness, DynamicDefinition, ResponseTime,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptionItem {
    pub value: i32,
    pub label: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Domain {
    Choices(Vec<OptionItem>),
    Slider(Capability),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Observation {
    Missing,
    /// Remains separate from selectable options (e.g. an upstream hidden scene).
    Observed { value: i32, label: Option<&'static str>, in_domain: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Unsupported,
    DependencyUnknown,
    Inactive,
    NoCompatibleDomain,
    Available { domain: Domain, observation: Observation, advertised_writable: bool },
}

fn accepts(cap: Capability, value: i32) -> bool {
    cap.step > 0 && value >= cap.min && value <= cap.max
        && (i64::from(value) - i64::from(cap.min)) % i64::from(cap.step) == 0
}

fn intersect(cap: Capability, min: i32, max: i32) -> Option<Capability> {
    if cap.step == 0 { return None; }
    let lo = i64::from(min.max(cap.min));
    let hi = i64::from(max.min(cap.max));
    let step = i64::from(cap.step);
    let first = lo + (i64::from(cap.min) - lo).rem_euclid(step);
    (first <= hi).then(|| Capability {
        min: first as i32, max: (hi - (hi - first) % step) as i32, ..cap
    })
}

pub fn hdr_state(signal: Option<bool>, mode: Option<i32>) -> Option<bool> {
    signal.or_else(|| {
        let value = mode?;
        match value {
            7 | 10..=20 | 22..=24 => Some(true),
            0..=6 | 21 => Some(false),
            _ => None,
        }
    })
}

enum Spec {
    Choices(&'static [OptionItem]),
    Slider(i32, i32),
}

fn spec(field: Field, hdr: Option<bool>, color: Option<i32>) -> Result<Spec, State> {
    use Spec::*;
    Ok(match field {
        PictureMode => Choices(if hdr.ok_or(State::DependencyUnknown)? { HDR_MODES } else { SDR_MODES }),
        HdrToneMapping => {
            if !hdr.ok_or(State::DependencyUnknown)? { return Err(State::Inactive); }
            Choices(HDR_TONE_MAPPING)
        }
        RedGain | GreenGain | BlueGain => {
            if color.ok_or(State::DependencyUnknown)? != 3 { return Err(State::Inactive); }
            Slider(524, 1524)
        }
        Backlight => Slider(1, 100),
        Brightness | Contrast | Saturation | Hue | Sharpness => Slider(0, 100),
        LocalDimming => Choices(LOCAL_DIMMING),
        ColorTemp => Choices(COLOR_TEMP),
        Gamut => Choices(GAMUT),
        DynamicDefinition => Choices(DYNAMIC_DEFINITION),
        ResponseTime => Choices(RESPONSE_TIME),
    })
}

/// The caller supplies one context's negotiated capabilities and fresh observed
/// scene-domain values. Omit stale readings; there is no clock or cache here.
/// Advertised writability is metadata, never permission.
pub fn project(
    capabilities: &BTreeMap<Field, Capability>,
    snapshot: &BTreeMap<Field, i32>,
    signal_hdr: Option<bool>,
) -> Vec<(Field, State)> {
    // Selectable catalog IDs and recognized readbacks are distinct. A known
    // hidden scene can drive a dependency only with consistent parent evidence.
    let parent_readback = |field| {
        let value = *snapshot.get(&field)?;
        accepts(*capabilities.get(&field)?, value).then_some(value)
    };
    let hdr = hdr_state(signal_hdr, parent_readback(PictureMode));
    // The pinned Python decoder recognizes 4/5, though Swift's menu hides them.
    let color = parent_readback(ColorTemp).filter(|value| matches!(value, 0..=5 | 8));
    ORDER.iter().map(|&field| (field, project_one(field, capabilities, snapshot, hdr, color))).collect()
}

fn project_one(
    field: Field, caps: &BTreeMap<Field, Capability>, snapshot: &BTreeMap<Field, i32>,
    hdr: Option<bool>, color: Option<i32>,
) -> State {
    let Some(&cap) = caps.get(&field) else { return State::Unsupported; };
    let domain = match spec(field, hdr, color) {
        Err(state) => return state,
        Ok(Spec::Choices(items)) => {
            let filtered: Vec<_> = items.iter().copied().filter(|item| accepts(cap, item.value)).collect();
            if filtered.is_empty() { return State::NoCompatibleDomain; }
            Domain::Choices(filtered)
        }
        Ok(Spec::Slider(min, max)) => match intersect(cap, min, max) {
            Some(slider) => Domain::Slider(slider),
            None => return State::NoCompatibleDomain,
        },
    };
    let observation = match snapshot.get(&field) {
        None => Observation::Missing,
        Some(&value) => {
            let (label, in_domain) = match &domain {
                Domain::Choices(items) => {
                    let label = items.iter().find(|item| item.value == value).map(|item| item.label);
                    (label, label.is_some())
                }
                Domain::Slider(slider) => (None, accepts(*slider, value)),
            };
            let label = if field == PictureMode { scene_label(value) } else { label };
            Observation::Observed { value, label, in_domain }
        }
    };
    State::Available { domain, observation, advertised_writable: cap.writable }
}
const SDR_MODES: &[OptionItem] = &[
    OptionItem { value: 2, label: "标准" },
    OptionItem { value: 3, label: "电影" },
    OptionItem { value: 4, label: "游戏" },
];
const HDR_MODES: &[OptionItem] = &[
    OptionItem { value: 22, label: "HDR 标准" },
    OptionItem { value: 17, label: "HDR 电影" },
    OptionItem { value: 15, label: "HDR 游戏" },
];
const LOCAL_DIMMING: &[OptionItem] = &[
    OptionItem { value: 0, label: "关" },
    OptionItem { value: 1, label: "低" },
    OptionItem { value: 2, label: "中" },
    OptionItem { value: 3, label: "高" },
];
const HDR_TONE_MAPPING: &[OptionItem] = &[
    OptionItem { value: 0, label: "HGiG" },
    OptionItem { value: 1, label: "层次" },
    OptionItem { value: 2, label: "动态" },
    OptionItem { value: 3, label: "明亮" },
];
const COLOR_TEMP: &[OptionItem] = &[
    OptionItem { value: 0, label: "冷色" },
    OptionItem { value: 1, label: "标准" },
    OptionItem { value: 2, label: "暖色" },
    OptionItem { value: 8, label: "原色" },
    OptionItem { value: 3, label: "自定义" },
];
const GAMUT: &[OptionItem] = &[
    OptionItem { value: 0, label: "自动" },
    OptionItem { value: 3, label: "sRGB" },
    OptionItem { value: 6, label: "DCI-P3" },
    OptionItem { value: 4, label: "AdobeRGB" },
    OptionItem { value: 5, label: "BT2020" },
    OptionItem { value: 7, label: "BT709" },
];
const DYNAMIC_DEFINITION: &[OptionItem] = &[
    OptionItem { value: 0, label: "关" },
    OptionItem { value: 1, label: "低" },
    OptionItem { value: 2, label: "中" },
    OptionItem { value: 3, label: "高" },
];
const RESPONSE_TIME: &[OptionItem] = &[
    OptionItem { value: 1, label: "普通" },
    OptionItem { value: 2, label: "快速" },
    OptionItem { value: 3, label: "高速" },
];
fn scene_label(value: i32) -> Option<&'static str> {
    match value {
        0 => Some("标准"),
        1 => Some("用户"),
        2 => Some("标准"),
        3 => Some("电影"),
        4 => Some("游戏"),
        5 => Some("艳丽"),
        6 => Some("运动"),
        7 => Some("HDR 标准"),
        10 => Some("HDR10+"),
        11 => Some("杜比视界明亮"),
        12 => Some("杜比视界柔和"),
        13 => Some("杜比视界自定义"),
        14 => Some("HLG"),
        15 => Some("HDR 游戏"),
        16 => Some("HDR 艳丽"),
        17 => Some("HDR 电影"),
        18 => Some("杜比视界 IQ"),
        19 => Some("杜比视界游戏"),
        20 => Some("IMAX"),
        21 => Some("FILMMAKER MODE"),
        22 => Some("HDR 标准"),
        23 => Some("HDR FILMMAKER MODE"),
        24 => Some("杜比视界 FILMMAKER MODE"),
        44 => Some("HDR VIVID"),
        _ => None,
    }
}
