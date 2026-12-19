//! Deterministic state and fixture-verification policy from Python
//! `gpro_schedule.py` and `gpro_schedule_runner.py` at 46e01939865c12c9ce733152e87494bf2f5403b5.
//! No clock, timezone conversion, callbacks, persistence, control, or transport:
//! callers supply existing local time labels and synthetic facts. A staged
//! intent is data only and is not an authorization to change a device.
//!
//! Scheduling adapted from GProCopilot v1.0.6 (silenceLee); MIT notice below.

use crate::saved_rule_day::Rule;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
pub mod civil;

// Compare identities only inside this process; this is not transport/session
// authentication, and an intent must never be serialized or replayed on a link.
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sample<T> {
    /// Local civil day in an increasing, consecutive day numbering system.
    pub day: i32,
    pub minute: u16,
    /// Opaque instant supplied by the caller; only stored on a new session.
    pub instant: T,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActiveSchedule<'a, T> {
    pub rule_id: &'a str,
    pub previous_profile_id: Option<&'a str>,
    pub applied_profile_id: &'a str,
    pub started_at: T,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    Integer(i64),
    Boolean(bool),
    Text(String),
    Rgb { red: i64, green: i64, blue: i64 },
}

pub type Effects = BTreeMap<String, Effect>;
pub type Profiles<'a> = BTreeMap<&'a str, Effects>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Apply,
    Restore,
}

/// Read-only request identity from this policy instance's current intent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Intent<'a> {
    instance: u64,
    action: Action,
    profile_id: &'a str,
    endpoint: &'a str,
    generation: u64,
    expected: &'a Effects,
}

impl<'a> Intent<'a> {
    pub fn action(self) -> Action { self.action }
    pub fn profile_id(self) -> &'a str { self.profile_id }
    pub fn endpoint(self) -> &'a str { self.endpoint }
    pub fn generation(self) -> u64 { self.generation }
    pub fn expected(self) -> &'a Effects { self.expected }
}

#[derive(Debug, Clone, Copy)]
pub enum Evidence<'a> {
    Failed,
    Fixture {
        echoed_intent: Intent<'a>,
        acknowledged: bool,
        independent: bool,
        observed: &'a Effects,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tick<'a> {
    Unchanged,
    Suppressed,
    Tracked,
    Ended,
    Unverified,
    Staged(Intent<'a>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Completion {
    AppliedVerifiedOffline,
    RestoredVerifiedOffline,
    Unverified,
    Stale,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyError {
    EmptyEndpoint,
    InvalidMinute,
    GenerationExhausted,
}

fn contains(rule: Rule<'_>, minute: u16) -> bool {
    let (start, end) = (rule.start_minute, rule.end_minute);
    rule.enabled && start < 1440 && end < 1440 && match start.cmp(&end) {
        std::cmp::Ordering::Less => start <= minute && minute < end,
        std::cmp::Ordering::Greater => start <= minute || minute < end,
        std::cmp::Ordering::Equal => false,
    }
}

fn occurrence<'a, T>(rule: Rule<'a>, sample: &Sample<T>) -> (&'a str, i64) {
    let tail = rule.start_minute > rule.end_minute && sample.minute < rule.end_minute;
    (rule.id, i64::from(sample.day) - i64::from(tail))
}

type Pending<'a, T> = (Intent<'a>, Option<ActiveSchedule<'a, T>>);

pub struct SchedulePolicy<'a, T> {
    instance: u64,
    rules: &'a [Rule<'a>],
    profiles: &'a Profiles<'a>,
    endpoint: Option<&'a str>,
    generation: u64,
    blocked: BTreeSet<(&'a str, i64)>,
    pending: Option<Pending<'a, T>>,
    active: Option<&'a str>,
    session: Option<ActiveSchedule<'a, T>>,
    incomplete: bool,
}

impl<'a, T: Copy> SchedulePolicy<'a, T> {
    pub fn new(rules: &'a [Rule<'a>], profiles: &'a Profiles<'a>) -> Self {
        let instance = NEXT_INSTANCE.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .expect("schedule policy instance IDs exhausted; never reuse an ID");
        Self {
            instance, rules, profiles, endpoint: None, generation: 0, blocked: BTreeSet::new(),
            pending: None, active: None, session: None, incomplete: false,
        }
    }

    pub fn active_profile_id(&self) -> Option<&'a str> { self.active }
    pub fn session(&self) -> Option<ActiveSchedule<'a, T>> { self.session }
    pub fn application_incomplete(&self) -> bool { self.incomplete }

    fn validate(sample: &Sample<T>) -> Result<(), PolicyError> {
        if sample.minute >= 1440 { Err(PolicyError::InvalidMinute) } else { Ok(()) }
    }

    fn next_generation(&self, delta: u64) -> Result<u64, PolicyError> {
        self.generation.checked_add(delta).ok_or(PolicyError::GenerationExhausted)
    }

    fn block_windows(&mut self, sample: &Sample<T>) {
        self.blocked.extend(self.rules.iter().copied()
            .filter(|rule| contains(*rule, sample.minute))
            .map(|rule| occurrence(rule, sample)));
    }

    /// Establish synthetic endpoint authority or replace the old one. A
    /// replacement invalidates the old generation and suppresses its windows.
    pub fn connect(&mut self, sample: Sample<T>, endpoint: &'a str,
                   verified_active_id: Option<&'a str>) -> Result<(), PolicyError> {
        if endpoint.is_empty() { return Err(PolicyError::EmptyEndpoint); }
        Self::validate(&sample)?;
        let replacing = self.endpoint.is_some();
        let generation = self.next_generation(if replacing { 2 } else { 1 })?;
        if replacing {
            self.block_windows(&sample);
            self.session = None;
        }
        self.endpoint = Some(endpoint);
        self.generation = generation;
        self.active = verified_active_id.filter(|id| self.profiles.contains_key(id));
        self.incomplete = false;
        Ok(())
    }

    pub fn disconnect(&mut self, sample: Sample<T>) -> Result<(), PolicyError> {
        Self::validate(&sample)?;
        let generation = self.next_generation(1)?;
        if self.endpoint.is_some() { self.block_windows(&sample); }
        self.endpoint = None;
        self.generation = generation;
        self.session = None;
        self.active = None;
        self.incomplete = false;
        Ok(())
    }

    pub fn manual_override(&mut self, sample: Sample<T>,
                           verified_active_id: Option<&'a str>) -> Result<(), PolicyError> {
        Self::validate(&sample)?;
        let generation = self.next_generation(1)?;
        self.block_windows(&sample);
        self.generation = generation;
        self.session = None;
        self.active = verified_active_id.filter(|id| self.endpoint.is_some() && self.profiles.contains_key(id));
        self.incomplete = verified_active_id.is_none();
        Ok(())
    }

    fn winner(&self, minute: u16) -> Option<Rule<'a>> {
        self.rules.iter().rev().copied().find(|rule| contains(*rule, minute))
    }

    pub(crate) fn winning_occurrence(&self, sample: &Sample<T>) -> Option<(&'a str, i64)> {
        self.winner(sample.minute).map(|rule| occurrence(rule, sample))
    }

    /// Reconcile only this sample. Never replay intervals skipped between samples.
    /// The caller must explicitly supply a gate result; pending intent
    /// also blocks reentrance until its completion is accounted for.
    pub fn evaluate(&mut self, sample: Sample<T>, write_gate_open: bool,
                    busy: bool) -> Result<Tick<'a>, PolicyError> {
        self.evaluate_filtered(sample, write_gate_open, busy, |_, _| true)
    }

    /// Optional supervisor gate for the selected target, including no-write
    /// tracking. A held winner does not fall back to a lower-priority rule.
    pub(crate) fn evaluate_filtered(&mut self, sample: Sample<T>, write_gate_open: bool,
                                    busy: bool, mut eligible: impl FnMut(Action, &'a str) -> bool)
                                    -> Result<Tick<'a>, PolicyError> {
        let Some(endpoint) = self.endpoint.filter(|_| write_gate_open && !busy && self.pending.is_none()) else {
            return Ok(Tick::Unchanged);
        };
        Self::validate(&sample)?;
        self.blocked.retain(|&(_, day)| day >= i64::from(sample.day) - 1);
        let wanted = self.winner(sample.minute);
        let (action, target, next_session) = if let Some(rule) = wanted {
            if self.blocked.contains(&occurrence(rule, &sample)) {
                // A suppressed winner does not fall back to another rule.
                return Ok(Tick::Suppressed);
            }
            let target = rule.profile_id;
            if self.session.is_some_and(|s| s.rule_id == rule.id && s.applied_profile_id == target)
                || !self.profiles.contains_key(target) || !eligible(Action::Apply, target)
            {
                return Ok(Tick::Unchanged);
            }
            let next = ActiveSchedule {
                rule_id: rule.id,
                previous_profile_id: self.session.map_or(self.active, |s| s.previous_profile_id),
                applied_profile_id: target,
                started_at: sample.instant,
            };
            if self.active == Some(target) && !self.incomplete {
                self.session = Some(next);
                return Ok(Tick::Tracked);
            }
            (Action::Apply, target, Some(next))
        } else {
            let Some(session) = self.session else { return Ok(Tick::Unchanged) };
            let previous = session.previous_profile_id.filter(|id| self.profiles.contains_key(id));
            let Some(target) = previous.filter(|_| !self.incomplete && self.active == Some(session.applied_profile_id)) else {
                self.session = None;
                return Ok(Tick::Ended);
            };
            if !eligible(Action::Restore, target) { return Ok(Tick::Unchanged); }
            (Action::Restore, target, None)
        };
        // An empty preset cannot stage a meaningful intent. No prior effect
        // was attempted, so keep existing verified ownership unchanged.
        let expected = &self.profiles[target];
        if expected.is_empty() { return Ok(Tick::Unverified); }
        let generation = self.next_generation(1)?;
        let intent = Intent { instance: self.instance, action, profile_id: target, endpoint, generation, expected };
        self.generation = generation;
        self.pending = Some((intent, next_session));
        Ok(Tick::Staged(intent))
    }

    pub(crate) fn forget_custody(&mut self, occurrence: Option<(&'a str, i64)>) {
        self.blocked.extend(occurrence);
        self.active = None;
        self.session = None;
        self.incomplete = true;
    }

    /// Withdraw a proposal known not to have run. Do not use for a failed or
    /// uncertain attempt: such an attempt must still clear verified ownership.
    pub(crate) fn withdraw(&mut self, intent: Intent<'a>) {
        if self.pending.is_some_and(|(pending, _)| pending == intent) {
            self.pending = None;
        }
    }

    /// Consume the matching staged intent once. Authority changes invalidate
    /// late evidence without touching the newer state. The caller must finish
    /// the pending synchronous synthetic attempt even if its authority changed.
    /// No new clock or gate sample is taken here. This is not a live dispatch
    /// authorization; unverifiable effects discard ownership rather than restore.
    pub fn complete(&mut self, intent: Intent<'a>, evidence: Evidence<'_>) -> Completion {
        let Some((pending, next_session)) = self.pending else { return Completion::Stale };
        if pending != intent { return Completion::Stale; }
        self.pending = None;
        if self.endpoint != Some(intent.endpoint) || self.generation != intent.generation {
            return Completion::Stale;
        }
        let verified = matches!(evidence,
            Evidence::Fixture { echoed_intent, acknowledged: true, independent: true, observed }
                if echoed_intent == intent && intent.expected.iter()
                    .all(|(key, value)| observed.get(key) == Some(value)));
        if !verified {
            self.active = None;
            self.session = None;
            self.incomplete = true;
            return Completion::Unverified;
        }
        self.active = Some(intent.profile_id);
        self.session = next_session;
        self.incomplete = false;
        match intent.action {
            Action::Apply => Completion::AppliedVerifiedOffline,
            Action::Restore => Completion::RestoredVerifiedOffline,
        }
    }
}

/*
MIT License

Copyright (c) 2026 silenceLee

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
*/

#[cfg(test)]
mod tests {
    use super::*;

    const NIGHT: Rule<'_> = Rule { id: "night", profile_id: "night", start_minute: 1320, end_minute: 360, enabled: true };
    const LATE: Rule<'_> = Rule { id: "late", profile_id: "late", start_minute: 1380, end_minute: 120, enabled: true };
    const RULES: [Rule<'_>; 2] = [NIGHT, LATE];

    fn sample(day: i32, minute: u16) -> Sample<(i32, u16)> {
        Sample { day, minute, instant: (day, minute) }
    }

    fn effects(brightness: i64, sensor: bool) -> Effects {
        BTreeMap::from([
            ("brightness".into(), Effect::Integer(brightness)),
            ("lightSensor".into(), Effect::Boolean(sensor)),
        ])
    }

    fn profiles() -> Profiles<'static> {
        BTreeMap::from([
            ("prior", effects(35, false)), ("night", effects(10, true)),
            ("late", effects(5, false)), ("manual", effects(85, false)),
        ])
    }

    fn intent<'a>(tick: Tick<'a>, action: Action, id: &str) -> Intent<'a> {
        let Tick::Staged(value) = tick else { panic!("unexpected: {tick:?}") };
        assert_eq!((value.action(), value.profile_id()), (action, id));
        value
    }

    fn good<'a>(value: Intent<'a>) -> Evidence<'a> {
        Evidence::Fixture {
            echoed_intent: value, acknowledged: true, independent: true, observed: value.expected(),
        }
    }

    #[test]
    fn different_policy_instances_never_share_an_intent_or_echo() {
        let profiles = profiles();
        let mut left = SchedulePolicy::new(&RULES, &profiles);
        let mut right = SchedulePolicy::new(&RULES, &profiles);
        let now = sample(1, 1320);
        left.connect(now, "same-endpoint", Some("prior")).unwrap();
        right.connect(now, "same-endpoint", Some("prior")).unwrap();
        let a = intent(left.evaluate(now, true, false).unwrap(), Action::Apply, "night");
        let b = intent(right.evaluate(now, true, false).unwrap(), Action::Apply, "night");
        assert_eq!(a.generation(), b.generation());
        assert_ne!(a, b);
        assert_eq!(right.complete(a, good(a)), Completion::Stale);
        assert_eq!(right.active_profile_id(), Some("prior"));
        assert_eq!(right.complete(b, good(b)), Completion::AppliedVerifiedOffline);
        assert_eq!(left.complete(a, good(b)), Completion::Unverified);
        assert!(left.application_incomplete());
        assert_eq!(left.active_profile_id(), None);
    }

    #[test]
    fn overlap_preserves_original_and_restores_only_after_verified_effects() {
        let profiles = profiles();
        let mut state = SchedulePolicy::new(&RULES, &profiles);
        state.connect(sample(1, 1320), "one", Some("prior")).unwrap();
        for (day, minute, id, prior) in [
            (1, 1320, "night", "prior"), (1, 1380, "late", "night"), (2, 120, "night", "late"),
        ] {
            let value = intent(state.evaluate(sample(day, minute), true, false).unwrap(), Action::Apply, id);
            assert_eq!(state.active_profile_id(), Some(prior));
            assert_eq!(state.evaluate(sample(day, minute), true, false), Ok(Tick::Unchanged));
            assert_eq!(state.complete(value, good(value)), Completion::AppliedVerifiedOffline);
            assert_eq!(state.session().unwrap().previous_profile_id, Some("prior"));
            assert_eq!(state.session().unwrap().started_at, (day, minute));
        }
        assert_eq!(state.evaluate(sample(2, 360), false, false), Ok(Tick::Unchanged));
        assert_eq!(state.evaluate(sample(2, 360), true, true), Ok(Tick::Unchanged));
        let restore = intent(state.evaluate(sample(2, 360), true, false).unwrap(), Action::Restore, "prior");
        assert_eq!(state.active_profile_id(), Some("night"));
        assert!(state.session().is_some());
        assert_eq!(state.complete(restore, good(restore)), Completion::RestoredVerifiedOffline);
        assert_eq!(state.active_profile_id(), Some("prior"));
        assert_eq!(state.session(), None);
        assert_eq!(state.complete(restore, good(restore)), Completion::Stale);
    }

    #[test]
    fn wake_does_not_replay_missed_winners_and_unchanged_keeps_start() {
        let profiles = profiles();
        let mut state = SchedulePolicy::new(&RULES, &profiles);
        state.connect(sample(1, 1320), "one", Some("night")).unwrap();
        assert_eq!(state.evaluate(sample(1, 1320), true, false), Ok(Tick::Tracked));
        assert_eq!(state.evaluate(sample(2, 240), true, false), Ok(Tick::Unchanged));
        assert_eq!(state.session().unwrap().started_at, (1, 1320));
        // Exact Python behavior: already matched profile is its own prior.
        let value = intent(state.evaluate(sample(2, 360), true, false).unwrap(), Action::Restore, "night");
        assert_eq!(state.complete(value, good(value)), Completion::RestoredVerifiedOffline);
        assert_eq!(state.evaluate(sample(3, 500), true, false), Ok(Tick::Unchanged));
    }

    #[test]
    fn connected_or_manual_generation_changes_make_pending_evidence_stale() {
        let profiles = profiles();
        for replace in [true, false] {
            let mut state = SchedulePolicy::new(&RULES, &profiles);
            assert_eq!(state.evaluate(sample(1, 1320), true, false), Ok(Tick::Unchanged));
            state.connect(sample(1, 1320), "one", Some("prior")).unwrap();
            let value = intent(state.evaluate(sample(1, 1320), true, false).unwrap(), Action::Apply, "night");
            // Both overlapping windows get blocked, including across midnight.
            if replace {
                state.connect(sample(1, 1380), "two", Some("manual")).unwrap();
            } else {
                state.manual_override(sample(1, 1380), Some("manual")).unwrap();
            }
            assert_eq!(state.complete(value, good(value)), Completion::Stale);
            for (day, minute) in [(1, 1380), (2, 0), (2, 120)] {
                assert_eq!(state.evaluate(sample(day, minute), true, false), Ok(Tick::Suppressed));
            }
            assert_eq!(state.active_profile_id(), Some("manual"));
            assert_eq!(state.evaluate(sample(2, 360), true, false), Ok(Tick::Unchanged));
            let next = intent(state.evaluate(sample(2, 1320), true, false).unwrap(), Action::Apply, "night");
            assert!(next.generation() > value.generation());
            assert_eq!(state.complete(value, good(value)), Completion::Stale);
            assert_eq!(state.complete(next, good(next)), Completion::AppliedVerifiedOffline);
            assert_eq!(state.session().unwrap().previous_profile_id, Some("manual"));
        }
    }

    #[test]
    fn disconnect_drops_prior_and_reconnect_does_not_resume_this_occurrence() {
        let profiles = profiles();
        let mut state = SchedulePolicy::new(&RULES, &profiles);
        state.connect(sample(1, 1320), "one", Some("prior")).unwrap();
        let value = intent(state.evaluate(sample(1, 1320), true, false).unwrap(), Action::Apply, "night");
        state.complete(value, good(value));
        state.disconnect(sample(2, 60)).unwrap();
        assert_eq!(state.active_profile_id(), None);
        assert_eq!(state.session(), None);
        state.connect(sample(2, 60), "one", Some("manual")).unwrap();
        assert_eq!(state.evaluate(sample(2, 60), true, false), Ok(Tick::Suppressed));
        assert_eq!(state.evaluate(sample(2, 360), true, false), Ok(Tick::Unchanged));
    }

    #[test]
    fn acknowledgement_wrong_echo_missing_wrong_type_wrong_value_and_failure_are_unverified() {
        let profiles = profiles();
        for variant in 0..7 {
            let mut state = SchedulePolicy::new(&RULES, &profiles);
            state.connect(sample(1, 1320), "one", Some("prior")).unwrap();
            let value = intent(state.evaluate(sample(1, 1320), true, false).unwrap(), Action::Apply, "night");
            let mut observed = value.expected().clone();
            let mut echo = value;
            match variant {
                2 => echo.endpoint = "wrong",
                3 => { observed.remove("lightSensor"); }
                4 => { observed.insert("lightSensor".into(), Effect::Integer(1)); }
                5 => { observed.insert("brightness".into(), Effect::Integer(11)); }
                _ => {}
            }
            let evidence = if variant == 6 {
                Evidence::Failed
            } else {
                Evidence::Fixture { echoed_intent: echo, acknowledged: variant != 0,
                                    independent: variant != 1, observed: &observed }
            };
            assert_eq!(state.complete(value, evidence), Completion::Unverified);
            assert_eq!(state.active_profile_id(), None);
            assert_eq!(state.session(), None);
            assert!(state.application_incomplete());
            assert_eq!(state.evaluate(sample(2, 360), true, false), Ok(Tick::Unchanged));
        }
    }

    #[test]
    fn empty_preset_does_not_stage_and_failed_restore_clears_ownership() {
        let mut profiles = profiles();
        profiles.insert("late", BTreeMap::new());
        let mut state = SchedulePolicy::new(&RULES, &profiles);
        state.connect(sample(1, 1320), "one", Some("prior")).unwrap();
        let value = intent(state.evaluate(sample(1, 1320), true, false).unwrap(), Action::Apply, "night");
        state.complete(value, good(value));
        assert_eq!(state.evaluate(sample(1, 1380), true, false), Ok(Tick::Unverified));
        assert_eq!(state.active_profile_id(), Some("night"));
        assert!(!state.application_incomplete());
        assert_eq!(state.session().unwrap().previous_profile_id, Some("prior"));
        let restore = intent(state.evaluate(sample(2, 360), true, false).unwrap(), Action::Restore, "prior");
        assert_eq!(state.complete(restore, Evidence::Failed), Completion::Unverified);
        assert!(state.application_incomplete());
        assert_eq!(state.active_profile_id(), None);
        assert_eq!(state.session(), None);
    }

    #[test]
    fn missing_target_never_falls_back_and_unknown_prior_ends() {
        let mut profiles = profiles();
        profiles.remove("late");
        let mut state = SchedulePolicy::new(&RULES, &profiles);
        state.connect(sample(1, 1320), "one", Some("nonexistent")).unwrap();
        assert_eq!(state.evaluate(sample(1, 1380), true, false), Ok(Tick::Unchanged));
        let value = intent(state.evaluate(sample(2, 120), true, false).unwrap(), Action::Apply, "night");
        state.complete(value, good(value));
        assert_eq!(state.session().unwrap().previous_profile_id, None);
        assert_eq!(state.evaluate(sample(2, 360), true, false), Ok(Tick::Ended));
        assert_eq!(state.active_profile_id(), Some("night"));
    }

    #[test]
    fn incomplete_or_unowned_effects_end_without_restoring() {
        let profiles = profiles();
        for (active, incomplete) in [(Some("manual"), false), (Some("night"), true)] {
            let mut state = SchedulePolicy::new(&RULES, &profiles);
            state.connect(sample(1, 1320), "one", Some("prior")).unwrap();
            let value = intent(state.evaluate(sample(1, 1320), true, false).unwrap(), Action::Apply, "night");
            state.complete(value, good(value));
            // Synthetic boundary snapshot: exercise the independent guard
            // even when there is a known preceding profile and old session.
            state.active = active;
            state.incomplete = incomplete;
            assert_eq!(state.evaluate(sample(2, 360), true, false), Ok(Tick::Ended));
            assert_eq!(state.session(), None);
            assert_eq!(state.active_profile_id(), active);
            assert_eq!(state.application_incomplete(), incomplete);
        }
    }

    #[test]
    fn local_input_and_authority_errors_fail_closed() {
        let profiles = profiles();
        let mut state = SchedulePolicy::new(&RULES, &profiles);
        assert_eq!(state.connect(sample(1, 1320), "", None), Err(PolicyError::EmptyEndpoint));
        assert_eq!(state.connect(sample(1, 1440), "one", None), Err(PolicyError::InvalidMinute));
        assert_eq!(state.evaluate(sample(1, 1320), true, false), Ok(Tick::Unchanged));
        state.connect(sample(1, 1320), "one", Some("night")).unwrap();
        assert_eq!(state.evaluate(sample(1, 1440), true, false), Err(PolicyError::InvalidMinute));
        state.generation = u64::MAX;
        assert_eq!(state.disconnect(sample(1, 1320)), Err(PolicyError::GenerationExhausted));
        assert_eq!(state.active_profile_id(), Some("night"));
        assert_eq!(state.evaluate(sample(1, 1320), true, false), Ok(Tick::Tracked));
    }
}
