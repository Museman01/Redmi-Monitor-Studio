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

_ALLOWED_EDID="XMI3009"
_ALLOWED_FIRMWARE="1.0.1.33"

def _nonempty(value: object)->bool:
    return isinstance(value,str) and bool(value.strip())

def eligibility(target: WriteTarget, *, require_signal: bool) -> str | None:
    if not target.connected:
        return "disconnected"
    if not target.identity_verified or not target.reported_profile_verified or not _nonempty(target.device_id):
        return "identity_unverified"
    if (target.edid.strip().upper(),target.firmware.strip()) != (_ALLOWED_EDID,_ALLOWED_FIRMWARE):
        return "read_only_target"
    if not isinstance(target.source,InputSource):
        return "unknown_source"
    if require_signal and type(target.signal_hdr) is not bool:
        return "unknown_signal"
    return None

def authorize(
    selection: WriteSelection, *, explicit_confirmation: bool, now: float, deadline: float,
    require_signal: bool,
) -> Authorization:
    if explicit_confirmation is not True:
        raise ValueError("explicit_confirmation_required")
    if reason := eligibility(selection.target,require_signal=require_signal):
        raise ValueError(reason)
    if (not _nonempty(selection.operation) or not isinstance(selection.plan_digest,str)
        or len(selection.plan_digest)!=64 or any(c not in "0123456789abcdef" for c in selection.plan_digest)):
        raise ValueError("invalid_operation_fingerprint")
    if not (math.isfinite(now) and math.isfinite(deadline) and now < deadline):
        raise ValueError("invalid_confirmation_window")
    return Authorization(selection,deadline)

class WriteLease:
    """Scope a single explicit confirmation to one exact plan and target generation."""
    def __init__(self, authorization: Authorization, *, require_signal: bool):
        self._authorization=authorization
        self._consumed=False
        self._revoked=False
        self._require_signal=require_signal

    def recheck(self, selection: WriteSelection, now: float) -> None:
        if self._revoked:
            raise ValueError("authorization_revoked")
        if not math.isfinite(now) or now >= self._authorization.expires_at:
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

