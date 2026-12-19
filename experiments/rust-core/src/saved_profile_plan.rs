//! Offline explanation of profile field order and saved values.
//!
//! Reference: redmi_monitor/gpro_profile_plan_cli.py and gpro_picture_plan.py
//! at 46e01939865c12c9ce733152e87494bf2f5403b5. No command generation,
//! hardware verification, I/O, writes, or inference about live state.

use crate::{
    picture::DynamicRange,
    saved_profile_library::{SavedProfileLibrary, Settings},
    Source,
};
use serde::Serialize;
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanError {
    InvalidField(&'static str),
    UnmappedPictureMode,
    SelectExactlyOneTarget,
    SelectExactlyOneBaseline,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    pub simulation_only: bool,
    pub hardware_verified: bool,
    pub assumed_source: &'static str,
    pub assumed_signal: &'static str,
    pub saved_mode_signal_family: &'static str,
    pub profile_matches_assumed_signal: bool,
    pub ordered_fields: Vec<&'static str>,
    pub skipped_fields: Vec<&'static str>,
    #[serde(flatten)]
    pub comparison: Option<Comparison>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Comparison {
    pub comparison_basis: &'static str,
    pub baseline_saved_mode_signal_family: &'static str,
    pub field_comparisons: Vec<FieldComparison>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FieldComparison {
    pub field: &'static str,
    pub status: ComparisonStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved_baseline: Option<Value>,
    pub saved_target: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ComparisonStatus {
    Changed,
    Unchanged,
    BaselineNotApplicableOrUnset,
}

/// Explain already supplied settings. The baseline is compared at its own
/// saved signal family: a target signal mismatch hides all rows, but an
/// otherwise valid baseline need not match that signal.
pub fn explain(
    target: &Settings,
    baseline: Option<&Settings>,
    source: Source,
    signal: DynamicRange,
    include_backlight: bool,
) -> Result<Report, PlanError> {
    let target = fields(target, include_backlight)?;
    report(target, baseline, source, signal, include_backlight)
}

/// Select profiles by exact ID in an already decoded in-memory library.
/// Unselected rows and rule metadata do not affect selection.
pub fn explain_saved(
    library: &SavedProfileLibrary,
    target_id: &str,
    baseline_id: Option<&str>,
    source: Source,
    signal: DynamicRange,
    include_backlight: bool,
) -> Result<Report, PlanError> {
    fn select<'a>(
        library: &'a SavedProfileLibrary,
        id: &str,
        error: PlanError,
    ) -> Result<&'a Settings, PlanError> {
        let mut rows = library.profiles.iter().filter(|row| row.id == id);
        let row = rows.next().ok_or(error)?;
        if rows.next().is_some() {
            return Err(error);
        }
        Ok(&row.settings)
    }

    let target = fields(
        select(library, target_id, PlanError::SelectExactlyOneTarget)?,
        include_backlight,
    )?;
    let baseline = baseline_id
        .map(|id| select(library, id, PlanError::SelectExactlyOneBaseline))
        .transpose()?;
    report(target, baseline, source, signal, include_backlight)
}

fn report(
    target: Fields,
    baseline: Option<&Settings>,
    source: Source,
    signal: DynamicRange,
    include_backlight: bool,
) -> Result<Report, PlanError> {
    // On DP/USB-C and HDMI the upstream FreeSync operation differs, but
    // this report deliberately exposes only the same saved field/value.
    let assumed_source = match source {
        Source::Dp => "dp",
        Source::Hdmi1 => "hdmi1",
        Source::Hdmi2 => "hdmi2",
        Source::UsbC => "usb-c",
    };
    let assumed_signal = family(signal == DynamicRange::Hdr);
    let saved_mode_signal_family = family(target.hdr);
    let matches = saved_mode_signal_family == assumed_signal;
    let comparison = if let Some(baseline) = baseline {
        let baseline = fields(baseline, include_backlight)?;
        let field_comparisons = if matches {
            target
                .ordered
                .iter()
                .map(|(field, desired)| {
                    let previous = baseline
                        .ordered
                        .iter()
                        .find(|(key, _)| key == field)
                        .map(|(_, value)| value);
                    FieldComparison {
                        field,
                        status: match previous {
                            None => ComparisonStatus::BaselineNotApplicableOrUnset,
                            Some(previous) if previous == desired => ComparisonStatus::Unchanged,
                            Some(_) => ComparisonStatus::Changed,
                        },
                        saved_baseline: previous.cloned(),
                        saved_target: desired.clone(),
                    }
                })
                .collect()
        } else {
            vec![]
        };
        Some(Comparison {
            comparison_basis: "saved_values_only_not_a_write_filter",
            baseline_saved_mode_signal_family: family(baseline.hdr),
            field_comparisons,
        })
    } else {
        None
    };
    Ok(Report {
        simulation_only: true,
        hardware_verified: false,
        assumed_source,
        assumed_signal,
        saved_mode_signal_family,
        profile_matches_assumed_signal: matches,
        ordered_fields: if matches {
            target.ordered.into_iter().map(|(field, _)| field).collect()
        } else {
            vec![]
        },
        skipped_fields: if matches { target.skipped } else { vec![] },
        comparison,
    })
}

fn family(hdr: bool) -> &'static str {
    if hdr { "hdr" } else { "sdr" }
}

pub(crate) struct Fields {
    pub(crate) ordered: Vec<(&'static str, Value)>,
    skipped: Vec<&'static str>,
    pub(crate) hdr: bool,
}

fn bounded<T: Ord>(
    field: &'static str,
    value: T,
    min: T,
    max: T,
) -> Result<T, PlanError> {
    if (min..=max).contains(&value) {
        Ok(value)
    } else {
        Err(PlanError::InvalidField(field))
    }
}

pub(crate) fn fields(s: &Settings, include_backlight: bool) -> Result<Fields, PlanError> {
    // Settings also has public fields, so do not assume an in-memory
    // value has passed the saved-library decoder.
    bounded("pictureMode", s.picture_mode, 0, 100)?;
    let hdr = matches!(s.picture_mode, 7 | 10..=20 | 22..=24);
    let mut ordered = Vec::new();
    let mut skipped = Vec::new();
    let mut push = |field, value, show_skip| {
        if let Some(value) = value {
            ordered.push((field, value));
        } else if show_skip {
            skipped.push(field);
        }
    };
    push("freesync", s.freesync.map(|v| json!(v)), true);
    push("pictureMode", Some(json!(s.picture_mode)), false);
    push("lightSensor", Some(json!(s.light_sensor)), false);
    let backlight = s.backlight.map(|v| bounded("backlight", v, 1, 100)).transpose()?;
    push("backlight", backlight.filter(|_| include_backlight).map(|v| json!(v)), true);
    for (field, value) in [
        ("brightness", s.brightness),
        ("contrast", s.contrast),
        ("saturation", s.saturation),
        ("hue", s.hue),
        ("sharpness", s.sharpness),
    ] {
        push(field, Some(json!(bounded(field, value, 0, 100)?)), false);
    }
    if !matches!(s.color_temp, 0..=5 | 8) {
        return Err(PlanError::InvalidField("colorTemp"));
    }
    push("colorTemp", Some(json!(s.color_temp)), false);
    let gains = if s.color_temp == 3 {
        let rgb = s.rgb_gains.as_ref().ok_or(PlanError::InvalidField("rgbGains"))?;
        let channel = |v: &crate::saved_profile_library::SavedInteger| {
            let v = v.as_i64().ok_or(PlanError::InvalidField("rgbGains"))?;
            bounded("rgbGains", v, 524, 1524)
        };
        Some(json!({"red": channel(&rgb.red)?, "green": channel(&rgb.green)?, "blue": channel(&rgb.blue)?}))
    } else {
        None
    };
    push("rgbGains", gains, true);
    for (field, value, min, max) in [
        ("lowBlueLight", s.low_blue_light.map(i16::from), 0, 100),
        ("gamma", s.gamma.map(i16::from), 0, 1),
        ("gammaOffset", s.gamma_offset.map(i16::from), -4, 4),
        ("blackStretch", s.black_stretch.map(i16::from), 0, 3),
        ("hdmiRgbRange", s.hdmi_rgb_range.map(i16::from), 0, 1),
    ] {
        let value = value.map(|v| bounded(field, v, min, max)).transpose()?;
        push(field, value.map(|v| json!(v)), false);
    }
    push("localDimming", Some(json!(bounded("localDimming", s.local_dimming, 0, 3)?)), false);
    let tone = if hdr {
        let tone = s.hdr_tone_mapping.as_ref().and_then(|v| v.as_i64())
            .ok_or(PlanError::InvalidField("hdrToneMapping"))?;
        Some(json!(bounded("hdrToneMapping", tone, 0, 3)?))
    } else {
        None
    };
    push("hdrToneMapping", tone, true);
    for (field, value, min, max) in [
        ("dynamicDefinition", s.dynamic_definition, 0, 3),
        ("responseTime", s.response_time, 1, 3),
        ("colorSpace", s.color_space, 0, 7),
    ] {
        push(field, Some(json!(bounded(field, value, min, max)?)), false);
    }
    if s.picture_mode > 24 {
        return Err(PlanError::UnmappedPictureMode);
    }
    Ok(Fields { ordered, skipped, hdr })
}
