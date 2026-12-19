"""Offline brightness state and value transforms from GProCopilot v1.0.6.

Upstream 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d:
Sync/BrightnessCurve.swift, Sync/BrightnessSyncPolicy.swift,
Sync/BrightnessSyncController.swift and Core/Coordinators/BrightnessSyncCoordinator.swift.
Copyright (c) 2026 silenceLee. MIT; see third_party/gprocopilot/LICENSE.
No device, files, observers, clock, timers, scheduling, or dispatch.
"""
from dataclasses import dataclass, replace
from math import floor, isfinite
from typing import Literal
import json

from .gpro_brightness import (
    BrightnessBucket, _ANCHORS, _evaluate_spline, default_backlight_percent,
    normalize_brightness,
)


@dataclass(frozen=True)
class CurvePoint:
    brightness: float
    backlight: int


Curve = tuple[CurvePoint, ...]
CurveStore = dict[str, dict[str, Curve]]
SyncState = Literal["disabled", "disconnected", "presetBusy", "displayOff", "manual", "active"]


def add_sample(curve: Curve, brightness: float, backlight: int) -> Curve:
    """New sample replaces neighbors and bounds earlier/later samples."""
    x = normalize_brightness(brightness)
    y = min(100, max(1, backlight))
    retained = [CurvePoint(p.brightness, min(p.backlight, y) if p.brightness < x
                          else max(p.backlight, y))
                for p in curve if abs(p.brightness - x) >= 0.03]
    return tuple(sorted((*retained, CurvePoint(x, y)), key=lambda p: p.brightness))


def calibrated_backlight(curve: Curve, brightness: float, bucket: BrightnessBucket) -> int:
    if not curve:
        return default_backlight_percent(brightness, bucket)
    if bucket not in _ANCHORS:
        raise ValueError("unknown brightness bucket")
    x = normalize_brightness(brightness)
    samples = tuple((p.brightness, p.backlight) for p in curve)
    points = list(samples)
    for anchor_x, anchor_y in _ANCHORS[bucket]:
        if any(abs(sample_x - anchor_x) < 0.06 for sample_x, _ in samples):
            continue
        left = next((y for a, y in reversed(samples) if a < anchor_x), 1)
        right = next((y for a, y in samples if a > anchor_x), 100)
        points.append((anchor_x, min(max(anchor_y, left), right)))
    value = min(max(_evaluate_spline(x, tuple(sorted(points))), 1), 100)
    whole = floor(value)
    return whole + (value - whole >= 0.5)


def set_curve(store: CurveStore, uuid: str, bucket: BrightnessBucket, curve: Curve) -> CurveStore:
    if bucket not in _ANCHORS:
        raise ValueError("unknown brightness bucket")
    return {**store, uuid: {**store.get(uuid, {}), bucket: curve}}


def clear_display_curves(store: CurveStore, uuid: str) -> CurveStore:
    return {display: curves for display, curves in store.items() if display != uuid}


def encode_store(store: CurveStore) -> str:
    """Swift Codable field names; outputs a string, not a file or preference."""
    return json.dumps({"displays": {uuid: {
        bucket: [{"internalBrightness": p.brightness, "backlight": p.backlight} for p in curve]
        for bucket, curve in curves.items()}
        for uuid, curves in store.items()}}, allow_nan=False, separators=(",", ":"))


def decode_store(value: str) -> CurveStore:
    """Corrupt values fall back to empty; reject noncanonical unsafe anchor ordering."""
    try:
        displays = json.loads(value)["displays"]
        store: CurveStore = {}
        for uuid, curves in displays.items():
            store[uuid] = {}
            for bucket, nodes in curves.items():
                points: list[CurvePoint] = []
                for node in nodes:
                    x, y = node["internalBrightness"], node["backlight"]
                    if (type(x) not in (int, float) or not isfinite(x) or not 0 <= x <= 1
                            or type(y) is not int or not 1 <= y <= 100
                            or points and (x <= points[-1].brightness or y < points[-1].backlight)):
                        return {}
                    points.append(CurvePoint(x, y))
                if not isinstance(nodes, list):
                    return {}
                store[uuid][bucket] = tuple(points)
        return store
    except (KeyError, TypeError, ValueError, AttributeError, OverflowError):
        return {}


@dataclass(frozen=True)
class SyncInputs:
    enabled: bool = True
    connected: bool = True
    preset_busy: bool = False
    awake: bool = True
    hdr: bool = False


@dataclass(frozen=True)
class SyncMemory:
    state: SyncState = "disabled"
    last_internal: float | None = None
    last_applied: int | None = None
    last_write_at: float | None = None
    manual_until: float | None = None
    manual_start: float | None = None
    dim_check: tuple[float, float] | None = None
    generation: int = 0


@dataclass(frozen=True)
class TickDecision:
    memory: SyncMemory
    bucket: BrightnessBucket
    target: int | None = None
    propose_write: bool = False


def next_state(inputs: SyncInputs, now: float, manual_until: float | None) -> SyncState:
    if not inputs.enabled:
        return "disabled"
    if not inputs.connected:
        return "disconnected"
    if inputs.preset_busy:
        return "presetBusy"
    if not inputs.awake:
        return "displayOff"
    if manual_until is not None and manual_until > now:
        return "manual"
    return "active"


def should_handle_brightness_key(sync_enabled: bool, focus_allowed: bool) -> bool:
    return not sync_enabled and focus_allowed


def tick_decision(memory: SyncMemory, inputs: SyncInputs, now: float,
                  brightness: float | None, active_curve: Curve = ()) -> TickDecision:
    """Compute a candidate, never dispatch it. Time and active curve are injected."""
    if brightness is not None:
        brightness = normalize_brightness(brightness)
    previous_state = memory.state
    bucket: BrightnessBucket = "hdr" if inputs.hdr else "sdr"
    if (previous_state == "manual" and memory.manual_start is not None and brightness is not None
            and abs(brightness - memory.manual_start) > 0.01):
        memory = replace(memory, manual_until=None, manual_start=None)
    state = next_state(inputs, now, memory.manual_until)
    memory = replace(memory, state=state)
    if state != "active":
        if state == "disabled":
            memory = replace(memory, dim_check=None)
        return TickDecision(memory, bucket)

    if previous_state in ("displayOff", "disconnected"):
        memory = replace(memory, last_internal=None, last_applied=None, dim_check=None)
    if brightness is None:
        return TickDecision(memory, bucket)

    previous = memory.last_internal
    if previous is None or abs(brightness - previous) >= 0.001:
        memory = replace(memory, last_internal=brightness)
    if memory.dim_check is not None:
        checked, since = memory.dim_check
        if abs(brightness - checked) > 0.01:
            return TickDecision(replace(memory, dim_check=(brightness, now)), bucket)
        if now - since < 1.0:
            return TickDecision(memory, bucket)
        memory = replace(memory, dim_check=None)
    elif previous is not None and brightness - previous < -0.5:
        return TickDecision(replace(memory, dim_check=(brightness, now)), bucket)

    target = calibrated_backlight(active_curve, brightness, bucket)
    changed = previous is None or abs(brightness - previous) >= 0.005
    changed |= memory.last_applied is None or target != memory.last_applied
    return TickDecision(memory, bucket, target, changed)


def record_calibration(memory: SyncMemory, inputs: SyncInputs, now: float,
                       brightness: float | None, backlight: int, curve: Curve) -> tuple[SyncMemory, Curve]:
    """Manual movement learns the active bucket without pausing follow."""
    if not inputs.enabled:
        return memory, curve
    current = brightness if brightness is not None else memory.last_internal
    x = normalize_brightness(current if current is not None else 0.5)
    y = min(100, max(1, backlight))
    published = x if memory.last_internal is None or abs(x - memory.last_internal) >= 0.001 else memory.last_internal
    return replace(memory, manual_until=None, manual_start=None, generation=memory.generation + 1,
                   last_internal=published, last_applied=y, last_write_at=now,
                   state="active" if memory.state == "manual" else memory.state), add_sample(curve, x, y)


def reset_active_curve(memory: SyncMemory, store: CurveStore, uuid: str,
                       bucket: BrightnessBucket) -> tuple[SyncMemory, CurveStore]:
    return replace(memory, manual_until=None, manual_start=None, last_applied=None,
                   state="active" if memory.state == "manual" else memory.state), set_curve(store, uuid, bucket, ())


def accepts_remote_calibration(memory: SyncMemory, inputs: SyncInputs, now: float,
                               value: int, *, source: str, in_flight: bool,
                               pending: bool) -> bool:
    return (source in ("device", "poll") and memory.state == "active"
            and next_state(inputs, now, memory.manual_until) == "active"
            and not in_flight and not pending and memory.last_applied is not None
            and (memory.last_write_at is None or now - memory.last_write_at >= 2.0)
            and abs(value - memory.last_applied) > 1)


def write_result(memory: SyncMemory, inputs: SyncInputs, now: float, *, generation: int,
                 target: int, attempt: int, success: bool, low_latency: bool = False,
                 verification: int | None = None,
                 verification_complete: bool = False
                 ) -> tuple[SyncMemory, Literal["ignored", "verify", "applied", "retry", "failed"]]:
    """Classify an ack/readback, with no scheduled retry or actual dispatch."""
    if (generation != memory.generation or memory.state != "active"
            or next_state(inputs, now, memory.manual_until) != "active"):
        return memory, "ignored"
    if success and not (low_latency or verification_complete):
        return memory, "verify"
    if success and (low_latency or verification is not None and abs(verification - target) <= 1):
        return replace(memory, last_applied=target, last_write_at=now), "applied"
    if attempt == 0:
        return memory, "retry"
    return replace(memory, last_applied=None), "failed"
