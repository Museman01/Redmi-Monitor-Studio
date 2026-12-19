//! Read-only projection of the core's embedded fictional scenarios for the desktop panel.
use redmi_wire_core::{
    display_catalog::{Observation, State},
    fixture_session::{FixtureFrame, FixtureScenario, Projection},
    offline_overview::Reading,
    shell_state::{Fact, Page, TrayBody},
};
use serde_json::{json, Value};

fn label(value: impl std::fmt::Debug) -> String {
    format!("{value:?}")
}

fn known<T>(fact: Fact<T>) -> Option<T> {
    match fact {
        Fact::Known(value) => Some(value),
        Fact::Unknown | Fact::Unavailable => None,
    }
}

fn reading<T: Copy>(reading: Reading<T>, value: impl FnOnce(T) -> Value) -> Value {
    match reading {
        Reading::Observed { value: v, .. } => json!({ "status": "observed", "value": value(v) }),
        Reading::Hint { value: v, .. } => json!({ "status": "hint", "value": value(v) }),
        Reading::ReadFailed => json!({ "status": "read-failed", "value": null }),
        Reading::SourceUnconfirmed => json!({ "status": "source-unconfirmed", "value": null }),
        Reading::Unsupported => json!({ "status": "unsupported", "value": null }),
        Reading::Unknown => json!({ "status": "unknown", "value": null }),
    }
}

fn frame(frame: &FixtureFrame) -> Value {
    let page = frame.main.selection.map(Page::id);
    let tray = match frame.tray.body {
        TrayBody::Connected(quick) => json!({
            "status": "connected",
            "backlight": known(quick.backlight.value),
            "volumePercent": known(quick.volume.value),
            "matchesMain": frame.main.quick == Some(quick),
        }),
        TrayBody::ConnectionPrompt(action) => json!({
            "status": "connection-prompt",
            "action": label(action),
        }),
    };
    let current = match &frame.projection {
        Projection::Current(current) => {
            let report = &current.overview;
            let picture_mode = match &current.picture_mode {
                State::Available { observation, .. } => {
                    let mode = match observation {
                        Observation::Observed { value, .. } => Some(*value),
                        Observation::Missing => None,
                    };
                    json!({ "status": "available", "mode": mode })
                }
                state => json!({ "status": label(state), "mode": null }),
            };
            json!({
                "backlight": reading(report.brightness_volume.backlight, Value::from),
                "volumeNative": reading(report.brightness_volume.volume, Value::from),
                "hdr": reading(report.display_mode.hdr, Value::from),
                "source": reading(report.input_source.active, |source| Value::from(label(source))),
                "pictureMode": picture_mode,
                "audioStatus": label(current.audio.sound_effect_status),
                "gameMode": known(current.game.game_mode),
                "crosshairGate": label(current.crosshair_gate),
            })
        }
        Projection::Offline => Value::Null,
    };
    json!({
        "revision": frame.revision,
        "page": page,
        "tray": tray,
        "retiredResult": if current.is_null() { Some("obsolete") } else { None },
        "current": current,
    })
}

pub fn replay(name: &str) -> Result<Value, String> {
    let scenario = FixtureScenario::parse(name).ok_or("不支持的虚构场景")?;
    // Only inspect replay output. Drop the synthetic shell without dispatching its intents.
    let session = scenario.replay().map_err(|_| "虚构场景回放失败")?;
    let frames = session.frames.iter().map(frame).collect::<Vec<_>>();
    Ok(json!({ "fixtureOnly": true, "scenario": name, "frames": frames }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_uses_shared_synthetic_readback() {
        let result = replay("normal").unwrap();
        assert_eq!(result["fixtureOnly"], true);
        assert_eq!(result["scenario"], "normal");
        assert_eq!(result["frames"].as_array().unwrap().len(), 1);
        let frame = &result["frames"][0];
        assert_eq!(frame["revision"], 2);
        assert_eq!(frame["tray"]["matchesMain"], true);
        assert_eq!(frame["tray"]["backlight"], frame["current"]["backlight"]["value"]);
        assert_eq!(frame["tray"]["volumePercent"], 30);
        assert_eq!(frame["current"]["volumeNative"]["value"], 15);
        assert_eq!(frame["current"]["hdr"]["value"], false);
        assert_eq!(frame["current"]["pictureMode"]["mode"], 4);
        assert_eq!(frame["current"]["audioStatus"], "Complete");
        assert_eq!(frame["current"]["crosshairGate"], "Eligible");
    }

    #[test]
    fn partial_keeps_hints_out_of_the_quick_controls() {
        let result = replay("partial").unwrap();
        assert_eq!(result["frames"].as_array().unwrap().len(), 2);
        let frame = &result["frames"][1];
        assert_eq!(frame["revision"], 3);
        assert_eq!(frame["tray"]["backlight"], Value::Null);
        assert_eq!(frame["tray"]["volumePercent"], Value::Null);
        assert_eq!(frame["current"]["backlight"], json!({ "status": "hint", "value": 42 }));
        assert_eq!(frame["current"]["volumeNative"]["status"], "read-failed");
        assert_eq!(frame["current"]["pictureMode"]["status"], "DependencyUnknown");
        assert_eq!(frame["current"]["crosshairGate"], "NoContext");
    }

    #[test]
    fn retired_result_does_not_restore_a_projection() {
        let result = replay("disconnected").unwrap();
        let frame = &result["frames"][1];
        assert_eq!(frame["revision"], 4);
        assert_eq!(frame["retiredResult"], "obsolete");
        assert_eq!(frame["current"], Value::Null);
        assert_eq!(frame["tray"], json!({ "status": "connection-prompt", "action": "Reconnect" }));
    }

    #[test]
    fn arbitrary_input_has_no_adapter_or_fallback() {
        for name in ["", "NORMAL", "normal ", "fixture.json", "192.0.2.1", "--adb"] {
            assert!(replay(name).is_err(), "accepted {name:?}");
        }
    }
}
