//! Pure settings capture from a supplied snapshot or one explicitly selected transcript.
//! Python reference: 46e01939865c12c9ce733152e87494bf2f5403b5,
//! redmi_monitor/gpro_profile_{capture,reader}.py and gpro_codec.py.
//! Adapted from GProCopilot v1.0.6, copyright (c) 2026 silenceLee, MIT;
//! see third_party/gprocopilot/LICENSE.

use std::{collections::BTreeMap, fmt};

use serde_json::{json, Map, Value};

use crate::{
    saved_profile_library::{is_hdr_picture_mode, validate_capture_settings, DecodeError},
    Source,
};

/// Already decoded values from a single source scope. The caller certifies
/// provenance; in particular, HDR tone mapping must not come from a mirror.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CaptureSnapshot {
    pub input_source: Option<Source>,
    pub picture_mode: Option<i64>,
    pub light_sensor: Option<bool>,
    pub backlight: Option<i64>,
    pub brightness: Option<i64>,
    pub contrast: Option<i64>,
    pub saturation: Option<i64>,
    pub hue: Option<i64>,
    pub sharpness: Option<i64>,
    pub color_temp: Option<i64>,
    pub red_gain: Option<i64>,
    pub green_gain: Option<i64>,
    pub blue_gain: Option<i64>,
    pub local_dimming: Option<i64>,
    pub hdr_tone_mapping: Option<i64>,
    pub dynamic_definition: Option<i64>,
    pub response_time: Option<i64>,
    pub color_space: Option<i64>,
    pub freesync: Option<bool>,
    pub low_blue_light: Option<i64>,
    pub gamma: Option<i64>,
    pub gamma_offset: Option<i64>,
    pub black_stretch: Option<i64>,
    pub hdmi_rgb_range: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureError {
    Incomplete(Vec<&'static str>),
    Invalid(DecodeError),
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Incomplete(fields) => write!(f, "profile capture is missing: {}", fields.join(", ")),
            Self::Invalid(error) => write!(f, "invalid captured settings: {error}"),
        }
    }
}

impl std::error::Error for CaptureError {}

fn incomplete(field: &'static str) -> CaptureError {
    CaptureError::Incomplete(vec![field])
}

/// Return only portable settings, never source identifiers or raw evidence.
/// Missing optional fields are omitted (not set to null, false, or zero).
pub fn capture_snapshot(
    snapshot: &CaptureSnapshot,
    expected_source: Source,
    include_backlight: bool,
) -> Result<Value, CaptureError> {
    if snapshot.input_source != Some(expected_source) {
        return Err(incomplete("inputSource"));
    }
    let s = snapshot;
    let mut out = Map::new();
    let mut missing = Vec::new();
    {
        let mut required = |key: &'static str, value: Value| {
            if value.is_null() {
                missing.push(key);
            } else {
                out.insert(key.into(), value);
            }
        };
        required("pictureMode", json!(s.picture_mode));
        required("lightSensor", json!(s.light_sensor));
        required("brightness", json!(s.brightness));
        required("contrast", json!(s.contrast));
        required("saturation", json!(s.saturation));
        required("hue", json!(s.hue));
        required("sharpness", json!(s.sharpness));
        required("colorTemp", json!(s.color_temp));
        required("localDimming", json!(s.local_dimming));
        required("dynamicDefinition", json!(s.dynamic_definition));
        required("responseTime", json!(s.response_time));
        required("colorSpace", json!(s.color_space));
        required("freesync", json!(s.freesync));
        if include_backlight {
            required("backlight", json!(s.backlight));
        }
    }
    if s.color_temp == Some(3) {
        let mut rgb = Map::new();
        for (channel, path, value) in [
            ("red", "rgbGains.red", s.red_gain),
            ("green", "rgbGains.green", s.green_gain),
            ("blue", "rgbGains.blue", s.blue_gain),
        ] {
            if let Some(value) = value {
                rgb.insert(channel.into(), json!(value));
            } else {
                missing.push(path);
            }
        }
        out.insert("rgbGains".into(), Value::Object(rgb));
    }
    if s.picture_mode.is_some_and(is_hdr_picture_mode) {
        if let Some(tone) = s.hdr_tone_mapping {
            out.insert("hdrToneMapping".into(), json!(tone));
        } else {
            missing.push("hdrToneMapping");
        }
    }
    if !missing.is_empty() {
        return Err(CaptureError::Incomplete(missing));
    }
    for (key, value) in [
        ("lowBlueLight", s.low_blue_light),
        ("gamma", s.gamma),
        ("gammaOffset", s.gamma_offset),
        ("blackStretch", s.black_stretch),
        ("hdmiRgbRange", s.hdmi_rgb_range),
    ] {
        if let Some(value) = value {
            out.insert(key.into(), json!(value));
        }
    }
    let result = Value::Object(out);
    validate_capture_settings(&result.to_string()).map_err(CaptureError::Invalid)?;
    Ok(result)
}

/// A single already recorded read. The generation must be the producer's
/// observation following that read; None means the session was disconnected.
#[derive(Debug, Clone, Copy)]
pub struct SavedRead<'a> {
    pub generation: Option<u64>,
    pub values: &'a BTreeMap<String, String>,
}

/// The stages of one selected acquisition. Do not assemble from unrelated
/// reports, historical refresh caches, or multiple inputs. This checks
/// consistency of supplied evidence, not its authenticity or currentness.
#[derive(Debug, Clone, Copy)]
pub struct SavedCapture<'a> {
    pub generation: u64,
    pub verified_jni_read_path: bool,
    pub settings: SavedRead<'a>,
    pub initial_jni: SavedRead<'a>,
    pub supplemental_jni: Option<SavedRead<'a>>,
    pub final_source: SavedRead<'a>,
}

const SOURCE_KEY: &str = "mitv.tvplayer.hdmi.last.source";
const TONE: &str = "g_video__vid_hdr_tone_mapping_mode";
const GAINS: [&str; 3] = ["g_video__clr_gain_r", "g_video__clr_gain_g", "g_video__clr_gain_b"];

fn number(read: SavedRead<'_>, key: &str) -> Option<i64> {
    // CPython str.strip() additionally recognizes the four ASCII information
    // separators; Python int(raw) in reader_integer does not.
    read.values.get(key)?
        .trim_matches(|ch: char| ch.is_whitespace() || ('\u{001c}'..='\u{001f}').contains(&ch))
        .parse()
        .ok()
}

// The reference reader uses Python int() directly for the custom-temperature
// request gate and raw gains/dynamic definition, unlike its Int64 codec.
// Saturate only beyond i64: all affected output fields have tiny domains,
// so a huge but valid integer still fails validation rather than falling back.
fn reader_integer(read: SavedRead<'_>, key: &str) -> Option<i64> {
    // Start of each Unicode 15.0.0 decimal ten-digit block.
    const ZEROES: &[u32] = &[
        0x30, 0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6,
        0xc66, 0xce6, 0xd66, 0xde6, 0xe50, 0xed0, 0xf20, 0x1040, 0x1090, 0x17e0,
        0x1810, 0x1946, 0x19d0, 0x1a80, 0x1a90, 0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620,
        0xa8d0, 0xa900, 0xa9d0, 0xa9f0, 0xaa50, 0xabf0, 0xff10, 0x104a0, 0x10d30, 0x11066,
        0x110f0, 0x11136, 0x111d0, 0x112f0, 0x11450, 0x114d0, 0x11650, 0x116c0, 0x11730, 0x118e0,
        0x11950, 0x11c50, 0x11d50, 0x11da0, 0x11f50, 0x16a60, 0x16ac0, 0x16b50, 0x1d7ce, 0x1d7d8,
        0x1d7e2, 0x1d7ec, 0x1d7f6, 0x1e140, 0x1e2f0, 0x1e4f0, 0x1e950, 0x1fbf0,
    ];
    let raw = read.values.get(key)?.trim();
    let (sign, digits) = match raw.as_bytes().first() {
        Some(b'-') => (-1i64, &raw[1..]),
        Some(b'+') => (1, &raw[1..]),
        _ => (1, raw),
    };
    let (mut value, mut count, mut needs_digit) = (0i64, 0, true);
    for ch in digits.chars() {
        if ch == '_' && !needs_digit {
            needs_digit = true;
            continue;
        }
        let n = u32::from(ch);
        let index = ZEROES.partition_point(|&start| start <= n);
        let digit = n - ZEROES[index.checked_sub(1)?];
        if digit > 9 || count == 4300 {
            return None;
        }
        count += 1;
        needs_digit = false;
        value = value.saturating_mul(10).saturating_add(sign * i64::from(digit));
    }
    (!needs_digit).then_some(value)
}

fn picture_mode(value: i64) -> i64 {
    match value {
        0 => 1,
        1 | 7 | 8 | 11 | 12 | 20 | 21 | 23 | 24 => 0,
        2 => 6,
        3 => 5,
        4 => 24,
        5 => 18,
        6 => 12,
        9 => 3,
        10 | 64..=68 => 4,
        13 => 19,
        14 | 69..=73 => 2,
        15 => 7,
        16 | 25..=29 => 15,
        17 => 17,
        18 | 30..=34 => 22,
        19 => 16,
        22 => 20,
        35 => 10,
        55 => 14,
        59 => 11,
        61 => 13,
        75 => 21,
        76 => 23,
        other => other,
    }
}

fn color_temp(value: i64) -> Option<i64> {
    match value {
        1..=3 => Some(value - 1),
        0 => Some(3),
        4 | 5 => Some(value),
        6 | 8 => Some(8),
        _ => None,
    }
}

fn gamma_offset(value: i64) -> Option<i64> {
    const OFFSETS: [i64; 9] = [2, 0, -2, -4, -3, -1, 1, 3, 4];
    if (1..=9).contains(&value) {
        Some(OFFSETS[value as usize - 1])
    } else {
        None
    }
}

/// Replay the reference reader's phase-specific evidence gates using saved
/// data only. Keys outside the requested phase are ignored. Raw wire values
/// use the pinned codec rules; malformed/unknown reads remain unavailable.
pub fn capture_saved_reads(
    saved: &SavedCapture<'_>,
    expected_source: Source,
    include_backlight: bool,
) -> Result<Value, CaptureError> {
    if !saved.verified_jni_read_path {
        return Err(incomplete("verifiedJniReadPath"));
    }
    let check = |read: SavedRead<'_>| {
        if saved.generation == 0 || read.generation != Some(saved.generation) {
            Err(incomplete("connectionGeneration"))
        } else {
            Ok(())
        }
    };
    check(saved.settings)?;
    let global = |key| number(saved.settings, key);
    if global(SOURCE_KEY) != Some(expected_source as i64) {
        return Err(incomplete("inputSource"));
    }
    check(saved.initial_jni)?;
    let jni = |key| number(saved.initial_jni, key);
    let mirror_mode = global("picture_mode").map(picture_mode);
    let mode = jni("g_video__picture_mode").map(picture_mode).or(mirror_mode);
    let tone_initial = mirror_mode.is_none_or(is_hdr_picture_mode);
    let gains_initial = reader_integer(saved.settings, "picture_color_temperature") == Some(0);
    let tone_extra = !tone_initial && mode.is_some_and(is_hdr_picture_mode);
    let gains_extra = !gains_initial && reader_integer(saved.initial_jni, "g_video__clr_temp") == Some(0);
    let extra = if tone_extra || gains_extra {
        let stage = saved.supplemental_jni.ok_or_else(|| incomplete("supplementalJniRead"))?;
        check(stage)?;
        Some(stage)
    } else {
        None
    };
    check(saved.final_source)?;
    if number(saved.final_source, SOURCE_KEY) != Some(expected_source as i64) {
        return Err(incomplete("inputSourceChanged"));
    }

    let backlight = |v: &i64| (1..=100).contains(v);
    let gain = |index: usize, mirror| {
        let key = GAINS[index];
        let value = if gains_initial { reader_integer(saved.initial_jni, key) } else if gains_extra {
            extra.and_then(|read| reader_integer(read, key))
        } else { None };
        value.or_else(|| global(mirror))
    };
    let prefer = |hardware, mirror| jni(hardware).or_else(|| global(mirror));
    let tone_raw = if tone_initial { jni(TONE) } else if tone_extra {
        extra.and_then(|read| number(read, TONE))
    } else { None };
    let hdr_tone_mapping = match tone_raw {
        Some(5) => Some(0),
        Some(0) => Some(1),
        Some(2) => Some(2),
        Some(1) => Some(3),
        _ => None,
    };
    let freesync = match expected_source {
        Source::Hdmi1 | Source::Hdmi2 => match jni("g_video__freesync_switch") {
            Some(1 | 3) => Some(true),
            Some(0 | 2) => Some(false),
            _ => None,
        },
        Source::Dp | Source::UsbC => match jni("g_video__dp_adaptive_sync") {
            Some(1) => Some(true),
            Some(0) => Some(false),
            _ => None,
        },
    };
    capture_snapshot(
        &CaptureSnapshot {
            input_source: Some(expected_source),
            picture_mode: mode,
            light_sensor: prefer("g_video__light_sensor_switch", "tv_picture_light_sensor").map(|v| v == 1),
            backlight: jni("g_disp__disp_back_light").filter(backlight).or_else(|| {
                global("picture_backlight").or_else(|| global("xiaomi_picture_backlight")).filter(backlight)
            }),
            brightness: global("picture_brightness"),
            contrast: global("picture_contrast"),
            saturation: global("picture_saturation"),
            hue: global("picture_hue"),
            sharpness: global("picture_sharpness"),
            color_temp: jni("g_video__clr_temp").and_then(color_temp)
                .or_else(|| global("picture_color_temperature").and_then(color_temp)),
            red_gain: gain(0, "picture_red_gain"),
            green_gain: gain(1, "picture_green_gain"),
            blue_gain: gain(2, "picture_blue_gain"),
            local_dimming: prefer("g_video__vid_local_dimming", "picture_local_dimming")
                .or_else(|| global("tv_picture_video_local_dimming")),
            hdr_tone_mapping,
            dynamic_definition: reader_integer(saved.initial_jni, "g_video__vid_insert_black")
                .or_else(|| global("picture_dynamic_definition")),
            response_time: prefer("g_video__vid_od_response_time", "picture_response_time"),
            color_space: prefer("g_video__vid_gamut_mapping_mode", "tv_picture_advanced_video_color_space")
                .or_else(|| global("tv_picture_video_color_space")),
            freesync,
            low_blue_light: prefer("g_video__vid_blue_light", "picture_blue_light"),
            gamma: prefer("g_video__vid_gamma_mode", "picture_gamma_mode").map(|n| n & 255),
            gamma_offset: jni("g_disp__disp_gamma").and_then(gamma_offset)
                .or_else(|| global("picture_gamma").and_then(gamma_offset)),
            black_stretch: prefer("g_video__vid_black_stretch", "picture_black_stretch"),
            hdmi_rgb_range: prefer("g_fusion_picture__hdmi_rgb_range", "tv_picture_video_hdmi_rgb_range"),
        },
        expected_source,
        include_backlight,
    )
}
