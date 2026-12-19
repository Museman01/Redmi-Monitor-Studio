//! Offline, nominal wall-clock projection of Python's `rule-day` at 46e0193.
//! The caller supplies decoded profile IDs/names and rules in saved order.
//! This module does not load files, validate picture settings or saved session
//! fields, consult a clock/timezone, or perform any scheduled action.
//!
//! Scheduling semantics adapted from GProCopilot v1.0.6 (silenceLee, MIT;
//! see third_party/gprocopilot/LICENSE).

use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write;

const MINUTES: u16 = 1440;
pub const REPORT_MAX_BYTES: usize = 256 * 1024;
const BASIS: &str = "nominal_local_wall_clock";
const COMPARISON: &str = "winning_rule_and_profile_ids_only";
const ASSUMPTIONS: &str = "starts_at_midnight_without_session_assumes_success_never_runs";

#[derive(Debug, Clone, Copy)]
pub struct Profile<'a> {
    pub id: &'a str,
    pub name: &'a str,
}

#[derive(Debug, Clone, Copy)]
pub struct Rule<'a> {
    pub id: &'a str,
    pub profile_id: &'a str,
    pub start_minute: u16,
    pub end_minute: u16,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct SavedSchedule<'a> {
    pub profiles: &'a [Profile<'a>],
    pub rules: &'a [Rule<'a>],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DayError {
    InvalidDay,
    EmptyProfileIdOrName,
    DuplicateProfileId,
    EmptyRuleIdOrTarget,
    DuplicateRuleId,
    InvalidWindow,
    UnknownTarget,
    UnknownStartingProfile,
    ReportTooLarge,
}

fn check_day(day: &str) -> Result<(), DayError> {
    let raw = day.as_bytes();
    if raw.len() != 10
        || raw[4] != b'-'
        || raw[7] != b'-'
        || !raw[..4].iter().chain(&raw[5..7]).chain(&raw[8..]).all(u8::is_ascii_digit)
    {
        return Err(DayError::InvalidDay);
    }
    let year: u16 = day[..4].parse().unwrap(); // fixed-width ASCII digits above
    let month = &day[5..7];
    let day_number: u8 = day[8..].parse().unwrap();
    let max = match month {
        "01" | "03" | "05" | "07" | "08" | "10" | "12" => 31,
        "04" | "06" | "09" | "11" => 30,
        "02" if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        "02" => 28,
        _ => return Err(DayError::InvalidDay),
    };
    if year == 0 || day_number == 0 || day_number > max {
        return Err(DayError::InvalidDay);
    }
    Ok(())
}

fn blank(text: &str) -> bool {
    // Python str.strip also treats ASCII FS, GS, RS and US as whitespace.
    text.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
        .is_empty()
}

impl<'a> SavedSchedule<'a> {
    fn validate(self) -> Result<HashMap<&'a str, &'a str>, DayError> {
        let mut profiles = HashMap::new();
        for profile in self.profiles {
            if blank(profile.id) || blank(profile.name) {
                return Err(DayError::EmptyProfileIdOrName);
            }
            if profiles.insert(profile.id, profile.name).is_some() {
                return Err(DayError::DuplicateProfileId);
            }
        }
        let mut ids = HashSet::new();
        for rule in self.rules {
            if blank(rule.id) || blank(rule.profile_id) {
                return Err(DayError::EmptyRuleIdOrTarget);
            }
            if !ids.insert(rule.id) {
                return Err(DayError::DuplicateRuleId);
            }
            if rule.start_minute >= MINUTES || rule.end_minute >= MINUTES
                || rule.start_minute == rule.end_minute
            {
                return Err(DayError::InvalidWindow);
            }
            if !profiles.contains_key(rule.profile_id) {
                return Err(DayError::UnknownTarget);
            }
        }
        Ok(profiles)
    }
}

#[derive(Default)]
struct Events {
    starts: Vec<usize>,
    ends: Vec<usize>,
}

fn sweep<'a>(
    rules: &[Rule<'a>],
    mut visit: impl FnMut(u16, u16, &BTreeSet<usize>, usize) -> Result<(), DayError>,
) -> Result<(), DayError> {
    let mut events = BTreeMap::<u16, Events>::new();
    events.entry(0).or_default();
    events.entry(MINUTES).or_default();
    for (index, rule) in rules.iter().enumerate() {
        if !rule.enabled {
            continue;
        }
        let mut interval = |low, high| {
            if low < high {
                events.entry(low).or_default().starts.push(index);
                events.entry(high).or_default().ends.push(index);
            }
        };
        let (start, end) = (rule.start_minute, rule.end_minute);
        if start > end {
            interval(0, end);
            interval(start, MINUTES);
        } else {
            interval(start, end);
        }
    }

    let mut active = BTreeSet::new();
    let mut active_id_bytes = 0;
    let mut cuts = events.into_iter().peekable();
    while let Some((start, event)) = cuts.next() {
        let Some((end, _)) = cuts.peek() else { break };
        for index in event.ends {
            active.remove(&index);
            active_id_bytes -= rules[index].id.len();
        }
        for index in event.starts {
            active.insert(index);
            active_id_bytes += rules[index].id.len();
        }
        visit(start, *end, &active, active_id_bytes)?;
    }
    Ok(())
}

fn time_label(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

// serde emits compact UTF-8. Python's ensure_ascii additionally escapes DEL,
// non-ASCII scalars and non-BMP scalars as lowercase UTF-16 surrogate pairs.
fn encode(row: &impl Serialize) -> String {
    let raw = serde_json::to_string(row).expect("fixed, infallible rule-day report schema");
    let mut ascii = String::with_capacity(raw.len());
    for c in raw.chars() {
        if c < '\u{7f}' {
            ascii.push(c);
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                write!(ascii, "\\u{unit:04x}").unwrap();
            }
        }
    }
    ascii
}

struct Rows {
    json: String,
    remaining: usize,
}

impl Rows {
    fn new(empty_report_bytes: usize) -> Self {
        Self {
            json: String::new(),
            // Python reserves enough for both counters to reach four digits,
            // and two more bytes for a possible CRLF.
            remaining: REPORT_MAX_BYTES - empty_report_bytes - 5,
        }
    }

    fn require_space(&self, lower: usize) -> Result<(), DayError> {
        if lower > self.remaining {
            return Err(DayError::ReportTooLarge);
        }
        Ok(())
    }

    fn push(&mut self, row: &impl Serialize) -> Result<(), DayError> {
        let row = encode(row);
        let comma = !self.json.is_empty();
        let bytes = row.len() + usize::from(comma);
        self.require_space(bytes)?;
        self.remaining -= bytes;
        if comma {
            self.json.push(',');
        }
        self.json.push_str(&row);
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
struct Selection<'a> {
    rule_id: &'a str,
    profile_id: &'a str,
}

#[derive(Serialize)]
struct Transition<'a> {
    action: &'static str,
    profile_id: Option<&'a str>,
    assumed_active_profile_id: &'a str,
}

#[derive(Serialize)]
struct DayRow<'a> {
    start: String,
    end: String,
    winner: Option<&'a str>,
    profile: Option<&'a str>,
    enabled_matches_in_saved_order: Vec<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hypothetical_transition: Option<Transition<'a>>,
}

/// Compact ASCII JSON (no trailing newline), matching rule-day for a valid
/// schedule projection. Invalid input or an oversized report returns no JSON.
/// The day is a canonical Gregorian YYYY-MM-DD label, always 1,440 minutes.
/// A starting profile optionally previews transitions assuming success, from
/// midnight with no previous session; the reported intents are never executed.
pub fn evaluate_day(
    input: SavedSchedule<'_>, day: &str, starting_profile: Option<&str>,
) -> Result<String, DayError> {
    check_day(day)?;
    let profiles = input.validate()?;
    if starting_profile.is_some_and(|id| !profiles.contains_key(id)) {
        return Err(DayError::UnknownStartingProfile);
    }
    let report = |matched, rows: &str| {
        let assumptions = if starting_profile.is_some() {
            format!(",\"transition_assumptions\":\"{ASSUMPTIONS}\"")
        } else {
            String::new()
        };
        format!(
            "{{\"day\":\"{day}\",\"basis\":\"{BASIS}\",\"dry_run\":true,\"matched_minutes\":{matched},\"unmatched_minutes\":{},\"segments\":[{rows}]{assumptions}}}",
            MINUTES - matched,
        )
    };
    let mut rows = Rows::new(report(0, "").len());
    let mut matched = 0;
    let mut current = starting_profile;
    let mut session = None;
    sweep(input.rules, |start, end, active, active_id_bytes| {
        let selection = active.last().map(|&index| {
            let rule = input.rules[index];
            Selection { rule_id: rule.id, profile_id: rule.profile_id }
        });
        let winner = selection.map(|s| s.rule_id);
        let name = selection.map(|s| profiles[s.profile_id]);
        let mut lower = active_id_bytes + 3 * active.len()
            + winner.map_or(0, str::len) + name.map_or(0, str::len);
        // Each UTF-8 byte in these strings costs at least a byte in the
        // ASCII output. Check before building potentially oversized rows.
        rows.require_space(lower)?;
        let mut transition = None;
        if let (Some(original), Some(old)) = (starting_profile, current) {
            let (action, profile_id, assumed) = match (session, selection) {
                (old_selection, new) if old_selection == new => ("", None, old),
                (_, Some(new)) if new.profile_id == old => ("track_match", None, old),
                (_, Some(new)) => ("apply", Some(new.profile_id), new.profile_id),
                (Some(_), None) => ("restore", Some(original), original),
                (None, None) => unreachable!("equal selections handled above"),
            };
            if !action.is_empty() {
                lower += profile_id.map_or(0, str::len) + assumed.len();
                rows.require_space(lower)?;
                transition = Some(Transition { action, profile_id, assumed_active_profile_id: assumed });
                current = Some(assumed);
                session = selection;
            }
        }
        rows.push(&DayRow {
            start: time_label(start),
            end: time_label(end),
            winner,
            profile: name,
            enabled_matches_in_saved_order: active.iter().map(|&i| input.rules[i].id).collect(),
            hypothetical_transition: transition,
        })?;
        if selection.is_some() {
            matched += end - start;
        }
        Ok(())
    })?;
    Ok(report(matched, &rows.json))
}

fn winning_slots<'a>(rules: &[Rule<'a>]) -> Result<Vec<Option<Selection<'a>>>, DayError> {
    let mut slots = vec![None; usize::from(MINUTES)];
    sweep(rules, |start, end, active, _| {
        if let Some(&i) = active.last() {
            let rule = rules[i];
            slots[usize::from(start)..usize::from(end)].fill(Some(Selection {
                rule_id: rule.id,
                profile_id: rule.profile_id,
            }));
        }
        Ok(())
    })?;
    Ok(slots)
}

#[derive(Serialize)]
struct ComparisonRow<'a> {
    start: String,
    end: String,
    before: Option<Selection<'a>>,
    after: Option<Selection<'a>>,
}

/// Compact ASCII JSON of changed spans only (no trailing newline). Adjacent identical
/// (before, after) pairs coalesce; names and non-winning matches are ignored.
pub fn compare_day(
    before: SavedSchedule<'_>, after: SavedSchedule<'_>, day: &str,
) -> Result<String, DayError> {
    check_day(day)?;
    before.validate()?;
    after.validate()?;
    let report = |changed, rows: &str| {
        format!(
            "{{\"day\":\"{day}\",\"basis\":\"{BASIS}\",\"comparison\":\"{COMPARISON}\",\"dry_run\":true,\"changed_minutes\":{changed},\"unchanged_minutes\":{},\"segments\":[{rows}]}}",
            MINUTES - changed,
        )
    };
    let left = winning_slots(before.rules)?;
    let right = winning_slots(after.rules)?;
    let mut rows = Rows::new(report(0, "").len());
    let mut changed = 0;
    let mut start = 0;
    for end in 1..=MINUTES {
        let (a, b) = (left[usize::from(start)], right[usize::from(start)]);
        if end < MINUTES && (left[usize::from(end)], right[usize::from(end)]) == (a, b) {
            continue;
        }
        if a != b {
            rows.require_space([a, b].into_iter().flatten()
                .map(|s| s.rule_id.len() + s.profile_id.len()).sum())?;
            rows.push(&ComparisonRow {
                start: time_label(start),
                end: time_label(end),
                before: a,
                after: b,
            })?;
            changed += end - start;
        }
        start = end;
    }
    Ok(report(changed, &rows.json))
}
