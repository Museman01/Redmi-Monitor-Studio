use redmi_wire_core::lab_store::LabStore;
use serde_json::{json, Value};

fn preview(lab: &mut LabStore, request: Value) -> Value {
    lab.preview_civil_rules(request).unwrap()
}

fn edit(lab: &mut LabStore, minute: u16) {
    lab.execute(serde_json::from_value(json!({"op":"put_rule","rule":{
        "id":"rule","target":"virtual-2025","enabled":true,"priority":1,
        "trigger":{"kind":"minute","value":minute},"action":{"kind":"backlight","value":30}
    }})).unwrap()).unwrap();
}

fn observe(rev: u64, gen: u64, seq: u64, minute: u16, event: &str) -> Value {
    json!({"kind":"observe","revision":rev,"generation":gen,"sequence":seq,"event":event,
        "resolution":{"kind":"resolved","year":2026,"month":2,"day":9,
        "hour":u8::try_from(minute / 60).unwrap(),"minute":minute%60,"utc_offset_minutes":480}})
}

fn present(kind: &str, rev: u64, gen: u64, seq: u64) -> Value {
    json!({"kind":kind,"revision":rev,"generation":gen,"sequence":seq,"target":"virtual-2025"})
}

#[test]
fn current_rules_preview_only_and_edits_refresh_without_replay() {
    let dir = tempfile::tempdir().unwrap();
    let mut lab = LabStore::open(dir.path().join("rules.json"));
    edit(&mut lab, 689);
    preview(&mut lab, json!({"kind":"rebaseline","revision":1,"generation":1}));
    assert_eq!(preview(&mut lab, observe(1, 1, 1, 689, "tick"))["status"], "baseline");
    assert!(lab.preview_civil_rules(present("inspect", 1, 1, 1)).is_err());
    assert_eq!(preview(&mut lab, observe(1, 1, 2, 690, "tick"))["status"], "current");
    assert_eq!(preview(&mut lab, present("inspect", 1, 1, 2))["matchingRuleIds"], json!([]));
    edit(&mut lab, 690);
    assert!(lab.preview_civil_rules(present("inspect", 1, 1, 2)).is_err());
    assert!(lab.preview_civil_rules(observe(1, 1, 3, 693, "tick")).is_err());
    assert_eq!(preview(&mut lab, observe(2, 1, 3, 690, "tick"))["status"], "duplicate");
    assert!(lab.preview_civil_rules(present("refresh", 2, 1, 2)).is_err());
    let outcome = preview(&mut lab, present("refresh", 2, 1, 3));
    assert_eq!(outcome["matchingRuleIds"], json!(["rule"]));
    assert_eq!(outcome["executed"], false);
    assert_eq!(outcome["target"], "virtual-2025");
    let mut other_request = present("refresh", 2, 1, 3);
    other_request["target"] = json!("virtual-2026");
    let other = preview(&mut lab, other_request);
    assert_eq!(other["target"], "virtual-2026");
    assert_eq!(other["matchingRuleIds"], json!([]));
    assert!(outcome.get("actions").is_none());
    assert!(lab.host_actions("virtual-2025").is_err());
    let snapshot = lab.execute(serde_json::from_value(json!({"op":"snapshot"})).unwrap()).unwrap();
    assert!(snapshot["journal"].as_array().unwrap().is_empty());
}

#[test]
fn backwards_utc_requires_new_authoritative_generation_without_replay() {
    let dir = tempfile::tempdir().unwrap();
    let mut lab = LabStore::open(dir.path().join("rules.json"));
    edit(&mut lab, 720);
    preview(&mut lab, json!({"kind":"rebaseline","revision":1,"generation":1}));
    preview(&mut lab, observe(1, 1, 1, 719, "tick"));
    preview(&mut lab, observe(1, 1, 2, 720, "tick"));
    let current = preview(&mut lab, present("inspect", 1, 1, 2));
    assert_eq!(current["target"], "virtual-2025");
    let mut other_request = present("inspect", 1, 1, 2);
    other_request["target"] = json!("virtual-2026");
    assert_eq!(preview(&mut lab, other_request)["target"], "virtual-2026");
    assert_eq!(lab.preview_civil_rules(observe(1, 1, 3, 710, "resume")).unwrap_err(), "EarlierInstant");
    for (sequence, event) in [(4, "tick"), (5, "resume")] {
        assert_eq!(
            lab.preview_civil_rules(observe(1, 1, sequence, 721, event)).unwrap_err(),
            "Backward UTC correction requires a new civil-time generation"
        );
    }
    assert_eq!(preview(&mut lab, json!({"kind":"status"}))["requiresRebaseline"], true);
    assert!(lab.preview_civil_rules(json!({"kind":"rebaseline","revision":1,"generation":1})).is_err());
    assert!(lab.preview_civil_rules(present("inspect", 1, 1, 2)).is_err());
    preview(&mut lab, json!({"kind":"rebaseline","revision":1,"generation":2}));
    assert_eq!(preview(&mut lab, json!({"kind":"status"}))["requiresRebaseline"], false);
    assert!(lab.preview_civil_rules(observe(1, 1, 4, 719, "tick")).is_err());
    assert_eq!(preview(&mut lab, observe(1, 2, 1, 710, "resume"))["status"], "baseline");
    assert_eq!(preview(&mut lab, observe(1, 2, 2, 720, "resume"))["status"], "current");
    assert_eq!(preview(&mut lab, present("inspect", 1, 2, 2))["matchingRuleIds"], json!(["rule"]));
}
