use std::{fs, process::Command};
use serde_json::{json, Value};

fn run(path: &std::path::Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_redmi-wire-core")).env("PATH", "").arg("profiles")
        .arg("--file").arg(path).args(args).output().unwrap()
}
fn data() -> Value {
    let s = json!({"pictureMode":0,"lightSensor":false,"brightness":12,"contrast":20,"saturation":30,
        "hue":40,"sharpness":50,"colorTemp":1,"localDimming":1,"dynamicDefinition":1,"responseTime":2,"colorSpace":0});
    let rule = |id, profile, from, to, enabled| json!({"id":id,"profileID":profile,"window":{"startMinute":from,"endMinute":to},"enabled":enabled});
    json!({"profiles":[{"id":"a","name":"baseline","updatedAt":0,"settings":s},
        {"id":"b","name":"second","updatedAt":0,"settings":s}],
        "rules":[rule("overnight","a",1320,60,true),rule("early","b",30,120,true),rule("disabled","a",20,48,false)],
        "applicationIncomplete":false})
}
#[test]
fn shows_saved_priority_and_overnight_winner_without_writing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("profiles.json");
    let source = serde_json::to_vec(&data()).unwrap();
    fs::write(&path, &source).unwrap();
    let list = run(&path, &["list"]);
    assert!(list.status.success());
    let decoded: Value = serde_json::from_slice(&list.stdout).unwrap();
    assert_eq!(decoded["rules"][0]["id"], "disabled");
    assert_eq!(decoded["rules"][1]["priority"], 2);
    assert_eq!(decoded["rules"][1]["overlaps"], json!(["overnight"]));
    assert_eq!(decoded["rules"][2]["overnight"], true);
    let now = run(&path, &["rule-at","00:40","--profile","a"]);
    assert!(now.status.success());
    let x: Value = serde_json::from_slice(&now.stdout).unwrap();
    assert_eq!(x["winning_rule_id"], "early");
    assert_eq!(x["selected_profile_rules"][0]["status"], "shadowed_by_later_rule");
    assert_eq!(x["selected_profile_rules"][1]["status"], "disabled");
    assert_eq!(fs::read(&path).unwrap(), source);
}
#[test]
fn missing_library_is_empty_for_plain_view_and_fails_for_explanation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("not-created.json");
    for (args, want) in [
        (vec!["list"], json!({"profiles":[],"rules":[]})),
        (vec!["rule-at","00:40"], json!({"matched":false,"rule_id":null,"profile_id":null})),
    ] {
        let out = run(&path, &args);
        assert!(out.status.success());
        assert_eq!(serde_json::from_slice::<Value>(&out.stdout).unwrap(), want);
    }
    for args in [vec!["rule-at","00:40","--profile","a"], vec!["rule-at","9223372036854775807:0"]] {
        let out = run(&path, &args);
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
    }
    assert!(!path.exists());
}
