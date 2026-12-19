use redmi_wire_core::{
    picture::DynamicRange,
    saved_profile_library::{
        export_settings,
        management::{Assignment, Edit, EditError as Error, Editor, Value},
        DecodeError, MAX_BYTES,
    },
    Source,
};

const SETTINGS: &str = r#"{"pictureMode":0,"lightSensor":false,"backlight":null,"brightness":50,
"contrast":50,"saturation":50,"hue":50,"sharpness":50,"colorTemp":0,"localDimming":1,
"dynamicDefinition":0,"responseTime":1,"colorSpace":0}"#;
const EMPTY: &[u8] = br#"{"profiles":[],"rules":[],"applicationIncomplete":false}"#;
const EXTENSION: &str = r#"{"future":-0,"large":1234567890123456789012345678901234,"underflow":1e-999}"#;

fn profile(id: &str, name: &str, settings: &str) -> String {
    format!(r#"{{"id":"{id}","name":"{name}","updatedAt":1,"settings":{settings},"ext":{EXTENSION}}}"#)
}

fn enabled_rule(id: &str, target: &str, enabled: bool) -> String {
    format!(r#"{{"id":"{id}","profileID":"{target}","window":{{"startMinute":60,"endMinute":120}},"enabled":{enabled},"ext":{EXTENSION}}}"#)
}

fn document(profiles: &str, rules: &str, extra: &str, incomplete: bool) -> String {
    format!(r#"{{"profiles":[{profiles}],"rules":[{rules}],"applicationIncomplete":{incomplete},"ext":{EXTENSION}{extra}}}"#)
}

fn insert<'a>(id: &'a str, name: &'a str) -> Edit<'a> {
    Edit::Insert { id, name, settings_json: SETTINGS.as_bytes(), updated_at: 2.5 }
}

#[test]
fn crud_capture_and_fixture_round_trip_never_cascade_or_change_unknown_values() {
    let import = redmi_wire_core::saved_profile_capture::capture_snapshot(
        &redmi_wire_core::saved_profile_capture::CaptureSnapshot {
            input_source: Some(Source::Hdmi1),
            picture_mode: Some(0), light_sensor: Some(false), brightness: Some(50),
            contrast: Some(50), saturation: Some(50), hue: Some(50), sharpness: Some(50),
            color_temp: Some(0), local_dimming: Some(1), dynamic_definition: Some(0),
            response_time: Some(1), color_space: Some(0), freesync: Some(false),
            ..Default::default()
        },
        Source::Hdmi1,
        false,
    ).unwrap().to_string();
    let extension_settings = SETTINGS.replacen(
        '{', &format!(r#"{{"ext":{EXTENSION},"rgbGains":{{"red":-0,"green":0,"blue":0,"extra":{EXTENSION}}},"#), 1);
    let extra = format!(r#", "activeProfileID":null, "activeDeviceIdentity":null,
        "baseline":{{"deviceIdentity":"fixture","capturedAt":1,"settings":{SETTINGS},"ext":{EXTENSION}}},
        "session":null"#);
    let rules = format!("{},{}", enabled_rule("second", "p", false), enabled_rule("first", "p", true));
    let input = document(&profile("p", "Original", &extension_settings), &rules, &extra, false);

    let mut editor = Editor::admit(input.as_bytes()).unwrap();
    let prior = editor.current().clone();
    let draft = editor.prepare(&editor.revision(), Edit::Insert {
        id: "capture", name: "  Test capture ", settings_json: import.as_bytes(), updated_at: 5.0,
    }).unwrap();
    assert!(draft.changed());
    assert_eq!(editor.bytes(), input.as_bytes());
    assert_eq!(draft.preview().profiles[1].name, "Test capture");
    assert!(editor.commit(draft).unwrap());
    let capture = editor.selected("capture").unwrap();
    assert_eq!(capture.settings.freesync, Some(false));
    assert_eq!(capture.settings.backlight, None);
    assert!(!String::from_utf8(export_settings(editor.bytes(), "capture").unwrap()).unwrap().contains("backlight"));

    let draft = editor.prepare(&editor.revision(), Edit::ClonePreset {
        source_id: "p", id: "clone", name: "Clone", updated_at: 6.0,
    }).unwrap();
    assert!(editor.commit(draft).unwrap());
    assert_eq!(editor.selected("clone").unwrap().settings, prior.profiles[0].settings);
    assert_eq!(editor.current().rules, prior.rules);

    let rename = Edit::Rename { id: "p", name: "Night", updated_at: 7.0 };
    let draft = editor.prepare(&editor.revision(), rename).unwrap();
    assert!(editor.commit(draft).unwrap());
    assert_eq!(editor.selected("p").unwrap().id, "p");
    assert_eq!(editor.selected("p").unwrap().updated_at, 7.0);
    assert_eq!(editor.selected("p").unwrap().name, "Night");

    let assignments = [
        Assignment { field: "brightness", value: Value::Integer(0) },
        Assignment { field: "backlight", value: Value::Omit },
        Assignment { field: "gamma", value: Value::Null },
    ];
    let draft = editor.prepare(&editor.revision(), Edit::SetSettings {
        id: "p", assignments: &assignments, updated_at: 8.0,
    }).unwrap();
    assert!(editor.commit(draft).unwrap());
    let exported = String::from_utf8(export_settings(editor.bytes(), "p").unwrap()).unwrap();
    assert!(!exported.contains("backlight"));
    assert!(exported.contains(r#""gamma": null"#));
    assert_eq!(editor.selected("p").unwrap().settings.brightness, 0);
    assert_eq!(editor.current().baseline, prior.baseline);

    assert!(matches!(editor.prepare(&editor.revision(), Edit::Delete { id: "p" }), Err(Error::IdReferenced)));
    let draft = editor.prepare(&editor.revision(), Edit::Delete { id: "capture" }).unwrap();
    assert!(editor.commit(draft).unwrap());
    assert_eq!(editor.selected("capture"), Err(Error::MissingProfile));
    let bytes = std::str::from_utf8(editor.bytes()).unwrap();
    assert!(bytes.contains(r#""activeProfileID":null"#));
    assert!(bytes.contains(r#""session":null"#));
    assert!(bytes.contains(&rules));
    // Root, profile, settings, gains, rules and baseline forward fields survive.
    assert_eq!(bytes.matches(EXTENSION).count(), 9);
    assert!(bytes.contains(r#""rgbGains":{"red":-0,"green":0,"blue":0,"extra":"#));
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), bytes).unwrap();
    let round_trip = Editor::admit(&std::fs::read(file.path()).unwrap()).unwrap();
    assert_eq!(round_trip.current(), editor.current());
    assert_eq!(round_trip.bytes(), editor.bytes());
}

#[test]
fn exact_revisions_and_instances_are_required_for_prepare_commit_and_preview() {
    let mut first = Editor::admit(EMPTY).unwrap();
    let mut second = Editor::admit(EMPTY).unwrap();
    let first_revision = first.revision();
    let next = first.prepare(&first_revision, insert("p", "First")).unwrap();
    let crossed = first.prepare(&first_revision, insert("x", "Crossed")).unwrap();
    let stale = first.prepare(&first_revision, insert("y", "Parallel")).unwrap();
    assert!(matches!(second.prepare(&first_revision, insert("p", "No")), Err(Error::StaleOrForeignRevision)));
    assert_eq!(second.commit(crossed), Err(Error::StaleOrForeignRevision));
    assert_eq!(second.bytes(), EMPTY);
    assert!(first.commit(next).unwrap());
    assert_eq!(first.commit(stale), Err(Error::StaleOrForeignRevision));
    assert!(matches!(first.prepare(&first_revision, Edit::Delete { id: "p" }), Err(Error::StaleOrForeignRevision)));
    assert_eq!(
        first.preview_activation(&first_revision, "p", None, Source::Dp, DynamicRange::Sdr, false),
        Err(Error::StaleOrForeignRevision),
    );
    let revision = first.revision();
    let no_op = first.prepare(&revision, Edit::Rename { id: "p", name: "First", updated_at: 4.0 }).unwrap();
    assert!(!no_op.changed());
    assert!(!first.commit(no_op).unwrap());
    assert_eq!(first.selected("p").unwrap().updated_at, 2.5);
    assert!(first.prepare(&revision, insert("p2", "Second")).is_ok());
}

#[test]
fn admission_is_strict_but_does_not_erase_ambiguous_or_dangling_evidence() {
    for input in [
        b"".as_slice(),
        b"null",
        br#"{"profiles":[],"rules":[],"applicationIncomplete":false,"extra":{"a":1,"\u0061":2}}"#,
        br#"{"profiles":[],"rules":[],"applicationIncomplete":false,"extra":1e999}"#,
    ] {
        assert!(Editor::admit(input).is_err());
    }
    assert!(matches!(Editor::admit(&vec![b' '; MAX_BYTES + 1]), Err(Error::InvalidDocument(DecodeError::TooLarge))));

    let one = profile("p", "One", SETTINGS);
    let dup = profile("p", "Two", SETTINGS);
    let ambiguous = document(&format!("{one},{dup}"), "", "", false);
    let editor = Editor::admit(ambiguous.as_bytes()).unwrap();
    assert_eq!(editor.bytes(), ambiguous.as_bytes());
    assert_eq!(editor.selected("p"), Err(Error::DuplicateProfileId));
    assert!(matches!(editor.prepare(&editor.revision(), insert("q", "New")), Err(Error::DuplicateProfileId)));

    let dup_rule = document(&one, &format!("{0},{0}", enabled_rule("same", "p", false)), "", false);
    let editor = Editor::admit(dup_rule.as_bytes()).unwrap();
    assert!(matches!(editor.prepare(&editor.revision(), Edit::Delete { id: "p" }), Err(Error::DuplicateRuleId)));

    let dangling = document(&one, &enabled_rule("r", "absent", false),
        r#", "activeProfileID":"active","session":{"ruleID":"r","appliedTargetID":"applied","previousProfileID":"prior","startedAt":0}"#, false);
    let editor = Editor::admit(dangling.as_bytes()).unwrap();
    for id in ["absent", "active", "applied", "prior"] {
        assert!(matches!(editor.prepare(&editor.revision(), insert(id, "New")), Err(Error::IdReferenced)));
    }
    assert!(editor.prepare(&editor.revision(), insert("q", "Unrelated")).is_ok());
}

#[test]
fn invalid_edit_batch_and_nonportable_imports_are_never_committed() {
    let original = document(&profile("p", "Original", SETTINGS), "", "", false);
    let editor = Editor::admit(original.as_bytes()).unwrap();
    let rev = editor.revision();
    assert!(matches!(editor.prepare(&rev, insert("p", "Different")), Err(Error::IdAlreadyExists)));
    assert!(matches!(editor.prepare(&rev, insert("q", " ORIGINAL ")), Err(Error::NameInUse)));
    assert!(matches!(editor.prepare(&rev, insert("__baseline__", "New")), Err(Error::InvalidId)));
    assert!(matches!(editor.prepare(&rev, insert("q", " \u{1c} ")), Err(Error::InvalidName)));

    for assignments in [
        vec![Assignment { field: "brightness", value: Value::Integer(20) }, Assignment { field: "hue", value: Value::Integer(101) }],
        vec![Assignment { field: "brightness", value: Value::Integer(20) }, Assignment { field: "brightness", value: Value::Integer(20) }],
        vec![Assignment { field: "brightness", value: Value::Omit }],
        vec![Assignment { field: "lightSensor", value: Value::Integer(0) }],
        vec![Assignment { field: "pictureMode", value: Value::Integer(24) }],
        vec![],
    ] {
        assert!(editor.prepare(&rev, Edit::SetSettings { id: "p", assignments: &assignments, updated_at: 2.0 }).is_err());
    }
    assert!(matches!(editor.prepare(&rev, Edit::Rename { id: "p", name: "Other", updated_at: f64::NAN }), Err(Error::InvalidDate)));
    for settings in [
        SETTINGS.replacen('{', r#"{"activeDeviceIdentity":"fixture","#, 1),
        SETTINGS.replacen('{', r#"{"rgbGains":{"red":0,"green":0,"blue":0,"other":1},"#, 1),
    ] {
        assert!(matches!(editor.prepare(&rev, Edit::Insert {
            id: "q", name: "New", settings_json: settings.as_bytes(), updated_at: 0.0,
        }), Err(Error::NonPortableSettings)));
    }
    assert_eq!(editor.bytes(), original.as_bytes());
}

#[test]
fn activation_is_a_saved_plan_only_even_when_saved_application_is_incomplete() {
    let target = profile("p", "Target", SETTINGS);
    let baseline = profile("b", "Baseline", &SETTINGS.replace("\"brightness\":50", "\"brightness\":20"));
    let extra = r#", "activeProfileID":"b","activeDeviceIdentity":"fixture",
        "session":{"ruleID":"r","appliedTargetID":"p","previousProfileID":"b","startedAt":0}"#;
    let input = document(&format!("{target},{baseline}"), &enabled_rule("r", "p", true), extra, true);
    let editor = Editor::admit(input.as_bytes()).unwrap();
    let rev = editor.revision();
    assert!(matches!(editor.prepare(&rev, insert("q", "New")), Err(Error::ApplicationIncomplete)));
    for id in ["p", "b"] {
        assert!(matches!(editor.prepare(&rev, Edit::Delete { id }), Err(Error::IdReferenced)));
    }
    let activation = editor.preview_activation(&rev, "p", Some("b"), Source::UsbC, DynamicRange::Sdr, false).unwrap();
    assert_eq!(activation.target_id, "p");
    assert!(activation.saved_application_incomplete);
    assert!(activation.report.simulation_only);
    assert!(!activation.report.hardware_verified);
    assert!(activation.report.profile_matches_assumed_signal);
    assert!(activation.report.comparison.unwrap().field_comparisons.iter().any(|row| row.field == "brightness"));
    let mismatch = editor.preview_activation(&rev, "p", None, Source::UsbC, DynamicRange::Hdr, false).unwrap();
    assert!(!mismatch.report.profile_matches_assumed_signal);
    assert!(mismatch.report.ordered_fields.is_empty());
    assert_eq!(editor.current().active_profile_id.as_deref(), Some("b"));
    assert_eq!(editor.bytes(), input.as_bytes());
}

#[test]
fn changed_draft_revalidates_the_serialized_size_and_retains_deep_extensions() {
    let extension = format!(r#","payload":"{}""#, "x".repeat(MAX_BYTES - EMPTY.len() - 13));
    let input = format!("{}{extension}}}", std::str::from_utf8(EMPTY).unwrap().trim_end_matches('}'));
    assert!(input.len() <= MAX_BYTES);
    let editor = Editor::admit(input.as_bytes()).unwrap();
    assert!(matches!(editor.prepare(&editor.revision(), insert("p", "Name")), Err(Error::InvalidDocument(DecodeError::TooLarge))));
    assert_eq!(editor.bytes(), input.as_bytes());

    let extension = format!(r#","deep":{}0{}"#, "[".repeat(126), "]".repeat(126));
    let input = format!("{}{extension}}}", std::str::from_utf8(EMPTY).unwrap().trim_end_matches('}'));
    let mut editor = Editor::admit(input.as_bytes()).unwrap();
    let draft = editor.prepare(&editor.revision(), insert("p", "Deep")).unwrap();
    assert!(editor.commit(draft).unwrap());
    assert!(std::str::from_utf8(editor.bytes()).unwrap().contains(&extension[1..]));
}

#[test]
fn utf16_admission_preserves_exact_integers_on_utf8_edit() {
    let n = "1234567890".repeat(40);
    let settings = SETTINGS.replacen('{', &format!(r#"{{"hdrToneMapping":{n},"#), 1);
    let input = document(&profile("p", "Initially", &settings), "", "", false);
    let utf16: Vec<u8> = [0xff, 0xfe].into_iter().chain(input.encode_utf16().flat_map(u16::to_le_bytes)).collect();
    let mut editor = Editor::admit(&utf16).unwrap();
    assert_eq!(editor.bytes(), utf16);
    let draft = editor.prepare(&editor.revision(), Edit::Rename {
        id: "p", name: "晚间", updated_at: 3.0,
    }).unwrap();
    assert!(editor.commit(draft).unwrap());
    let revised = std::str::from_utf8(editor.bytes()).unwrap();
    assert!(revised.contains("晚间"));
    assert!(revised.contains(&n));
    let mode = editor.selected("p").unwrap().settings.hdr_tone_mapping.as_ref().unwrap();
    assert_eq!(mode.as_decimal(), n);
}

#[test]
fn active_and_session_settings_edits_are_blocked_even_without_incomplete_flag() {
    let rows = ["active", "target", "previous"].map(|id| profile(id, id, SETTINGS)).join(",");
    let extra = r#", "activeProfileID":"active",
        "session":{"ruleID":"r","appliedTargetID":"target","previousProfileID":"previous","startedAt":0}"#;
    let input = document(&rows, "", extra, false);
    let editor = Editor::admit(input.as_bytes()).unwrap();
    for id in ["active", "target", "previous"] {
        let attempt = editor.prepare(&editor.revision(), Edit::SetSettings {
            id, assignments: &[Assignment { field: "brightness", value: Value::Integer(0) }], updated_at: 2.0,
        });
        assert!(matches!(attempt, Err(Error::IdReferenced)));
    }
    assert_eq!(editor.bytes(), input.as_bytes());
}
