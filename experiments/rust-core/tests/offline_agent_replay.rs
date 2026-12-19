#![cfg(feature = "offline-agent-replay")]

use redmi_wire_core::{
    agent_read::ReadError,
    agent_trusted_session::SessionError,
    offline_agent_replay::{replay_state, DEVICE_ID},
    offline_overview::{Evidence, MirrorStatus, Reading},
};

const HELLO: &[u8] = b"{\"v\":3,\"deviceId\":\"0123456789abcdef0123456789abcdef\",\"nonce\":\"0000000000000000000000000000000000000000000000000000000000000000\"}\r\n";

#[test]
fn literal_frames_to_typed_state_and_overview_preserve_provenance() {
    let frames = b"{\"t\":\"ev\",\"b\":{\"volume\":99}}\n\
{\"t\":\"res\",\"id\":99,\"ok\":true,\"b\":{\"volume\":88}}\n\
{\"t\":\"res\",\"id\":1,\"ok\":true,\"b\":{ \"volume\":0, \"max\":40, \"muted\":false, \"backlight\":48, \"xiaomi_backlight\":45, \"unknown\":1e+900 }}\r\n";
    let replay = replay_state(HELLO, frames).unwrap();
    assert_eq!(replay.scope().device_id.as_str(), DEVICE_ID);
    assert_eq!(replay.scope().endpoint.host(), "monitor.invalid");
    assert_eq!(replay.generation(), 1);
    assert_eq!(replay.request_id(), 1);
    assert_eq!(replay.observed_at_fixture_ms(), 10);
    assert_eq!(
        replay.accepted_body(),
        r#"{ "volume":0, "max":40, "muted":false, "backlight":48, "xiaomi_backlight":45, "unknown":1e+900 }"#
    );
    assert!(!format!("{replay:?}").contains("1e+900"));
    let audio = replay.state().unwrap();
    assert_eq!(audio.volume, Some(0));
    assert_eq!(audio.volume_max, Some(40));
    assert_eq!(audio.muted, Some(false));
    let report = replay.overview();
    let card = report.brightness_volume;
    assert_eq!(card.volume.value(), Some(0));
    assert_eq!(card.muted.value(), Some(false));
    assert_eq!(
        card.backlight,
        Reading::Observed { value: 48, evidence: Evidence::FixtureDeviceState }
    );
    assert_eq!(card.xiaomi_backlight.value(), Some(45));
    assert_eq!(card.mirror_status.value(), Some(MirrorStatus::Mismatch));
    assert_eq!(card.settings_backlight, Reading::Unknown);
    assert_eq!(report.input_source.active, Reading::Unknown);
    assert_eq!(report.display_mode.hdr, Reading::Unknown);
}

#[test]
fn independent_partial_batch_never_refills_from_previous_or_from_mirror() {
    replay_state(HELLO, br#"{"t":"res","id":1,"ok":true,"b":{"volume":30,"backlight":50}}
"#).unwrap();
    let fallback = replay_state(HELLO, br#"{"t":"res","id":1,"ok":true,"b":{"volume":8.0,"max":0,"muted":false,"backlight":101,"xiaomi_backlight":20}}
"#).unwrap();
    let card = fallback.overview().brightness_volume;
    assert_eq!(card.volume, Reading::Unknown);
    assert_eq!(card.volume_max, Reading::Unknown);
    assert_eq!(card.backlight, Reading::Unknown);
    assert_eq!(card.xiaomi_backlight.value(), Some(20));
    assert_eq!(card.muted.value(), Some(false));
    assert_eq!(card.mirror_status, Reading::Unknown);

    let normalized = replay_state(HELLO, b"{\"t\":\"res\",\"id\":1,\"ok\":true,\"b\":[] }\n").unwrap();
    assert_eq!(normalized.accepted_body(), "{}");
    assert_eq!(normalized.overview().brightness_volume.volume, Reading::Unknown);
}

#[test]
fn wrong_hello_stale_id_and_malformed_frames_cannot_publish() {
    let wrong = String::from_utf8(HELLO.to_vec()).unwrap().replace(DEVICE_ID, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
    let good = b"{\"t\":\"res\",\"id\":1,\"ok\":true,\"b\":{\"volume\":11}}\n";
    assert_eq!(
        replay_state(wrong.as_bytes(), good).unwrap_err(),
        SessionError::Read(ReadError::WrongVersionOrDevice)
    );

    for (frames, error) in [
        (b"{\"t\":\"res\",\"id\":41,\"ok\":true,\"b\":{\"volume\":81}}\n".as_slice(), SessionError::NoMatchingReply),
        (b"{\"t\":\"res\",\"id\":1,\"ok\":true,\"b\":{\"volume\":7,\"volume\":90}}\n", SessionError::Frame),
        (b"{\"t\":\"res\",\"id\":1,\"ok\":false}\n", SessionError::Read(ReadError::Rejected)),
        (b"{\"t\":\"res\",\"id\":1,\"ok\":true,\"b\":{\"transact\":false}}\n", SessionError::Read(ReadError::NotExecuted)),
        (b"{\"t\":\"res\",\"id\":1,\"ok\":true}", SessionError::Frame),
    ] {
        assert_eq!(replay_state(HELLO, frames).unwrap_err(), error);
    }
}
