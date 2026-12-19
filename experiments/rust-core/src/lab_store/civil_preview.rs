//! Explicit preview on the live in-memory Desktop rule configuration.
//! All input is caller-supplied preview data, never a trusted host trigger.

use crate::{
    lab::{Lab, Trigger},
    schedule_policy::{civil::*, Profiles, SchedulePolicy},
};
use serde::Deserialize;
use serde_json::{json, Value};

// Avoid numeric aliasing at the JavaScript boundary.
pub(super) const MAX_JSON_INTEGER: u64 = (1 << 53) - 1;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Input {
    Status,
    Rebaseline { revision: u64, generation: u64 },
    Observe {
        revision: u64, generation: u64, sequence: u64,
        event: Event, resolution: Time,
    },
    Refresh { revision: u64, generation: u64, sequence: u64, target: String },
    Inspect { revision: u64, generation: u64, sequence: u64, target: String },
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Event { Tick, Resume }

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Time {
    Resolved { year: u16, month: u8, day: u8, hour: u8, minute: u8, utc_offset_minutes: i16 },
    Nonexistent,
    UnresolvedFold,
}

impl Time {
    fn resolution(&self) -> Resolution {
        match *self {
            Self::Resolved { year, month, day, hour, minute, utc_offset_minutes } => Resolution::Resolved {
                local: CivilMinute { year, month, day, hour, minute }, utc_offset_minutes,
            },
            Self::Nonexistent => Resolution::Nonexistent,
            Self::UnresolvedFold => Resolution::UnresolvedFold,
        }
    }

    fn minute(&self) -> Option<u16> {
        match *self {
            Self::Resolved { hour, minute, .. } => Some(u16::from(hour) * 60 + u16::from(minute)),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(super) struct RulePreview {
    gate: CivilPreview,
    generation: u64,
    delivered_sequence: u64,
    requires_rebaseline: bool,
    current: Option<(Resolution, u16, u64)>, // resolved occurrence, minute, edit revision
}

impl RulePreview {
    fn check(&self, supplied: u64, actual: u64, generation: u64) -> Result<(), String> {
        if supplied != actual { return Err("Stale rules revision".into()); }
        if generation == 0 || generation != self.generation { return Err("Stale civil-time generation".into()); }
        Ok(())
    }

    pub(super) fn run(&mut self, lab: &Lab, revision: u64, request: Value) -> Result<Value, String> {
        let input: Input = serde_json::from_value(request).map_err(|e| e.to_string())?;
        match input {
            Input::Status => Ok(json!({"revision": revision, "generation": self.generation, "sequence": self.delivered_sequence, "requiresRebaseline": self.requires_rebaseline})),
            Input::Rebaseline { revision: expected, generation } => {
                if expected != revision { return Err("Stale rules revision".into()); }
                if generation > MAX_JSON_INTEGER { return Err("Civil-time generation out of range".into()); }
                self.gate.reset(generation).map_err(|e| format!("{e:?}"))?;
                self.generation = generation;
                self.delivered_sequence = 0;
                self.requires_rebaseline = false;
                self.current = None;
                Ok(json!({"status":"rebaselined", "revision":revision, "generation":generation, "sequence":0}))
            }
            Input::Observe { revision: expected, generation, sequence, event, resolution } => {
                self.check(expected, revision, generation)?;
                if self.requires_rebaseline {
                    return Err("Backward UTC correction requires a new civil-time generation".into());
                }
                if sequence <= self.delivered_sequence || sequence > MAX_JSON_INTEGER {
                    return Err("Stale or invalid civil-time sequence".into());
                }
                // No cached presentation survives a newer event unless it is
                // admitted. Backward UTC needs explicit host rebaseline.
                self.delivered_sequence = sequence;
                let previous = self.current.take();
                let resolved = resolution.resolution();
                let profiles = Profiles::new();
                let empty = SchedulePolicy::new(&[], &profiles);
                let admission = self.gate.preview(&empty, Observation {
                    generation, sequence, resolution: resolved,
                    event: match event { Event::Tick => SourceEvent::ClockSample, Event::Resume => SourceEvent::Resume },
                }, ());
                let admitted = admission.map_err(|error| {
                    if error == Rejected::EarlierInstant { self.requires_rebaseline = true; }
                    format!("{error:?}")
                })?;
                let status = match admitted {
                    Preview::Baseline => "baseline",
                    Preview::DuplicateOrRepeatedMinute => {
                        // A second sample of the exact same civil offset
                        // occurrence can retain the preview. A repeated fold
                        // label with a different offset cannot borrow it.
                        self.current = previous.filter(|(occurrence, _, _)| *occurrence == resolved);
                        "duplicate"
                    }
                    Preview::Current { .. } => {
                        self.current = Some((resolved, resolution.minute().ok_or("No admitted minute")?, revision));
                        "current"
                    }
                };
                Ok(json!({"status":status, "revision":revision, "generation":generation, "sequence":sequence}))
            }
            Input::Inspect { revision: expected, generation, sequence, target } => {
                self.present(lab, revision, expected, generation, sequence, &target, false)
            }
            Input::Refresh { revision: expected, generation, sequence, target } => {
                self.present(lab, revision, expected, generation, sequence, &target, true)
            }
        }
    }

    fn present(
        &self, lab: &Lab, revision: u64, expected: u64, generation: u64,
        sequence: u64, target: &str, after_edit: bool,
    ) -> Result<Value, String> {
        self.check(expected, revision, generation)?;
        if sequence != self.delivered_sequence { return Err("Stale civil-time preview".into()); }
        let (_, minute, admitted_revision) = self.current.ok_or("No current civil-time preview")?;
        if (after_edit && admitted_revision >= revision) || (!after_edit && admitted_revision != revision) {
            return Err("Rule preview needs the current edit revision".into());
        }

        // Use the exact existing virtual-lab winner selector (priority/target
        // semantics), but export only IDs, never an action payload.
        let selected = lab.selected_actions(&Trigger::Minute(minute), target)?;
        let ids: Vec<&str> = selected.as_array().ok_or("Missing rule preview")?
            .iter().map(|row| row.get("id").and_then(Value::as_str).ok_or("Missing rule ID"))
            .collect::<Result<_, _>>()?;
        Ok(json!({
            "status":"preview", "revision":revision, "generation":generation,
            "sequence":sequence, "target":target, "minute":minute, "matchingRuleIds":ids, "executed":false
        }))
    }
}
