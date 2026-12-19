//! Offline sync state and tick policy from Python 46e01939865c12c9ce733152e87494bf2f5403b5.
//! GProCopilot v1.0.6 (6786a876f9ee5fbd31fbb037bb026ab93da6ca9d),
//! Copyright (c) 2026 silenceLee; MIT, see third_party/gprocopilot/LICENSE.
//! This module computes candidates: it does not read a clock or dispatch writes.

use crate::brightness_curve::{calibrated_backlight, normalize_brightness, BrightnessBucket, Curve, CurveError};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SyncState {
    #[default]
    Disabled,
    Disconnected,
    PresetBusy,
    DisplayOff,
    Manual,
    Active,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncInputs {
    pub enabled: bool,
    pub connected: bool,
    pub preset_busy: bool,
    pub awake: bool,
    pub hdr: bool,
}

impl Default for SyncInputs {
    fn default() -> Self {
        Self {
            enabled: true,
            connected: true,
            preset_busy: false,
            awake: true,
            hdr: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DimCheck {
    pub brightness: f64,
    /// Injected timestamp in seconds, on the same timeline as `now`.
    pub since: f64,
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct SyncMemory {
    pub state: SyncState,
    pub last_internal: Option<f64>,
    pub last_applied: Option<u8>,
    pub last_write_at: Option<f64>,
    pub manual_until: Option<f64>,
    pub manual_start: Option<f64>,
    pub dim_check: Option<DimCheck>,
    pub generation: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TickDecision {
    pub memory: SyncMemory,
    pub bucket: BrightnessBucket,
    pub target: Option<u8>,
    pub propose_write: bool,
}

/// All supplied timestamps should be finite seconds on one monotonic timeline.
pub fn next_state(inputs: SyncInputs, now: f64, manual_until: Option<f64>) -> SyncState {
    if !inputs.enabled {
        SyncState::Disabled
    } else if !inputs.connected {
        SyncState::Disconnected
    } else if inputs.preset_busy {
        SyncState::PresetBusy
    } else if !inputs.awake {
        SyncState::DisplayOff
    } else if manual_until.is_some_and(|until| until > now) {
        SyncState::Manual
    } else {
        SyncState::Active
    }
}

pub const fn should_handle_brightness_key(sync_enabled: bool, focus_allowed: bool) -> bool {
    !sync_enabled && focus_allowed
}

/// Computes a proposal using the caller-selected curve for the input HDR/SDR bucket.
/// Use an empty curve for the corresponding default. Invalid brightness or curve
/// interpolation returns an error without a proposal or a replacement memory.
pub fn tick_decision(
    mut memory: SyncMemory,
    inputs: SyncInputs,
    now: f64,
    brightness: Option<f64>,
    active_curve: &Curve,
) -> Result<TickDecision, CurveError> {
    let brightness = brightness.map(normalize_brightness).transpose()?;
    let previous_state = memory.state;
    let bucket = if inputs.hdr { BrightnessBucket::Hdr } else { BrightnessBucket::Sdr };
    let held = |memory| Ok(TickDecision { memory, bucket, target: None, propose_write: false });

    if previous_state == SyncState::Manual {
        if let (Some(start), Some(brightness)) = (memory.manual_start, brightness) {
            if (brightness - start).abs() > 0.01 {
                memory.manual_until = None;
                memory.manual_start = None;
            }
        }
    }

    memory.state = next_state(inputs, now, memory.manual_until);
    if memory.state != SyncState::Active {
        if memory.state == SyncState::Disabled {
            memory.dim_check = None;
        }
        return held(memory);
    }

    if matches!(previous_state, SyncState::DisplayOff | SyncState::Disconnected) {
        memory.last_internal = None;
        memory.last_applied = None;
        memory.dim_check = None;
    }
    let Some(brightness) = brightness else {
        return held(memory);
    };

    let previous = memory.last_internal;
    if previous.is_none_or(|value| (brightness - value).abs() >= 0.001) {
        memory.last_internal = Some(brightness);
    }

    if let Some(check) = memory.dim_check {
        if (brightness - check.brightness).abs() > 0.01 {
            memory.dim_check = Some(DimCheck { brightness, since: now });
            return held(memory);
        }
        if now - check.since < 1.0 {
            return held(memory);
        }
        memory.dim_check = None;
    } else if previous.is_some_and(|value| brightness - value < -0.5) {
        memory.dim_check = Some(DimCheck { brightness, since: now });
        return held(memory);
    }

    let target = calibrated_backlight(active_curve, brightness, bucket)?;
    let propose_write = previous.is_none_or(|value| (brightness - value).abs() >= 0.005)
        || memory.last_applied != Some(target);
    Ok(TickDecision { memory, bucket, target: Some(target), propose_write })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tick(memory: SyncMemory, inputs: SyncInputs, now: f64, brightness: Option<f64>) -> TickDecision {
        tick_decision(memory, inputs, now, brightness, &Curve::default()).unwrap()
    }

    #[test]
    fn precedence_expiry_and_key_gate() {
        use SyncState::*;
        for flags in 0..16 {
            let inputs = SyncInputs {
                enabled: flags & 1 != 0,
                connected: flags & 2 != 0,
                preset_busy: flags & 4 != 0,
                awake: flags & 8 != 0,
                hdr: false,
            };
            let expected = match flags {
                _ if flags & 1 == 0 => Disabled,
                _ if flags & 2 == 0 => Disconnected,
                _ if flags & 4 != 0 => PresetBusy,
                _ if flags & 8 == 0 => DisplayOff,
                _ => Manual,
            };
            assert_eq!(next_state(inputs, 9.99, Some(10.0)), expected);
            assert_eq!(next_state(inputs, 10.0, Some(10.0)), if expected == Manual { Active } else { expected });
            assert_eq!(next_state(inputs, 11.0, None), if expected == Manual { Active } else { expected });
        }
        assert!(!should_handle_brightness_key(true, true));
        assert!(!should_handle_brightness_key(true, false));
        assert!(!should_handle_brightness_key(false, false));
        assert!(should_handle_brightness_key(false, true));
    }

    #[test]
    fn dim_hold_restarts_on_movement_and_settles_at_one_second() {
        let inputs = SyncInputs::default();
        let start = SyncMemory { state: SyncState::Active, last_internal: Some(0.9), last_applied: Some(90), ..Default::default() };
        let pending = tick(start, inputs, 10.0, Some(0.2));
        assert_eq!(pending.target, None);
        assert_eq!(pending.memory.dim_check, Some(DimCheck { brightness: 0.2, since: 10.0 }));
        assert_eq!(pending.memory.last_internal, Some(0.2));
        assert!(!tick(pending.memory, inputs, 10.5, Some(0.2)).propose_write);
        let moved = tick(pending.memory, inputs, 10.75, Some(0.25));
        assert_eq!(moved.memory.dim_check, Some(DimCheck { brightness: 0.25, since: 10.75 }));
        assert!(!tick(moved.memory, inputs, 11.5, Some(0.25)).propose_write);
        let settled = tick(moved.memory, inputs, 11.75, Some(0.25));
        assert_eq!(settled.target, Some(18));
        assert!(settled.propose_write);
        assert_eq!(settled.memory.dim_check, None);
        assert_eq!(settled.memory.last_applied, Some(90));
    }

    #[test]
    fn strict_drop_and_movement_thresholds() {
        let inputs = SyncInputs::default();
        let memory = SyncMemory { state: SyncState::Active, last_internal: Some(0.5), ..Default::default() };
        assert_eq!(tick(memory, inputs, 1.0, Some(0.0)).target, Some(5));
        let check = SyncMemory { last_internal: Some(0.0), dim_check: Some(DimCheck { brightness: 0.0, since: 1.0 }), ..memory };
        assert!(tick(check, inputs, 2.0, Some(0.01)).target.is_some());
        assert_eq!(tick(check, inputs, 2.0, Some(f64::from_bits(0.01_f64.to_bits() + 1))).target, None);
    }

    #[test]
    fn blocked_states_and_resume_clear_only_reference_fields() {
        let original = SyncMemory {
            state: SyncState::Active,
            last_internal: Some(0.5),
            last_applied: Some(55),
            last_write_at: Some(9.5),
            dim_check: Some(DimCheck { brightness: 0.5, since: 10.0 }),
            generation: 6,
            ..Default::default()
        };
        let default = SyncInputs::default();
        let asleep = tick(original, SyncInputs { awake: false, ..default }, 12.0, Some(0.0));
        assert_eq!(asleep.memory.state, SyncState::DisplayOff);
        assert_eq!(asleep.target, None);
        assert_eq!(asleep.memory.dim_check, original.dim_check);
        let busy = tick(original, SyncInputs { preset_busy: true, ..default }, 12.0, None);
        assert_eq!(busy.memory.dim_check, original.dim_check);
        let disabled = tick(original, SyncInputs { enabled: false, ..default }, 12.0, None);
        assert_eq!(disabled.memory.dim_check, None);
        assert_eq!(disabled.memory.last_applied, original.last_applied);
        let hdr = SyncInputs { hdr: true, ..default };
        for state in [SyncState::DisplayOff, SyncState::Disconnected] {
            let stale = SyncMemory { state, ..asleep.memory };
            let recovered = tick(stale, hdr, 13.0, Some(0.5));
            assert_eq!((recovered.bucket, recovered.target), (BrightnessBucket::Hdr, Some(55)));
            assert!(recovered.propose_write);
            assert_eq!(recovered.memory.dim_check, None);
            assert_eq!(recovered.memory.last_applied, None);
            assert_eq!(recovered.memory.last_write_at, original.last_write_at);
            assert_eq!(recovered.memory.generation, original.generation);
            let missing = tick(stale, default, 13.0, None);
            assert_eq!((missing.memory.state, missing.memory.last_internal, missing.memory.last_applied, missing.memory.dim_check), (SyncState::Active, None, None, None));
        }
    }

    #[test]
    fn manual_release_noise_and_missing_samples() {
        let memory = SyncMemory {
            state: SyncState::Manual,
            manual_until: Some(100.0),
            manual_start: Some(0.5),
            last_internal: Some(0.5),
            last_applied: Some(42),
            ..Default::default()
        };
        let inputs = SyncInputs::default();
        assert_eq!(tick(memory, inputs, 1.0, None).memory, memory);
        assert!(!tick(memory, inputs, 1.0, Some(0.501)).propose_write);
        let resumed = tick(memory, inputs, 1.0, Some(0.52));
        assert_eq!(resumed.memory.state, SyncState::Active);
        assert_eq!((resumed.memory.manual_until, resumed.memory.manual_start), (None, None));
        assert!(resumed.propose_write);
        let expired = tick(memory, inputs, 100.0, None);
        assert_eq!(expired.memory.state, SyncState::Active);
        assert_eq!(expired.memory.manual_until, Some(100.0));
        let stable = tick(expired.memory, inputs, 101.0, Some(0.5001));
        assert_eq!(stable.memory.last_internal, Some(0.5));
        assert_eq!(stable.target, Some(42));
        assert!(!stable.propose_write);
        let disabled = tick(memory, SyncInputs { enabled: false, ..inputs }, 1.0, Some(0.52));
        assert_eq!(disabled.memory.manual_until, None);
        assert_eq!(disabled.memory.state, SyncState::Disabled);
    }

    #[test]
    fn publication_and_proposal_have_independent_thresholds() {
        let inputs = SyncInputs::default();
        let memory = SyncMemory { state: SyncState::Active, last_internal: Some(0.0), last_applied: Some(5), ..Default::default() };
        assert_eq!(tick(memory, inputs, 1.0, Some(f64::from_bits(0.001_f64.to_bits() - 1))).memory.last_internal, Some(0.0));
        assert_eq!(tick(memory, inputs, 1.0, Some(0.001)).memory.last_internal, Some(0.001));
        assert!(!tick(memory, inputs, 1.0, Some(f64::from_bits(0.005_f64.to_bits() - 1))).propose_write);
        assert!(tick(memory, inputs, 1.0, Some(0.005)).propose_write);
        assert!(tick(SyncMemory { last_applied: Some(6), ..memory }, inputs, 1.0, Some(0.0)).propose_write);
        assert!(tick(SyncMemory { last_internal: None, ..memory }, inputs, 1.0, Some(0.0)).propose_write);
    }

    #[test]
    fn integrates_calibration_clamping_and_non_finite_validation() {
        let inputs = SyncInputs { hdr: true, ..Default::default() };
        let memory = SyncMemory::default();
        let curve = crate::brightness_curve::add_sample(&Curve::default(), 0.6, 22).unwrap();
        let calibrated = tick_decision(memory, inputs, 1.0, Some(0.6), &curve).unwrap();
        assert_eq!((calibrated.bucket, calibrated.target), (BrightnessBucket::Hdr, Some(22)));
        assert_ne!(tick(memory, SyncInputs::default(), 1.0, Some(0.6)).target, Some(22));
        assert_eq!(tick(memory, inputs, 1.0, Some(-50.0)).target, Some(10));
        assert_eq!(tick(memory, inputs, 1.0, Some(50.0)).target, Some(100));
        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(tick_decision(memory, SyncInputs { enabled: false, ..inputs }, 1.0, Some(invalid), &curve), Err(CurveError::NonFiniteInput));
        }
    }
}
