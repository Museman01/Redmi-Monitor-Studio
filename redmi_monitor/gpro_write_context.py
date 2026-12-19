"""Portable single-use authorization context for future monitor write adapters.

This pure model never opens a socket, changes device settings, or requests user
approval. Authorization must come from the UI for an exact, verified target.
"""
from dataclasses import dataclass
import math

from .gpro_codec import InputSource

@dataclass(frozen=True)
class WriteTarget:
    device_id: str
    edid: str
    firmware: str
    session_generation: int
    source: InputSource
    signal_hdr: bool | None
    connected: bool
    identity_verified: bool
    reported_profile_verified: bool

@dataclass(frozen=True)
class WriteSelection:
    target: WriteTarget
    operation: str
    plan_digest: str

@dataclass(frozen=True)
class Authorization:
    selection: WriteSelection
    expires_at: float
    require_signal: bool

_ALLOWED_EDID="XMI3009"
_ALLOWED_FIRMWARE="1.0.1.33"

def _nonempty(value: object)->bool:
    return isinstance(value,str) and bool(value.strip())

def eligibility(target: WriteTarget, *, require_signal: bool) -> str | None:
    if target.connected is not True:
        return "disconnected"
    if (target.identity_verified is not True or target.reported_profile_verified is not True
            or not _nonempty(target.device_id)):
        return "identity_unverified"
    if type(target.session_generation) is not int or target.session_generation <= 0:
        return "unknown_session"
    if not _nonempty(target.edid) or not _nonempty(target.firmware):
        return "read_only_target"
    if (target.edid.strip().upper(),target.firmware.strip()) != (_ALLOWED_EDID,_ALLOWED_FIRMWARE):
        return "read_only_target"
    if not isinstance(target.source,InputSource):
        return "unknown_source"
    if require_signal and type(target.signal_hdr) is not bool:
        return "unknown_signal"
    return None

def _finite_time(value: object) -> bool:
    return type(value) in (int, float) and -1e18 <= value <= 1e18 and math.isfinite(value)

def authorize(
    selection: WriteSelection, *, explicit_confirmation: bool, now: float, deadline: float,
    require_signal: bool,
) -> Authorization:
    if type(require_signal) is not bool:
        raise ValueError("invalid_signal_policy")
    if explicit_confirmation is not True:
        raise ValueError("explicit_confirmation_required")
    if reason := eligibility(selection.target,require_signal=require_signal):
        raise ValueError(reason)
    if (not _nonempty(selection.operation) or not isinstance(selection.plan_digest,str)
        or len(selection.plan_digest)!=64 or any(c not in "0123456789abcdef" for c in selection.plan_digest)):
        raise ValueError("invalid_operation_fingerprint")
    if not (_finite_time(now) and _finite_time(deadline) and now < deadline):
        raise ValueError("invalid_confirmation_window")
    return Authorization(selection, deadline, require_signal)

class WriteLease:
    """Scope a single explicit confirmation to one exact plan and target generation."""
    def __init__(self, authorization: Authorization, *, require_signal: bool):
        if type(require_signal) is not bool or require_signal is not authorization.require_signal:
            raise ValueError("signal_policy_changed")
        self._authorization=authorization
        self._consumed=False
        self._revoked=False
        self._require_signal=authorization.require_signal

    def recheck(self, selection: WriteSelection, now: float) -> None:
        if self._revoked:
            raise ValueError("authorization_revoked")
        if not _finite_time(now) or now >= self._authorization.expires_at:
            self._revoked=True
            raise ValueError("authorization_expired")
        if reason := eligibility(selection.target,require_signal=self._require_signal):
            self._revoked=True
            raise ValueError(reason)
        if selection != self._authorization.selection:
            self._revoked=True
            raise ValueError("operation_or_target_changed")

    def begin(self, selection: WriteSelection, now: float) -> None:
        if self._consumed:
            raise ValueError("authorization_already_used")
        self.recheck(selection,now)
        self._consumed=True

    def revoke(self) -> None:
        self._revoked=True

