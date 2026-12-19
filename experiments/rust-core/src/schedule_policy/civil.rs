//! Non-executing desktop schedule preview from owner-supplied time facts.

use super::{Sample, SchedulePolicy};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CivilMinute {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    /// The host resolved exactly one real instant for the local label.
    /// For a fold it supplies the offset of the actual occurrence.
    Resolved { local: CivilMinute, utc_offset_minutes: i16 },
    /// A skipped/gap label cannot be an observation of actual time.
    Nonexistent,
    /// Ambiguous local label with no resolved UTC offset.
    UnresolvedFold,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceEvent {
    ClockSample,
    Resume,
}

/// Ordered delivery from one trusted host source. A new nonzero generation
/// is required on a zone/rule change or observer restart. The generation
/// changes by owner action, never from a wall-time sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Observation {
    pub generation: u64,
    pub sequence: u64,
    pub resolution: Resolution,
    pub event: SourceEvent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejected {
    WrongGeneration,
    StaleDelivery,
    InvalidCivilMinute,
    Unresolved,
    EarlierInstant,
    InconsistentInstant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window<'a> {
    pub rule_id: &'a str,
    /// Consecutive civil day that owns this occurrence, not an elapsed-day count.
    pub occurrence_day: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preview<'a> {
    Baseline,
    DuplicateOrRepeatedMinute,
    Current { event: SourceEvent, winner: Option<Window<'a>> },
}

#[derive(Default)]
pub struct CivilPreview {
    generation: u64,
    seen: Option<u64>,
    last_utc: Option<i64>,
    last_civil: Option<i64>,
    civil_high_water: Option<i64>,
    last_resume: Option<i64>,
}

impl CivilPreview {
    /// Reset with a strictly new zone/event-stream generation. Discarded
    /// queued events cannot establish the replacement baseline.
    pub fn reset(&mut self, generation: u64) -> Result<(), Rejected> {
        if generation <= self.generation {
            return Err(Rejected::WrongGeneration);
        }
        *self = Self { generation, ..Self::default() };
        Ok(())
    }

    /// Read-only: does not advance scheduler ownership, timers or pending work.
    /// Window selection uses the existing schedule policy, including overlap
    /// priority and the original start day for a crossing-midnight window.
    pub fn preview<'a, T: Copy>(
        &mut self,
        schedule: &SchedulePolicy<'a, T>,
        observation: Observation,
        instant: T,
    ) -> Result<Preview<'a>, Rejected> {
        if self.generation == 0 || observation.generation != self.generation {
            return Err(Rejected::WrongGeneration);
        }
        if observation.sequence == 0 || self.seen.is_some_and(|seen| observation.sequence <= seen) {
            return Err(Rejected::StaleDelivery);
        }
        // An invalid delivered event still consumes its delivery sequence.
        self.seen = Some(observation.sequence);
        let Resolution::Resolved { local, utc_offset_minutes } = observation.resolution else {
            return Err(Rejected::Unresolved);
        };
        let (day, minute) = local.ordinal_minute().ok_or(Rejected::InvalidCivilMinute)?;
        if !(-1439..=1439).contains(&utc_offset_minutes) {
            return Err(Rejected::InvalidCivilMinute);
        }
        let civil = i64::from(day) * 1440 + i64::from(minute);
        let utc = civil - i64::from(utc_offset_minutes);
        if self.last_utc.is_some_and(|old| utc < old) {
            return Err(Rejected::EarlierInstant);
        }

        if self.last_utc == Some(utc) && self.last_civil != Some(civil) {
            return Err(Rejected::InconsistentInstant);
        }
        self.last_civil = Some(civil);
        let prior_civil = self.civil_high_water;
        let prior_utc = self.last_utc.replace(utc);
        self.civil_high_water = Some(prior_civil.map_or(civil, |old| old.max(civil)));
        let repeated_civil = prior_civil.is_some_and(|old| civil <= old);
        let event = observation.event;
        if event == SourceEvent::Resume {
            if self.last_resume == Some(utc) {
                return Ok(Preview::DuplicateOrRepeatedMinute);
            }
            self.last_resume = Some(utc);
        }
        if prior_utc.is_none() {
            return Ok(Preview::Baseline);
        }
        // A genuine resume may preview the current local window once, even
        // on the second side of a fold. Regular ticks suppress repeated
        // local labels, and neither mode enumerates missed labels.
        if event == SourceEvent::ClockSample && (repeated_civil || prior_utc == Some(utc)) {
            return Ok(Preview::DuplicateOrRepeatedMinute);
        }
        let winner = schedule.winning_occurrence(&Sample { day, minute, instant })
            .map(|(rule_id, occurrence_day)| Window { rule_id, occurrence_day });
        Ok(Preview::Current { event, winner })
    }
}

impl CivilMinute {
    fn ordinal_minute(self) -> Option<(i32, u16)> {
        let y = i32::from(self.year);
        let m = usize::from(self.month);
        let d = i32::from(self.day);
        if !(1..=9999).contains(&y) || !(1..=12).contains(&m)
            || self.hour > 23 || self.minute > 59
        {
            return None;
        }
        let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
        let days_before = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334, 365];
        let limit = days_before[m] - days_before[m - 1] + i32::from(leap && m == 2);
        if !(1..=limit).contains(&d) {
            return None;
        }
        let prev = y - 1;
        let ordinal = 365 * prev + prev / 4 - prev / 100 + prev / 400
            + days_before[m - 1] + i32::from(leap && m > 2) + d - 1;
        Some((ordinal, u16::from(self.hour) * 60 + u16::from(self.minute)))
    }
}
