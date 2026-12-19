//! Offline event supervisor. Inputs are synthetic facts; proposals do not
//! authorize or perform device operations. No clock, timer, transport, or I/O.
//!
//! GProCopilot v1.0.6 (6786a876f9ee5fbd31fbb037bb026ab93da6ca9d):
//! ProfileCoordinator schedules on wake and uses an exclusive transaction;
//! AppState excludes preset backlight while BrightnessSyncCoordinator is
//! active (enabled and controller present), and suspends HDRDimmingCoordinator
//! during preset/VRR work. The latter reacts only to matching signal events.
//! Fixture safety rules (independent verification, holds, stale and retry
//! handling) are documented in `docs/offline-automation.md`.

use crate::{
    brightness_curve::{add_sample, normalize_brightness, BrightnessBucket, CurveError, CurveStore},
    brightness_sync::{tick_decision, SyncInputs, SyncMemory},
    hdr_policy::{self, DimmingEligibility, DimmingIntent, DimmingMemory, DimmingSnapshot},
    saved_profile_library::SavedProfileLibrary,
    saved_profile_plan::{self, PlanError},
    saved_rule_day::Rule,
    schedule_policy::{self as schedule, Effect, Effects, Profiles, Sample, SchedulePolicy},
    Source,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

/// Immutable in-memory picture plans and schedule. Backlight ownership is
/// fixed for this supervisor: true models an enabled, available sync controller.
pub struct Catalog<'a> {
    effects: Profiles<'a>,
    plans: BTreeMap<&'a str, PresetPlan>,
    rules: Vec<Rule<'a>>,
    sync_owns_backlight: bool,
}

struct PresetPlan {
    hdr: bool,
    ordered: Vec<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogError {
    InvalidProfileId,
    InvalidRule,
    ProfilePlan(PlanError),
    UnsupportedEffect,
}

impl<'a> Catalog<'a> {
    pub fn new(
        library: &'a SavedProfileLibrary,
        sync_owns_backlight: bool,
    ) -> Result<Self, CatalogError> {
        let mut effects = Profiles::new();
        let mut plans = BTreeMap::new();
        for profile in &library.profiles {
            if profile.id.is_empty() || plans.contains_key(profile.id.as_str()) {
                return Err(CatalogError::InvalidProfileId);
            }
            let fields = saved_profile_plan::fields(&profile.settings, !sync_owns_backlight)
                .map_err(CatalogError::ProfilePlan)?;
            let mut expected = Effects::new();
            let mut ordered = Vec::new();
            for (field, value) in fields.ordered {
                let value = if let Some(value) = value.as_bool() {
                    Effect::Boolean(value)
                } else if let Some(value) = value.as_i64() {
                    Effect::Integer(value)
                } else if field == "rgbGains" {
                    let channel = |name: &str| {
                        value[name].as_i64().ok_or(CatalogError::UnsupportedEffect)
                    };
                    Effect::Rgb {
                        red: channel("red")?,
                        green: channel("green")?,
                        blue: channel("blue")?,
                    }
                } else {
                    return Err(CatalogError::UnsupportedEffect);
                };
                ordered.push(field);
                expected.insert(field.to_owned(), value);
            }
            effects.insert(profile.id.as_str(), expected);
            plans.insert(profile.id.as_str(), PresetPlan { hdr: fields.hdr, ordered });
        }
        let mut rule_ids = BTreeSet::new();
        let mut rules = Vec::with_capacity(library.rules.len());
        for rule in &library.rules {
            let (start, end) = (rule.window.start_minute, rule.window.end_minute);
            if rule.id.is_empty() || !rule_ids.insert(rule.id.as_str())
                || rule.profile_id.is_empty() || start >= 1440 || end >= 1440 || start == end
            {
                return Err(CatalogError::InvalidRule);
            }
            rules.push(Rule {
                id: &rule.id,
                profile_id: &rule.profile_id,
                start_minute: start,
                end_minute: end,
                enabled: rule.enabled,
            });
        }
        Ok(Self { effects, plans, rules, sync_owns_backlight })
    }

    fn applies(&self, profile: &str, signal: Option<bool>) -> bool {
        self.plans.get(profile).is_some_and(|plan| signal == Some(plan.hdr))
    }
}

/// A new connection generation must be supplied on every reconnect, including
/// to the same endpoint. Only synthetic fixture identity, not authentication.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Connection<'a> {
    pub endpoint: &'a str,
    pub generation: u64,
    pub display: &'a str,
    pub source: Source,
}

#[derive(Debug, Clone, Copy)]
pub struct Frame<'a, 'o> {
    /// Caller-owned timezone conversion; day/minute may move backward, but
    /// the injected elapsed time must not. No replay of skipped civil periods.
    pub time: Sample<Duration>,
    pub connection: Option<Connection<'a>>,
    pub awake: bool,
    pub write_gate_open: bool,
    pub preset_busy: bool,
    pub preset_exclusive: bool,
    pub vrr_transition: bool,
    /// Actual fixture signal evidence, never inferred from a picture mode.
    pub signal_hdr: Option<bool>,
    pub internal_brightness: Option<f64>,
    pub proved_profile_id: Option<&'a str>,
    /// Independent current effect observations, not values from a proposal.
    /// `backlight` and `localDimming` here are the same resources the scalar
    /// policies use; missing or ill-typed scalar readings are not writable.
    pub observed: &'o Effects,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Tick,
    Wake,
    SignalChanged(bool),
    /// Caller reports user intent; missing readback cannot create ownership.
    ManualPreset,
    ManualBacklight,
    ManualDimming,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidTime,
    InvalidConnection,
    Schedule(schedule::PolicyError),
    Brightness(CurveError),
}

impl From<schedule::PolicyError> for Error {
    fn from(value: schedule::PolicyError) -> Self { Self::Schedule(value) }
}

impl From<CurveError> for Error {
    fn from(value: CurveError) -> Self { Self::Brightness(value) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Candidate<'a> {
    Preset {
        action: schedule::Action,
        profile_id: &'a str,
        ordered_fields: &'a [&'static str],
        expected: &'a Effects,
    },
    Backlight(u8),
    Dimming(DimmingIntent),
}

// A handle for in-memory fixture matching only; the opaque ID is unique
// across supervisors so an answer from another fixture cannot match.
static NEXT_PROPOSAL: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Proposal<'a> {
    id: u64,
    generation: u64,
    connection: Connection<'a>,
    candidate: Candidate<'a>,
}

impl<'a> Proposal<'a> {
    pub fn connection(self) -> Connection<'a> { self.connection }
    pub fn candidate(self) -> Candidate<'a> { self.candidate }
    pub fn generation(self) -> u64 { self.generation }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Proposals<'a> {
    pub preset: Option<Proposal<'a>>,
    pub backlight: Option<Proposal<'a>>,
    pub dimming: Option<Proposal<'a>>,
}

#[derive(Debug, Clone, Copy)]
pub struct Outcome<'a, 'o> {
    pub echoed: Proposal<'a>,
    pub acknowledged: bool,
    pub independent_fixture: bool,
    pub observed: &'o Effects,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Completion {
    VerifiedOffline,
    Unverified,
    Stale,
}

#[derive(Clone, Copy)]
struct Previous<'a> {
    time: Sample<Duration>,
    connection: Option<Connection<'a>>,
    awake: bool,
    eligible: bool,
    signal: Option<bool>,
    internal: Option<f64>,
    observed_backlight: Option<i64>,
    observed_dimming: Option<i64>,
}

pub struct Supervisor<'a> {
    catalog: &'a Catalog<'a>,
    schedule: SchedulePolicy<'a, Duration>,
    previous: Option<Previous<'a>>,
    generation: u64,
    endpoint_generations: BTreeMap<&'a str, u64>,
    sync: SyncMemory,
    curves: CurveStore,
    dimming: DimmingMemory,
    last_known_signal: Option<bool>,
    manual_dimming: bool,
    manual_backlight: bool,
    attempted_backlight: Option<u8>,
    attempted_dimming: Option<DimmingIntent>,
    owned_occurrence: Option<(&'a str, i64)>,
    pending_preset: Option<(Proposal<'a>, schedule::Intent<'a>)>,
    pending_backlight: Option<Proposal<'a>>,
    pending_dimming: Option<Proposal<'a>>,
}

fn matches_effects(expected: &Effects, observed: &Effects) -> bool {
    expected.iter().all(|(key, value)| observed.get(key) == Some(value))
}

fn level(observed: &Effects, key: &str, min: i64, max: i64) -> Option<i64> {
    match observed.get(key) {
        Some(&Effect::Integer(value)) if (min..=max).contains(&value) => Some(value),
        _ => None,
    }
}

impl<'a> Supervisor<'a> {
    pub fn new(catalog: &'a Catalog<'a>, curves: CurveStore, dimming: DimmingMemory) -> Self {
        Self {
            catalog,
            schedule: SchedulePolicy::new(&catalog.rules, &catalog.effects),
            previous: None,
            generation: 0,
            endpoint_generations: BTreeMap::new(),
            sync: SyncMemory::default(),
            curves,
            dimming,
            last_known_signal: None,
            manual_dimming: false,
            manual_backlight: false,
            attempted_backlight: None,
            attempted_dimming: None,
            owned_occurrence: None,
            pending_preset: None,
            pending_backlight: None,
            pending_dimming: None,
        }
    }

    pub fn active_profile_id(&self) -> Option<&'a str> { self.schedule.active_profile_id() }

    fn proposal(&mut self, connection: Connection<'a>, candidate: Candidate<'a>) -> Proposal<'a> {
        let id = NEXT_PROPOSAL
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .expect("fixture proposal IDs exhausted; never reuse an ID");
        self.generation = self.generation.checked_add(1).expect("fixture generation exhausted");
        Proposal { id, generation: self.generation, connection, candidate }
    }

    fn withdraw_preset(&mut self) {
        if let Some((_, intent)) = self.pending_preset.take() {
            self.schedule.withdraw(intent);
        }
    }

    fn invalidate_all(&mut self) {
        self.generation = self.generation.checked_add(1).expect("fixture generation exhausted");
        self.withdraw_preset();
        self.pending_backlight = None;
        self.pending_dimming = None;
    }

    /// Advance the fixture once. Treat a re-evaluation as the newest fact;
    /// never obtain or complete a proposal against an older Frame.
    pub fn step(&mut self, frame: Frame<'a, '_>, event: Event) -> Result<Proposals<'a>, Error> {
        let old = self.previous;
        if frame.time.minute >= 1440
            || old.is_some_and(|old| old.time.instant > frame.time.instant)
        {
            return Err(Error::InvalidTime);
        }
        if let Some(connection) = frame.connection {
            let still_connected = old.and_then(|old| old.connection)
                .is_some_and(|old| old.endpoint == connection.endpoint);
            let stale = self.endpoint_generations.get(connection.endpoint).is_some_and(|&seen| {
                connection.generation < seen || (connection.generation == seen && !still_connected)
            });
            if connection.endpoint.is_empty() || connection.display.is_empty() || stale {
                return Err(Error::InvalidConnection);
            }
        }
        // Invalid host telemetry may suppress sync, but must not prevent an
        // observed disconnect or gate closure from retiring pending work.
        let internal = frame.internal_brightness.and_then(|raw| normalize_brightness(raw).ok());
        let eligible = frame.connection.is_some()
            && frame.awake && frame.write_gate_open && !frame.preset_busy
            && !frame.preset_exclusive && !frame.vrr_transition && frame.signal_hdr.is_some();
        let connected_changed = old.and_then(|old| old.connection) != frame.connection;
        let signal_changed = old.is_some_and(|old| old.signal != frame.signal_hdr);
        let woke = event == Event::Wake || (frame.awake && old.is_some_and(|old| !old.awake));
        let manual = matches!(event, Event::ManualPreset | Event::ManualBacklight | Event::ManualDimming);
        let occurrence_changed = old.is_some_and(|old| {
            self.schedule.winning_occurrence(&old.time) != self.schedule.winning_occurrence(&frame.time)
        });
        let actual_domain_changed = frame.signal_hdr.is_some()
            && self.last_known_signal.is_some() && frame.signal_hdr != self.last_known_signal;
        let observed_backlight = level(frame.observed, "backlight", 1, 100);
        let observed_dimming = level(frame.observed, "localDimming", 0, 3);

        if connected_changed || signal_changed || woke || manual
            || old.is_some_and(|old| old.eligible != eligible)
        {
            self.invalidate_all();
        } else if occurrence_changed {
            self.withdraw_preset();
        }
        if old.is_some_and(|old| old.internal != internal || old.observed_backlight != observed_backlight) {
            self.pending_backlight = None;
        }
        if old.is_some_and(|old| old.observed_dimming != observed_dimming) {
            self.pending_dimming = None;
        }
        if internal.is_some() && old.is_some_and(|old| old.internal != internal) {
            self.manual_backlight = false;
        }

        let proved_profile = frame.proved_profile_id.filter(|id| {
            self.catalog.applies(id, frame.signal_hdr)
                && matches_effects(&self.catalog.effects[id], frame.observed)
        });
        if connected_changed {
            if old.and_then(|old| old.connection).is_some() {
                self.schedule.disconnect(frame.time)?;
            }
            if let Some(connection) = frame.connection {
                self.schedule.connect(frame.time, connection.endpoint, proved_profile)?;
                self.endpoint_generations.insert(connection.endpoint, connection.generation);
            }
        } else if signal_changed && self.schedule.active_profile_id().is_some() {
            // Changing/losing the observed signal forfeits old preset
            // custody. Never restore an old domain's profile afterwards.
            self.schedule.manual_override(frame.time, None)?;
        }
        if connected_changed || signal_changed || woke {
            self.sync = SyncMemory::default();
            self.attempted_backlight = None;
        }
        if connected_changed || actual_domain_changed {
            self.attempted_dimming = None;
            self.manual_dimming = false;
            self.manual_backlight = false;
        }
        if connected_changed || frame.signal_hdr.is_some() {
            self.last_known_signal = frame.signal_hdr;
        }
        self.previous = Some(Previous {
            time: frame.time, connection: frame.connection, awake: frame.awake,
            eligible, signal: frame.signal_hdr, internal, observed_backlight, observed_dimming,
        });
        let catalog = self.catalog;
        let owned = self.schedule.active_profile_id();
        // Revalidate custody before tracking, capturing a prior profile for
        // an apply, or restoring. A missing or divergent frame permanently
        // drops the old ownership; a later lookalike cannot revive it.
        if owned.is_some_and(|id| {
            !catalog.applies(id, frame.signal_hdr)
                || !matches_effects(&catalog.effects[id], frame.observed)
        }) {
            self.withdraw_preset();
            // Block only the occurrence whose verified custody was lost.
            // A different current winner can reconcile against no baseline.
            let blocked = self.schedule.session().and(self.owned_occurrence.take());
            self.schedule.forget_custody(blocked);
        }
        if manual {
            return self.manual(frame, event, proved_profile, internal);
        }
        let Some(connection) = frame.connection.filter(|_| eligible) else {
            return Ok(Proposals::default());
        };
        let mut forget_schedule = false;
        let tick = self.schedule.evaluate_filtered(frame.time, true, false, |action, id| {
            let matches = catalog.applies(id, frame.signal_hdr);
            if action == schedule::Action::Restore && !matches {
                forget_schedule = true;
            }
            matches
        })?;
        if forget_schedule {
            self.schedule.forget_custody(self.owned_occurrence.take());
        }
        if let Some(session) = self.schedule.session() {
            let occurrence = self.schedule.winning_occurrence(&frame.time);
            if occurrence.is_some_and(|(winner, _)| winner == session.rule_id) {
                self.owned_occurrence = occurrence;
            }
        }
        if let schedule::Tick::Staged(intent) = tick {
            self.pending_backlight = None;
            self.pending_dimming = None;
            let profile_id = intent.profile_id();
            let proposal = self.proposal(connection, Candidate::Preset {
                action: intent.action(), profile_id,
                ordered_fields: &catalog.plans[profile_id].ordered,
                expected: intent.expected(),
            });
            self.pending_preset = Some((proposal, intent));
            return Ok(Proposals { preset: Some(proposal), ..Proposals::default() });
        }
        if self.pending_preset.is_some() {
            return Ok(Proposals::default());
        }

        self.scalars(frame, connection, event, internal)
    }

    fn manual(
        &mut self,
        frame: Frame<'a, '_>,
        event: Event,
        proved_profile: Option<&'a str>,
        internal: Option<f64>,
    ) -> Result<Proposals<'a>, Error> {
        match event {
            Event::ManualPreset => {
                self.schedule.manual_override(frame.time, proved_profile)?;
                self.manual_dimming = true;
                if !self.catalog.sync_owns_backlight {
                    self.manual_backlight = true;
                }
            }
            Event::ManualDimming => {
                self.manual_dimming = true;
                // Presets always contain local dimming; a user change makes
                // that preset's prior automatic restore ownership uncertain.
                self.schedule.manual_override(frame.time, proved_profile)?;
            }
            Event::ManualBacklight if !self.catalog.sync_owns_backlight => {
                self.manual_backlight = true;
                self.schedule.manual_override(frame.time, proved_profile)?;
            }
            Event::ManualBacklight => {
                // In-memory calibration only with a known new sample. Unlike
                // upstream never fabricate a 50% host-brightness sample.
                self.manual_backlight = true;
                if let (Some(conn), Some(hdr), Some(x), Some(y)) = (
                    frame.connection, frame.signal_hdr, internal,
                    level(frame.observed, "backlight", 1, 100),
                ) {
                    let bucket = if hdr { BrightnessBucket::Hdr } else { BrightnessBucket::Sdr };
                    let curve = self.curves.curve(conn.display, bucket).cloned().unwrap_or_default();
                    self.curves.set_curve(conn.display, bucket, add_sample(&curve, x, y)?);
                    self.sync.last_internal = Some(x);
                    self.sync.last_applied = Some(y as u8);
                    self.sync.last_write_at = Some(frame.time.instant.as_secs_f64());
                    self.manual_backlight = false;
                }
            }
            _ => unreachable!("only manual events reach the manual handler"),
        }
        Ok(Proposals::default())
    }

    fn scalars(
        &mut self,
        frame: Frame<'a, '_>,
        conn: Connection<'a>,
        event: Event,
        internal: Option<f64>,
    ) -> Result<Proposals<'a>, Error> {
        let hdr = frame.signal_hdr.expect("eligible frame has a known signal");
        let mut proposals = Proposals::default();
        if self.catalog.sync_owns_backlight && !self.manual_backlight {
            let bucket = if hdr { BrightnessBucket::Hdr } else { BrightnessBucket::Sdr };
            let curve = self.curves.curve(conn.display, bucket).cloned().unwrap_or_default();
            let decision = tick_decision(
                self.sync, SyncInputs { hdr, ..SyncInputs::default() },
                frame.time.instant.as_secs_f64(), internal, &curve,
            )?;
            self.sync = decision.memory;
            if let (true, Some(target), Some(measured), None) = (
                decision.propose_write, decision.target, level(frame.observed, "backlight", 1, 100),
                self.pending_backlight,
            ) {
                if self.attempted_backlight != Some(target)
                    && measured.abs_diff(i64::from(target)) > 1
                {
                    let proposal = self.proposal(conn, Candidate::Backlight(target));
                    self.pending_backlight = Some(proposal);
                    proposals.backlight = Some(proposal);
                }
            }
        }

        if let Event::SignalChanged(event_hdr) = event {
            let observed = level(frame.observed, "localDimming", 0, 3);
            let snapshot = DimmingSnapshot { signal_is_hdr: Some(hdr), local_dimming: observed };
            let gates = DimmingEligibility { connected: true, ..DimmingEligibility::default() };
            if !self.manual_dimming && self.pending_dimming.is_none() && observed.is_some() {
                if let Some(intent) = hdr_policy::decide(self.dimming, gates, snapshot, Some(event_hdr)) {
                    if self.attempted_dimming != Some(intent)
                        && hdr_policy::allow_at_commit(intent, gates, snapshot, true)
                    {
                        let proposal = self.proposal(conn, Candidate::Dimming(intent));
                        self.pending_dimming = Some(proposal);
                        proposals.dimming = Some(proposal);
                    }
                }
            }
        }
        Ok(proposals)
    }

    /// Consume one synthetic response, not a dispatch authorization. Duplicate
    /// or superseded answers do not clear newer proposals or publish progress.
    pub fn complete(
        &mut self,
        proposal: Proposal<'a>,
        outcome: Outcome<'a, '_>,
    ) -> Result<Completion, Error> {
        let proof = outcome.echoed == proposal && outcome.acknowledged && outcome.independent_fixture;
        match proposal.candidate {
            Candidate::Preset { .. } => {
                let Some((pending, intent)) = self.pending_preset else {
                    return Ok(Completion::Stale);
                };
                if pending != proposal { return Ok(Completion::Stale); }
                self.pending_preset = None;
                let evidence = if proof {
                    schedule::Evidence::Fixture {
                        echoed_intent: intent, acknowledged: true, independent: true,
                        observed: outcome.observed,
                    }
                } else {
                    schedule::Evidence::Failed
                };
                match self.schedule.complete(intent, evidence) {
                    schedule::Completion::AppliedVerifiedOffline => {
                        let time = self.previous.expect("staged after frame").time;
                        self.owned_occurrence = self.schedule.winning_occurrence(&time);
                        Ok(Completion::VerifiedOffline)
                    }
                    schedule::Completion::RestoredVerifiedOffline => {
                        self.owned_occurrence = None;
                        Ok(Completion::VerifiedOffline)
                    }
                    schedule::Completion::Unverified => {
                        self.schedule.manual_override(self.previous.expect("staged after frame").time, None)?;
                        Ok(Completion::Unverified)
                    }
                    schedule::Completion::Stale => Ok(Completion::Stale),
                }
            }
            Candidate::Backlight(target) => {
                if self.pending_backlight != Some(proposal) { return Ok(Completion::Stale); }
                self.pending_backlight = None;
                self.attempted_backlight = Some(target);
                if proof && level(outcome.observed, "backlight", 1, 100)
                    .is_some_and(|value| value.abs_diff(i64::from(target)) <= 1)
                {
                    self.sync.last_applied = Some(target);
                    self.sync.last_write_at = self.previous.map(|prev| prev.time.instant.as_secs_f64());
                    Ok(Completion::VerifiedOffline)
                } else {
                    Ok(Completion::Unverified)
                }
            }
            Candidate::Dimming(intent) => {
                if self.pending_dimming != Some(proposal) { return Ok(Completion::Stale); }
                self.pending_dimming = None;
                self.attempted_dimming = Some(intent);
                if proof && level(outcome.observed, "localDimming", 0, 3) == Some(intent.level) {
                    Ok(Completion::VerifiedOffline)
                } else {
                    Ok(Completion::Unverified)
                }
            }
        }
    }
}
