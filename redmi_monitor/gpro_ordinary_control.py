"""Portable ordinary-control candidate service with fixture-only execution.

Pinned GProCopilot v1.0.6 (6786a876f9ee5fbd31fbb037bb026ab93da6ca9d):
MonitorSession.setVolume / setMuted / setBacklight; ControlPipeline write gate.
Copyright (c) 2026 silenceLee (MIT); see third_party/gprocopilot/LICENSE.
No sockets, hardware binding, native code, polling, raw commands, or rollback.
"""
from __future__ import annotations

import asyncio
from collections.abc import Callable
from copy import deepcopy
from dataclasses import dataclass
from enum import Enum
import hashlib
import json
import re
from math import isfinite
from typing import Protocol
from uuid import uuid4

from .gpro_audio_plan import AudioCapabilities, plan_mute, plan_volume
from .gpro_write_context import Authorization, WriteLease, WriteSelection, WriteTarget, eligibility
from .gprocopilot import DeviceState


class TransportKind(str, Enum):
    FIXTURE = "fixture"
    HARDWARE = "hardware"


class ControlMode(str, Enum):
    DISABLED = "disabled"
    FIXTURE_ONLY = "fixture_only"


@dataclass(frozen=True)
class Volume:
    value: int


@dataclass(frozen=True)
class Mute:
    value: bool


@dataclass(frozen=True)
class Backlight:
    value: int


OrdinaryIntent = Volume | Mute | Backlight


class Opcode(str, Enum):
    VOLUME = "volume.set"
    MUTE = "volume.mute"
    BACKLIGHT = "backlight.set"


@dataclass(frozen=True)
class OrdinaryCommand:
    opcode: Opcode
    fields: tuple[tuple[str, int | bool], ...]
    timeout_seconds: float = 10.0

    def parameters(self) -> dict[str, int | bool]:
        return dict(self.fields)


@dataclass(frozen=True)
class SessionContext:
    target: WriteTarget
    instance_id: str
    protocol_version: int
    operations: frozenset[Opcode]
    preset_exclusive: bool = False


@dataclass(frozen=True)
class StateRead:
    context: SessionContext
    sequence: int
    state_revision: int
    observed_at: float
    state: DeviceState


class AckStatus(str, Enum):
    ACCEPTED = "accepted"
    REJECTED = "rejected"
    PRECONDITION = "precondition_changed"


@dataclass(frozen=True)
class Acknowledge:
    context: SessionContext
    status: AckStatus
    read_barrier: int
    recorded_at: float


class CommitFence:
    """Candidate adapter must read this immediately at its atomic send boundary."""
    def __init__(self, valid: Callable[[], bool]):
        self._valid = valid
        self._cancelled = False

    @property
    def active(self) -> bool:
        return not self._cancelled and self._valid()

    def cancel(self) -> None:
        self._cancelled = True


class OrdinaryTransport(Protocol):
    """Injected fixture boundary, not an implementation or an enabling switch.

    read_state must issue a standalone read and return its own fresh sequence.
    compare_and_send must atomically verify the exact selected context, unchanged
    state_revision, and live fence at actual dispatch; if it cannot, refuse.
    An ACK has only a read barrier and never contains a state confirmation.
    """
    @property
    def kind(self) -> TransportKind: ...
    async def read_state(self) -> StateRead: ...
    async def compare_and_send(self, expected: StateRead, command: OrdinaryCommand,
                               fence: CommitFence) -> Acknowledge: ...


class ControlError(ValueError):
    pass


@dataclass(frozen=True)
class ControlOffer:
    selection: WriteSelection
    command: OrdinaryCommand
    initial: StateRead
    generation: int
    number: int
    require_signal: bool


class Status(str, Enum):
    CONFIRMED = "confirmed"
    MISMATCH = "observed_mismatch"
    BLOCKED = "blocked"
    STALE = "stale"
    REJECTED = "rejected"
    UNVERIFIED = "accepted_unverified"
    INDETERMINATE = "dispatch_indeterminate"


@dataclass(frozen=True)
class ControlOutcome:
    status: Status
    reason: str
    observation: StateRead | None = None
    accepted: bool | None = False
    fixture_only: bool = True


def _finite(value: object) -> bool:
    return type(value) in (int, float) and -1e18 <= value <= 1e18 and isfinite(value)


def _range(value: object, minimum: int) -> bool:
    return type(value) is int and minimum <= value <= 100


def _valid_state(state: object) -> bool:
    return (type(state) is DeviceState
            and (state.volume is None or _range(state.volume, 0))
            and (state.muted is None or type(state.muted) is bool)
            and (state.backlight is None or _range(state.backlight, 1)))


def _subset(state: DeviceState, opcode: Opcode) -> tuple[int | bool | None, ...]:
    if opcode is Opcode.VOLUME:
        return state.volume, state.muted
    if opcode is Opcode.MUTE:
        return (state.muted,)
    return (state.backlight,)


def _desired(command: OrdinaryCommand, baseline: DeviceState) -> tuple[int | bool, ...]:
    values = command.parameters()
    if command.opcode is Opcode.VOLUME:
        assert type(baseline.muted) is bool
        return values["value"], False if values["unmute"] is True else baseline.muted
    if command.opcode is Opcode.MUTE:
        return (values["muted"],)
    return (values["value"],)


def _compile(intent: OrdinaryIntent, state: DeviceState) -> OrdinaryCommand:
    if type(intent) is Volume and _range(intent.value, 0) and type(state.muted) is bool:
        plan = plan_volume(AudioCapabilities(connected=True), intent.value, baseline_muted=state.muted)
        return OrdinaryCommand(Opcode.VOLUME, plan.parameters, plan.timeout_seconds)
    if type(intent) is Mute and type(intent.value) is bool:
        plan = plan_mute(AudioCapabilities(connected=True), intent.value)
        return OrdinaryCommand(Opcode.MUTE, plan.parameters, plan.timeout_seconds)
    if type(intent) is Backlight and _range(intent.value, 1):
        return OrdinaryCommand(Opcode.BACKLIGHT, (("value", intent.value),))
    raise ControlError("unsupported_intent_value_or_missing_mute_baseline")


class OrdinaryControlService:
    def __init__(self, transport: OrdinaryTransport, *, clock: Callable[[], float],
                 mode: ControlMode = ControlMode.DISABLED, max_sample_age: float = 2.0):
        if (not isinstance(mode, ControlMode) or not _finite(max_sample_age)
                or max_sample_age <= 0):
            raise ValueError("invalid fixture control mode or freshness window")
        self._transport = transport
        self._clock = clock
        self._mode = mode
        self._age = max_sample_age
        self._issuer = uuid4().hex
        self._gate = asyncio.Lock()
        self._generation = self._number = 0
        self._offer: ControlOffer | None = None
        self._offer_handle: ControlOffer | None = None
        self._fence: CommitFence | None = None
        self._last_now: float | None = None

    def invalidate(self) -> None:
        """Call when the owning UI session changes, closes or revokes its scope."""
        self._generation += 1
        self._offer_handle = self._offer = None
        if self._fence is not None:
            self._fence.cancel()

    def _now(self) -> float:
        value = self._clock()
        if not _finite(value) or (self._last_now is not None and value < self._last_now):
            raise ControlError("invalid_monotonic_clock")
        self._last_now = value
        return value

    def _enabled(self) -> bool:
        return (self._mode is ControlMode.FIXTURE_ONLY
                and self._transport.kind is TransportKind.FIXTURE)

    def _fresh(self, read: StateRead, now: float) -> bool:
        return (type(read) is StateRead and type(read.sequence) is int and read.sequence > 0
                and type(read.state_revision) is int and read.state_revision >= 0
                and _finite(read.observed_at) and 0 <= now - read.observed_at <= self._age
                and _valid_state(read.state))

    def _context_reason(self, context: SessionContext, expected: WriteTarget,
                        opcode: Opcode) -> str | None:
        if (type(context) is not SessionContext or type(context.target) is not WriteTarget
                or context.target != expected):
            return "target_changed"
        if (type(context.protocol_version) is not int or context.protocol_version != 3
                or not isinstance(context.instance_id, str) or not context.instance_id.strip()):
            return "unverified_session"
        if context.target.signal_hdr is not None and type(context.target.signal_hdr) is not bool:
            return "unverified_signal_state"
        if context.preset_exclusive is not False:
            return "preset_busy"
        if (type(context.operations) is not frozenset or opcode not in context.operations
                or any(type(operation) is not Opcode for operation in context.operations)):
            return "operation_unsupported"
        return eligibility(context.target, require_signal=opcode is Opcode.BACKLIGHT)

    async def prepare(self, intent: OrdinaryIntent, *, expected_target: WriteTarget) -> ControlOffer:
        async with self._gate:
            if not self._enabled():
                raise ControlError("live_or_disabled_control")
            if (type(expected_target) is not WriteTarget
                    or not isinstance(expected_target.device_id, str)
                    or re.fullmatch(r"[0-9a-f]{32}", expected_target.device_id) is None):
                raise ControlError("explicit_verified_target_required")
            opcode = {Volume: Opcode.VOLUME, Mute: Opcode.MUTE, Backlight: Opcode.BACKLIGHT}.get(type(intent))
            if opcode is None:
                raise ControlError("unsupported_intent")
            if reason := eligibility(expected_target, require_signal=opcode is Opcode.BACKLIGHT):
                raise ControlError(reason)
            self._offer_handle = self._offer = None
            generation = self._generation
            try:
                initial = await self._transport.read_state()
            except Exception:
                raise ControlError("baseline_read_failed") from None
            if generation != self._generation or not self._enabled():
                raise ControlError("scope_changed")
            if not self._fresh(initial, self._now()):
                raise ControlError("invalid_baseline_read")
            if reason := self._context_reason(initial.context, expected_target, opcode):
                raise ControlError(reason)
            command = _compile(intent, initial.state)
            baseline = _subset(initial.state, command.opcode)
            if any(value is None for value in baseline):
                raise ControlError("required_baseline_missing")
            if baseline == _desired(command, initial.state):
                raise ControlError("already_at_target")
            self._number += 1
            body = {
                "issuer": self._issuer, "generation": generation, "number": self._number,
                "instance": initial.context.instance_id, "baseline_sequence": initial.sequence,
                "state_revision": initial.state_revision, "baseline": baseline,
                "command": command.opcode.value, "parameters": command.parameters(),
            }
            digest = hashlib.sha256(json.dumps(body, sort_keys=True,
                                              separators=(",", ":")).encode("utf-8")).hexdigest()
            selection = WriteSelection(expected_target, command.opcode.value, digest)
            self._offer = ControlOffer(selection, command, initial, generation, self._number,
                                       command.opcode is Opcode.BACKLIGHT)
            self._offer_handle = deepcopy(self._offer)
            return self._offer_handle

    async def execute(self, offer: ControlOffer, authorization: Authorization) -> ControlOutcome:
        async with self._gate:
            if not self._enabled():
                return ControlOutcome(Status.BLOCKED, "live_or_disabled_control")
            # Equality cannot authorize a command: Python treats True == 1
            # and str-enum values compare equal to bare strings. Use the
            # original handle and execute only our separate validated record.
            if offer is not self._offer_handle or self._offer is None:
                return ControlOutcome(Status.STALE, "offer_changed")
            offer = self._offer
            if offer.generation != self._generation:
                return ControlOutcome(Status.STALE, "offer_changed")
            if (type(authorization) is not Authorization or authorization.selection != offer.selection
                    or authorization.require_signal is not offer.require_signal):
                return ControlOutcome(Status.BLOCKED, "consent_does_not_match")
            clock_now = self._now()
            try:
                lease = WriteLease(authorization, require_signal=offer.require_signal)
                lease.recheck(offer.selection, clock_now)
            except ValueError:
                return ControlOutcome(Status.BLOCKED, "consent_invalid_or_expired")
            try:
                preflight = await self._transport.read_state()
            except Exception:
                self._offer_handle = self._offer = None
                return ControlOutcome(Status.BLOCKED, "preflight_read_failed")
            if offer.generation != self._generation or not self._enabled():
                return ControlOutcome(Status.STALE, "scope_changed")
            now = self._now()
            if (not self._fresh(preflight, now)
                    or self._context_reason(preflight.context, offer.selection.target, offer.command.opcode)
                    or preflight.context != offer.initial.context
                    or preflight.sequence <= offer.initial.sequence
                    or preflight.observed_at < offer.initial.observed_at
                    or preflight.state_revision != offer.initial.state_revision
                    or _subset(preflight.state, offer.command.opcode)
                    != _subset(offer.initial.state, offer.command.opcode)):
                self._offer_handle = self._offer = None
                return ControlOutcome(Status.STALE, "preflight_changed")
            try:
                lease.begin(offer.selection, now)
            except ValueError:
                self._offer_handle = self._offer = None
                return ControlOutcome(Status.BLOCKED, "consent_invalid_or_expired")
            self._offer_handle = self._offer = None
            fence = CommitFence(lambda: self._commit_current(offer, authorization))
            self._fence = fence
            try:
                ack = await self._transport.compare_and_send(preflight, offer.command, fence)
            except Exception:
                return ControlOutcome(Status.INDETERMINATE, "dispatch_not_confirmed", accepted=None)
            finally:
                fence.cancel()
                self._fence = None
            now = self._now()
            if (type(ack) is not Acknowledge or not isinstance(ack.status, AckStatus)
                    or self._context_reason(ack.context, offer.selection.target, offer.command.opcode)
                    or ack.context != preflight.context or not _finite(ack.recorded_at)
                    or not preflight.observed_at <= ack.recorded_at <= now
                    or type(ack.read_barrier) is not int or ack.read_barrier < preflight.sequence):
                return ControlOutcome(Status.INDETERMINATE, "malformed_ack", accepted=None)
            if offer.generation != self._generation or not self._enabled():
                return ControlOutcome(Status.STALE, "scope_changed", accepted=ack.status is AckStatus.ACCEPTED)
            if ack.status is AckStatus.PRECONDITION:
                return ControlOutcome(Status.STALE, "dispatch_precondition_changed")
            if ack.status is AckStatus.REJECTED:
                return ControlOutcome(Status.REJECTED, "fixture_rejected")
            try:
                observed = await self._transport.read_state()
            except Exception:
                return ControlOutcome(Status.UNVERIFIED, "readback_failed", accepted=True)
            if offer.generation != self._generation or not self._enabled():
                return ControlOutcome(Status.STALE, "scope_changed", accepted=True)
            if (not self._fresh(observed, self._now())
                    or self._context_reason(observed.context, offer.selection.target, offer.command.opcode)
                    or observed.context != preflight.context
                    or observed.sequence <= ack.read_barrier
                    or observed.observed_at < ack.recorded_at
                    or observed.state_revision <= preflight.state_revision):
                return ControlOutcome(Status.UNVERIFIED, "independent_readback_missing", accepted=True)
            actual = _subset(observed.state, offer.command.opcode)
            if any(value is None for value in actual):
                return ControlOutcome(Status.UNVERIFIED, "requested_readback_missing", accepted=True)
            matches = actual == _desired(offer.command, preflight.state)
            return ControlOutcome(Status.CONFIRMED if matches else Status.MISMATCH,
                                  "exact_readback" if matches else "different_observed_value",
                                  observed, True)

    def _commit_current(self, offer: ControlOffer, authorization: Authorization) -> bool:
        if not self._enabled() or offer.generation != self._generation:
            return False
        try:
            return self._now() < authorization.expires_at
        except ControlError:
            return False
