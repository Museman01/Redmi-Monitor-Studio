//! Pure adapter for explicitly supplied, bound Windows display observations.
//! No Windows API, policy decision, event, or write is performed here.
use redmi_wire_core::{
    brightness_curve::BrightnessBucket,
    brightness_sync::SyncInputs,
    hdr_policy::DimmingSnapshot,
};
use serde_json::Value;

/// A caller-owned stamp for one target in one evidence capture. Capture IDs
/// must not be reused within an epoch. The caller must replace its current
/// stamp when the selection/availability changes or the capture is no longer
/// fresh, even if a Windows power-lifecycle epoch has not changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TargetStamp<'a> {
    pub id: &'a str,
    /// Exact private query_bound() monitorDevicePath; not a friendly name,
    /// public hdrControl binding token, or guessed monitor/Agent identity.
    pub interface: &'a str,
    pub epoch: u64,
    pub capture: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ColorMode {
    Sdr,
    Wcg,
    Hdr,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    InvalidSelection,
    StaleCapture,
    ForeignTarget,
    TargetUnavailable,
    InvalidTopology,
    MissingTarget,
    AmbiguousTarget,
    UnprovenBinding,
    UnknownMode,
    NoWcgPolicy,
    MonitorSignalUnproven,
    MonitorSignalMismatch,
}

pub(crate) struct WindowsObservation<'a> {
    /// Caller attests that it took this sample for the stamped capture.
    pub stamp: TargetStamp<'a>,
    /// Separate, same-capture evidence of target availability. An active
    /// QueryDisplayConfig path may survive disconnect; query_bound does not
    /// encode targetAvailable. Unknown is not a positive attestation.
    pub target_available: Option<bool>,
    pub bound_outputs: &'a Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CurrentColor<'a> {
    stamp: TargetStamp<'a>,
    mode: ColorMode,
}

fn valid_identity(value: &str, max: usize) -> bool {
    !value.trim().is_empty() && value.len() <= max && !value.chars().any(char::is_control)
}

fn require_current(current: TargetStamp<'_>, sample: TargetStamp<'_>) -> Result<(), Refusal> {
    if current.epoch != sample.epoch || current.capture != sample.capture {
        return Err(Refusal::StaleCapture);
    }
    if current.id != sample.id || current.interface != sample.interface {
        return Err(Refusal::ForeignTarget);
    }
    Ok(())
}

pub(crate) fn current_color<'a>(
    current: TargetStamp<'a>,
    observed: WindowsObservation<'_>,
) -> Result<CurrentColor<'a>, Refusal> {
    if !valid_identity(current.id, 64) || !valid_identity(current.interface, 2048) {
        return Err(Refusal::InvalidSelection);
    }
    require_current(current, observed.stamp)?;
    if observed.target_available != Some(true) {
        return Err(Refusal::TargetUnavailable);
    }

    let rows = observed.bound_outputs.as_array().ok_or(Refusal::InvalidTopology)?;
    let mut selected = rows.iter().filter(|row| row["id"].as_str() == Some(current.id));
    let row = selected.next().ok_or(Refusal::MissingTarget)?;
    if selected.next().is_some() {
        return Err(Refusal::AmbiguousTarget);
    }
    if row["binding"].as_str() != Some(current.interface) || row.get("nameError") != Some(&Value::Null) {
        return Err(Refusal::UnprovenBinding);
    }
    // One interface appearing under competing IDs is not a unique match.
    if rows.iter().filter(|row| row["binding"].as_str() == Some(current.interface)).count() != 1 {
        return Err(Refusal::AmbiguousTarget);
    }

    let color = &row["color"];
    let mode = match (color["api"].as_str(), color["mode"].as_str(), color.get("error")) {
        (Some("advanced_color_2"), Some("hdr"), Some(Value::Null)) => ColorMode::Hdr,
        (Some("advanced_color_2"), Some("wcg"), Some(Value::Null)) => ColorMode::Wcg,
        (Some("advanced_color_2"), Some("sdr"), Some(Value::Null)) => ColorMode::Sdr,
        (Some("legacy_advanced_color"), Some("sdr"), Some(Value::Null))
            if color["advancedColorEnabled"].as_bool() == Some(false) => ColorMode::Sdr,
        _ => ColorMode::Unknown,
    };
    Ok(CurrentColor { stamp: current, mode })
}

/// Caller must already have correlated the monitor and its input to the
/// stamped Windows interface and captured fresh Agent video.info evidence.
/// Windows mode alone cannot populate the core DimmingSnapshot signal.
pub(crate) struct MonitorSignal<'a> {
    pub stamp: TargetStamp<'a>,
    pub signal_is_hdr: Option<bool>,
    pub local_dimming: Option<i64>,
}

pub(crate) struct BrightnessGates {
    pub enabled: bool,
    pub connected: bool,
    pub preset_busy: bool,
    pub awake: bool,
}

impl CurrentColor<'_> {
    pub(crate) fn mode(self) -> ColorMode {
        self.mode
    }

    fn policy_hdr(self) -> Result<bool, Refusal> {
        match self.mode {
            ColorMode::Sdr => Ok(false),
            ColorMode::Hdr => Ok(true),
            ColorMode::Wcg => Err(Refusal::NoWcgPolicy),
            ColorMode::Unknown => Err(Refusal::UnknownMode),
        }
    }

    /// Produces inputs, never an input event or a monitor-dimming intent.
    pub(crate) fn dimming_input(
        self,
        current: TargetStamp<'_>,
        monitor: Option<MonitorSignal<'_>>,
    ) -> Result<DimmingSnapshot, Refusal> {
        require_current(current, self.stamp)?;
        let hdr = self.policy_hdr()?;
        let monitor = monitor.ok_or(Refusal::MonitorSignalUnproven)?;
        require_current(current, monitor.stamp)?;
        match monitor.signal_is_hdr {
            None => return Err(Refusal::MonitorSignalUnproven),
            Some(signal) if signal != hdr => return Err(Refusal::MonitorSignalMismatch),
            Some(_) => {}
        }
        if monitor.local_dimming.is_some_and(|level| !(0..=3).contains(&level)) {
            return Err(Refusal::MonitorSignalUnproven);
        }
        Ok(DimmingSnapshot {
            signal_is_hdr: monitor.signal_is_hdr,
            local_dimming: monitor.local_dimming,
        })
    }

    /// The existing policy only defines SDR and HDR curves; do not silently
    /// use an SDR curve for WCG/unknown. Explicit gates are not inferred.
    pub(crate) fn brightness_input(
        self,
        current: TargetStamp<'_>,
        gates: BrightnessGates,
    ) -> Result<(SyncInputs, BrightnessBucket), Refusal> {
        require_current(current, self.stamp)?;
        let hdr = self.policy_hdr()?;
        let bucket = if hdr { BrightnessBucket::Hdr } else { BrightnessBucket::Sdr };
        Ok((SyncInputs {
            enabled: gates.enabled,
            connected: gates.connected,
            preset_busy: gates.preset_busy,
            awake: gates.awake,
            hdr,
        }, bucket))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const TARGET: TargetStamp<'static> = TargetStamp { id: "a:1", interface: "path-a", epoch: 7, capture: 21 };
    const FOREIGN: TargetStamp<'static> = TargetStamp { interface: "path-b", ..TARGET };
    const GATES: BrightnessGates = BrightnessGates { enabled: false, connected: true, preset_busy: true, awake: false };

    fn row(mode: &str) -> Value {
        json!({"id":"a:1","binding":"path-a","name":"same name","nameError":null,
            "color":{"api":"advanced_color_2","mode":mode,"error":null}})
    }

    fn classify(row: Value) -> CurrentColor<'static> {
        current_color(TARGET, WindowsObservation {
            stamp: TARGET, target_available: Some(true), bound_outputs: &json!([row]),
        }).unwrap()
    }

    #[test]
    fn modern_color_separates_all_four_modes_and_uses_explicit_brightness_gates() {
        for (raw, mode, expected) in [
            ("sdr", ColorMode::Sdr, Ok((false, BrightnessBucket::Sdr))),
            ("hdr", ColorMode::Hdr, Ok((true, BrightnessBucket::Hdr))),
            ("wcg", ColorMode::Wcg, Err(Refusal::NoWcgPolicy)),
            ("unknown", ColorMode::Unknown, Err(Refusal::UnknownMode)),
            ("future", ColorMode::Unknown, Err(Refusal::UnknownMode)),
        ] {
            let color = classify(row(raw));
            assert_eq!(color.mode(), mode);
            assert_eq!(color.brightness_input(TARGET, GATES).map(|(inputs, bucket)| {
                assert!(!inputs.enabled && inputs.connected && inputs.preset_busy && !inputs.awake);
                (inputs.hdr, bucket)
            }), expected);
            if let Err(reason) = expected {
                assert_eq!(color.dimming_input(TARGET, None), Err(reason));
            }
        }
    }

    #[test]
    fn legacy_and_ambiguous_color_signals_are_not_promoted() {
        for (api, raw, active, error, expected) in [
            ("legacy_advanced_color", "sdr", json!(false), Value::Null, ColorMode::Sdr),
            ("legacy_advanced_color", "sdr", json!(true), Value::Null, ColorMode::Unknown),
            ("legacy_advanced_color", "hdr", json!(true), Value::Null, ColorMode::Unknown),
            ("legacy_advanced_color", "sdr", json!("false"), Value::Null, ColorMode::Unknown),
            ("unavailable", "hdr", Value::Null, json!("failed"), ColorMode::Unknown),
            ("advanced_color_2", "hdr", Value::Null, json!("failed"), ColorMode::Unknown),
            ("future_api", "hdr", Value::Null, Value::Null, ColorMode::Unknown),
        ] {
            let mut value = row(raw);
            value["color"] = json!({"mode":raw,"api":api,"advancedColorEnabled":active,
                "error":error,"bitsPerChannel":12,"hdrSupported":true,"hdrControl":{"enabled":true}});
            assert_eq!(classify(value).mode(), expected);
        }
    }

    #[test]
    fn refuses_unbound_public_and_status_only_shapes_and_reused_targets() {
        let mut public = row("hdr");
        public.as_object_mut().unwrap().remove("binding");
        public["color"]["hdrControl"] = json!({"binding":"path-a","enabled":true});
        let mut foreign = row("sdr");
        foreign["binding"] = json!("path-b");
        let mut ambiguous = row("sdr");
        ambiguous["id"] = json!("b:1");
        for (value, expected) in [
            (json!({"id":"a:1","mode":"hdr","active":true}), Refusal::InvalidTopology),
            (json!([{"id":"wrong","name":"same name"}]), Refusal::MissingTarget),
            (json!([public]), Refusal::UnprovenBinding),
            (json!([foreign.clone()]), Refusal::UnprovenBinding),
            (json!([foreign, row("hdr")]), Refusal::AmbiguousTarget),
            (json!([ambiguous, row("hdr")]), Refusal::AmbiguousTarget),
        ] {
            let observed = WindowsObservation { stamp: TARGET, target_available: Some(true), bound_outputs: &value };
            assert_eq!(current_color(TARGET, observed), Err(expected));
        }
    }

    #[test]
    fn fresh_capture_current_identity_and_availability_are_required() {
        let evidence = json!([row("hdr")]);
        for (stamp, available, reason) in [
            (TargetStamp { epoch: 6, ..TARGET }, Some(true), Refusal::StaleCapture),
            (TargetStamp { capture: 20, ..TARGET }, Some(true), Refusal::StaleCapture),
            (FOREIGN, Some(true), Refusal::ForeignTarget),
            (TARGET, None, Refusal::TargetUnavailable),
            (TARGET, Some(false), Refusal::TargetUnavailable),
        ] {
            let observed = WindowsObservation { stamp, target_available: available, bound_outputs: &evidence };
            assert_eq!(current_color(TARGET, observed), Err(reason));
        }
        let color = classify(row("hdr"));
        assert_eq!(color.brightness_input(TargetStamp { capture: 22, ..TARGET }, GATES), Err(Refusal::StaleCapture));
        assert_eq!(color.dimming_input(FOREIGN, None), Err(Refusal::ForeignTarget));
    }

    #[test]
    fn passthrough_to_dimming_needs_independent_matching_monitor_signal() {
        let color = classify(row("hdr"));
        assert_eq!(color.dimming_input(TARGET, None), Err(Refusal::MonitorSignalUnproven));
        for (stamp, signal, dimming, expected) in [
            (TARGET, None, Some(1), Err(Refusal::MonitorSignalUnproven)),
            (TARGET, Some(false), Some(1), Err(Refusal::MonitorSignalMismatch)),
            (TARGET, Some(true), Some(4), Err(Refusal::MonitorSignalUnproven)),
            (FOREIGN, Some(true), Some(2), Err(Refusal::ForeignTarget)),
            (TargetStamp { capture: 20, ..TARGET }, Some(true), Some(2), Err(Refusal::StaleCapture)),
            (TARGET, Some(true), Some(2), Ok(DimmingSnapshot { signal_is_hdr: Some(true), local_dimming: Some(2) })),
        ] {
            let evidence = MonitorSignal { stamp, signal_is_hdr: signal, local_dimming: dimming };
            assert_eq!(color.dimming_input(TARGET, Some(evidence)), expected);
        }
        let sdr = classify(row("sdr"));
        let evidence = MonitorSignal { stamp: TARGET, signal_is_hdr: Some(false), local_dimming: None };
        assert_eq!(sdr.dimming_input(TARGET, Some(evidence)), Ok(DimmingSnapshot {
            signal_is_hdr: Some(false), local_dimming: None,
        }));
    }

    #[test]
    fn accepted_inputs_feed_actual_core_policies_without_dispatch() {
        use redmi_wire_core::{
            brightness_curve::Curve,
            brightness_sync::{self, SyncMemory},
            hdr_policy::{self, DimmingEligibility, DimmingMemory},
        };
        let mode = classify(row("hdr"));
        let gates = BrightnessGates {
            enabled: true, connected: true, preset_busy: false, awake: true,
        };
        let (brightness, bucket) = mode.brightness_input(TARGET, gates).unwrap();
        let decision = brightness_sync::tick_decision(
            SyncMemory::default(), brightness, 1.0, Some(0.5), &Curve::default(),
        ).unwrap();
        assert_eq!(decision.bucket, bucket);
        assert_eq!(decision.target, Some(55));

        let monitor = MonitorSignal { stamp: TARGET, signal_is_hdr: Some(true), local_dimming: Some(2) };
        let snapshot = mode.dimming_input(TARGET, Some(monitor)).unwrap();
        let memory = DimmingMemory { enabled: true, ..DimmingMemory::default() };
        let eligibility = DimmingEligibility { connected: true, ..DimmingEligibility::default() };
        let intent = hdr_policy::decide(memory, eligibility, snapshot, Some(true)).unwrap();
        assert!(intent.following_signal_hdr);
        assert_eq!(intent.level, 3);
    }
}
