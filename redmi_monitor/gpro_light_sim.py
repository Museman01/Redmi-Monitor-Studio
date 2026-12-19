"""Offline ambient-light evidence gates; no command dispatch or device reads.

Source GProCopilot v1.0.6 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d:
ControlPipeline.swift 55888a95c8f63134b617fd09e787ced4d5acc020;
MonitorSession.swift e3b45ef07e90a9149480e8f4ee8452cd27244a10;
MonitorCodec.swift 5fbfc5b3f75629924bbe811badb22fec49315f76.
Upstream sends light.set, considers completion successful, mirrors individual
settings best-effort, and decodes those settings later. That mirror can echo
the write; it is not independent physical verification. This harness imposes
an additional independent typed observation check for simulated runs only.
"""
from dataclasses import dataclass, replace
from enum import Enum
from typing import Mapping

from .gpro_lighting_plan import (
    ConfirmedLighting, LightPlan, LightingGate, PROTOCOL_MODES,
    plan_light, resolve_light,
)


class ReadbackSource(str, Enum):
    INDEPENDENT_FIXTURE = "independent_fixture"
    SETTINGS_MIRROR = "settings_mirror"


class Evidence(str, Enum):
    PENDING = "pending"
    ACKNOWLEDGED_ONLY = "acknowledged_only"
    REJECTED = "rejected"
    STALE = "stale"
    UNAVAILABLE = "unavailable"
    MISMATCH = "mismatch"
    VERIFIED_OFFLINE = "verified_offline"


@dataclass(frozen=True)
class RequestKey:
    session: str
    revision: int


@dataclass(frozen=True)
class LightAck:
    key: RequestKey
    successful: bool


@dataclass(frozen=True)
class LightReadback:
    key: RequestKey
    source: ReadbackSource
    mode: int | None
    illumination: int | None
    color_temp: int | None
    color_value: int | None


@dataclass(frozen=True)
class LightTrial:
    key: RequestKey
    plan: LightPlan
    baseline: ConfirmedLighting
    evidence: Evidence = Evidence.PENDING
    acknowledged: ConfirmedLighting | None = None
    mirror_proposal: tuple[str, str] | None = None
    independently_confirmed: ConfirmedLighting | None = None


def begin_trial(key: RequestKey, gate: LightingGate, baseline: ConfirmedLighting,
                current_mode: int | None, field: str, value: int) -> LightTrial | None:
    if field not in ("mode", "illumination", "color_temp", "color_value"):
        raise ValueError("unsupported light control")
    plan = plan_light(gate, baseline, current_mode, field, value)
    return LightTrial(key, plan, baseline) if plan is not None else None


def accept_ack(trial: LightTrial, ack: LightAck, *, current: RequestKey) -> LightTrial:
    if trial.key != current or trial.key != ack.key:
        return replace(trial, evidence=Evidence.STALE, mirror_proposal=None, independently_confirmed=None)
    if trial.evidence is not Evidence.PENDING:
        return trial
    if ack.successful is not True:
        return replace(trial, evidence=Evidence.REJECTED)
    outcome = resolve_light(trial.baseline, trial.plan, hardware_success=True, same_session=True)
    return replace(trial, evidence=Evidence.ACKNOWLEDGED_ONLY, acknowledged=outcome.confirmed,
                   mirror_proposal=outcome.mirror_after_hardware)


def _expected(plan: LightPlan) -> dict[str, int]:
    mode = PROTOCOL_MODES.index(plan.mode)
    target = {"mode": mode}
    if mode in (0, 2):
        target["illumination"] = plan.illumination
    if mode == 0 and plan.color_temp is not None:
        target["color_temp"] = plan.color_temp
    if mode == 2 and plan.color_value is not None:
        target["color_value"] = plan.color_value
    return target


def verify_observation(trial: LightTrial, snapshot: LightReadback, *, current: RequestKey) -> LightTrial:
    if trial.key != current or trial.key != snapshot.key:
        return replace(trial, evidence=Evidence.STALE, mirror_proposal=None, independently_confirmed=None)
    if trial.acknowledged is None or trial.evidence is Evidence.STALE:
        return trial
    if snapshot.source is not ReadbackSource.INDEPENDENT_FIXTURE:
        return trial
    targets = _expected(trial.plan)
    observed = {name: getattr(snapshot, name) for name in targets}
    if any(type(value) is not int for value in observed.values()):
        return replace(trial, evidence=Evidence.UNAVAILABLE, independently_confirmed=None)
    if observed != targets:
        return replace(trial, evidence=Evidence.MISMATCH, independently_confirmed=None)
    return replace(trial, evidence=Evidence.VERIFIED_OFFLINE,
                   independently_confirmed=replace(trial.baseline, **observed))


_MIRROR_SETTINGS = {
    "mode": "atmosphere_light_switcher_pm2",
    "illumination": "atmosphere_light_illumination",
    "color_temp": "atmosphere_light_color_temp",
    "color_value": "atmosphere_light_color_value",
}
_RANGES = {"mode": (0, 4), "illumination": (0, 14), "color_temp": (0, 2), "color_value": (0, 4)}


def decode_mirror(key: RequestKey, settings: Mapping[str, object]) -> LightReadback:
    """Label settings-derived observations correctly; these never certify a trial."""
    values = {}
    for field, setting in _MIRROR_SETTINGS.items():
        value = settings.get(setting)
        if isinstance(value, str):
            try:
                value = int(value.strip(), 10)
            except ValueError:
                value = None
        lo, hi = _RANGES[field]
        values[field] = value if type(value) is int and lo <= value <= hi else None
    return LightReadback(key, ReadbackSource.SETTINGS_MIRROR, **values)
