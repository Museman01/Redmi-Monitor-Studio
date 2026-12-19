//! Offline HDR/SDR Local Dimming policy, ported from Python at
//! 46e01939865c12c9ce733152e87494bf2f5403b5 (redmi_monitor/gpro_hdr_policy.py).
//! GProCopilot v1.0.6 (6786a876f9ee5fbd31fbb037bb026ab93da6ca9d),
//! Copyright (c) 2026 silenceLee; MIT, see third_party/gprocopilot/LICENSE.
//! Intents are proposals, not observations or proof of application. No I/O.

use serde_json::{Map, Value};

pub const ENABLED_KEY: &str = "gpro.binding.hdrDimmingEnabled";
pub const HDR_LEVEL_KEY: &str = "gpro.binding.hdrDimmingHDRLevel";
pub const SDR_LEVEL_KEY: &str = "gpro.binding.hdrDimmingSDRLevel";

fn valid_level(level: i64, hdr: bool) -> bool {
    (i64::from(hdr)..=3).contains(&level)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DimmingMemory {
    pub enabled: bool,
    pub hdr_level: i64,
    pub sdr_level: i64,
}

impl Default for DimmingMemory {
    fn default() -> Self {
        Self { enabled: false, hdr_level: 3, sdr_level: 0 }
    }
}

impl DimmingMemory {
    /// Decode only the current binding keys. Booleans, floats and numeric
    /// strings are not accepted as levels; only literal true enables it.
    pub fn from_preferences(preferences: &Map<String, Value>) -> Self {
        let defaults = Self::default();
        let level = |key, hdr, default| {
            preferences.get(key).and_then(Value::as_i64)
                .filter(|&level| valid_level(level, hdr))
                .unwrap_or(default)
        };
        Self {
            enabled: preferences.get(ENABLED_KEY) == Some(&Value::Bool(true)),
            hdr_level: level(HDR_LEVEL_KEY, true, defaults.hdr_level),
            sdr_level: level(SDR_LEVEL_KEY, false, defaults.sdr_level),
        }
    }

    pub fn preferences(self) -> Map<String, Value> {
        [
            (ENABLED_KEY.into(), self.enabled.into()),
            (HDR_LEVEL_KEY.into(), self.hdr_level.into()),
            (SDR_LEVEL_KEY.into(), self.sdr_level.into()),
        ].into_iter().collect()
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct DimmingSnapshot {
    /// Caller-supplied Agent video.info signal domain; unknown is None.
    /// A picture preset is not evidence of signal domain.
    pub signal_is_hdr: Option<bool>,
    pub local_dimming: Option<i64>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct DimmingEligibility {
    pub connected: bool,
    pub preset_busy: bool,
    pub preset_exclusive: bool,
    pub vrr_transition: bool,
}

impl DimmingEligibility {
    pub fn automatic_allowed(self) -> bool {
        self.connected && !self.preset_busy && !self.preset_exclusive && !self.vrr_transition
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DimmingIntent {
    pub following_signal_hdr: bool,
    pub level: i64,
}

impl DimmingIntent {
    pub const JNI_KEY: &'static str = "g_video__vid_local_dimming";
    pub const JNI_UPDATE: u8 = 3;

    /// Pure description of ordered best-effort OSD mirrors, for a caller
    /// that independently confirmed JNI success. Does not perform a write.
    pub fn on_jni_success(self) -> [(&'static str, String); 2] {
        let value = self.level.to_string();
        [
            ("picture_local_dimming", value.clone()),
            ("tv_picture_video_local_dimming", value),
        ]
    }
}

pub fn decide(
    memory: DimmingMemory,
    gates: DimmingEligibility,
    snapshot: DimmingSnapshot,
    event_is_hdr: Option<bool>,
) -> Option<DimmingIntent> {
    let hdr = event_is_hdr?;
    if !memory.enabled || !gates.automatic_allowed() || snapshot.signal_is_hdr != Some(hdr) {
        return None;
    }
    let level = if hdr { memory.hdr_level } else { memory.sdr_level };
    if !valid_level(level, hdr) || snapshot.local_dimming == Some(level) {
        return None;
    }
    Some(DimmingIntent { following_signal_hdr: hdr, level })
}

/// An explicit edit updates only the selected bucket, even if no intent
/// can be proposed immediately. This does not alter the supplied snapshot.
pub fn edit_level(
    mut memory: DimmingMemory,
    gates: DimmingEligibility,
    snapshot: DimmingSnapshot,
    hdr: bool,
    level: i64,
) -> (DimmingMemory, Option<DimmingIntent>) {
    if !valid_level(level, hdr) {
        return (memory, None);
    }
    if hdr {
        memory.hdr_level = level;
    } else {
        memory.sdr_level = level;
    }
    (memory, decide(memory, gates, snapshot, Some(hdr)))
}

/// Recheck a proposal against the latest caller-supplied inputs. An explicit
/// session match is required; a true result does not prove application.
pub fn allow_at_commit(
    intent: DimmingIntent,
    gates: DimmingEligibility,
    snapshot: DimmingSnapshot,
    same_session: bool,
) -> bool {
    same_session
        && gates.automatic_allowed()
        && snapshot.signal_is_hdr == Some(intent.following_signal_hdr)
        && valid_level(intent.level, intent.following_signal_hdr)
        && snapshot.local_dimming != Some(intent.level)
}

/// Project a caller-confirmed manual change; never learn a remembered level
/// or change the signal domain. Manual levels are clamped, including in HDR.
pub fn manual_level(
    memory: DimmingMemory,
    mut snapshot: DimmingSnapshot,
    level: i64,
) -> (DimmingMemory, DimmingSnapshot) {
    snapshot.local_dimming = Some(level.clamp(0, 3));
    (memory, snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const MEMORY: DimmingMemory = DimmingMemory { enabled: true, hdr_level: 3, sdr_level: 0 };
    const CONNECTED: DimmingEligibility = DimmingEligibility {
        connected: true, preset_busy: false, preset_exclusive: false, vrr_transition: false,
    };

    fn snapshot(signal_is_hdr: Option<bool>, local_dimming: Option<i64>) -> DimmingSnapshot {
        DimmingSnapshot { signal_is_hdr, local_dimming }
    }

    #[test]
    fn exact_preference_keys_round_trip_and_legacy_does_not_enable() {
        let legacy = Map::from_iter([
            ("gpro.rules.hdrDimmingEnabled".into(), json!(true)),
            ("gpro.rules.freesyncEnabled".into(), json!(true)),
            (HDR_LEVEL_KEY.into(), json!(0)),
            (SDR_LEVEL_KEY.into(), json!(8)),
        ]);
        assert_eq!(DimmingMemory::from_preferences(&legacy), DimmingMemory::default());
        assert_eq!(DimmingMemory::from_preferences(&Map::new()), DimmingMemory::default());
        let current = Map::from_iter([
            ("gpro.binding.hdrDimmingEnabled".into(), json!(true)),
            ("gpro.binding.hdrDimmingHDRLevel".into(), json!(1)),
            ("gpro.binding.hdrDimmingSDRLevel".into(), json!(2)),
        ]);
        let memory = DimmingMemory::from_preferences(&current);
        assert_eq!(memory, DimmingMemory { enabled: true, hdr_level: 1, sdr_level: 2 });
        assert_eq!(memory.preferences(), current);
    }

    #[test]
    fn preferences_do_not_coerce_json_values() {
        for invalid in [json!(true), json!(false), json!(1.0), json!("1"), json!(null),
            json!(-1), json!(4), json!(i64::MIN), json!(u64::MAX), json!([1]), json!({"n":1})] {
            let prefs = Map::from_iter([
                (ENABLED_KEY.into(), json!(1)),
                (HDR_LEVEL_KEY.into(), invalid.clone()),
                (SDR_LEVEL_KEY.into(), invalid),
            ]);
            assert_eq!(DimmingMemory::from_preferences(&prefs), DimmingMemory::default());
        }
    }

    #[test]
    fn exact_hdr_sdr_option_ranges_and_mirror_order() {
        for hdr in [false, true] {
            for level in -1..=4 {
                let snap = snapshot(Some(hdr), Some((level+1) % 4));
                let (edited, intent) = edit_level(MEMORY, CONNECTED, snap, hdr, level);
                match (hdr, level) {
                    (true, 1..=3) | (false, 0..=3) => {
                        let intent = intent.unwrap();
                        assert_eq!(intent, DimmingIntent { following_signal_hdr: hdr, level });
                        assert_eq!(edited.hdr_level, if hdr { level } else { MEMORY.hdr_level });
                        assert_eq!(edited.sdr_level, if hdr { MEMORY.sdr_level } else { level });
                        assert_eq!(DimmingIntent::JNI_KEY, "g_video__vid_local_dimming");
                        assert_eq!(DimmingIntent::JNI_UPDATE, 3);
                        assert_eq!(intent.on_jni_success(), [
                            ("picture_local_dimming", level.to_string()),
                            ("tv_picture_video_local_dimming", level.to_string()),
                        ]);
                    }
                    _ => assert_eq!((edited, intent), (MEMORY, None)),
                }
            }
        }
    }

    #[test]
    fn decide_suppresses_unknown_stale_duplicate_disabled_and_invalid_target() {
        let real_hdr = snapshot(Some(true), Some(0));
        let bad_hdr = DimmingMemory { hdr_level: 0, ..MEMORY };
        let bad_sdr = DimmingMemory { sdr_level: 4, ..MEMORY };
        for (memory, snap, event) in [
            (MEMORY, snapshot(None, Some(0)), Some(true)),
            (MEMORY, real_hdr, Some(false)),
            (MEMORY, real_hdr, None),
            (MEMORY, snapshot(Some(true), Some(3)), Some(true)),
            (DimmingMemory::default(), real_hdr, Some(true)),
            (bad_hdr, real_hdr, Some(true)),
            (bad_sdr, snapshot(Some(false), None), Some(false)),
        ] {
            assert_eq!(decide(memory, CONNECTED, snap, event), None);
        }
        let unknown_level = snapshot(Some(true), None);
        let intent = decide(MEMORY, CONNECTED, unknown_level, Some(true)).unwrap();
        assert!(allow_at_commit(intent, CONNECTED, unknown_level, true));
        assert_eq!(unknown_level.local_dimming, None);
    }

    #[test]
    fn all_gates_and_commit_recheck() {
        let real_hdr = snapshot(Some(true), Some(0));
        let intent = decide(MEMORY, CONNECTED, real_hdr, Some(true)).unwrap();
        assert!(allow_at_commit(intent, CONNECTED, real_hdr, true));
        for gates in [
            DimmingEligibility::default(),
            DimmingEligibility { preset_busy: true, ..CONNECTED },
            DimmingEligibility { preset_exclusive: true, ..CONNECTED },
            DimmingEligibility { vrr_transition: true, ..CONNECTED },
        ] {
            assert_eq!(decide(MEMORY, gates, real_hdr, Some(true)), None);
            assert!(!allow_at_commit(intent, gates, real_hdr, true));
        }
        for snap in [snapshot(None, Some(0)), snapshot(Some(false), Some(0)),
            snapshot(Some(true), Some(3))] {
            assert!(!allow_at_commit(intent, CONNECTED, snap, true));
        }
        assert!(!allow_at_commit(intent, CONNECTED, real_hdr, false));
        let invalid_intent = DimmingIntent { level: 0, ..intent };
        assert!(!allow_at_commit(invalid_intent, CONNECTED, snapshot(Some(true), None), true));
    }

    #[test]
    fn inactive_and_disabled_edits_only_change_memory() {
        let real_hdr = snapshot(Some(true), Some(0));
        let (edited, intent) = edit_level(MEMORY, CONNECTED, real_hdr, false, 2);
        assert_eq!(intent, None);
        assert_eq!(edited, DimmingMemory { sdr_level: 2, ..MEMORY });
        assert_eq!(decide(edited, CONNECTED, snapshot(Some(false), Some(1)), Some(false))
            .unwrap().level, 2);

        let off = DimmingMemory::default();
        let (edited, intent) = edit_level(off, CONNECTED, real_hdr, true, 2);
        assert_eq!(intent, None);
        assert_eq!(edited, DimmingMemory { hdr_level: 2, ..off });
    }

    #[test]
    fn manual_projection_is_clamped_and_never_relearns_or_changes_signal() {
        let memory = DimmingMemory { sdr_level: 2, ..MEMORY };
        for hdr in [None, Some(false), Some(true)] {
            for (level, expected) in [(i64::MIN, 0), (0, 0), (1, 1), (3, 3), (i64::MAX, 3)] {
                assert_eq!(manual_level(memory, snapshot(hdr, None), level),
                    (memory, snapshot(hdr, Some(expected))));
            }
        }
    }
}
