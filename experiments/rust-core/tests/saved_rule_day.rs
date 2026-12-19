use redmi_wire_core::saved_rule_day::{
    compare_day, evaluate_day, DayError, Profile, Rule, SavedSchedule, REPORT_MAX_BYTES,
};
use serde::Deserialize;
use serde_json::{json, Value};

const DAY: &str = "2028-02-29";
const PROFILES: [Profile<'static>; 2] = [
    Profile { id: "p", name: "Profile P" },
    Profile { id: "q", name: "Profile Q" },
];

#[derive(Deserialize)]
struct Fixtures {
    profiles: Vec<FixtureProfile>,
    rules: Vec<FixtureRule>,
}

#[derive(Deserialize)]
struct FixtureProfile {
    id: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FixtureRule {
    id: String,
    #[serde(rename = "profileID")]
    profile_id: String,
    window: Window,
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    start_minute: u16,
    end_minute: u16,
}

impl Fixtures {
    fn model(&self) -> (Vec<Profile<'_>>, Vec<Rule<'_>>) {
        (
            self.profiles.iter().map(|p| Profile { id: &p.id, name: &p.name }).collect(),
            self.rules.iter().map(|r| Rule {
                id: &r.id, profile_id: &r.profile_id, start_minute: r.window.start_minute,
                end_minute: r.window.end_minute, enabled: r.enabled,
            }).collect(),
        )
    }
}

fn model<'a>(profiles: &'a [Profile<'a>], rules: &'a [Rule<'a>]) -> SavedSchedule<'a> {
    SavedSchedule { profiles, rules }
}

fn rule<'a>(id: &'a str, profile_id: &'a str, start: u16, end: u16) -> Rule<'a> {
    Rule { id, profile_id, start_minute: start, end_minute: end, enabled: true }
}

#[test]
fn python_cli_goldens() {
    let before: Fixtures = serde_json::from_str(include_str!("fixtures/saved_rule_day/before.json")).unwrap();
    let after: Fixtures = serde_json::from_str(include_str!("fixtures/saved_rule_day/after.json")).unwrap();
    let (bp, br) = before.model();
    let (ap, ar) = after.model();
    let left = model(&bp, &br);
    let right = model(&ap, &ar);
    // Byte-for-byte output from the Python rule-day entry point at 46e0193.
    assert_eq!(
        evaluate_day(left, DAY, None).unwrap() + "\n",
        include_str!("fixtures/saved_rule_day/plan.json"),
    );
    assert_eq!(
        evaluate_day(left, DAY, Some("p-night")).unwrap() + "\n",
        include_str!("fixtures/saved_rule_day/transition.json"),
    );
    assert_eq!(
        compare_day(left, right, DAY).unwrap() + "\n",
        include_str!("fixtures/saved_rule_day/compare.json"),
    );
}

#[test]
fn unchanged_ignores_renames_and_hidden_matches_but_not_rule_or_target_id() {
    let right_profiles = [
        Profile { id: "p", name: "Renamed" },
        Profile { id: "q", name: "Same name still doesn't identify a profile" },
    ];
    let winner = rule("winner", "p", 10, 100);
    let before = [winner];
    let unchanged = [rule("hidden", "q", 11, 12), winner];
    let left = model(&PROFILES, &before);
    let comparison: Value = serde_json::from_str(&compare_day(
        left, model(&right_profiles, &unchanged), DAY,
    ).unwrap()).unwrap();
    assert_eq!(comparison["segments"], json!([]));
    assert_eq!(comparison["changed_minutes"], 0);
    assert_eq!(comparison["unchanged_minutes"], 1440);

    for changed in [rule("different id", "p", 10, 100), rule("winner", "q", 10, 100)] {
        let after = [rule("hidden", "q", 12, 13), changed];
        let report: Value = serde_json::from_str(&compare_day(
            left, model(&right_profiles, &after), DAY,
        ).unwrap()).unwrap();
        assert_eq!(report["changed_minutes"], 90);
        assert_eq!(report["segments"], json!([{
            "start":"00:10", "end":"01:40",
            "before":{"rule_id":"winner","profile_id":"p"},
            "after":{"rule_id":changed.id,"profile_id":changed.profile_id}
        }]));
    }
}

#[test]
fn strict_projection_checks_also_cover_disabled_rules() {
    let good = rule("valid", "p", 1439, 0);
    let disabled = |rule| Rule { enabled: false, ..rule };
    for (r, expected) in [
        (disabled(rule("dangling", "unknown", 0, 30)), DayError::UnknownTarget),
        (disabled(rule("empty interval", "p", 0, 0)), DayError::InvalidWindow),
        (disabled(rule("bad end", "p", 0, 1440)), DayError::InvalidWindow),
        (disabled(rule("bad start", "p", 1440, 0)), DayError::InvalidWindow),
        (disabled(rule("\u{1c}", "p", 0, 1)), DayError::EmptyRuleIdOrTarget),
        (disabled(good), DayError::DuplicateRuleId),
    ] {
        assert_eq!(
            evaluate_day(model(&PROFILES, &[good, r]), DAY, None),
            Err(expected),
        );
    }
    let single = [good];
    let valid = model(&PROFILES, &single);
    assert_eq!(evaluate_day(valid, DAY, Some("absent")), Err(DayError::UnknownStartingProfile));
    assert_eq!(compare_day(valid, model(&[PROFILES[0], PROFILES[0]], &[]), DAY), Err(DayError::DuplicateProfileId));
    assert_eq!(evaluate_day(model(&[Profile { id: " ", name: "valid" }], &[]), DAY, None), Err(DayError::EmptyProfileIdOrName));
    assert_eq!(evaluate_day(model(&[Profile { id: "valid", name: "\u{a0}" }], &[]), DAY, None), Err(DayError::EmptyProfileIdOrName));
    for date in ["0000-01-01", "2100-02-29", "2028-04-31", "2028-00-30", "2028-01-00", "20280229", "2028-02-💥", "2028-2-29"] {
        assert_eq!(evaluate_day(valid, date, None), Err(DayError::InvalidDay));
    }
    assert!(evaluate_day(valid, "2000-02-29", None).is_ok());
    assert!(evaluate_day(valid, "9999-12-31", None).is_ok());
}

#[test]
fn empty_day_and_midnight_end_are_not_full_day_rules() {
    let empty = model(&[], &[]);
    let report: Value = serde_json::from_str(&evaluate_day(empty, DAY, None).unwrap()).unwrap();
    assert_eq!(report["matched_minutes"], 0);
    assert_eq!(report["unmatched_minutes"], 1440);
    assert_eq!(report["segments"], json!([{
        "start": "00:00", "end": "24:00", "winner": null, "profile": null, "enabled_matches_in_saved_order": []
    }]));
    let rules = [rule("one minute", "p", 1439, 0)];
    let report: Value = serde_json::from_str(&compare_day(empty, model(&PROFILES, &rules), DAY).unwrap()).unwrap();
    assert_eq!(report["changed_minutes"], 1);
    assert_eq!(report["segments"], json!([{
       "start":"23:59", "end":"24:00", "before":null,
       "after":{"rule_id":"one minute","profile_id":"p"}
    }]));
}

#[test]
fn ascii_escape_counts_toward_report_cap() {
    let empty = model(&[], &[]);
    let short = "🌙".repeat(9000);
    let oversized = "🌙".repeat(11000);
    for (id, fits) in [(short.as_str(), true), (oversized.as_str(), false)] {
        let rules = [rule(id, "p", 10, 11)];
        let input = model(&PROFILES, &rules);
        let preview = evaluate_day(input, DAY, None);
        if fits {
            assert!(preview.unwrap().len() + 2 <= REPORT_MAX_BYTES);
        } else {
            assert_eq!(preview, Err(DayError::ReportTooLarge));
        }

        let renamed = "☀".repeat(24000);
        let other_rules = [rule(&renamed, "q", 10, 11)];
        let right = model(&PROFILES, &other_rules);
        assert!(compare_day(empty, input, DAY).is_ok());
        let comparison = compare_day(input, right, DAY);
        if fits {
            assert!(comparison.unwrap().len() + 2 <= REPORT_MAX_BYTES);
        } else {
            assert_eq!(comparison, Err(DayError::ReportTooLarge));
        }
    }
}

#[test]
fn exact_python_report_cap_boundaries() {
    // Thresholds measured using Python's evaluate_day/compare_day at 46e0193.
    let empty = model(&[], &[]);
    for (max, comparison, encoded_bytes) in [(10904, false, 262122), (21823, true, 262139)] {
        for n in [max, max + 1] {
            let id = "🌙".repeat(n);
            let rules = [rule(&id, "p", 10, 11)];
            let input = model(&PROFILES, &rules);
            let result = if comparison {
                compare_day(empty, input, DAY)
            } else {
                evaluate_day(input, DAY, None)
            };
            if n == max {
                assert_eq!(result.unwrap().len(), encoded_bytes);
            } else {
                assert_eq!(result, Err(DayError::ReportTooLarge));
            }
        }
    }
}

fn minute(label: &str) -> usize {
    let (hr, min) = label.split_once(':').unwrap();
    hr.parse::<usize>().unwrap() * 60 + min.parse::<usize>().unwrap()
}

#[test]
fn sweep_and_comparison_agree_with_independent_minute_oracle() {
    let ids: Vec<_> = (0..20).map(|i| format!("rule-{i:02}")).collect();
    let mut state: u64 = 0x1234_abcd_fe90_8765;
    let mut next = || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        ((state >> 40) % 1440) as u16
    };
    for _ in 0..32 {
        let mut rules = |target| ids.iter().map(|id| {
            let start = next();
            let mut end = next();
            if start == end {
                end = (end + 1) % 1440;
            }
            Rule { enabled: next() % 3 != 0, ..rule(id, target, start, end) }
        }).collect::<Vec<_>>();
        let before = rules("p");
        let after = rules("q");
        fn active<'a>(rs: &[Rule<'a>], m: u16) -> Vec<Rule<'a>> {
            rs.iter().filter(move |r| r.enabled
                && if r.start_minute < r.end_minute {
                    r.start_minute <= m && m < r.end_minute
                } else {
                    r.start_minute <= m || m < r.end_minute
                }).copied().collect::<Vec<_>>()
        }

        let left = model(&PROFILES, &before);
        let right = model(&PROFILES, &after);
        let report: Value = serde_json::from_str(&evaluate_day(left, DAY, None).unwrap()).unwrap();
        let mut seen = 0;
        for row in report["segments"].as_array().unwrap() {
            let start = minute(row["start"].as_str().unwrap());
            let end = minute(row["end"].as_str().unwrap());
            assert_eq!(start, seen);
            assert!(end > start);
            seen = end;
            for m in start..end {
                let all = active(&before, m as u16);
                assert_eq!(row["enabled_matches_in_saved_order"], json!(all.iter().map(|r| r.id).collect::<Vec<_>>()));
                assert_eq!(row["winner"], json!(all.last().map(|r| r.id)));
            }
        }
        assert_eq!(seen, 1440);

        let report: Value = serde_json::from_str(&compare_day(left, right, DAY).unwrap()).unwrap();
        let mut minutes = vec![None; 1440];
        for row in report["segments"].as_array().unwrap() {
            let start = minute(row["start"].as_str().unwrap());
            let end = minute(row["end"].as_str().unwrap());
            assert!(end > start);
            for slot in &mut minutes[start..end] {
                assert!(slot.is_none());
                *slot = Some((&row["before"], &row["after"]));
            }
        }
        let mut changed = 0;
        for (m, slot) in minutes.into_iter().enumerate() {
            let l = active(&before, m as u16);
            let r = active(&after, m as u16);
            let val = |rule: Option<&Rule<'_>>| rule.map_or(Value::Null, |r| json!({
                "rule_id": r.id, "profile_id": r.profile_id,
            }));
            let (a, b) = (val(l.last()), val(r.last()));
            if a == b {
                assert!(slot.is_none());
            } else {
                assert_eq!(slot, Some((&a, &b)));
                changed += 1;
            }
        }
        assert_eq!(report["changed_minutes"], changed);
    }
}
