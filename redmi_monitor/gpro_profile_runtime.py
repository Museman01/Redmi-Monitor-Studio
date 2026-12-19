"""Portable prepared profile application with injected execution/readback ports.

No transport is bound by this module. It is exercised using synthetic peers.
"""
from __future__ import annotations

import asyncio
from dataclasses import asdict, dataclass
from hashlib import sha256
import json
from typing import Awaitable, Callable, Mapping

from .gpro_picture_plan import PictureCommand, PicturePlan, plan_profile
from .gpro_picture_verify import PictureVerification, Readback, verify_profile
from .gpro_write_context import Authorization, WriteLease, WriteSelection, WriteTarget, eligibility
from .gprocopilot import AgentError

_OPERATION = "profile.apply"


@dataclass(frozen=True)
class PreparedProfile:
    selection: WriteSelection
    payload: bytes


def _build(
    settings: Mapping[str, object], target: WriteTarget, *, include_backlight: bool,
) -> tuple[PreparedProfile, PicturePlan]:
    if reason := eligibility(target, require_signal=True):
        raise ValueError(reason)
    if type(include_backlight) is not bool:
        raise TypeError("include_backlight must be boolean")
    plan = plan_profile(settings, source=target.source, include_backlight=include_backlight)
    if plan.picture_hdr != target.signal_hdr:
        raise ValueError("profile_signal_mismatch")
    payload = json.dumps(
        {"settings": dict(settings), "include_backlight": include_backlight, "plan": asdict(plan)},
        sort_keys=True, allow_nan=False, separators=(",", ":"),
    ).encode()
    return PreparedProfile(WriteSelection(target, _OPERATION, sha256(payload).hexdigest()), payload), plan


def prepare_profile(
    settings: Mapping[str, object], target: WriteTarget, *, include_backlight: bool,
) -> PreparedProfile:
    return _build(settings, target, include_backlight=include_backlight)[0]


@dataclass(frozen=True)
class ProfileOutcome:
    status: str
    commands_attempted: int
    verification: PictureVerification | None = None

    @property
    def ok(self) -> bool:
        return self.status == "verified"


@dataclass(frozen=True)
class ProfileCapture:
    """Independent read result, stamped with its authenticated origin when it began."""
    device_id: str
    session_generation: int
    observation: Readback


class ProfileRuntime:
    def __init__(
        self, *, current_target: Callable[[], WriteTarget],
        dispatch: Callable[[PictureCommand], Awaitable[bool]],
        readback: Callable[[], Awaitable[ProfileCapture | None]],
        revision: Callable[[], int], now: Callable[[], float],
    ):
        self._current_target, self._dispatch, self._readback = current_target, dispatch, readback
        self._revision, self._now = revision, now
        self._lock = asyncio.Lock()
        self._used: dict[Authorization, None] = {}

    async def apply(self, prepared: PreparedProfile, authorization: Authorization) -> ProfileOutcome:
        """Run exactly the confirmed plan, never promoting ACK-only success."""
        async with self._lock:
            if authorization.selection != prepared.selection:
                return ProfileOutcome("not_authorized", 0)
            if authorization in self._used:
                return ProfileOutcome("authorization_already_used", 0)
            try:
                data = json.loads(prepared.payload)
                rebuilt, plan = _build(data["settings"], prepared.selection.target,
                                       include_backlight=data["include_backlight"])
                if rebuilt != prepared:
                    return ProfileOutcome("plan_changed", 0)
                lease = WriteLease(authorization, require_signal=True)
                lease.begin(self._current_selection(prepared), self._now())
            except (ValueError, TypeError, KeyError):
                return ProfileOutcome("not_authorized", 0)
            # Keep all unexpired approvals single-use; discard only expired ones.
            self._used = {a: None for a in self._used if a.expires_at > self._now()}
            self._used[authorization] = None
            attempted = 0
            completed = set()
            try:
                for step in plan.steps:
                    for command in step.commands:
                        lease.recheck(self._current_selection(prepared), self._now())
                        attempted += 1
                        ack = await self._dispatch(command)
                        lease.recheck(self._current_selection(prepared), self._now())
                        if ack is not True:
                            return ProfileOutcome("command_rejected", attempted)
                    completed.add(step.field)
                barrier = self._revision()
                if type(barrier) is not int or barrier < 0:
                    return ProfileOutcome("invalid_readback_revision", attempted)
                lease.recheck(self._current_selection(prepared), self._now())
                captured = await self._readback()
                lease.recheck(self._current_selection(prepared), self._now())
                target = prepared.selection.target
                if (not isinstance(captured, ProfileCapture)
                        or captured.device_id != target.device_id
                        or type(captured.session_generation) is not int
                        or captured.session_generation != target.session_generation):
                    return ProfileOutcome("unconfirmed_readback_origin", attempted)
                observed = captured.observation
                if (not isinstance(observed, Readback) or type(observed.revision) is not int
                        or observed.snapshot.input_source != target.source.value
                        or observed.snapshot.signal_is_hdr is not target.signal_hdr):
                    return ProfileOutcome("unconfirmed_readback_context", attempted)
                verified = verify_profile(data["settings"], plan, observed, write_revision=barrier,
                                          completed=frozenset(completed))
                return ProfileOutcome("verified" if verified.ok else "readback_unconfirmed",
                                      attempted, verified)
            except ValueError:
                return ProfileOutcome("context_changed", attempted)
            except (AgentError, OSError, asyncio.TimeoutError):
                return ProfileOutcome("transport_unconfirmed", attempted)
            finally:
                lease.revoke()

    def _current_selection(self, prepared: PreparedProfile) -> WriteSelection:
        return WriteSelection(self._current_target(), _OPERATION, prepared.selection.plan_digest)
