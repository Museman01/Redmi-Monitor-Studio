//! Offline validation and comparison of Python compare-read v1 snapshots.
//! This module performs no file I/O or device communication.

use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use std::{borrow::Cow, collections::BTreeMap, fmt};

const PROVENANCE: &str = "saved_file_and_operator_values_not_independently_verified";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Overview,
    Picture,
    Audio,
    Game,
    Light,
}

#[derive(Clone, Copy)]
enum Bounds {
    Bool,
    Int(i64, i64),
}

impl Scope {
    fn slots(self) -> &'static [(&'static str, Bounds)] {
        use Bounds::*;
        match self {
            Self::Overview => &[
                ("signal_is_hdr", Bool),
                ("backlight", Int(1, 100)),
                ("volume", Int(0, 100)),
                ("muted", Bool),
            ],
            Self::Picture => &[
                ("backlight", Int(1, 100)),
                ("brightness", Int(0, 100)),
                ("contrast", Int(0, 100)),
                ("saturation", Int(0, 100)),
                ("local_dimming", Int(0, 3)),
            ],
            Self::Audio => &[
                ("volume", Int(0, 100)),
                ("muted", Bool),
                ("dap_surround", Int(0, 10)),
                ("eq_band120", Int(-10, 10)),
                ("eq_band500", Int(-10, 10)),
                ("eq_band1500", Int(-10, 10)),
                ("eq_band4500", Int(-10, 10)),
                ("eq_band10000", Int(-10, 10)),
            ],
            Self::Game => &[("freesync", Bool), ("signal_is_hdr", Bool)],
            Self::Light => &[("light_illumination", Int(0, 14))],
        }
    }
}

// A separate null variant keeps missing keys distinct from explicit JSON null.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Reading {
    Bool(bool),
    Int(i64),
    Null,
}

impl Reading {
    fn permitted(self, bounds: Bounds) -> bool {
        match (self, bounds) {
            (Self::Bool(_), Bounds::Bool) => true,
            (Self::Int(n), Bounds::Int(lo, hi)) => (lo..=hi).contains(&n),
            _ => false,
        }
    }

    fn compare(self, goal: Self) -> Comparison {
        if self == Self::Null || goal == Self::Null {
            Comparison::Unknown
        } else if self == goal {
            Comparison::Pass
        } else {
            Comparison::Mismatch
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Comparison {
    Pass,
    Unknown,
    Mismatch,
}

fn parse_scope<'de, D: Deserializer<'de>>(d: D) -> Result<Scope, D::Error> {
    match String::deserialize(d)?.as_str() {
        "overview" => Ok(Scope::Overview),
        "picture" => Ok(Scope::Picture),
        "audio" => Ok(Scope::Audio),
        "game" => Ok(Scope::Game),
        "light" => Ok(Scope::Light),
        _ => Err(de::Error::custom("invalid scope")),
    }
}

fn parse_comparison<'de, D: Deserializer<'de>>(d: D) -> Result<Comparison, D::Error> {
    match String::deserialize(d)?.as_str() {
        "pass" => Ok(Comparison::Pass),
        "unknown" => Ok(Comparison::Unknown),
        "mismatch" => Ok(Comparison::Mismatch),
        _ => Err(de::Error::custom("invalid comparison")),
    }
}

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FieldComparison {
    pub field: String,
    pub observed: Reading,
    pub expected: Reading,
    #[serde(deserialize_with = "parse_comparison")]
    pub comparison: Comparison,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    format_version: u8,
    #[serde(deserialize_with = "parse_scope")]
    scope: Scope,
    observed_at_utc: String,
    #[serde(deserialize_with = "parse_comparison")]
    comparison: Comparison,
    #[serde(deserialize_with = "rows")]
    fields: Vec<FieldComparison>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ComparedRead {
    scope: Scope,
    observed_at_utc: String,
    comparison: Comparison,
    fields: Vec<FieldComparison>,
    physical_acceptance_verified: bool,
    provenance: &'static str,
}

impl ComparedRead {
    pub fn scope(&self) -> Scope {
        self.scope
    }

    pub fn observed_at_utc(&self) -> &str {
        &self.observed_at_utc
    }

    pub fn comparison(&self) -> Comparison {
        self.comparison
    }

    pub fn fields(&self) -> &[FieldComparison] {
        &self.fields
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompareReadError {
    InvalidSnapshot,
    InvalidExpectations,
}

impl fmt::Display for CompareReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidSnapshot => "invalid saved v1 read snapshot",
            Self::InvalidExpectations => "invalid independent comparison values",
        })
    }
}

impl std::error::Error for CompareReadError {}

struct Expectations(BTreeMap<String, Reading>);

impl<'de> Deserialize<'de> for Expectations {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Object;
        impl<'de> Visitor<'de> for Object {
            type Value = Expectations;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object of unique comparison fields")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut values = BTreeMap::new();
                while let Some((key, value)) = map.next_entry()? {
                    if values.insert(key, value).is_some() {
                        return Err(de::Error::custom("duplicate field"));
                    }
                }
                Ok(Expectations(values))
            }
        }
        deserializer.deserialize_map(Object)
    }
}

fn aggregate(rows: &[FieldComparison]) -> Comparison {
    let mut status = None;
    for row in rows.iter().filter(|row| row.expected != Reading::Null) {
        status = Some(match (status, row.comparison) {
            (_, Comparison::Mismatch) => return Comparison::Mismatch,
            (Some(Comparison::Unknown), _) | (_, Comparison::Unknown) => Comparison::Unknown,
            _ => Comparison::Pass,
        });
    }
    status.unwrap_or(Comparison::Unknown)
}

// Python regenerates the timestamp and compares it exactly, so only canonical
// YYYY-MM-DDTHH:MM:SSZ survives, including the Gregorian calendar checks.
fn canonical_utc(time: &str) -> bool {
    let b = time.as_bytes();
    if b.len() != 20 {
        return false;
    }
    for (idx, ch) in b.iter().copied().enumerate() {
        let valid = match idx {
            4 | 7 => ch == b'-',
            10 => ch == b'T',
            13 | 16 => ch == b':',
            19 => ch == b'Z',
            _ => ch.is_ascii_digit(),
        };
        if !valid {
            return false;
        }
    }
    let pair = |i: usize| u16::from(b[i] - b'0') * 10 + u16::from(b[i + 1] - b'0');
    let (year, month, day) = (pair(0) * 100 + pair(2), pair(5), pair(8));
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        _ => return false,
    };
    year != 0 && (1..=days).contains(&day) && pair(11) < 24 && pair(14) < 60 && pair(17) < 60
}

// serde_json represents integer -0 as a float; Python's json.loads produces
// int(0). Normalize only standalone numeric -0, never strings/floats or bad JSON.
fn python_integer_zero(text: &str) -> Cow<'_, str> {
    if !text.contains("-0") {
        return Cow::Borrowed(text);
    }
    let bytes = text.as_bytes();
    let mut string = false;
    let mut escaped = false;
    let mut result = None::<Vec<u8>>;
    for (i, ch) in bytes.iter().copied().enumerate() {
        if string {
            if escaped {
                escaped = false;
            } else if ch == b'\\' {
                escaped = true;
            } else if ch == b'"' {
                string = false;
            }
        } else if ch == b'"' {
            string = true;
        } else if ch == b'-'
            && (i == 0 || matches!(bytes[i - 1], b':' | b',' | b'[' | b' ' | b'\t' | b'\r' | b'\n'))
            && bytes.get(i + 1) == Some(&b'0')
            && matches!(bytes.get(i + 2), None | Some(b',' | b'}' | b']' | b' ' | b'\t' | b'\r' | b'\n'))
        {
            result.get_or_insert_with(|| bytes.to_vec())[i] = b' ';
        }
    }
    match result {
        Some(b) => Cow::Owned(String::from_utf8(b).expect("only ASCII bytes replaced")),
        None => Cow::Borrowed(text),
    }
}

// A derive for a struct accepts positional JSON arrays as well as objects.
// The Python format accepts only objects, including inside the snapshot rows.
fn object<'de, D: Deserializer<'de>, T: Deserialize<'de>>(deserializer: D) -> Result<T, D::Error> {
    struct Object<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for Object<T> {
        type Value = T;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a JSON object")
        }

        fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<T, M::Error> {
            T::deserialize(de::value::MapAccessDeserializer::new(map))
        }
    }
    deserializer.deserialize_map(Object(std::marker::PhantomData))
}

#[derive(Deserialize)]
#[serde(transparent)]
struct SnapshotObject(#[serde(deserialize_with = "object")] Snapshot);

#[derive(Deserialize)]
#[serde(transparent)]
struct RowObject(#[serde(deserialize_with = "object")] FieldComparison);

fn rows<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<FieldComparison>, D::Error> {
    Ok(Vec::<RowObject>::deserialize(deserializer)?
        .into_iter()
        .map(|row| row.0)
        .collect())
}

/// Compare an exported snapshot with a nonempty object of separate operator
/// expectations. Inputs are decoded JSON text, not paths. Preserve raw object
/// keys until validation; a pre-parsed JSON map may have discarded duplicates.
/// Success certifies only this comparison, never physical monitor acceptance.
pub fn compare_saved_read_json(
    report: &str,
    expected: &str,
) -> Result<ComparedRead, CompareReadError> {
    use CompareReadError::*;
    let SnapshotObject(snapshot) = serde_json::from_str(&python_integer_zero(report))
        .map_err(|_| InvalidSnapshot)?;
    let slots = snapshot.scope.slots();
    if snapshot.format_version != 1
        || !canonical_utc(&snapshot.observed_at_utc)
        || snapshot.fields.len() != slots.len()
        || snapshot.fields.iter().zip(slots).any(|(row, &(name, bounds))| {
            row.field != name
                || (row.observed != Reading::Null && !row.observed.permitted(bounds))
                || (row.expected != Reading::Null && !row.expected.permitted(bounds))
                || row.comparison != row.observed.compare(row.expected)
        })
        || snapshot.comparison != aggregate(&snapshot.fields)
    {
        return Err(InvalidSnapshot);
    }

    let Expectations(goals) = serde_json::from_str(&python_integer_zero(expected))
        .map_err(|_| InvalidExpectations)?;
    if goals.is_empty() || goals.iter().any(|(name, &value)| {
        !slots.iter().any(|&(field, bounds)| name == field && value.permitted(bounds))
    }) {
        return Err(InvalidExpectations);
    }
    let fields: Vec<_> = snapshot
        .fields
        .into_iter()
        .filter_map(|mut row| {
            row.expected = *goals.get(&row.field)?;
            row.comparison = row.observed.compare(row.expected);
            Some(row)
        })
        .collect();
    Ok(ComparedRead {
        scope: snapshot.scope,
        observed_at_utc: snapshot.observed_at_utc,
        comparison: aggregate(&fields),
        fields,
        physical_acceptance_verified: false,
        provenance: PROVENANCE,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    // v1 export shape from the reference Python implementation.
    const OVERVIEW: &str = r#"{
      "format_version": 1, "scope": "overview",
      "observed_at_utc": "2024-02-29T01:02:03Z", "comparison": "mismatch",
      "fields": [
        {"field":"signal_is_hdr","observed":true,"expected":null,"comparison":"unknown"},
        {"field":"backlight","observed":50,"expected":40,"comparison":"mismatch"},
        {"field":"volume","observed":null,"expected":7,"comparison":"unknown"},
        {"field":"muted","observed":false,"expected":false,"comparison":"pass"}
      ]
    }"#;

    #[test]
    fn compares_independent_values_in_export_order_with_no_acceptance_claim() {
        let result = compare_saved_read_json(
            OVERVIEW,
            r#"{"volume":0,"muted":true,"backlight":50}"#,
        )
        .unwrap();
        assert_eq!(
            serde_json::to_value(result).unwrap(),
            json!({
                "scope": "overview", "observed_at_utc": "2024-02-29T01:02:03Z",
                "comparison":"mismatch","fields":[
                    {"field":"backlight","observed":50,"expected":50,"comparison":"pass"},
                    {"field":"volume","observed":null,"expected":0,"comparison":"unknown"},
                    {"field":"muted","observed":false,"expected":true,"comparison":"mismatch"}
                ],
                "physical_acceptance_verified":false,
                "provenance":"saved_file_and_operator_values_not_independently_verified"
            })
        );
        for (expected, status) in [
            (r#"{"backlight":50,"muted":false}"#, Comparison::Pass),
            (r#"{"backlight":50,"volume":0}"#, Comparison::Unknown),
            (r#"{"volume":0}"#, Comparison::Unknown),
        ] {
            assert_eq!(compare_saved_read_json(OVERVIEW, expected).unwrap().comparison(), status);
        }
    }

    #[test]
    fn recognizes_all_other_v1_scopes_and_slot_orders() {
        for (scope, fields, expected) in [
            (
                "picture",
                vec![("backlight", json!(1)), ("brightness", json!(0)),
                     ("contrast", json!(100)), ("saturation", json!(0)),
                     ("local_dimming", json!(3))],
                r#"{"backlight":1,"local_dimming":3}"#,
            ),
            (
                "audio",
                vec![("volume", json!(100)), ("muted", json!(false)),
                     ("dap_surround", json!(10)), ("eq_band120", json!(-10)),
                     ("eq_band500", json!(10)), ("eq_band1500", json!(0)),
                     ("eq_band4500", json!(0)), ("eq_band10000", json!(10))],
                r#"{"eq_band120":-10,"muted":false,"dap_surround":10}"#,
            ),
            (
                "game",
                vec![("freesync", json!(false)), ("signal_is_hdr", json!(true))],
                r#"{"signal_is_hdr":true,"freesync":false}"#,
            ),
            (
                "light",
                vec![("light_illumination", json!(14))],
                r#"{"light_illumination":14}"#,
            ),
        ] {
            let rows: Vec<_> = fields.iter().map(|(name, value)| json!({
                "field": name, "observed": value, "expected": null, "comparison": "unknown",
            })).collect();
            let report = json!({
                "format_version": 1, "scope": scope,
                "observed_at_utc": "2000-02-29T00:00:00Z",
                "comparison": "unknown", "fields": rows,
            });
            let result = compare_saved_read_json(&report.to_string(), expected).unwrap();
            assert_eq!(result.comparison(), Comparison::Pass, "{scope}");
        }
    }

    #[test]
    fn rejects_tampered_reports_and_missing_fields() {
        let mut cases = Vec::new();
        for (path, replacement) in [
            ("/format_version", json!(true)),
            ("/format_version", json!(1.0)),
            ("/scope", json!({"overview":null})),
            ("/observed_at_utc", json!("1900-02-29T01:02:03Z")),
            ("/observed_at_utc", json!("0000-02-29T01:02:03Z")),
            ("/observed_at_utc", json!("2024-02-29 01:02:03Z")),
            ("/observed_at_utc", json!("2024-02-29T01:02:60Z")),
            ("/observed_at_utc", json!("2024-02-29T24:02:03Z")),
            ("/comparison", json!("pass")),
            ("/comparison", json!({"mismatch":null})),
            ("/fields/0/observed", json!(1)),
            ("/fields/1/observed", json!(50.0)),
            ("/fields/1/observed", json!(101)),
            ("/fields/1/expected", json!(0)),
            ("/fields/1/comparison", json!("pass")),
            ("/fields/2/observed", json!([])),
            ("/fields/2/observed", json!({})),
            ("/fields/2/observed", json!([null])),
            ("/fields/2", json!(["volume", null, 7, "unknown"])),
            ("/fields/3/field", json!("volume")),
            ("/fields/3/field", json!("unallowlisted")),
        ] {
            let mut report: Value = serde_json::from_str(OVERVIEW).unwrap();
            *report.pointer_mut(path).unwrap() = replacement;
            cases.push(report);
        }
        for mutate in [
            |r: &mut Value| r["leaked_private_data"] = json!("test"),
            |r: &mut Value| r["fields"][0]["extra"] = json!("test"),
            |r: &mut Value| { r["fields"][0].as_object_mut().unwrap().remove("expected"); },
            |r: &mut Value| { r["fields"][2].as_object_mut().unwrap().remove("observed"); },
            |r: &mut Value| { r["fields"].as_array_mut().unwrap().pop(); },
            |r: &mut Value| r["fields"].as_array_mut().unwrap().swap(0, 1),
            |r: &mut Value| *r = json!([1, r["scope"], r["observed_at_utc"], r["comparison"], r["fields"]]),
        ] {
            let mut report: Value = serde_json::from_str(OVERVIEW).unwrap();
            mutate(&mut report);
            cases.push(report);
        }
        for report in cases {
            assert_eq!(compare_saved_read_json(&report.to_string(), r#"{"volume":0}"#),
                       Err(CompareReadError::InvalidSnapshot), "{report}");
        }
    }

    #[test]
    fn rejects_duplicates_and_noncanonical_input_types() {
        for report in [
            OVERVIEW.replace(r#""format_version": 1"#, r#""format_version": 1,"format_version": 1"#),
            OVERVIEW.replace(r#""observed":true"#, r#""observed":true,"obser\u0076ed":false"#),
        ] {
            assert_eq!(compare_saved_read_json(&report, r#"{"volume":0}"#),
                       Err(CompareReadError::InvalidSnapshot));
        }
        for expected in [
            r#"{"volume":0,"volu\u006de":0}"#, r#"{}"#, r#"null"#, r#"[]"#,
            r#"{"freesync":true}"#, r#"{"volume":null}"#, r#"{"volume":true}"#,
            r#"{"muted":0}"#, r#"{"volume":0.0}"#, r#"{"volume":-0.0}"#,
            r#"{"volume":-0e0}"#, r#"{"volume":-00}"#, r#"{"volume":-1}"#,
            r#"{"volume":101}"#, r#"{"volume":1e0}"#, r#"{"volume":NaN}"#,
            r#"{"volume":Infinity}"#, r#"{"volume":9223372036854775808}"#,
            r#"{"volume":{"k":0,"k":0}}"#, r#"{"volume":0}{}"#,
        ] {
            assert_eq!(compare_saved_read_json(OVERVIEW, expected),
                       Err(CompareReadError::InvalidExpectations), "{expected}");
        }
        let zero = compare_saved_read_json(OVERVIEW, r#"{"volume":-0}"#).unwrap();
        assert_eq!(zero.fields()[0].expected, Reading::Int(0));
    }
}
