//! Pure brightness curves, adapted from the Python parity reference at 46e0193.
//! GProCopilot v1.0.6 (6786a876f9ee5fbd31fbb037bb026ab93da6ca9d),
//! Copyright (c) 2026 silenceLee; MIT, see third_party/gprocopilot/LICENSE.
//! No monitor discovery, I/O, clocks, or command dispatch.

use serde::Serialize;
use std::collections::BTreeMap;
use std::{error::Error, fmt, str::FromStr};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrightnessBucket {
    Sdr,
    Hdr,
}

impl BrightnessBucket {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sdr => "sdr",
            Self::Hdr => "hdr",
        }
    }

    fn anchors(self) -> &'static [(f64, f64)] {
        match self {
            Self::Sdr => &[(0.0, 5.0), (0.25, 18.0), (0.5, 42.0), (0.75, 72.0), (1.0, 100.0)],
            Self::Hdr => &[(0.0, 10.0), (0.25, 28.0), (0.5, 55.0), (0.75, 80.0), (1.0, 100.0)],
        }
    }
}

impl FromStr for BrightnessBucket {
    type Err = CurveError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "sdr" => Ok(Self::Sdr),
            "hdr" => Ok(Self::Hdr),
            _ => Err(CurveError::UnknownBucket),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurveError {
    NonFiniteInput,
    UnknownBucket,
    InvalidPoint(usize),
    InvalidOrdering(usize),
    UndefinedInterpolation,
    InvalidStore,
}

impl fmt::Display for CurveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFiniteInput => f.write_str("brightness inputs must be finite"),
            Self::UnknownBucket => f.write_str("brightness bucket must be 'sdr' or 'hdr'"),
            Self::InvalidPoint(i) => write!(f, "curve point {i} is out of range"),
            Self::InvalidOrdering(i) => write!(f, "curve point {i} is out of order"),
            Self::UndefinedInterpolation => f.write_str("brightness interpolation is undefined"),
            Self::InvalidStore => f.write_str("invalid local brightness curve store"),
        }
    }
}

impl Error for CurveError {}

fn finite(value: f64) -> Result<f64, CurveError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(CurveError::NonFiniteInput)
    }
}

pub fn normalize_brightness(brightness: f64) -> Result<f64, CurveError> {
    Ok(finite(brightness)?.clamp(0.0, 1.0))
}

pub fn sdr_brightness_to_nits(brightness: f64, max_nits: f64) -> Result<f64, CurveError> {
    let brightness = normalize_brightness(brightness)?;
    let maximum = finite(max_nits)?.max(140.0);
    Ok(if brightness <= 0.5 {
        brightness * 280.0
    } else {
        140.0 * (maximum / 140.0).powf((brightness - 0.5) / 0.5)
    })
}

/// Legacy SDR estimate based on EDID maximum frame-average nits, not peak HDR nits.
pub fn analytic_sdr_backlight(brightness: f64, max_frame_average_nits: f64) -> Result<f64, CurveError> {
    let denominator = finite(max_frame_average_nits)?.max(1.0);
    Ok((1.0 + 99.0 * (sdr_brightness_to_nits(brightness, 500.0)? / denominator)).clamp(1.0, 100.0))
}

fn evaluate_spline(x: f64, points: &[(f64, f64)]) -> f64 {
    let widths: Vec<_> = points.windows(2).map(|pair| pair[1].0 - pair[0].0).collect();
    let slopes: Vec<_> = points.windows(2).zip(&widths)
        .map(|(pair, width)| (pair[1].1 - pair[0].1) / width)
        .collect();
    let mut tangents = Vec::with_capacity(points.len());
    tangents.push(slopes[0]);
    tangents.extend(slopes.windows(2).map(|p| {
        if p[0] * p[1] <= 0.0 { 0.0 } else { (p[0] + p[1]) / 2.0 }
    }));
    tangents.push(slopes[slopes.len() - 1]);

    // Fritsch–Carlson tangent limiting is intentionally sequential.
    for (i, &slope) in slopes.iter().enumerate() {
        if slope == 0.0 {
            tangents[i] = 0.0;
            tangents[i + 1] = 0.0;
        } else {
            let a = tangents[i] / slope;
            let b = tangents[i + 1] / slope;
            let norm_squared = a * a + b * b;
            if norm_squared > 9.0 {
                let scale = 3.0 / norm_squared.sqrt();
                tangents[i] = scale * a * slope;
                tangents[i + 1] = scale * b * slope;
            }
        }
    }

    let mut i = 0;
    while i < widths.len() - 1 && x > points[i + 1].0 {
        i += 1;
    }
    let width = widths[i];
    let t = (x - points[i].0) / width;
    let t2 = t * t;
    let t3 = t2 * t;
    (2.0 * t3 - 3.0 * t2 + 1.0) * points[i].1
        + (t3 - 2.0 * t2 + t) * width * tangents[i]
        + (-2.0 * t3 + 3.0 * t2) * points[i + 1].1
        + (t3 - t2) * width * tangents[i + 1]
}

fn rounded_percent(value: f64) -> u8 {
    let whole = value.floor();
    whole as u8 + u8::from(value - whole >= 0.5)
}

pub fn default_backlight(brightness: f64, bucket: BrightnessBucket) -> Result<f64, CurveError> {
    Ok(evaluate_spline(normalize_brightness(brightness)?, bucket.anchors()).clamp(1.0, 100.0))
}

pub fn default_backlight_percent(brightness: f64, bucket: BrightnessBucket) -> Result<u8, CurveError> {
    default_backlight(brightness, bucket).map(rounded_percent)
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct CurvePoint {
    #[serde(rename = "internalBrightness")]
    pub brightness: f64,
    pub backlight: u8,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(transparent)]
pub struct Curve(Vec<CurvePoint>);

impl Curve {
    /// Validate canonical sample ordering without applying the replacement threshold.
    pub fn from_points(points: Vec<CurvePoint>) -> Result<Self, CurveError> {
        for (i, point) in points.iter().enumerate() {
            if !(0.0..=1.0).contains(&point.brightness) || !(1..=100).contains(&point.backlight) {
                return Err(CurveError::InvalidPoint(i));
            }
            if i > 0 {
                let previous = points[i - 1];
                if point.brightness <= previous.brightness || point.backlight < previous.backlight {
                    return Err(CurveError::InvalidOrdering(i));
                }
            }
        }
        Ok(Self(points))
    }

    pub fn points(&self) -> &[CurvePoint] {
        &self.0
    }
}

pub fn add_sample(curve: &Curve, brightness: f64, backlight: i64) -> Result<Curve, CurveError> {
    let brightness = normalize_brightness(brightness)?;
    let backlight = backlight.clamp(1, 100) as u8;
    let mut points = Vec::with_capacity(curve.0.len() + 1);
    for point in &curve.0 {
        if (point.brightness - brightness).abs() >= 0.03 {
            points.push(CurvePoint {
                brightness: point.brightness,
                backlight: if point.brightness < brightness {
                    point.backlight.min(backlight)
                } else {
                    point.backlight.max(backlight)
                },
            });
        }
    }
    let i = points.partition_point(|point| point.brightness < brightness);
    points.insert(i, CurvePoint { brightness, backlight });
    Ok(Curve(points))
}

pub fn calibrated_backlight(
    curve: &Curve,
    brightness: f64,
    bucket: BrightnessBucket,
) -> Result<u8, CurveError> {
    if curve.0.is_empty() {
        return default_backlight_percent(brightness, bucket);
    }
    let x = normalize_brightness(brightness)?;
    let mut points: Vec<_> = curve.0.iter().map(|p| (p.brightness, f64::from(p.backlight))).collect();
    for &(anchor_x, anchor_y) in bucket.anchors() {
        let i = curve.0.partition_point(|p| p.brightness < anchor_x);
        let left = i.checked_sub(1).map(|j| curve.0[j]);
        let right = curve.0.get(i).copied();
        if [left, right].into_iter().flatten().any(|p| (p.brightness - anchor_x).abs() < 0.06) {
            continue;
        }
        let left = left.map_or(1.0, |p| f64::from(p.backlight));
        let right = right.map_or(100.0, |p| f64::from(p.backlight));
        points.push((anchor_x, anchor_y.clamp(left, right)));
    }
    points.sort_by(|left, right| left.0.total_cmp(&right.0));

    // Like the reference, use the outer spline segment when calibration replaced
    // an endpoint. Clamp the resulting percentage, not the input to that segment.
    let value = evaluate_spline(x, &points).clamp(1.0, 100.0);
    if value.is_nan() {
        return Err(CurveError::UndefinedInterpolation);
    }
    Ok(rounded_percent(value))
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct CurveStore {
    displays: BTreeMap<String, BTreeMap<String, Curve>>,
}

impl CurveStore {
    /// Exact display ID and bucket lookup, without normalization or fallback.
    pub fn curve(&self, display_id: &str, bucket: BrightnessBucket) -> Option<&Curve> {
        self.displays.get(display_id)?.get(bucket.as_str())
    }

    pub fn set_curve(&mut self, display_id: &str, bucket: BrightnessBucket, curve: Curve) {
        self.displays.entry(display_id.to_owned()).or_default().insert(bucket.as_str().to_owned(), curve);
    }

    pub fn clear_display_curves(&mut self, display_id: &str) {
        self.displays.remove(display_id);
    }

    pub fn encode(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Fail closed to an empty store for corrupt input, matching the reference.
    /// Well-formed unknown bucket keys round-trip but cannot be used for lookup.
    /// The crate must enable serde_json's `float_roundtrip` feature to preserve
    /// exact sample values at the interpolation thresholds.
    pub fn decode(value: &str) -> Self {
        Self::try_decode(value).unwrap_or_default()
    }

    fn try_decode(value: &str) -> Option<Self> {
        // Inspect the shape first: serde structs may also accept positional arrays.
        let value: serde_json::Value = serde_json::from_str(value).ok()?;
        Self::from_value(&value, false)
    }

    /// Strictly load a user-selected local curve snapshot, never discard invalid data.
    pub fn decode_selected(value: &str) -> Result<Self, CurveError> {
        let value = crate::response::strict_json(value.as_bytes())
            .map_err(|_| CurveError::InvalidStore)?;
        Self::from_value(&value, true).ok_or(CurveError::InvalidStore)
    }

    fn from_value(value: &serde_json::Value, selected: bool) -> Option<Self> {
        if selected && value.as_object()?.len() != 1 {
            return None;
        }
        let mut displays = BTreeMap::new();
        for (display_id, raw_curves) in value.get("displays")?.as_object()? {
            let mut curves = BTreeMap::new();
            for (bucket, raw_points) in raw_curves.as_object()? {
                if selected && bucket.parse::<BrightnessBucket>().is_err() {
                    return None;
                }
                let mut points = Vec::new();
                for node in raw_points.as_array()? {
                    let node = node.as_object()?;
                    if selected && node.len() != 2 {
                        return None;
                    }
                    let brightness = node.get("internalBrightness")?.as_f64()?;
                    let backlight = u8::try_from(node.get("backlight")?.as_u64()?).ok()?;
                    points.push(CurvePoint { brightness, backlight });
                }
                curves.insert(bucket.clone(), Curve::from_points(points).ok()?);
            }
            displays.insert(display_id.clone(), curves);
        }
        Some(Self { displays })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use BrightnessBucket::{Hdr, Sdr};

    fn curve(samples: &[(f64, u8)]) -> Curve {
        Curve::from_points(samples.iter().map(|&(brightness, backlight)| CurvePoint {
            brightness, backlight,
        }).collect()).unwrap()
    }

    #[test]
    fn defaults_match_python_anchors_and_cubic_midpoints() {
        for (bucket, anchors, midpoint) in [
            (Sdr, [5, 18, 42, 72, 100], 10.8125),
            (Hdr, [10, 28, 55, 80, 100], 18.4375),
        ] {
            let actual = [0.0, 0.25, 0.5, 0.75, 1.0]
                .map(|x| default_backlight_percent(x, bucket).unwrap());
            assert_eq!(actual, anchors);
            assert_eq!(default_backlight(0.125, bucket), Ok(midpoint));
            let values: Vec<_> = (0..=1000)
                .map(|i| default_backlight_percent(f64::from(i) / 1000.0, bucket).unwrap())
                .collect();
            assert!(values.windows(2).all(|pair| pair[0] <= pair[1]));
        }
        assert_eq!(rounded_percent(10.5), 11);
        assert_eq!(rounded_percent(f64::from_bits(0.5_f64.to_bits() - 1)), 0);
        assert_eq!(default_backlight_percent(-10.0, Hdr), Ok(10));
        assert_eq!(default_backlight_percent(10.0, Hdr), Ok(100));
    }

    #[test]
    fn checks_finite_values_and_exact_bucket_names() {
        assert_eq!("sdr".parse(), Ok(Sdr));
        assert_eq!("hdr".parse(), Ok(Hdr));
        for invalid in ["HDR", " hdr", "", "unknown"] {
            assert_eq!(invalid.parse::<BrightnessBucket>(), Err(CurveError::UnknownBucket));
        }
        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(normalize_brightness(invalid), Err(CurveError::NonFiniteInput));
            assert_eq!(default_backlight(invalid, Sdr), Err(CurveError::NonFiniteInput));
            assert_eq!(analytic_sdr_backlight(0.5, invalid), Err(CurveError::NonFiniteInput));
            assert_eq!(add_sample(&Curve::default(), invalid, 50), Err(CurveError::NonFiniteInput));
            assert_eq!(calibrated_backlight(&curve(&[(0.5, 25)]), invalid, Sdr), Err(CurveError::NonFiniteInput));
        }
        assert_eq!(sdr_brightness_to_nits(0.5, 500.0), Ok(140.0));
        assert_eq!(sdr_brightness_to_nits(1.0, 100.0), Ok(140.0));
        assert!((sdr_brightness_to_nits(0.75, 500.0).unwrap() - (140.0_f64 * 500.0).sqrt()).abs() < 1e-12);
        assert!((analytic_sdr_backlight(1.0, 603.66).unwrap() - 82.9998).abs() < 0.0005);
        assert_eq!(analytic_sdr_backlight(1.0, 100.0), Ok(100.0));
    }

    #[test]
    fn new_samples_replace_close_neighbors_and_bound_remaining_values() {
        let a = add_sample(&Curve::default(), 0.5, 25).unwrap();
        let b = add_sample(&a, 0.7, 20).unwrap();
        assert_eq!(a, curve(&[(0.5, 25)]));
        assert_eq!(b, curve(&[(0.5, 20), (0.7, 20)]));
        assert_eq!(add_sample(&b, 0.51, 31), Ok(curve(&[(0.51, 31), (0.7, 31)])));
        assert_eq!(add_sample(&Curve::default(), -1.0, 500), Ok(curve(&[(0.0, 100)])));
        assert_eq!(add_sample(&Curve::default(), 9.0, i64::MIN), Ok(curve(&[(1.0, 1)])));
        let edge = curve(&[(0.0, 10)]);
        assert_eq!(add_sample(&edge, 0.03, 20), Ok(curve(&[(0.0, 10), (0.03, 20)])));
        let below = f64::from_bits(0.03_f64.to_bits() - 1);
        assert_eq!(add_sample(&edge, below, 20), Ok(curve(&[(below, 20)])));
    }

    #[test]
    fn calibration_matches_python_at_endpoints_and_anchor_threshold() {
        let active = curve(&[(0.03, 2), (0.97, 90)]);
        let inputs = [0.0, 0.03, 0.125, 0.25, 0.4, 0.5, 0.6, 0.75, 0.875, 0.97, 1.0];
        let expected_sdr = [1, 2, 9, 18, 32, 42, 54, 72, 83, 90, 93];
        let expected_hdr = [1, 2, 13, 28, 44, 55, 66, 80, 86, 90, 91];
        for (bucket, expected) in [(Sdr, expected_sdr), (Hdr, expected_hdr)] {
            assert_eq!(inputs.map(|x| calibrated_backlight(&active, x, bucket).unwrap()), expected);
            assert_eq!(calibrated_backlight(&Curve::default(), 0.5, bucket), default_backlight_percent(0.5, bucket));
        }
        let edge = curve(&[(0.06, 70), (0.56, 70)]);
        let below = curve(&[(f64::from_bits(0.06_f64.to_bits() - 1), 70), (0.56, 70)]);
        assert_eq!(calibrated_backlight(&edge, 0.0, Sdr), Ok(5));
        assert_eq!(calibrated_backlight(&below, 0.0, Sdr), Ok(70));
        assert_eq!(calibrated_backlight(&curve(&[(0.25, 20), (0.75, 30)]), 0.5, Hdr), Ok(30));
    }

    #[test]
    fn store_preserves_values_adjacent_to_calibration_threshold() {
        let x = f64::from_bits(0.06_f64.to_bits() - 1);
        let active = curve(&[(x, 70), (0.56, 70)]);
        let mut store = CurveStore::default();
        store.set_curve("fixture", Sdr, active);
        let decoded = CurveStore::decode(&store.encode().unwrap());
        let restored = decoded.curve("fixture", Sdr).unwrap();
        assert_eq!(restored.points()[0].brightness.to_bits(), x.to_bits());
        assert_eq!(calibrated_backlight(restored, 0.0, Sdr), Ok(70));
    }

    #[test]
    fn store_validation_fails_closed_and_scope_is_exact() {
        let active = curve(&[(0.6, 40)]);
        let raw = r#"{"displays":{"first":{"sdr":[{"internalBrightness":0.6,"backlight":40}],"unknown":[]},"second":{"hdr":[]}}}"#;
        let mut store = CurveStore::decode(raw);
        assert_eq!(store.curve("first", Sdr), Some(&active));
        assert_eq!(store.curve("First", Sdr), None);
        assert_eq!(store.curve("first", Hdr), None);
        assert_eq!(store, CurveStore::decode(&store.encode().unwrap()));
        assert!(store.encode().unwrap().contains(r#""unknown":[]"#));
        store.set_curve("first", Hdr, active);
        store.clear_display_curves("first");
        assert_eq!(store.curve("first", Hdr), None);
        assert_eq!(store.curve("second", Hdr), Some(&Curve::default()));

        for points in [
            "{}", "[[0.6,40]]",
            r#"[{"internalBrightness":NaN,"backlight":40}]"#,
            r#"[{"internalBrightness":1.1,"backlight":40}]"#,
            r#"[{"internalBrightness":true,"backlight":40}]"#,
            r#"[{"internalBrightness":0.6,"backlight":true}]"#,
            r#"[{"internalBrightness":0.6,"backlight":40.0}]"#,
            r#"[{"internalBrightness":0.6,"backlight":0}]"#,
            r#"[{"internalBrightness":0.6,"backlight":101}]"#,
            r#"[{"internalBrightness":0.6,"backlight":40},{"internalBrightness":0.6,"backlight":50}]"#,
            r#"[{"internalBrightness":0.6,"backlight":40},{"internalBrightness":0.2,"backlight":50}]"#,
            r#"[{"internalBrightness":0.6,"backlight":40},{"internalBrightness":0.8,"backlight":39}]"#,
        ] {
            let mixed = format!(r#"{{"displays":{{"valid":{{"hdr":[]}},"invalid":{{"sdr":{points}}}}}}}"#);
            assert_eq!(CurveStore::decode(&mixed), CurveStore::default(), "{mixed}");
        }
    }
}

