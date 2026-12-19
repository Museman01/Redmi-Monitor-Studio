use redmi_wire_core::{
    saved_rule_day::Rule,
    schedule_policy::{civil::*, Profiles, SchedulePolicy},
};

const RULES: [Rule<'static>; 3] = [
    Rule { id: "overnight", profile_id: "night", start_minute: 1320, end_minute: 120, enabled: true },
    Rule { id: "fold", profile_id: "fold", start_minute: 80, end_minute: 100, enabled: true },
    Rule { id: "gap", profile_id: "gap", start_minute: 125, end_minute: 130, enabled: true },
];

fn reading(seq: u64, date: (u16, u8, u8), hm: (u8, u8), offset: i16) -> Observation {
    Observation {
        generation: 1,
        sequence: seq,
        resolution: Resolution::Resolved {
            local: CivilMinute { year: date.0, month: date.1, day: date.2, hour: hm.0, minute: hm.1 },
            utc_offset_minutes: offset,
        },
        event: SourceEvent::ClockSample,
    }
}

fn expect_winner(preview: Preview<'_>, expected: &str) -> i64 {
    match preview {
        Preview::Current { winner: Some(window), .. } => {
            assert_eq!(window.rule_id, expected);
            window.occurrence_day
        }
        _ => panic!("expected a window: {preview:?}"),
    }
}

#[test]
fn gregorian_validation_and_consecutive_overnight_occurrence() {
    let profiles = Profiles::new();
    let policy = SchedulePolicy::new(&RULES, &profiles);
    let mut civil = CivilPreview::default();
    civil.reset(1).unwrap();
    assert_eq!(civil.preview(&policy, reading(1, (2100, 2, 29), (1, 20), 0), ()), Err(Rejected::InvalidCivilMinute));
    assert_eq!(civil.preview(&policy, reading(2, (2000, 2, 29), (21, 59), 0), ()), Ok(Preview::Baseline));
    let start = expect_winner(civil.preview(&policy, reading(3, (2000, 2, 29), (23, 59), 0), ()).unwrap(), "overnight");
    let tail = expect_winner(civil.preview(&policy, reading(4, (2000, 3, 1), (0, 0), 0), ()).unwrap(), "overnight");
    assert_eq!(start, tail);
    assert_eq!(policy.active_profile_id(), None);
    assert!(policy.session().is_none());
}

#[test]
fn spring_gap_and_sleep_reconcile_only_current_window() {
    let profiles = Profiles::new();
    let policy = SchedulePolicy::new(&RULES, &profiles);
    let mut civil = CivilPreview::default();
    civil.reset(1).unwrap();
    let date = (2026, 3, 8);
    assert_eq!(civil.preview(&policy, reading(1, date, (1, 59), -300), ()), Ok(Preview::Baseline));
    let mut hole = reading(2, date, (2, 5), -300);
    hole.resolution = Resolution::Nonexistent;
    assert_eq!(civil.preview(&policy, hole, ()), Err(Rejected::Unresolved));
    let mut resume = reading(3, date, (3, 0), -240);
    resume.event = SourceEvent::Resume;
    assert_eq!(civil.preview(&policy, resume, ()), Ok(Preview::Current { event: SourceEvent::Resume, winner: None }));
    resume.sequence += 1;
    assert_eq!(civil.preview(&policy, resume, ()), Ok(Preview::DuplicateOrRepeatedMinute));
}

#[test]
fn fold_suppresses_duplicate_ticks_but_resolved_resume_can_preview_once() {
    let profiles = Profiles::new();
    let policy = SchedulePolicy::new(&RULES, &profiles);
    let mut civil = CivilPreview::default();
    civil.reset(1).unwrap();
    let date = (2026, 11, 1);
    assert_eq!(civil.preview(&policy, reading(1, date, (1, 19), -240), ()), Ok(Preview::Baseline));
    let first = expect_winner(civil.preview(&policy, reading(2, date, (1, 20), -240), ()).unwrap(), "fold");
    assert_eq!(civil.preview(&policy, reading(3, date, (1, 20), -300), ()), Ok(Preview::DuplicateOrRepeatedMinute));
    let mut resume = reading(4, date, (1, 20), -300);
    resume.event = SourceEvent::Resume;
    let second = expect_winner(civil.preview(&policy, resume, ()).unwrap(), "fold");
    assert_eq!(first, second);
    resume.sequence += 1;
    assert_eq!(civil.preview(&policy, resume, ()), Ok(Preview::DuplicateOrRepeatedMinute));
    let mut unresolved = reading(6, date, (1, 45), -300);
    unresolved.resolution = Resolution::UnresolvedFold;
    assert_eq!(civil.preview(&policy, unresolved, ()), Err(Rejected::Unresolved));
}

#[test]
fn generation_clock_and_delivery_are_fail_closed() {
    let profiles = Profiles::new();
    let policy = SchedulePolicy::new(&RULES, &profiles);
    let mut civil = CivilPreview::default();
    civil.reset(1).unwrap();
    let date = (2026, 1, 1);
    let started = reading(1, date, (5, 0), -300);
    assert_eq!(civil.preview(&policy, started, ()), Ok(Preview::Baseline));
    assert_eq!(civil.preview(&policy, started, ()), Err(Rejected::StaleDelivery));
    assert_eq!(civil.preview(&policy, reading(2, date, (6, 0), -240), ()), Err(Rejected::InconsistentInstant));
    assert_eq!(civil.preview(&policy, reading(3, date, (4, 59), -300), ()), Err(Rejected::EarlierInstant));
    civil.reset(2).unwrap();
    assert_eq!(civil.reset(1), Err(Rejected::WrongGeneration));
    let mut next = reading(4, date, (6, 0), -240);
    assert_eq!(civil.preview(&policy, next, ()), Err(Rejected::WrongGeneration));
    next.generation = 2;
    next.sequence = 1;
    assert_eq!(civil.preview(&policy, next, ()), Ok(Preview::Baseline));
}
