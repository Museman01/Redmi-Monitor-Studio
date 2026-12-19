use redmi_wire_core::agent_read::{Capability, FixtureSession, Namespace, Read, ReadError, ScriptLine, ScriptStep};
use serde_json::{json, Value};

const DEVICE: &str = "00000000000000000000000000000001";
const GENERATION: u64 = 7;

fn hello(caps: Value) -> String {
    format!("{}\r\n", json!({"v":3,"deviceId":DEVICE,"nonce":"0".repeat(64),"caps":caps}))
}
fn incoming(generation: u64, wire: &str) -> ScriptLine {
    ScriptLine { generation, wire: wire.as_bytes().to_vec() }
}
fn step(id: u64, cmd: &str, p: Value, incoming: Vec<ScriptLine>) -> ScriptStep {
    ScriptStep { expected_request: json!({"t":"req","id":id,"cmd":cmd,"p":p}), incoming }
}
fn session(caps: Value, script: Vec<ScriptStep>) -> FixtureSession {
    FixtureSession::from_hello(GENERATION, DEVICE, hello(caps).as_bytes(), script).unwrap()
}

#[test]
fn all_pinned_python_read_verbs_and_params() {
    use Namespace::{Global, System};
    let reads = [
        (Read::Ping, "ping", json!({})),
        (Read::State {include_desktop:false}, "state", json!({})),
        (Read::State {include_desktop:true}, "state", json!({"desktop":true})),
        (Read::SubscribeState, "subscribe", json!({"keys":["volume","backlight"]})),
        (Read::Setting {key:"demo",namespace:Global}, "setting.get", json!({"key":"demo","ns":"global"})),
        (Read::Settings {keys:&["demo"],namespace:System}, "setting.getBatch", json!({"keys":["demo"],"ns":"system"})),
        (Read::JniSettings {keys:&["demo"]}, "jni.batchGet", json!({"keys":["demo"]})),
        (Read::VideoInfo, "video.info", json!({})),
        (Read::SoundEffect, "soundEffectGet", json!({})),
    ];
    let script = reads.iter().enumerate().map(|(i, (_, cmd,p))| {
        let id = i as u64 + 1;
        step(id,cmd,p.clone(),vec![incoming(GENERATION,&format!(
            "{{\"t\":\"res\",\"id\":{id},\"ok\":true,\"b\":{{\"huge\":18446744073709551616}}}}\n"
        ))])
    }).collect();
    let mut bound = session(json!(null),script);
    for (read, _, _) in reads {
        assert_eq!(bound.read(read).unwrap().get(), r#"{"huge":18446744073709551616}"#);
    }
    assert_eq!(bound.remaining_steps(),0);
}
#[test]
fn gate_capabilities_without_spending_a_step_or_id() {
    let mut bound = session(json!({"soundEffect":1.0,"videoSignal":1,"systemSettings":false}),vec![
        step(1,"video.info",json!({}),vec![incoming(GENERATION,"{\"t\":\"res\",\"id\":1,\"ok\":true,\"b\":[] }\n")])
    ]);
    assert!(bound.capability(Capability::JniExec));
    assert!(bound.capability(Capability::StateEvents));
    assert_eq!(bound.read(Read::SoundEffect).unwrap_err(),ReadError::Unsupported);
    assert_eq!(bound.read(Read::Setting {key:"demo", namespace:Namespace::System}).unwrap_err(),ReadError::Unsupported);
    assert_eq!(bound.read(Read::Settings {keys:&[],namespace:Namespace::System}).unwrap().get(),"{}");
    assert_eq!(bound.remaining_steps(),1);
    assert_eq!(bound.read(Read::VideoInfo).unwrap().get(),"{}");
    bound.close();
    assert_eq!(bound.read(Read::Ping).unwrap_err(),ReadError::Closed);
    assert!(!bound.capability(Capability::JniExec));
}
#[test]
fn stale_replayed_unrelated_and_rejected() {
    let mut bound = session(json!({}),vec![
        step(1,"ping",json!({}),vec![
            incoming(6,"not a live line"),
            incoming(GENERATION,"{\"t\":\"ev\",\"ev\":\"state\"}\n"),
            incoming(GENERATION,"{\"t\":\"res\",\"id\":99,\"ok\":true}\n"),
        ]),
        step(2,"ping",json!({}),vec![
            incoming(GENERATION,"{\"t\":\"res\",\"id\":1,\"ok\":true}\n"),
            incoming(GENERATION,"{\"t\":\"res\",\"id\":2,\"ok\":false,\"error\":\"redacted\"}\n"),
        ]),
        step(3,"ping",json!({}),vec![
            incoming(GENERATION,"{\"t\":\"res\",\"id\":3,\"ok\":true,\"b\":{\"transact\":-0}}\n")
        ]),
        step(4,"ping",json!({}),vec![
            incoming(GENERATION,"{\"t\":\"res\",\"id\":4,\"ok\":true,\"b\":{\"transact\":0.0}}\n")
        ]),
    ]);
    for expected in [ReadError::NoMatchingReply,ReadError::Rejected,ReadError::NotExecuted] {
        assert_eq!(bound.read(Read::Ping).unwrap_err(), expected);
    }
    assert_eq!(bound.read(Read::Ping).unwrap().get(),r#"{"transact":0.0}"#);
}
#[test]
fn malformed_lines_drop_fixture_and_preserve_strictness() {
    for line in [
        "{\"t\":\"res\",\"id\":1,\"ok\":true}",
        "{\"t\":\"res\",\"id\":1,\"ok\":true}\n{}\n",
        "{\"t\":\"res\",\"id\":true,\"ok\":true}\n",
        "{\"t\":\"res\",\"id\":1.0,\"ok\":true}\n",
        "{\"t\":\"res\",\"id\":1,\"ok\":1}\n",
        "{\"t\":\"res\",\"id\":1,\"ok\":true,\"b\":{\"x\":0,\"\\u0078\":1}}\n",
        "{\"id\":1,\"ok\":true}\n",
    ] {
        let mut bound = session(json!({}),vec![step(1,"ping",json!({}),vec![incoming(GENERATION,line)])]);
        assert_eq!(bound.read(Read::Ping).unwrap_err(), ReadError::Malformed, "{line}");
        assert_eq!(bound.read(Read::Ping).unwrap_err(), ReadError::Closed);
    }
}
#[test]
fn hello_rejects_wrong_identity_version_nonce_and_unpaired() {
    let valid = hello(json!({}));
    let bind = |s: &str| FixtureSession::from_hello(GENERATION, DEVICE, s.as_bytes(), vec![]).err();
    assert!(bind(&valid).is_none());
    assert_eq!(bind(&valid.replace(DEVICE, &"a".repeat(32))),Some(ReadError::WrongVersionOrDevice));
    assert_eq!(bind(&valid.replace("\"v\":3", "\"v\":2")),Some(ReadError::WrongVersionOrDevice));
    assert_eq!(bind(&valid.replace(&"0".repeat(64), "invalid")),Some(ReadError::Malformed));
    assert_eq!(bind("{\"error\":\"unpaired\"}\n"),Some(ReadError::Unpaired));
}

#[test]
fn line_boundaries_and_unverified_fixture_requests() {
    let object = r#"{"t":"res","id":1,"ok":true}"#;
    let exact = format!("{object}{}\r\n", " ".repeat(1024 * 1024 - object.len()));
    let over = format!(" {exact}");
    for (line, accepted) in [(&exact, true), (&over, false)] {
        let mut bound = session(json!({}), vec![step(1, "ping", json!({}), vec![
            incoming(GENERATION, line),
        ])]);
        assert_eq!(bound.read(Read::Ping).is_ok(), accepted);
    }
    let mut bound = session(json!({}), vec![step(1, "setting.set", json!({}), vec![])]);
    assert_eq!(bound.read(Read::Ping).unwrap_err(), ReadError::FixtureMismatch);
    assert_eq!(bound.read(Read::Ping).unwrap_err(), ReadError::Closed);
}
