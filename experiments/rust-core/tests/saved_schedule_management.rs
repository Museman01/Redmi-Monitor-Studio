use redmi_wire_core::{
    saved_profile_library::{
        management::{Edit, EditError as Error, Editor, RuleEdit},
        SavedProfileLibrary, Window,
    },
    saved_rule_day::{self, SavedSchedule},
};

const SETTINGS: &str = r#"{"pictureMode":0,"lightSensor":false,"brightness":50,
"contrast":50,"saturation":50,"hue":50,"sharpness":50,"colorTemp":0,"localDimming":1,
"dynamicDefinition":0,"responseTime":1,"colorSpace":0}"#;
const RULE: &str = r#"{"id":"night","profileID":"p","window":{"startMinute":1320,"endMinute":360,"future":[1e-999,null]},
"enabled":true,"future":123456789012345678901234567890}"#;
const SESSION: &str = r#", "session":{"ruleID":"night","appliedTargetID":"p","previousProfileID":"q","startedAt":0,"future":-0}"#;
const ACTIVE: &str = r#", "activeProfileID":"p","activeDeviceIdentity":"fixture","future":[null, -0]"#;

fn fixture(rules: &str, other: &str) -> String {
    format!(r#"{{"profiles":[{{"id":"p","name":"P","updatedAt":0,"settings":{SETTINGS}}},
{{"id":"q","name":"Q","updatedAt":1,"settings":{SETTINGS}}}],"rules":[{rules}],"applicationIncomplete":true{other}}}"#)
}

fn insert<'a>(id: &'a str, profile_id: &'a str, start_minute: u16, end_minute: u16) -> RuleEdit<'a> {
    RuleEdit::Insert { id, profile_id, window: Window { start_minute, end_minute }, enabled: true }
}

fn apply(editor: &mut Editor, op: RuleEdit<'_>) -> bool {
    let draft = editor.prepare(&editor.revision(), Edit::Schedule(op)).unwrap();
    editor.commit(draft).unwrap()
}

fn reject(editor: &Editor, op: RuleEdit<'_>, error: Error) {
    assert!(matches!(editor.prepare(&editor.revision(), Edit::Schedule(op)), Err(actual) if actual == error));
}

fn winner_at(library: &SavedProfileLibrary, minute: u16) -> Option<String> {
    let profiles: Vec<_> = library.profiles.iter().map(|row| saved_rule_day::Profile {
        id: &row.id, name: &row.name,
    }).collect();
    let rules: Vec<_> = library.rules.iter().map(|row| saved_rule_day::Rule {
        id: &row.id, profile_id: &row.profile_id,
        start_minute: row.window.start_minute, end_minute: row.window.end_minute, enabled: row.enabled,
    }).collect();
    let report = saved_rule_day::evaluate_day(SavedSchedule { profiles: &profiles, rules: &rules }, "2026-11-01", None).unwrap();
    let report: serde_json::Value = serde_json::from_str(&report).unwrap();
    let label = format!("{:02}:{:02}", minute / 60, minute % 60);
    report["segments"].as_array().unwrap().iter().find(|row| {
        row["start"].as_str().unwrap() <= label.as_str()
            && label.as_str() < row["end"].as_str().unwrap()
    }).unwrap()["winner"].as_str().map(str::to_owned)
}

#[test]
fn drafts_project_priority_boundaries_and_overnight_without_actuating() {
    let bytes = fixture(RULE, ACTIVE);
    let mut editor = Editor::admit(bytes.as_bytes()).unwrap();
    let before = editor.current().clone();
    let draft = editor.prepare(&editor.revision(), Edit::Schedule(insert("overlap", "q", 30, 330))).unwrap();
    assert_eq!(editor.bytes(), bytes.as_bytes());
    for (minute, expected) in [(0, Some("night")), (29, Some("night")), (30, Some("overlap")),
        (329, Some("overlap")), (330, Some("night")), (360, None), (1319, None),
        (1320, Some("night")), (1439, Some("night"))] {
        assert_eq!(winner_at(draft.preview(), minute).as_deref(), expected);
    }
    assert!(editor.commit(draft).unwrap());
    assert!(apply(&mut editor, RuleEdit::Move { id: "overlap", offset: -1 }));
    assert_eq!(winner_at(editor.current(), 30).as_deref(), Some("night"));
    assert!(apply(&mut editor, RuleEdit::Update {
        id: "night", profile_id: Some("q"), window: Some(Window { start_minute: 1320, end_minute: 300 }), enabled: Some(false),
    }));
    assert_eq!(winner_at(editor.current(), 30).as_deref(), Some("overlap"));
    assert_eq!(winner_at(editor.current(), 1320), None);
    let night = &editor.current().rules[1];
    assert_eq!((&*night.id, &*night.profile_id, night.window.end_minute, night.enabled), ("night", "q", 300, false));
    let after_edit = std::str::from_utf8(editor.bytes()).unwrap();
    for token in ["[1e-999,null]", "123456789012345678901234567890", "[null, -0]"] {
        assert!(after_edit.contains(token));
    }
    assert!(matches!(editor.prepare(&editor.revision(), Edit::Delete { id: "q" }), Err(Error::IdReferenced)));
    assert!(apply(&mut editor, RuleEdit::Delete { id: "overlap" }));
    assert!(matches!(editor.prepare(&editor.revision(), Edit::Delete { id: "q" }), Err(Error::IdReferenced)));
    assert!(apply(&mut editor, RuleEdit::Delete { id: "night" }));
    let mut expected = before;
    expected.rules.clear();
    assert_eq!(editor.current(), &expected);
}

#[test]
fn revision_errors_and_noops_are_atomic() {
    let bytes = fixture(RULE, "");
    let mut editor = Editor::admit(bytes.as_bytes()).unwrap();
    let other = Editor::admit(bytes.as_bytes()).unwrap();
    let old = editor.revision();
    let op = Edit::Schedule(RuleEdit::Move { id: "night", offset: 0 });
    let noop = editor.prepare(&old, op).unwrap();
    let foreign = other.prepare(&other.revision(), op).unwrap();
    assert!(!noop.changed());
    assert_eq!(editor.commit(noop), Ok(false));
    assert_eq!(editor.bytes(), bytes.as_bytes());
    assert_eq!(editor.commit(foreign), Err(Error::StaleOrForeignRevision));
    assert!(matches!(editor.prepare(&other.revision(), op), Err(Error::StaleOrForeignRevision)));
    let pending = editor.prepare(&old, op).unwrap();
    assert!(apply(&mut editor, insert("new", "q", 0, 1)));
    assert_eq!(editor.commit(pending), Err(Error::StaleOrForeignRevision));
    assert!(matches!(editor.prepare(&old, op), Err(Error::StaleOrForeignRevision)));

    for offset in [isize::MIN, isize::MAX, -1, 2] {
        reject(&editor, RuleEdit::Move { id: "night", offset }, Error::InvalidPriority);
    }
    for (start, end) in [(0, 0), (1439, 1440), (1440, 1439)] {
        reject(&editor, insert("invalid", "p", start, end), Error::InvalidWindow);
        reject(&editor, RuleEdit::Update { id: "night", profile_id: Some("q"),
            window: Some(Window { start_minute: start, end_minute: end }), enabled: Some(false) }, Error::InvalidWindow);
    }
    reject(&editor, RuleEdit::Update { id: "night", profile_id: None, window: None, enabled: None }, Error::EmptyRuleUpdate);
    reject(&editor, RuleEdit::Delete { id: "Night" }, Error::MissingRule);
    reject(&editor, insert("night", "q", 0, 1), Error::IdAlreadyExists);
    for id in ["", " \u{1c} ", "__baseline__"] {
        reject(&editor, insert(id, "p", 0, 1), Error::InvalidId);
    }
    assert_eq!((&*editor.current().rules[0].profile_id, editor.current().rules[0].enabled), ("p", true));
}

#[test]
fn dangling_ambiguous_and_session_references_do_not_get_silently_adopted() {
    let bytes = fixture(&RULE.replace(r#""profileID":"p""#, r#""profileID":"missing""#), "");
    let mut editor = Editor::admit(bytes.as_bytes()).unwrap();
    reject(&editor, insert("new", "missing", 0, 1), Error::MissingProfile);
    reject(&editor, RuleEdit::Move { id: "night", offset: 0 }, Error::MissingProfile);
    reject(&editor, RuleEdit::Update {
        id: "night", profile_id: None, window: None, enabled: Some(false),
    }, Error::MissingProfile);
    assert!(apply(&mut editor, RuleEdit::Update {
        id: "night", profile_id: Some("q"), window: None, enabled: None,
    }));
    assert!(apply(&mut Editor::admit(bytes.as_bytes()).unwrap(), RuleEdit::Delete { id: "night" }));
    let dup = fixture(&format!("{RULE},{RULE}"), "");
    reject(&Editor::admit(dup.as_bytes()).unwrap(), RuleEdit::Delete { id: "night" }, Error::DuplicateRuleId);
    let dup = fixture(RULE, "").replace(r#""id":"q""#, r#""id":"p""#);
    reject(&Editor::admit(dup.as_bytes()).unwrap(), insert("new", "p", 0, 1), Error::DuplicateProfileId);

    let bytes = fixture(RULE, &format!("{ACTIVE}{SESSION}"));
    let mut editor = Editor::admit(bytes.as_bytes()).unwrap();
    let session = editor.current().session.clone();
    reject(&editor, RuleEdit::Delete { id: "night" }, Error::IdReferenced);
    reject(&editor, RuleEdit::Update {
        id: "night", profile_id: Some("q"), window: None, enabled: Some(false),
    }, Error::IdReferenced);
    assert!(!apply(&mut editor, RuleEdit::Update {
        id: "night", profile_id: None, window: None, enabled: Some(true),
    }));
    assert!(apply(&mut editor, insert("new", "q", 60, 61)));
    assert!(apply(&mut editor, RuleEdit::Move { id: "night", offset: 1 }));
    assert_eq!(editor.current().session, session);
    let bytes = fixture("", SESSION);
    reject(&Editor::admit(bytes.as_bytes()).unwrap(), insert("night", "p", 0, 1), Error::IdReferenced);
}
