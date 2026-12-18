//! Deterministic offline fleet. No transport, threads, timers or OS event polling.
use crate::{control::{Backend, ControlError, Controller, Profile, Setting, State}, Source};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub const MAX_DEVICES: usize = 32;
pub const MAX_RULES: usize = 64;
pub const JOURNAL_LIMIT: usize = 128;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Fault { #[default] None, Offline, RejectWrite, IgnoreWrite, LostReadback }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimError { Offline, Rejected, ReadbackLost, UnknownDevice, DuplicateDevice, Capacity, InvalidId, InvalidEvent, DuplicateRule }

pub struct VirtualMonitor {
    profile: Profile,
    state: State,
    fault: Fault,
    pending_lost_readback: bool,
    writes: u64,
}
impl VirtualMonitor {
    fn new(profile: Profile) -> Self {
        Self { profile, state: State { source: Some(Source::Dp), volume: Some(40),
            backlight: Some(65), muted: Some(false) }, fault: Fault::None,
            pending_lost_readback: false, writes: 0 }
    }
    pub fn state(&self) -> State { self.state }
    pub fn profile(&self) -> Profile { self.profile }
    pub fn writes(&self) -> u64 { self.writes }
    pub fn fault(&self) -> Fault { self.fault }
}
impl Backend for &mut VirtualMonitor {
    type Error = SimError;
    fn read_state(&mut self) -> Result<State, SimError> {
        if self.fault == Fault::Offline { return Err(SimError::Offline); }
        if self.pending_lost_readback {
            self.pending_lost_readback = false;
            return Err(SimError::ReadbackLost);
        }
        Ok(self.state)
    }
    fn write(&mut self, setting: Setting) -> Result<(), SimError> {
        if self.fault == Fault::Offline { return Err(SimError::Offline); }
        self.writes = self.writes.saturating_add(1);
        if self.fault == Fault::RejectWrite { return Err(SimError::Rejected); }
        if self.fault != Fault::IgnoreWrite {
            match setting {
                Setting::Source(v) => self.state.source = Some(v),
                Setting::Volume(v) => self.state.volume = Some(v),
                Setting::Backlight(v) => self.state.backlight = Some(v),
            }
        }
        self.pending_lost_readback = self.fault == Fault::LostReadback;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event { Hdr(bool), ForegroundApp(String), Minute(u16) }
impl Event {
    pub fn valid(&self) -> bool {
        match self {
            Self::Hdr(_) => true,
            Self::ForegroundApp(s) => !s.trim().is_empty() && s.len() <= 128 && !s.chars().any(char::is_control),
            Self::Minute(m) => *m < 1440,
        }
    }
    pub(crate) fn matches(&self, event: &Self) -> bool {
        match (self, event) {
            (Self::ForegroundApp(a), Self::ForegroundApp(b)) => a.trim().eq_ignore_ascii_case(b.trim()),
            _ => self == event,
        }
    }
}
#[derive(Debug, Clone)]
pub struct Rule {
    pub id: String,
    pub target: String,
    pub enabled: bool,
    pub priority: i32,
    pub trigger: Event,
    pub action: Setting,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome { Confirmed(State), InvalidSetting, NotConfirmed, Failed(SimError), SkippedAfterFailure }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalEntry {
    pub sequence: u64,
    pub target: String,
    pub rule: String,
    pub setting: Setting,
    pub outcome: Outcome,
}
#[derive(Default)]
pub struct Fleet {
    devices: BTreeMap<String, VirtualMonitor>,
    journal: VecDeque<JournalEntry>,
    sequence: u64,
}
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
fn kind(setting: Setting) -> u8 {
    match setting { Setting::Source(_) => 0, Setting::Backlight(_) => 1, Setting::Volume(_) => 2 }
}

pub(crate) fn winners<'a>(event: &Event, rules: &'a [Rule]) -> BTreeMap<(&'a str, u8), &'a Rule> {
    let mut selected = BTreeMap::<(&str, u8), &Rule>::new();
    for rule in rules.iter().filter(|r| r.enabled && r.trigger.matches(event)) {
        let key = (rule.target.as_str(), kind(rule.action));
        if selected.get(&key).map_or(true, |old| old.priority < rule.priority) {
            selected.insert(key, rule);
        }
    }
    selected
}

impl Fleet {
    pub fn standard() -> Self {
        let mut fleet = Self::default();
        fleet.add("virtual-2025", Profile::GPro2025).expect("static device");
        fleet.add("virtual-2026", Profile::GPro2026).expect("static device");
        fleet
    }
    pub fn add(&mut self, id: &str, profile: Profile) -> Result<(), SimError> {
        if !valid_id(id) { return Err(SimError::InvalidId); }
        if self.devices.contains_key(id) { return Err(SimError::DuplicateDevice); }
        if self.devices.len() >= MAX_DEVICES { return Err(SimError::Capacity); }
        self.devices.insert(id.into(), VirtualMonitor::new(profile));
        Ok(())
    }
    pub fn devices(&self) -> impl Iterator<Item = (&str, &VirtualMonitor)> {
        self.devices.iter().map(|(id, monitor)| (id.as_str(), monitor))
    }
    pub fn device(&self, id: &str) -> Option<&VirtualMonitor> { self.devices.get(id) }
    pub fn journal(&self) -> &VecDeque<JournalEntry> { &self.journal }
    pub fn clear_journal(&mut self) { self.journal.clear(); }
    pub fn set_fault(&mut self, id: &str, fault: Fault) -> Result<(), SimError> {
        let monitor = self.devices.get_mut(id).ok_or(SimError::UnknownDevice)?;
        monitor.fault = fault;
        monitor.pending_lost_readback = false;
        Ok(())
    }
    /// One winner per device and setting kind. Higher priority wins, ties use
    /// declaration order. Device IDs and setting kinds define execution order.
    /// Failures halt remaining actions on that device for this event, never
    /// retry or roll back uncertain writes, and never halt independent devices.
    /// Caller provides discrete events; no clock, OS listener, or implicit replay.
    pub fn dispatch(&mut self, event: &Event, rules: &[Rule]) -> Result<Vec<JournalEntry>, SimError> {
        if rules.len() > MAX_RULES { return Err(SimError::Capacity); }
        if !event.valid() || rules.iter().any(|r| !r.trigger.valid()) { return Err(SimError::InvalidEvent); }
        if rules.iter().any(|r| !valid_id(&r.id)) { return Err(SimError::InvalidId); }
        let mut ids = BTreeSet::new();
        if rules.iter().any(|r| !ids.insert(r.id.as_str())) { return Err(SimError::DuplicateRule); }
        if rules.iter().any(|r| !self.devices.contains_key(&r.target)) { return Err(SimError::UnknownDevice); }
        let mut result = Vec::new();
        self.dispatch_inner(event, rules, Some(&mut result));
        Ok(result)
    }
    /// Internal fast path: Lab validates the immutable rules at edit/import time.
    /// The standard fleet has no device removal or profile mutation.
    pub(crate) fn dispatch_prepared(&mut self, event: &Event, rules: &[Rule]) -> usize {
        self.dispatch_inner(event, rules, None)
    }
    fn dispatch_inner(&mut self, event: &Event, rules: &[Rule], mut result: Option<&mut Vec<JournalEntry>>) -> usize {
        let winners = winners(event, rules);
        let mut failed = BTreeSet::new();
        let count = winners.len();
        if let Some(entries) = result.as_deref_mut() { entries.reserve(count); }
        for ((id, _), rule) in winners {
            let outcome = if failed.contains(id) { Outcome::SkippedAfterFailure } else {
                let monitor = self.devices.get_mut(id).expect("validated target");
                let profile = monitor.profile;
                let outcome = match Controller::new(profile, &mut *monitor).set(rule.action) {
                    Ok(state) => Outcome::Confirmed(state),
                    Err(ControlError::InvalidSetting) => Outcome::InvalidSetting,
                    Err(ControlError::NotConfirmed(_)) => Outcome::NotConfirmed,
                    Err(ControlError::Backend(e)) => Outcome::Failed(e),
                };
                if !matches!(outcome, Outcome::Confirmed(_)) { failed.insert(id); }
                outcome
            };
            self.sequence = self.sequence.saturating_add(1);
            let entry = JournalEntry { sequence: self.sequence, target: id.into(), rule: rule.id.clone(), setting: rule.action, outcome };
            if self.journal.len() == JOURNAL_LIMIT { self.journal.pop_front(); }
            if let Some(entries) = result.as_deref_mut() { entries.push(entry.clone()); }
            self.journal.push_back(entry);
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const A: &str = "virtual-2025";
    const B: &str = "virtual-2026";
    fn rule(id: &str, target: &str, priority: i32, action: Setting) -> Rule {
        Rule { id: id.into(), target: target.into(), enabled: true, priority, trigger: Event::Hdr(true), action }
    }
    #[test]
    fn devices_and_capabilities() {
        let mut f = Fleet::standard();
        let rules = [rule("a", A, 0, Setting::Volume(73)), rule("b", B, 0, Setting::Source(Source::UsbC))];
        assert!(f.dispatch(&Event::Hdr(true), &rules).unwrap().iter().all(|e| matches!(e.outcome, Outcome::Confirmed(_))));
        assert_eq!(f.device(A).unwrap().state().volume, Some(73));
        assert_eq!(f.device(A).unwrap().state().source, Some(Source::Dp));
        assert_eq!(f.device(B).unwrap().state().volume, Some(40));
        assert_eq!(f.device(B).unwrap().state().source, Some(Source::UsbC));
        let bad = f.dispatch(&Event::Hdr(true), &[rule("bad", A, 0, Setting::Source(Source::UsbC))]).unwrap();
        assert_eq!(bad[0].outcome, Outcome::InvalidSetting);
        assert_eq!(f.device(A).unwrap().writes(), 1);
    }
    #[test]
    fn priority_ties_and_independent_settings() {
        let mut f = Fleet::standard();
        let rules = [rule("low", A, 0, Setting::Volume(10)), rule("high", A, 9, Setting::Volume(30)),
            rule("tie", A, 9, Setting::Volume(99)), rule("light", A, 1, Setting::Backlight(80))];
        let e = f.dispatch(&Event::Hdr(true), &rules).unwrap();
        assert_eq!(e.iter().map(|e| e.rule.as_str()).collect::<Vec<_>>(), ["light", "high"]);
        assert_eq!(f.device(A).unwrap().state().volume, Some(30));
        assert_eq!(f.device(A).unwrap().state().backlight, Some(80));
    }
    #[test]
    fn disabled_and_unmatched() {
        let mut f = Fleet::standard();
        let mut r = rule("disabled", A, 1, Setting::Volume(20)); r.enabled = false;
        assert!(f.dispatch(&Event::Hdr(true), &[r]).unwrap().is_empty());
        assert!(f.dispatch(&Event::Hdr(false), &[rule("no-match", A, 1, Setting::Volume(20))]).unwrap().is_empty());
        assert!(f.journal().is_empty());
        assert_eq!(f.device(A).unwrap().writes(), 0);
    }
    #[test]
    fn app_and_minute_events() {
        let mut f = Fleet::standard();
        let mut r = rule("app", A, 1, Setting::Volume(10));
        r.trigger = Event::ForegroundApp("game.exe".into());
        assert_eq!(f.dispatch(&Event::ForegroundApp(" GAME.EXE ".into()), &[r.clone()]).unwrap().len(), 1);
        r.trigger = Event::Minute(1439);
        assert!(f.dispatch(&Event::Minute(0), &[r.clone()]).unwrap().is_empty());
        assert_eq!(f.dispatch(&Event::Minute(1439), &[r]).unwrap().len(), 1);
        assert_eq!(f.dispatch(&Event::Minute(1440), &[]), Err(SimError::InvalidEvent));
    }
    #[test]
    fn faults_no_retry_and_isolation() {
        for (fault, outcome, volume, writes) in [
            (Fault::Offline, Outcome::Failed(SimError::Offline), 40, 0),
            (Fault::RejectWrite, Outcome::Failed(SimError::Rejected), 40, 1),
            (Fault::IgnoreWrite, Outcome::NotConfirmed, 40, 1),
            (Fault::LostReadback, Outcome::Failed(SimError::ReadbackLost), 90, 1),
        ] {
            let mut f = Fleet::standard();
            f.set_fault(A, fault).unwrap();
            let rules = [rule("a", A, 0, Setting::Volume(90)), rule("b", B, 0, Setting::Backlight(20))];
            let e = f.dispatch(&Event::Hdr(true), &rules).unwrap();
            assert_eq!(e[0].outcome, outcome);
            assert!(matches!(e[1].outcome, Outcome::Confirmed(_)));
            assert_eq!(f.device(A).unwrap().state().volume, Some(volume));
            assert_eq!(f.device(A).unwrap().writes(), writes);
            assert_eq!(f.device(B).unwrap().state().backlight, Some(20));
        }
    }
    #[test]
    fn failure_stops_only_target_and_explicit_recovery() {
        let mut f = Fleet::standard();
        f.set_fault(A, Fault::LostReadback).unwrap();
        let rules = [rule("a-light", A, 0, Setting::Backlight(90)), rule("a-volume", A, 0, Setting::Volume(90)), rule("b", B, 0, Setting::Volume(20))];
        let e = f.dispatch(&Event::Hdr(true), &rules).unwrap();
        assert_eq!(e[0].outcome, Outcome::Failed(SimError::ReadbackLost));
        assert_eq!(e[1].outcome, Outcome::SkippedAfterFailure);
        assert!(matches!(e[2].outcome, Outcome::Confirmed(_)));
        assert_eq!(f.device(A).unwrap().writes(), 1);
        f.set_fault(A, Fault::None).unwrap();
        assert!(f.dispatch(&Event::Hdr(true), &rules).unwrap().iter().all(|e| matches!(e.outcome, Outcome::Confirmed(_))));
        assert_eq!(f.device(A).unwrap().writes(), 2);
    }
    #[test]
    fn validation_precedes_execution() {
        let mut f = Fleet::standard();
        let rules = [rule("ok", A, 0, Setting::Volume(20)), rule("bad", "missing", 0, Setting::Volume(99))];
        assert_eq!(f.dispatch(&Event::Hdr(true), &rules), Err(SimError::UnknownDevice));
        let rules = [rule("same", A, 0, Setting::Volume(20)), rule("same", B, 0, Setting::Volume(99))];
        assert_eq!(f.dispatch(&Event::Hdr(true), &rules), Err(SimError::DuplicateRule));
        assert_eq!(f.device(A).unwrap().writes(), 0);
        assert_eq!(f.add(A, Profile::GPro2025), Err(SimError::DuplicateDevice));
        assert_eq!(f.add("../x", Profile::GPro2025), Err(SimError::InvalidId));
    }
    #[test]
    fn bounded_stress_and_dedup() {
        let mut f = Fleet::standard();
        for i in 0..10_000 {
            let value = ((i / 2) % 101) as u8;
            let r = rule("stress", A, 0, Setting::Volume(value));
            assert!(matches!(f.dispatch(&Event::Hdr(true), &[r]).unwrap()[0].outcome, Outcome::Confirmed(_)));
        }
        assert_eq!(f.device(A).unwrap().writes(), 5_000);
        assert_eq!(f.device(B).unwrap().writes(), 0);
        assert_eq!(f.journal().len(), JOURNAL_LIMIT);
        assert_eq!(f.journal().front().unwrap().sequence, 10_000 - JOURNAL_LIMIT as u64 + 1);
        assert_eq!(f.journal().back().unwrap().sequence, 10_000);
        f.clear_journal(); assert!(f.journal().is_empty());
    }
    #[test]
    fn capacity_limits() {
        let mut f = Fleet::default();
        for i in 0..MAX_DEVICES { f.add(&format!("d{i}"), Profile::GPro2025).unwrap(); }
        assert_eq!(f.add("overflow", Profile::GPro2025), Err(SimError::Capacity));
        let rules: Vec<_> = (0..=MAX_RULES).map(|i| rule(&format!("r{i}"), "d0", 0, Setting::Volume(1))).collect();
        assert_eq!(f.dispatch(&Event::Hdr(true), &rules), Err(SimError::Capacity));
    }
}
