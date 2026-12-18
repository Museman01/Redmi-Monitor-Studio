"""Offline reference intent and readback for GProCopilot input and VRR.

Upstream v1.0.6 (6786a876f9ee5fbd31fbb037bb026ab93da6ca9d):
MonitorInputPlan, ControlPipeline and MonitorSession.
Copyright (c) 2026 silenceLee (MIT); see third_party/gprocopilot/LICENSE.
No hardware transport, writes, discovery, callbacks, timers, or live tests.
"""
from __future__ import annotations

from dataclasses import dataclass
from enum import Enum

from .gpro_codec import InputKind, InputSource, input_read_keys


def parse_source(raw: int | str | None) -> InputSource | None:
    if isinstance(raw, InputSource):
        return raw
    if isinstance(raw, str):
        token = raw.strip()
        digits = token[1:] if token.startswith(("+", "-")) else token
        if not digits.isascii() or not digits.isdecimal():
            return None
        compact = digits.lstrip("0")
        if len(compact) > 2 or token.startswith("-"):
            return None
        raw = int(compact or "0")
    if type(raw) is not int:
        return None
    try:
        return InputSource(raw)
    except ValueError:
        return None


@dataclass(frozen=True)
class RawVrr:
    edid: int | None
    freesync: int | None


@dataclass(frozen=True)
class VrrState:
    mode320: bool | None
    freesync: bool | None


def decode_vrr(source: int | str | None, raw: RawVrr) -> VrrState:
    port = parse_source(source)
    if port is None:
        return VrrState(None, None)
    hdmi = port.kind is InputKind.HDMI
    edid = {5: True, 6: True, 1: False, 3: False} if hdmi else {3: True, 2: False}
    sync = {1: True, 3: True, 0: False, 2: False} if hdmi else {1: True, 0: False}
    return VrrState(edid.get(raw.edid) if type(raw.edid) is int else None,
                    sync.get(raw.freesync) if type(raw.freesync) is int else None)


def target_tuple(source: int | str | None, mode320: bool, freesync: bool) -> RawVrr | None:
    port = parse_source(source)
    if port is None:
        return None
    if type(mode320) is not bool or type(freesync) is not bool:
        raise TypeError("target toggles must be boolean")
    if port.kind is InputKind.HDMI:
        return {(False, False): RawVrr(1, 0), (False, True): RawVrr(3, 1),
                (True, False): RawVrr(5, 0), (True, True): RawVrr(5, 3)}[mode320, freesync]
    return RawVrr(3 if mode320 else 2, 1 if freesync else 0)


def register_target_satisfied(source: int | str | None, raw: RawVrr, *,
                              mode320: bool, freesync: bool) -> bool:
    port = parse_source(source)
    if (port is None or type(mode320) is not bool or type(freesync) is not bool
            or (port.kind is InputKind.HDMI and raw.edid == 6)):
        return False
    observed = decode_vrr(port, raw)
    return observed.mode320 is mode320 and observed.freesync is freesync


@dataclass(frozen=True)
class InputPolicy:
    edid_identifier: str | None = None
    revision_verified: bool = False
    read_only: bool = True
    jni_read: bool = False
    jni_write: bool = False
    source_switch: bool = False

    def guard(self, *, switch: bool = False) -> None:
        # No compatibility extrapolation from names or from a neighboring model.
        if self.edid_identifier != "XMI3009" or self.revision_verified is not True:
            raise ValueError("monitor revision is not qualified for modeled writes")
        if self.read_only is not False:
            raise ValueError("only readback is permitted")
        if switch and self.source_switch is not True:
            raise ValueError("source switching capability is unavailable")
        if not switch and (self.jni_read is not True or self.jni_write is not True):
            raise ValueError("VRR reference requires verified register read/write capability")


@dataclass(frozen=True)
class RegisterIntent:
    key: str
    value: int
    update: int = 3


@dataclass(frozen=True)
class VrrIntent:
    port: InputSource
    mode320: bool
    freesync: bool
    raw_target: RawVrr
    first: tuple[RegisterIntent, ...]
    recheck_edid_key: str | None = None
    initial_edid: int | None = None

    def after_edid_read(self, raw: int | None) -> tuple[RegisterIntent, ...]:
        """HDMI second-stage reference after FreeSync's firmware side effect."""
        if self.recheck_edid_key is None:
            return ()
        edid = raw if type(raw) is int else self.initial_edid
        if self.raw_target.edid is None or edid == self.raw_target.edid:
            return ()
        return (RegisterIntent(self.recheck_edid_key, self.raw_target.edid),)

    def confirms_registers(self, source: int | str | None, raw: RawVrr) -> bool:
        return parse_source(source) is self.port and register_target_satisfied(
            self.port, raw, mode320=self.mode320, freesync=self.freesync)


def plan_vrr(policy: InputPolicy, source: int | str | None, current: RawVrr, *,
             mode320: bool | None = None, freesync: bool | None = None) -> VrrIntent:
    policy.guard()
    port = parse_source(source)
    if port is None:
        raise ValueError("active input source is unknown")
    actual = decode_vrr(port, current)
    mode320 = actual.mode320 if mode320 is None else mode320
    freesync = actual.freesync if freesync is None else freesync
    if type(mode320) is not bool or type(freesync) is not bool:
        raise ValueError("a preserved toggle requires a known active value")
    target = target_tuple(port, mode320, freesync)
    assert target is not None and target.edid is not None and target.freesync is not None
    if register_target_satisfied(port, current, mode320=mode320, freesync=freesync):
        return VrrIntent(port, mode320, freesync, target, ())
    edid_key, sync_key = input_read_keys(port)
    edid = RegisterIntent(edid_key, target.edid)
    sync = RegisterIntent(sync_key, target.freesync)
    edid_changed = current.edid != target.edid
    sync_changed = current.freesync != target.freesync
    if port.kind is InputKind.HDMI and sync_changed:
        return VrrIntent(port, mode320, freesync, target, (sync,), edid_key, current.edid)
    first = tuple(step for step, changed in ((edid, edid_changed), (sync, sync_changed)) if changed)
    return VrrIntent(port, mode320, freesync, target, first)


@dataclass(frozen=True)
class SourceSwitchIntent:
    target: InputSource
    command: str = "source.switch"
    timeout_seconds: float = 4.0
    readback_delay_ms: int = 800

    def parameter_map(self) -> dict[str, int]:
        return {"input": self.target.value}

    def confirms_source(self, observed: int | str | None, *, desktop: bool | None) -> bool:
        return desktop is False and parse_source(observed) is self.target


def plan_source_switch(policy: InputPolicy, target: int | str | None) -> SourceSwitchIntent:
    policy.guard(switch=True)
    port = parse_source(target)
    if port is None:
        raise ValueError("requested input is unknown")
    return SourceSwitchIntent(port)


class SignalDomainCheck(str, Enum):
    UNCONFIRMED = "unconfirmed"
    PRESERVED = "preserved"
    CHANGED = "changed"


def compare_signal_domain(*, source: int | str | None, observed_source: int | str | None,
                          before_hdr: bool | None, after_hdr: bool | None) -> SignalDomainCheck:
    """Compare fresh independent link observations, never infer one from registers."""
    expected = parse_source(source)
    if (expected is None or parse_source(observed_source) is not expected
            or type(before_hdr) is not bool or type(after_hdr) is not bool):
        return SignalDomainCheck.UNCONFIRMED
    return SignalDomainCheck.PRESERVED if before_hdr is after_hdr else SignalDomainCheck.CHANGED
