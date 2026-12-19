use redmi_wire_core::{
    automation_supervisor::{Candidate, Catalog, Completion, Connection, Error, Event, Frame, Outcome, Proposal, Supervisor},
    brightness_curve::{CurvePoint, Curve, CurveStore, BrightnessBucket},
    hdr_policy::DimmingMemory,
    saved_profile_library::{decode, SavedProfileLibrary},
    schedule_policy::{Action, Effect, Effects, Sample},
    Source,
};
use serde_json::{json, Value};
use std::time::Duration;

fn settings(brightness: u8, backlight: u8, local_dimming: u8, hdr: bool) -> Value {
    let mut settings = json!({
        "pictureMode": if hdr { 12 } else { 0 },
        "lightSensor": false, "backlight": backlight, "brightness": brightness,
        "contrast": 20, "saturation": 30, "hue": 40, "sharpness": 50,
        "colorTemp": 1, "localDimming": local_dimming, "dynamicDefinition": 1,
        "responseTime": 2, "colorSpace": 0, "freesync": false
    });
    if hdr { settings["hdrToneMapping"] = 2.into(); }
    settings
}

fn rule(id: &str, profile: &str, start: u16, end: u16) -> Value {
    json!({"id": id, "profileID": profile, "window": {"startMinute": start, "endMinute": end}, "enabled": true})
}

fn library(rules: Vec<Value>) -> SavedProfileLibrary {
    decode(&serde_json::to_vec(&json!({
        "profiles": [
            {"id":"previous","name":"Previous","updatedAt":0,"settings":settings(10, 13, 1, false)},
            {"id":"night","name":"Night","updatedAt":0,"settings":settings(20, 21, 2, false)},
            {"id":"movie","name":"Movie","updatedAt":0,"settings":settings(30, 31, 3, false)},
            {"id":"hdr","name":"HDR","updatedAt":0,"settings":settings(40, 41, 2, true)}
        ],
        "rules": rules, "applicationIncomplete": false
    })).unwrap()).unwrap()
}

fn observed(brightness: u8, backlight: u8, dimming: u8) -> Effects {
    settings(brightness, backlight, dimming, false).as_object().unwrap().iter().map(|(key, value)| {
        let value = if let Some(value) = value.as_bool() {
            Effect::Boolean(value)
        } else {
            Effect::Integer(value.as_i64().unwrap())
        };
        (key.clone(), value)
    }).collect()
}

const CONN: Connection<'static> = Connection {
    endpoint: "fixture", generation: 1, display: "synthetic display", source: Source::Hdmi1,
};

fn frame(at: u64, day: i32, minute: u16, observed: &Effects) -> Frame<'static, '_> {
    Frame {
        time: Sample { day, minute, instant: Duration::from_secs(at) },
        connection: Some(CONN),
        awake: true, write_gate_open: true, preset_busy: false, preset_exclusive: false,
        vrr_transition: false, signal_hdr: Some(false), internal_brightness: Some(0.8),
        proved_profile_id: None, observed,
    }
}

fn fixture<'a>(catalog: &'a Catalog<'a>) -> Supervisor<'a> {
    let mut curves = CurveStore::default();
    curves.set_curve(CONN.display, BrightnessBucket::Sdr, Curve::from_points(vec![
        CurvePoint { brightness: 0.4, backlight: 42 },
        CurvePoint { brightness: 0.8, backlight: 77 },
    ]).unwrap());
    Supervisor::new(catalog, curves, DimmingMemory { enabled: true, hdr_level: 3, sdr_level: 0 })
}

fn preset<'a>(proposal: Proposal<'a>, action: Action, target: &str) -> (&'a [&'static str], &'a Effects) {
    let Candidate::Preset { action: which, profile_id, ordered_fields, expected } = proposal.candidate()
        else { panic!("expected preset candidate") };
    assert_eq!((which, profile_id), (action, target));
    (ordered_fields, expected)
}

fn proof<'a, 'o>(p: Proposal<'a>, observed: &'o Effects) -> Outcome<'a, 'o> {
    Outcome { echoed: p, acknowledged: true, independent_fixture: true, observed }
}

#[test]
fn wake_applies_exact_current_winner_then_restores_verified_baseline() {
    let lib = library(vec![
        rule("overnight", "night", 1200, 150),
        rule("overlap", "movie", 60, 120),
        rule("missed", "hdr", 15, 30),
    ]);
    let catalog = Catalog::new(&lib, true).unwrap();
    let mut sim = fixture(&catalog);
    let previous = observed(10, 13, 1);
    let night = observed(20, 88, 2); // Backlight is owned by sync, not the preset.
    let movie = observed(30, 85, 3);
    let mut initial = frame(0, 20, 1199, &previous);
    initial.proved_profile_id = Some("previous");
    initial.internal_brightness = None;
    assert!(sim.step(initial, Event::Tick).unwrap().preset.is_none());

    let mut asleep = frame(300, 20, 1200, &previous);
    asleep.awake = false;
    assert_eq!(sim.step(asleep, Event::Tick).unwrap(), Default::default());
    let now = frame(30000, 21, 60, &previous);
    let wake = sim.step(now, Event::Wake).unwrap();
    assert!(wake.backlight.is_none() && wake.dimming.is_none());
    let p = wake.preset.unwrap();
    let (order, expected) = preset(p, Action::Apply, "movie");
    assert_eq!(&order[..3], &["freesync", "pictureMode", "lightSensor"]);
    assert!(expected.contains_key("brightness"));
    assert!(!expected.contains_key("backlight"));
    assert_eq!(sim.complete(p, proof(p, &movie)).unwrap(), Completion::VerifiedOffline);

    let end_of_overlap = frame(33600, 21, 120, &movie);
    let p = sim.step(end_of_overlap, Event::Tick).unwrap().preset.unwrap();
    preset(p, Action::Apply, "night");
    assert_eq!(sim.complete(p, proof(p, &night)).unwrap(), Completion::VerifiedOffline);

    let p = sim.step(frame(35400, 21, 150, &night), Event::Tick).unwrap().preset.unwrap();
    preset(p, Action::Restore, "previous");
    assert_eq!(sim.complete(p, proof(p, &previous)).unwrap(), Completion::VerifiedOffline);
    assert_eq!(sim.active_profile_id(), Some("previous"));
}

#[test]
fn pending_preset_survives_a_tick_but_not_a_new_winner_and_reconnect() {
    let lib = library(vec![rule("first", "night", 60, 120), rule("winner", "movie", 100, 110)]);
    let cat = Catalog::new(&lib, false).unwrap();
    let mut sim = fixture(&cat);
    let now = observed(10, 13, 1);
    let first = sim.step(frame(0, 2, 60, &now), Event::Tick).unwrap().preset.unwrap();
    let (order, expected) = preset(first, Action::Apply, "night");
    assert_eq!(order[3], "backlight");
    assert_eq!(expected["backlight"], Effect::Integer(21));
    assert_eq!(sim.step(frame(60, 2, 61, &now), Event::Tick).unwrap(), Default::default());
    let winner = sim.step(frame(2400, 2, 100, &now), Event::Tick).unwrap().preset.unwrap();
    assert!(winner.generation() > first.generation());
    assert_eq!(sim.complete(first, proof(first, expected)).unwrap(), Completion::Stale);
    let (_, movie) = preset(winner, Action::Apply, "movie");
    let mut reconnection = frame(2401, 2, 100, &now);
    reconnection.connection = Some(Connection { generation: 2, ..CONN });
    assert_eq!(sim.step(reconnection, Event::Tick).unwrap(), Default::default());
    assert_eq!(sim.complete(winner, proof(winner, movie)).unwrap(), Completion::Stale);
    assert_eq!(sim.active_profile_id(), None);
    let mut next_day = frame(90000, 3, 60, &now);
    assert_eq!(sim.step(next_day, Event::Tick), Err(Error::InvalidConnection));
    next_day.connection = reconnection.connection;
    let next = sim.step(next_day, Event::Tick).unwrap().preset.unwrap();
    preset(next, Action::Apply, "night");
}

#[test]
fn false_ack_partial_effects_and_stale_foreign_tokens_do_not_create_ownership() {
    let lib = library(vec![rule("night", "night", 60, 120)]);
    let cat = Catalog::new(&lib, false).unwrap();
    let mut sim = fixture(&cat);
    let mut other = fixture(&cat);
    let base = observed(10, 13, 1);
    let night = observed(20, 21, 2);
    let frame = frame(10, 3, 60, &base);
    let p = sim.step(frame, Event::Tick).unwrap().preset.unwrap();
    let foreign = other.step(frame, Event::Tick).unwrap().preset.unwrap();
    assert_eq!(sim.complete(foreign, proof(foreign, &night)).unwrap(), Completion::Stale);
    let mut incomplete = night.clone();
    incomplete.insert("localDimming".into(), Effect::Boolean(true));
    assert_eq!(sim.complete(p, proof(p, &incomplete)).unwrap(), Completion::Unverified);
    assert!(sim.step(frame, Event::Tick).unwrap().preset.is_none());
    assert_eq!(sim.complete(p, proof(p, &night)).unwrap(), Completion::Stale);
    assert_eq!(sim.active_profile_id(), None);
}

#[test]
fn manual_preset_and_dimming_preempt_schedule_ownership_without_automatic_restore() {
    let lib = library(vec![rule("night", "night", 60, 120)]);
    let cat = Catalog::new(&lib, true).unwrap();
    let base = observed(10, 13, 1);
    let night = observed(20, 21, 2);
    for (manual, complete_first) in [(Event::ManualPreset, false), (Event::ManualDimming, true)] {
        let mut sim = fixture(&cat);
        let mut initial = frame(0, 3, 59, &base);
        initial.proved_profile_id = Some("previous");
        initial.internal_brightness = None;
        sim.step(initial, Event::Tick).unwrap();
        let p = sim.step(frame(60, 3, 60, &base), Event::Tick).unwrap().preset.unwrap();
        if complete_first {
            assert_eq!(sim.complete(p, proof(p, &night)).unwrap(), Completion::VerifiedOffline);
        }
        let mut manual_frame = frame(100, 3, 60, &base);
        manual_frame.proved_profile_id = Some("previous");
        assert_eq!(sim.step(manual_frame, manual).unwrap(), Default::default());
        assert_eq!(sim.complete(p, proof(p, &night)).unwrap(), Completion::Stale);
        assert!(sim.step(manual_frame, Event::SignalChanged(false)).unwrap().dimming.is_none());
        assert!(sim.step(frame(3700, 3, 120, &base), Event::Wake).unwrap().preset.is_none());
        assert_eq!(sim.active_profile_id(), Some("previous"));
    }
}

#[test]
fn lost_or_unproved_custody_prevents_reapply_and_restore_even_if_later_readback_matches() {
    let lib = library(vec![rule("night", "night", 60, 120)]);
    let cat = Catalog::new(&lib, true).unwrap();
    let base = observed(10, 13, 1);
    let night = observed(20, 21, 2);
    let mut sim = fixture(&cat);
    let mut initial = frame(0, 3, 59, &base);
    initial.proved_profile_id = Some("previous");
    sim.step(initial, Event::Tick).unwrap();
    let p = sim.step(frame(60, 3, 60, &base), Event::Tick).unwrap().preset.unwrap();
    assert_eq!(sim.complete(p, proof(p, &night)).unwrap(), Completion::VerifiedOffline);
    let mut incomplete = night.clone();
    incomplete.remove("lightSensor");
    assert!(sim.step(frame(121, 3, 61, &incomplete), Event::Tick).unwrap().preset.is_none());
    assert!(sim.step(frame(122, 3, 61, &night), Event::Tick).unwrap().preset.is_none());
    assert!(sim.step(frame(3700, 3, 120, &night), Event::Wake).unwrap().preset.is_none());
    assert_eq!(sim.active_profile_id(), None);
}

#[test]
fn independent_scalar_resources_can_coexist_but_never_retry_an_unchanged_unverified_target() {
    let lib = library(vec![]);
    let cat = Catalog::new(&lib, true).unwrap();
    let mut sim = fixture(&cat);
    let host = observed(10, 13, 1);
    let f = frame(1, 3, 60, &host);
    let mut unknown = f;
    unknown.signal_hdr = None;
    assert_eq!(sim.step(unknown, Event::SignalChanged(false)).unwrap(), Default::default());
    let mismatched_event = sim.step(f, Event::SignalChanged(true)).unwrap();
    assert!(mismatched_event.dimming.is_none());
    let b = mismatched_event.backlight.unwrap();
    assert_eq!(b.candidate(), Candidate::Backlight(77));

    let d = sim.step(f, Event::SignalChanged(false)).unwrap().dimming.unwrap();
    assert!(matches!(d.candidate(), Candidate::Dimming(i) if i.level == 0 && !i.following_signal_hdr));
    let alleged = observed(10, 78, 0);
    let mut false_proof = proof(d, &alleged);
    false_proof.independent_fixture = false;
    assert_eq!(sim.complete(d, false_proof).unwrap(), Completion::Unverified);
    assert_eq!(sim.complete(b, proof(b, &alleged)).unwrap(), Completion::VerifiedOffline);
    assert_eq!(sim.step(f, Event::SignalChanged(false)).unwrap(), Default::default());
    let mut changed = frame(2, 3, 60, &host);
    changed.internal_brightness = Some(0.4);
    let next = sim.step(changed, Event::SignalChanged(false)).unwrap();
    assert_eq!(next.backlight.unwrap().candidate(), Candidate::Backlight(42));
    assert!(next.dimming.is_none());
}

#[test]
fn manual_calibration_keeps_backlight_but_an_independently_observed_domain_change_releases_dimming() {
    let lib = library(vec![]);
    let cat = Catalog::new(&lib, true).unwrap();
    let mut sim = fixture(&cat);
    let old = observed(10, 13, 1);
    let moved = observed(10, 34, 2);
    let b = sim.step(frame(0, 2, 60, &old), Event::Tick).unwrap().backlight.unwrap();
    let manual = frame(1, 2, 60, &moved);
    assert_eq!(sim.step(manual, Event::ManualBacklight).unwrap(), Default::default());
    assert_eq!(sim.complete(b, proof(b, &moved)).unwrap(), Completion::Stale);
    assert!(sim.step(manual, Event::Tick).unwrap().backlight.is_none());
    sim.step(manual, Event::ManualDimming).unwrap();
    let mut unknown = frame(2, 2, 60, &moved);
    unknown.signal_hdr = None;
    sim.step(unknown, Event::Tick).unwrap();
    assert!(sim.step(frame(3, 2, 60, &moved), Event::SignalChanged(false)).unwrap().dimming.is_none());
    let mut hdr = frame(4, 2, 60, &moved);
    hdr.signal_hdr = Some(true);
    let p = sim.step(hdr, Event::SignalChanged(true)).unwrap().dimming.unwrap();
    assert!(matches!(p.candidate(), Candidate::Dimming(i) if i.level == 3 && i.following_signal_hdr));
}

#[test]
fn stale_scalar_cannot_win_over_preset_or_newer_gates_and_bad_clock_is_not_consumed() {
    let lib = library(vec![rule("night", "night", 61, 90)]);
    let cat = Catalog::new(&lib, true).unwrap();
    let mut sim = fixture(&cat);
    let before = observed(10, 13, 1);
    let after = observed(20, 21, 2);
    let live = sim.step(frame(10, 7, 60, &before), Event::SignalChanged(false)).unwrap();
    let b = live.backlight.unwrap();
    let d = live.dimming.unwrap();
    let p = sim.step(frame(60, 7, 61, &before), Event::SignalChanged(false)).unwrap().preset.unwrap();
    assert_eq!(sim.complete(b, proof(b, &before)).unwrap(), Completion::Stale);
    assert_eq!(sim.complete(d, proof(d, &before)).unwrap(), Completion::Stale);
    assert_eq!(sim.step(frame(10, 7, 61, &before), Event::Tick), Err(Error::InvalidTime));
    let mut busy = frame(61, 7, 61, &before);
    busy.vrr_transition = true;
    assert_eq!(sim.step(busy, Event::SignalChanged(false)).unwrap(), Default::default());
    assert_eq!(sim.complete(p, proof(p, &after)).unwrap(), Completion::Stale);
    let reopened = sim.step(frame(62, 7, 61, &before), Event::Tick).unwrap();
    assert!(reopened.preset.unwrap().generation() > p.generation());
}

#[test]
fn matching_agents_can_stage_hdr_presets_but_never_infer_signal_or_fall_back_to_sdr() {
    let lib = library(vec![rule("sdr", "night", 30, 150), rule("hdr", "hdr", 30, 150)]);
    let cat = Catalog::new(&lib, false).unwrap();
    let mut sim = fixture(&cat);
    let measured = observed(10, 13, 1);
    assert!(sim.step(frame(0, 1, 60, &measured), Event::Tick).unwrap().preset.is_none());
    let mut hdr_frame = frame(1, 1, 60, &measured);
    hdr_frame.signal_hdr = Some(true);
    let proposal = sim.step(hdr_frame, Event::SignalChanged(true)).unwrap();
    assert!(proposal.dimming.is_none());
    let (order, effects) = preset(proposal.preset.unwrap(), Action::Apply, "hdr");
    assert!(order.contains(&"hdrToneMapping"));
    assert_eq!(effects["hdrToneMapping"], Effect::Integer(2));
}

#[test]
fn disconnect_with_bad_host_sample_still_retires_pending_and_requires_fresh_attachment() {
    let lib = library(vec![rule("overnight", "night", 1200, 150)]);
    let cat = Catalog::new(&lib, true).unwrap();
    let state = observed(10, 13, 1);
    let mut sim = fixture(&cat);
    let p = sim.step(frame(0, 4, 1250, &state), Event::Tick).unwrap().preset.unwrap();
    let mut disconnected = frame(100, 5, 20, &state);
    disconnected.connection = None;
    disconnected.internal_brightness = Some(f64::NAN);
    assert_eq!(sim.step(disconnected, Event::Tick).unwrap(), Default::default());
    assert_eq!(sim.complete(p, proof(p, &state)).unwrap(), Completion::Stale);

    let mut reattached = frame(101, 5, 20, &state);
    assert_eq!(sim.step(reattached, Event::Tick), Err(Error::InvalidConnection));
    reattached.connection = Some(Connection { generation: 2, ..CONN });
    assert!(sim.step(reattached, Event::Tick).unwrap().preset.is_none());
    // Same clock label can be supplied again for a repeated civil period;
    // the overnight occurrence is still suppressed for that start day.
    reattached.time.instant = Duration::from_secs(3690);
    assert!(sim.step(reattached, Event::Tick).unwrap().preset.is_none());
    reattached.time.day = 6;
    reattached.time.instant = Duration::from_secs(89900);
    preset(sim.step(reattached, Event::Wake).unwrap().preset.unwrap(), Action::Apply, "night");
}

#[test]
fn new_brightness_target_supersedes_old_proposal_without_consuming_the_new_one() {
    let lib = library(vec![]);
    let cat = Catalog::new(&lib, true).unwrap();
    let state = observed(10, 13, 1);
    let mut sim = fixture(&cat);
    let first = sim.step(frame(10, 5, 20, &state), Event::Tick).unwrap().backlight.unwrap();
    let mut updated = frame(11, 5, 20, &state);
    updated.internal_brightness = Some(0.4);
    let second = sim.step(updated, Event::Tick).unwrap().backlight.unwrap();
    assert_eq!(second.candidate(), Candidate::Backlight(42));
    assert!(second.generation() > first.generation());
    assert_eq!(sim.complete(first, proof(first, &observed(10, 77, 1))).unwrap(), Completion::Stale);
    let mut no_ack = proof(second, &state);
    no_ack.acknowledged = false;
    assert_eq!(sim.complete(second, no_ack).unwrap(), Completion::Unverified);
    assert!(sim.step(updated, Event::Tick).unwrap().backlight.is_none());
}

#[test]
fn rejects_duplicate_rule_tokens_at_the_catalog_boundary() {
    let lib = library(vec![rule("shared", "hdr", 30, 60), rule("shared", "night", 1200, 150)]);
    assert!(matches!(Catalog::new(&lib, true),
        Err(redmi_wire_core::automation_supervisor::CatalogError::InvalidRule)));
}

#[test]
fn pre_window_drift_cannot_seed_restore_or_no_write_tracking() {
    let previous = observed(10, 13, 1);
    let changed = observed(44, 85, 1);
    for target in ["previous", "night"] {
        let lib = library(vec![rule("night", target, 60, 120)]);
        let cat = Catalog::new(&lib, false).unwrap();
        let mut sim = fixture(&cat);
        let mut initial = frame(1, 3, 58, &previous);
        initial.proved_profile_id = Some("previous");
        sim.step(initial, Event::Tick).unwrap();
        assert_eq!(sim.active_profile_id(), Some("previous"));

        let mut blocked = frame(61, 3, 59, &changed);
        blocked.write_gate_open = false;
        sim.step(blocked, Event::Tick).unwrap();
        assert_eq!(sim.active_profile_id(), None);
        let p = sim.step(frame(121, 3, 60, &changed), Event::Tick).unwrap().preset.unwrap();
        let (_, effect) = preset(p, Action::Apply, target);
        let independent = if target == "night" { observed(20, 21, 2) } else { previous.clone() };
        assert_eq!(effect, &independent);
        assert_eq!(sim.complete(p, proof(p, &independent)).unwrap(), Completion::VerifiedOffline);
        assert!(sim.step(frame(3601, 3, 120, &independent), Event::Tick).unwrap().preset.is_none());
    }
}

#[test]
fn forecast_scalars_withdrawn_by_preset_do_not_count_as_attempted() {
    let lib = library(vec![rule("night", "night", 61, 90)]);
    let cat = Catalog::new(&lib, true).unwrap();
    let mut sim = fixture(&cat);
    let before = observed(10, 13, 1);
    let after = observed(20, 13, 2);
    let first = sim.step(frame(1, 3, 60, &before), Event::SignalChanged(false)).unwrap();
    let b = first.backlight.unwrap();
    let d = first.dimming.unwrap();
    let p = sim.step(frame(61, 3, 61, &before), Event::Tick).unwrap().preset.unwrap();
    assert_eq!(sim.complete(p, proof(p, &after)).unwrap(), Completion::VerifiedOffline);
    assert_eq!(sim.complete(b, proof(b, &after)).unwrap(), Completion::Stale);
    assert_eq!(sim.complete(d, proof(d, &after)).unwrap(), Completion::Stale);

    let next = sim.step(frame(62, 3, 61, &after), Event::SignalChanged(false)).unwrap();
    let fresh_b = next.backlight.unwrap();
    let fresh_d = next.dimming.unwrap();
    assert_eq!(fresh_b.candidate(), b.candidate());
    assert_eq!(fresh_d.candidate(), d.candidate());
    assert!(fresh_b.generation() > b.generation() && fresh_d.generation() > d.generation());
    for p in [fresh_b, fresh_d] {
        let mut outcome = proof(p, &after);
        outcome.acknowledged = false;
        assert_eq!(sim.complete(p, outcome).unwrap(), Completion::Unverified);
    }
    assert_eq!(sim.step(frame(63, 3, 61, &after), Event::SignalChanged(false)).unwrap(), Default::default());
}

#[test]
fn verified_dimming_change_retires_only_the_owned_occurrence_and_fresh_winners_can_apply() {
    let lib = library(vec![rule("night", "night", 60, 150), rule("later", "movie", 120, 130)]);
    let cat = Catalog::new(&lib, true).unwrap();
    let base = observed(10, 13, 1);
    let night = observed(20, 13, 2);
    let dimmed = observed(20, 13, 0);
    let mut sim = fixture(&cat);
    let p = sim.step(frame(0, 3, 60, &base), Event::Tick).unwrap().preset.unwrap();
    assert_eq!(sim.complete(p, proof(p, &night)).unwrap(), Completion::VerifiedOffline);
    let d = sim.step(frame(1, 3, 60, &night), Event::SignalChanged(false)).unwrap().dimming.unwrap();
    assert_eq!(sim.complete(d, proof(d, &dimmed)).unwrap(), Completion::VerifiedOffline);
    assert!(sim.step(frame(60, 3, 61, &dimmed), Event::Tick).unwrap().preset.is_none());

    let mut wake = frame(3600, 3, 120, &dimmed);
    let fresh = sim.step(wake, Event::Wake).unwrap().preset.unwrap();
    preset(fresh, Action::Apply, "movie");
    wake.time = Sample { day: 4, minute: 60, instant: Duration::from_secs(86400) };
    let next_day = sim.step(wake, Event::Wake).unwrap().preset.unwrap();
    preset(next_day, Action::Apply, "night");
}
