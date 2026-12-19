"""Offline event/commit harness for upstream v1.0.6 brightness and HDR policies.

Templates use existing gpro_brightness_policy and gpro_hdr_policy (pins in
those modules). Unlike upstream low-latency acknowledgment, this fixture
runner requires independent typed readback before publishing an automated
result. No native events/polling/timers, monitor operations, disk, or network.
"""
from dataclasses import dataclass, replace
from enum import Enum
from typing import Callable, Literal

from . import gpro_brightness_policy as b
from . import gpro_hdr_policy as h

Feature = Literal["brightness", "dimming"]


@dataclass(frozen=True)
class Context:
    session: str
    input_source: str
    display_uuid: str
    signal_hdr: bool | None
    enabled: bool = True
    awake: bool = True
    preset_busy: bool = False
    preset_exclusive: bool = False
    vrr_transition: bool = False

    def brightness_inputs(self) -> b.SyncInputs:
        return b.SyncInputs(self.enabled, bool(self.session),
                           self.preset_busy or self.preset_exclusive or self.vrr_transition,
                           self.awake, self.signal_hdr is True)

    def dimming_gates(self) -> h.DimmingEligibility:
        return h.DimmingEligibility(bool(self.session) and self.awake, self.preset_busy,
                                   self.preset_exclusive, self.vrr_transition)


@dataclass(frozen=True)
class FixtureRequest:
    feature: Feature
    serial: int
    session: str
    input_source: str
    signal_hdr: bool
    target: int


@dataclass(frozen=True)
class FixtureOutcome:
    request: FixtureRequest
    acknowledged: bool
    independent_fixture: bool
    value: int | None


class EventResult(str, Enum):
    NO_CHANGE = "no_change"
    UNVERIFIED = "unverified"
    STALE = "stale"
    APPLIED = "applied_verified_offline"
    RETRYABLE = "retryable_without_dispatch"


class FixtureBrightnessRunner:
    def __init__(self, *, clock: Callable[[], float],
                 callback: Callable[[FixtureRequest], FixtureOutcome],
                 dimming: h.DimmingMemory | None = None):
        self._clock, self._callback = clock, callback
        self._serial = 0
        self._busy = False
        self.context: Context | None = None
        self.brightness = b.SyncMemory()
        self.observed_backlight: int | None = None
        self.dimming = dimming or h.DimmingMemory()
        self.display_dimming = h.DimmingSnapshot()
        self.curves: b.CurveStore = {}
        self._manual_dimming = False

    def set_context(self, context: Context | None) -> None:
        previous = self.context
        if context == previous:
            return
        self._serial += 1
        self.context = context
        if context is None or previous is None or (
                context.session, context.input_source, context.display_uuid, context.signal_hdr,
        ) != (previous.session, previous.input_source, previous.display_uuid, previous.signal_hdr):
            self.brightness = b.SyncMemory(generation=self.brightness.generation + 1)
            self.observed_backlight = None
            self.display_dimming = h.DimmingSnapshot(context.signal_hdr if context else None)
            self._manual_dimming = False

    def _usable(self) -> Context | None:
        ctx = self.context
        if (self._busy or ctx is None or not ctx.session or not ctx.input_source
                or not ctx.display_uuid or type(ctx.signal_hdr) is not bool):
            return None
        return ctx

    def _dispatch(self, ctx: Context, feature: Feature, target: int):
        self._serial += 1
        request = FixtureRequest(feature, self._serial, ctx.session, ctx.input_source,
                                 ctx.signal_hdr, target)
        self._busy = True
        try:
            try:
                result = self._callback(request)
            except Exception:
                result = None
        finally:
            self._busy = False
        if self._serial != request.serial or self.context != ctx:
            return EventResult.STALE, None
        if (not isinstance(result, FixtureOutcome) or result.request != request
                or result.acknowledged is not True or result.independent_fixture is not True
                or type(result.value) is not int):
            return EventResult.UNVERIFIED, None
        return EventResult.APPLIED, result.value

    def brightness_event(self, internal_brightness: float | None, *, attempt: int = 0) -> EventResult:
        ctx = self._usable()
        if ctx is None:
            return EventResult.NO_CHANGE
        bucket = "hdr" if ctx.signal_hdr else "sdr"
        old = self.brightness
        decision = b.tick_decision(old, ctx.brightness_inputs(), self._clock(), internal_brightness,
                                   self.curves.get(ctx.display_uuid, {}).get(bucket, ()))
        self.brightness = decision.memory
        if not decision.propose_write or decision.target is None:
            return EventResult.NO_CHANGE
        status, value = self._dispatch(ctx, "brightness", decision.target)
        if status is EventResult.STALE:
            return status
        if status is EventResult.UNVERIFIED:
            return status
        if value is None or not 1 <= value <= 100:
            return EventResult.UNVERIFIED
        next_memory, verdict = b.write_result(
            self.brightness, ctx.brightness_inputs(), self._clock(),
            generation=decision.memory.generation, target=decision.target, attempt=attempt,
            success=True, verification=value, verification_complete=True,
        )
        if verdict == "applied":
            # Store the actual observed backlight (source permits +/-1), not
            # the target. Keep the requested value in policy bookkeeping to
            # avoid proposing it again while the internal value is unchanged.
            self.brightness = next_memory
            self.observed_backlight = value
            return EventResult.APPLIED
        return EventResult.RETRYABLE if verdict == "retry" else EventResult.UNVERIFIED

    def dimming_event(self, signal_event: bool | None) -> EventResult:
        ctx = self._usable()
        if ctx is None or self._manual_dimming:
            return EventResult.NO_CHANGE
        intent = h.decide(self.dimming, ctx.dimming_gates(), self.display_dimming, event_is_hdr=signal_event)
        if intent is None or not h.allow_at_commit(intent, ctx.dimming_gates(), self.display_dimming):
            return EventResult.NO_CHANGE
        status, observed = self._dispatch(ctx, "dimming", intent.level)
        if status is EventResult.APPLIED:
            if observed != intent.level:
                return EventResult.UNVERIFIED
            self.display_dimming = replace(self.display_dimming, local_dimming=observed)
        return status

    def manual_observation(self, feature: Feature, value: int, *, independent_fixture: bool,
                           expected_context: Context, internal_brightness: float | None = None) -> bool:
        ctx = self.context
        if (independent_fixture is not True or ctx is None or ctx != expected_context
                or not ctx.session or not ctx.display_uuid or type(ctx.signal_hdr) is not bool
                or type(value) is not int):
            return False
        if feature == "brightness" and 1 <= value <= 100:
            self.observed_backlight = value
            self._serial += 1
            bucket = "hdr" if ctx.signal_hdr else "sdr"
            self.brightness, curve = b.record_calibration(
                self.brightness, ctx.brightness_inputs(), self._clock(), internal_brightness, value,
                self.curves.get(ctx.display_uuid, {}).get(bucket, ()),
            )
            if ctx.enabled:
                self.curves = b.set_curve(self.curves, ctx.display_uuid, bucket, curve)
            return True
        if feature == "dimming" and 0 <= value <= 3:
            self._serial += 1
            self.dimming, self.display_dimming = h.manual_level(self.dimming, self.display_dimming, value)
            # Manual changes never edit configured HDR/SDR levels. Avoid
            # reasserting the same signal's binding until context domain changes.
            self._manual_dimming = True
            return True
        return False
