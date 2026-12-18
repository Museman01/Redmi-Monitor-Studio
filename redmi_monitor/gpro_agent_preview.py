"""End-to-end pairing/upgrade preview for fictional targets only.

Composes the existing pure provisioning and upgrade policies. Callers supply
all observations. No device selection, credentials, ADB/installer process,
transport, persistence, or automatic action.
"""
from __future__ import annotations

from dataclasses import dataclass
from enum import Enum

from .gpro_agent_upgrade import (
    AdbBaseline, Decision, FailureKey, Outcome, Ownership, RestoreObligation, UpgradeTarget,
    assess, clear_retry_cooldown, confirm_restored, finish, plan_baseline,
)
from .gpro_provision import PINNED_AGENT, ProvisionAction, ProvisionPlan, plan_provisioning


class FixtureTarget(str, Enum):
    FIRST = "first"
    SECOND = "second"


class Phase(str, Enum):
    IDLE = "idle"
    AWAIT_PROVISION = "await_fixture_provision"
    AWAIT_SESSION = "await_paired_fixture_session"
    CONNECTED = "fixture_connected"
    AWAIT_BASELINE = "await_adb_baseline"
    AWAIT_READINESS = "await_temporary_readiness"
    AWAIT_ARTIFACT_RESULT = "await_pinned_artifact_result"
    AWAIT_RECONNECT = "await_authenticated_reconnect"
    AWAIT_RESTORE = "await_confirmed_adb_restoration"
    COOLDOWN = "fixture_retry_cooldown"
    FAILED = "fixture_failed"
    UPGRADED = "fixture_upgraded"


@dataclass(frozen=True)
class FixtureProvision:
    adb_connected: bool
    tcp_ready: bool
    package_installed: bool
    process_running: bool
    artifact_verified: bool
    reported_version: int | None = None


@dataclass(frozen=True)
class Ticket:
    owner: Ownership
    number: int


@dataclass(frozen=True)
class FixtureView:
    phase: Phase
    target: FixtureTarget | None
    ticket: Ticket | None
    reported_version: int | None
    confirmed_version: int | None
    provision: ProvisionPlan | None
    restore_pending: bool
    warning: str | None
    pinned_version: int = PINNED_AGENT.version_code
    simulated: bool = True


class AgentWorkflowPreview:
    """Manual simulation with scoped callbacks and retained restore obligations."""
    def __init__(self):
        self._fixture: FixtureTarget | None = None
        self._owner: Ownership | None = None
        self._phase = Phase.IDLE
        self._number = 0
        self._generation = 0
        self._ticket: Ticket | None = None
        self._markers: dict[UpgradeTarget, RestoreObligation] = {}
        self._failed: frozenset[FailureKey] = frozenset()
        self._reported: int | None = None
        self._confirmed: int | None = None
        self._authenticated = False
        self._provision: ProvisionPlan | None = None
        self._warning: str | None = None
        self._key: FailureKey | None = None
        self._baseline: AdbBaseline | None = None
        self._reconnected = False
        self._primary_success = False

    @property
    def view(self) -> FixtureView:
        return FixtureView(self._phase, self._fixture, self._ticket, self._reported,
                           self._confirmed, self._provision, self._pending() is not None,
                           self._warning)

    def select(self, fixture: FixtureTarget) -> FixtureView:
        if not isinstance(fixture, FixtureTarget):
            raise TypeError("only fixed synthetic fixture targets are available")
        self._generation += 1
        target = UpgradeTarget(f"preview-{fixture.value}", f"fixture:{fixture.value}", 39876)
        self._fixture, self._owner = fixture, Ownership(target, self._generation)
        self._phase, self._ticket = Phase.IDLE, None
        self._reported = self._confirmed = None
        self._authenticated = False
        self._provision = None
        self._warning = None
        self._key = self._baseline = None
        self._primary_success = self._reconnected = False
        return self.view

    def _pending(self) -> RestoreObligation | None:
        return None if self._owner is None else self._markers.get(self._owner.target)

    def _start(self, phase: Phase) -> Ticket:
        if self._owner is None:
            raise ValueError("select a synthetic fixture first")
        self._number += 1
        self._ticket = Ticket(self._owner, self._number)
        self._phase = phase
        return self._ticket

    def _current(self, ticket: Ticket, *phases: Phase) -> bool:
        return ticket == self._ticket and ticket.owner == self._owner and self._phase in phases

    @staticmethod
    def _version(value: int | None) -> int | None:
        return value if type(value) is int and value > 0 else None

    def _record_provision(self, observation: FixtureProvision) -> None:
        self._reported = self._version(observation.reported_version)
        self._provision = plan_provisioning(
            adb_connected=observation.adb_connected, tcp_ready=observation.tcp_ready,
            package_installed=observation.package_installed, process_running=observation.process_running,
            apk_available=observation.artifact_verified is True, installed_version=self._reported,
            bundled_version=PINNED_AGENT.version_code,
        )
        # No version from package/process evidence can establish a paired session.
        if observation.tcp_ready is True:
            self._phase = Phase.AWAIT_SESSION
        else:
            self._phase = Phase.AWAIT_PROVISION
        self._warning = (self._provision.reason if self._provision.action is ProvisionAction.BLOCKED
                         else None)

    def begin_pairing(self, observation: FixtureProvision) -> Ticket:
        if self._phase not in (Phase.IDLE, Phase.FAILED, Phase.COOLDOWN):
            raise ValueError("fixture workflow already active or paired")
        self._key = self._baseline = None
        self._confirmed = None
        self._authenticated = False
        self._reconnected = self._primary_success = False
        ticket = self._start(Phase.AWAIT_PROVISION)
        self._record_provision(observation)
        return ticket

    def observe_provision(self, ticket: Ticket, observation: FixtureProvision) -> bool:
        if not self._current(ticket, Phase.AWAIT_PROVISION):
            return False
        self._record_provision(observation)
        return True

    def observe_paired_session(self, ticket: Ticket, *, authenticated: bool,
                               version: int | None) -> bool:
        if not self._current(ticket, Phase.AWAIT_SESSION):
            return False
        self._reported = self._version(version)
        if authenticated is not True:
            self._warning = "fixture_authentication_not_confirmed"
            return True
        self._confirmed = self._reported
        self._authenticated = True
        self._phase = Phase.CONNECTED
        self._warning = "restore_pending" if self._pending() else None
        return True

    def begin_upgrade(self, *, artifact_verified: bool, manual_retry: bool = False) -> Ticket | None:
        if self._phase not in (Phase.CONNECTED, Phase.UPGRADED, Phase.FAILED, Phase.COOLDOWN):
            return None
        assert self._owner is not None
        if manual_retry:
            self._failed = clear_retry_cooldown(self._failed, saved=True, busy=False)
        outcome = assess(owner=self._owner, authenticated=self._authenticated,
                         remote_version=self._confirmed, pending_restore=self._pending(),
                         failed=self._failed, manual_retry=manual_retry,
                         artifact_verified=artifact_verified)
        if outcome.decision is Decision.RESTORE_PENDING:
            self._key = self._baseline = None
            self._warning = "restore_pending"
            return self._start(Phase.AWAIT_RESTORE)
        if outcome.decision is Decision.SNAPSHOT_REQUIRED:
            self._key = outcome.key
            self._baseline = None
            self._primary_success = self._reconnected = False
            self._warning = None
            return self._start(Phase.AWAIT_BASELINE)
        if outcome.decision is Decision.COOLDOWN:
            self._phase = Phase.COOLDOWN
            self._warning = "retry_required"
        elif outcome.decision is Decision.NOT_READY:
            self._warning = "pinned_artifact_or_session_not_verified"
        return None

    def observe_adb_baseline(self, ticket: Ticket, *, reported_adb: str | None) -> bool:
        if not self._current(ticket, Phase.AWAIT_BASELINE):
            return False
        try:
            baseline = plan_baseline(ticket.owner, observed_owner=self._owner,
                                     reported_adb=reported_adb, pending_restore=self._pending())
        except ValueError:
            self._fail_before_reconnect("adb_baseline_unconfirmed")
            return True
        self._baseline = baseline
        if baseline.obligation is not None:
            self._markers[ticket.owner.target] = baseline.obligation
        self._phase = Phase.AWAIT_READINESS
        self._warning = "restore_pending" if baseline.obligation else None
        return True

    def observe_readiness(self, ticket: Ticket, *, adb_ready: bool) -> bool:
        if not self._current(ticket, Phase.AWAIT_READINESS):
            return False
        if adb_ready is True:
            self._phase = Phase.AWAIT_ARTIFACT_RESULT
        else:
            self._fail_before_reconnect("fixture_readiness_failed")
        return True

    def observe_artifact_result(self, ticket: Ticket, *, success: bool) -> bool:
        if not self._current(ticket, Phase.AWAIT_ARTIFACT_RESULT):
            return False
        if success is True:
            # An artifact/application acknowledgement does not prove the running version.
            self._reported = PINNED_AGENT.version_code
            self._confirmed = None
            self._authenticated = False
            self._primary_success = True
            self._phase = Phase.AWAIT_RECONNECT
        else:
            self._fail_before_reconnect("fixture_artifact_failed")
        return True

    def observe_reconnect(self, ticket: Ticket, *, authenticated: bool,
                          version: int | None) -> bool:
        if not self._current(ticket, Phase.AWAIT_RECONNECT):
            return False
        self._reported = self._version(version)
        self._authenticated = self._reconnected = authenticated is True
        self._confirmed = self._reported if self._reconnected else None
        if self._pending() is not None:
            self._phase = Phase.AWAIT_RESTORE
            self._warning = "restore_pending"
        else:
            self._finish()
        return True

    def observe_restore(self, ticket: Ticket, *, authenticated: bool, reported_adb: str | None) -> bool:
        if not self._current(ticket, Phase.AWAIT_RESTORE):
            return False
        owed = self._pending()
        after = confirm_restored(owed, expected_owner=ticket.owner, current_owner=self._owner,
                                 authenticated=authenticated, reported_adb=reported_adb)
        if owed is not None and after is not None:
            self._warning = "unconfirmed_restore_marker_retained"
            return True
        self._markers.pop(ticket.owner.target, None)
        if self._baseline is None:
            self._phase = Phase.CONNECTED
            self._warning = None
        else:
            self._finish(restored=reported_adb)
        return True

    def _fail_before_reconnect(self, message: str) -> None:
        self._primary_success = False
        self._warning = message
        if self._key is not None:
            self._failed |= {self._key}
        self._phase = Phase.AWAIT_RESTORE if self._pending() is not None else Phase.FAILED

    def _finish(self, restored: str | None = None) -> None:
        assert self._baseline is not None and self._key is not None
        if not self._primary_success:
            self._phase = Phase.FAILED
            self._warning = "fixture_upgrade_failed"
            return
        if not self._reconnected:
            # Restoration can succeed later without proving that the new Agent is paired.
            self._failed |= {self._key}
            self._phase = Phase.FAILED
            self._warning = "session_missing"
            return
        result = finish(self._baseline, self._key, current_owner=self._owner,
                        authenticated=self._reconnected,
                        remote_version=self._confirmed, primary_success=self._primary_success,
                        reported_adb=restored, failed=self._failed)
        self._failed = result.failed
        self._phase = Phase.UPGRADED if result.outcome is Outcome.UPGRADED else Phase.FAILED
        self._warning = result.reason
