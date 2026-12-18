"""Offline decision model for the pinned GProCopilot Agent upgrade workflow.

Adapted from v1.0.6 (6786a876f9ee5fbd31fbb037bb026ab93da6ca9d):
AgentUpgradeCoordinator, ConnectionCoordinator, Resources/agent_release.lock.
Copyright (c) 2026 silenceLee (MIT); see third_party/gprocopilot/LICENSE.
No credentials, download, commands, shell fallback, socket or device I/O.
"""
from __future__ import annotations

from dataclasses import dataclass
from enum import Enum

from .gpro_provision import AGENT_PACKAGE, PINNED_AGENT


@dataclass(frozen=True)
class UpgradeTarget:
    device_id: str
    host: str
    port: int

    def __post_init__(self) -> None:
        if (not isinstance(self.device_id, str) or not self.device_id.strip()
                or not isinstance(self.host, str) or not self.host.strip()
                or type(self.port) is not int or not 1 <= self.port <= 65535):
            raise ValueError("a complete paired target is required")


@dataclass(frozen=True)
class Ownership:
    target: UpgradeTarget
    generation: int

    def __post_init__(self) -> None:
        if type(self.generation) is not int or self.generation < 0:
            raise ValueError("generation must be a nonnegative integer")


@dataclass(frozen=True)
class RestoreObligation:
    device_id: str
    host: str

    @classmethod
    def for_target(cls, target: UpgradeTarget) -> RestoreObligation:
        return cls(target.device_id, target.host)

    def matches(self, target: UpgradeTarget) -> bool:
        return self == self.for_target(target)


@dataclass(frozen=True)
class FailureKey:
    target: UpgradeTarget
    remote_version: int
    package: str = AGENT_PACKAGE
    bundled_version: int = PINNED_AGENT.version_code


class Decision(str, Enum):
    BUSY = "busy"
    NOT_READY = "not_ready"
    RESTORE_PENDING = "restore_pending"
    NOT_NEEDED = "not_needed"
    COOLDOWN = "cooldown"
    SNAPSHOT_REQUIRED = "snapshot_required"


@dataclass(frozen=True)
class UpgradeAssessment:
    decision: Decision
    key: FailureKey | None = None
    artifact_tag: str = PINNED_AGENT.tag


def should_upgrade(remote_version: int | None) -> bool:
    return type(remote_version) is int and 0 < remote_version < PINNED_AGENT.version_code


def assess(*, owner: Ownership | None, authenticated: bool, remote_version: int | None,
           pending_restore: RestoreObligation | None = None,
           failed: frozenset[FailureKey] = frozenset(), busy: bool = False,
           manual_retry: bool = False, artifact_verified: bool = False) -> UpgradeAssessment:
    """Nonexecuting readiness assessment; manual retry bypasses only cooldown."""
    if busy:
        return UpgradeAssessment(Decision.BUSY)
    if owner is None or authenticated is not True:
        return UpgradeAssessment(Decision.NOT_READY)
    if pending_restore is not None and pending_restore.matches(owner.target):
        return UpgradeAssessment(Decision.RESTORE_PENDING)
    if not should_upgrade(remote_version):
        return UpgradeAssessment(Decision.NOT_NEEDED)
    if artifact_verified is not True:
        return UpgradeAssessment(Decision.NOT_READY)
    assert remote_version is not None
    key = FailureKey(owner.target, remote_version)
    if key in failed and not manual_retry:
        return UpgradeAssessment(Decision.COOLDOWN, key)
    return UpgradeAssessment(Decision.SNAPSHOT_REQUIRED, key)


def clear_retry_cooldown(failed: frozenset[FailureKey], *, saved: bool,
                         busy: bool) -> frozenset[FailureKey]:
    """The upstream retry button clears session failure keys, never restore markers."""
    return frozenset() if saved and not busy else failed


class RestoreDecision(str, Enum):
    NOT_REQUIRED = "not_required"
    AUTHENTICATED_OWNER = "authenticated_owner"
    REVERIFY_OWNER = "reverify_owner"


@dataclass(frozen=True)
class AdbBaseline:
    owner: Ownership
    current_enabled: bool
    originally_enabled: bool
    obligation: RestoreObligation | None

    @property
    def needs_temporary_access(self) -> bool:
        return not self.originally_enabled and not self.current_enabled


def plan_baseline(owner: Ownership, *, observed_owner: Ownership | None,
                  reported_adb: str | None,
                  pending_restore: RestoreObligation | None = None) -> AdbBaseline:
    """Represent the restore obligation before temporary access could be considered.

    An unknown setting is blocked rather than interpreted as an off value.
    A matching prior obligation is authoritative over a presently enabled setting.
    """
    if observed_owner != owner:
        raise ValueError("owner changed before ADB baseline was captured")
    if not isinstance(reported_adb, str) or reported_adb.strip() not in ("0", "1"):
        raise ValueError("ADB baseline setting was not confirmed")
    current = reported_adb.strip() == "1"
    matching = pending_restore is not None and pending_restore.matches(owner.target)
    original = current and not matching
    obligation = None if original else RestoreObligation.for_target(owner.target)
    return AdbBaseline(owner, current, original, obligation)


def next_restore(owed: RestoreObligation | None, *, expected_owner: Ownership,
                 current_owner: Ownership | None, authenticated: bool) -> RestoreDecision:
    if owed is None or not owed.matches(expected_owner.target):
        return RestoreDecision.NOT_REQUIRED
    if expected_owner != current_owner or authenticated is not True:
        # A stale generation or moved target must never reuse a shared session.
        return RestoreDecision.REVERIFY_OWNER
    return RestoreDecision.AUTHENTICATED_OWNER


def confirm_restored(owed: RestoreObligation | None, *, expected_owner: Ownership,
                     current_owner: Ownership | None, authenticated: bool,
                     reported_adb: str | None) -> RestoreObligation | None:
    if (next_restore(owed, expected_owner=expected_owner, current_owner=current_owner,
                     authenticated=authenticated) is RestoreDecision.AUTHENTICATED_OWNER
            and isinstance(reported_adb, str) and reported_adb.strip() == "0"):
        return None
    return owed


class Outcome(str, Enum):
    ABORTED = "aborted"
    FAILED = "failed"
    UPGRADED = "upgraded"


@dataclass(frozen=True)
class UpgradeCompletion:
    outcome: Outcome
    obligation: RestoreObligation | None
    failed: frozenset[FailureKey]
    reason: str | None = None


def finish(baseline: AdbBaseline, key: FailureKey, *, current_owner: Ownership | None,
           authenticated: bool, remote_version: int | None, primary_success: bool,
           reported_adb: str | None = None,
           failed: frozenset[FailureKey] = frozenset()) -> UpgradeCompletion:
    """Only new authenticated handshake and confirmed restoration can complete."""
    if (key.target != baseline.owner.target or not should_upgrade(key.remote_version)
            or key.package != AGENT_PACKAGE or key.bundled_version != PINNED_AGENT.version_code):
        raise ValueError("baseline and pinned attempt do not match")
    owed = baseline.obligation
    if current_owner != baseline.owner:
        return UpgradeCompletion(Outcome.ABORTED, owed, failed, "owner_changed")
    owed = confirm_restored(owed, expected_owner=baseline.owner, current_owner=current_owner,
                            authenticated=authenticated, reported_adb=reported_adb)
    reason = None
    if primary_success is not True:
        reason = "attempt_failed"
    elif authenticated is not True:
        reason = "session_missing"
    elif type(remote_version) is not int or remote_version < PINNED_AGENT.version_code:
        reason = "version_not_updated"
    elif owed is not None:
        reason = "restore_unconfirmed"
    if reason is not None:
        return UpgradeCompletion(Outcome.FAILED, owed, failed | {key}, reason)
    return UpgradeCompletion(Outcome.UPGRADED, None, failed)
