"""In-memory fixture runner above the v1.0.6 scheduling decision.

Upstream ProfileCoordinator.swift at 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d,
blob a10e4c0b98aa3f6bad5b72ac2e07559203d6edf9. Upstream retains the
preceding profile across overlapping winners and restores at the end.
Conservative harness differences: requires a typed independent fixture for
all expected effects, suppresses current-window automation after a manual
override or disconnect, and invalidates unverified ownership. No actual
preset operations, retries, threads, persistence, timers, or I/O.
"""
from dataclasses import dataclass
from datetime import date, datetime, timedelta, tzinfo
from enum import Enum
from typing import Callable, Mapping

from .gpro_profiles import ScheduleRule, active_rule, local_minute
from .gpro_schedule import ActiveSchedule, ScheduleAction, decide_schedule

Effect = int | bool | str


@dataclass(frozen=True)
class PresetRequest:
    action: ScheduleAction
    profile_id: str
    endpoint: str
    generation: int
    expected: tuple[tuple[str, Effect], ...]


@dataclass(frozen=True)
class FixtureResult:
    request: PresetRequest
    acknowledged: bool
    independent_fixture: bool
    observed: Mapping[str, Effect]


class TickResult(str, Enum):
    UNCHANGED = "unchanged"
    SUPPRESSED = "suppressed"
    TRACKED = "tracked"
    APPLIED = "applied_verified_offline"
    RESTORED = "restored_verified_offline"
    ENDED = "ended"
    UNVERIFIED = "unverified"
    STALE = "stale"


def _verified(request: PresetRequest, result: FixtureResult) -> bool:
    if (result.request != request or result.acknowledged is not True
            or result.independent_fixture is not True or not request.expected):
        return False
    return all(key in result.observed and type(result.observed[key]) is type(value)
               and result.observed[key] == value for key, value in request.expected)


class FixtureScheduleRunner:
    def __init__(
        self, *, clock: Callable[[], datetime], zone: tzinfo,
        rules: tuple[ScheduleRule, ...], profiles: Mapping[str, Mapping[str, Effect]],
        result_callback: Callable[[PresetRequest], FixtureResult],
    ):
        self._clock = clock
        self._zone = zone
        self._rules = tuple(rules)
        self._profiles = {name: tuple(profile.items()) for name, profile in profiles.items()}
        self._callback = result_callback
        self._endpoint: str | None = None
        self._generation = 0
        self._blocked_windows: set[tuple[str, date]] = set()
        self._busy = False
        self.active_profile_id: str | None = None
        self.session: ActiveSchedule | None = None
        self.application_incomplete = False

    def connect(self, endpoint: str, *, verified_active_id: str | None = None) -> None:
        """The endpoint is an opaque authenticated-session identifier from fixtures."""
        if not endpoint:
            raise ValueError("authenticated fixture endpoint required")
        if self._endpoint is not None:
            self.disconnect()
        self._endpoint = endpoint
        self._generation += 1
        self.active_profile_id = (verified_active_id if verified_active_id in self._profiles else None)
        self.application_incomplete = False

    def _occurrence(self, rule: ScheduleRule, now: datetime, minute: int) -> tuple[str, date]:
        day = now.astimezone(self._zone).date()
        if rule.window.is_overnight and minute < rule.window.end_minute:
            day -= timedelta(days=1)
        return rule.id, day

    def _block_windows(self) -> None:
        now = self._clock()
        minute = local_minute(now, self._zone)
        self._blocked_windows.update(self._occurrence(rule, now, minute) for rule in self._rules
                                     if rule.enabled and rule.window.contains(minute))

    def disconnect(self) -> None:
        if self._endpoint is not None:
            self._block_windows()
        self._endpoint = None
        self._generation += 1
        self.session = None
        self.active_profile_id = None
        self.application_incomplete = False

    def manual_override(self, *, verified_active_id: str | None) -> None:
        """Called on user override; even unverifiable manual edits invalidate ownership."""
        self._block_windows()
        self._generation += 1
        self.session = None
        self.active_profile_id = (verified_active_id if verified_active_id in self._profiles
                                  and self._endpoint is not None else None)
        self.application_incomplete = verified_active_id is None

    def tick(self, *, write_gate_open: bool = False) -> TickResult:
        if self._busy or self._endpoint is None or not write_gate_open:
            return TickResult.UNCHANGED
        now = self._clock()
        minute = local_minute(now, self._zone)
        day = now.astimezone(self._zone).date()
        # Retain today's and yesterday's occurrence tokens for overnight windows.
        self._blocked_windows = {token for token in self._blocked_windows
                                 if token[1] >= day - timedelta(days=1)}
        wanted = active_rule(self._rules, minute)
        if wanted and self._occurrence(wanted, now, minute) in self._blocked_windows:
            return TickResult.SUPPRESSED
        # Do not restore a preset if prior effects became uncertain, not ours,
        # or already changed away from the scheduled target.
        if wanted is None and self.session and (self.application_incomplete or
                self.active_profile_id != self.session.applied_profile_id):
            self.session = None
            return TickResult.ENDED
        decision = decide_schedule(self._rules, minute, now, known_profile_ids=self._profiles.keys(),
                                   active_profile_id=self.active_profile_id, session=self.session,
                                   application_incomplete=self.application_incomplete, write_gate_open=True)
        if decision.action is ScheduleAction.NO_CHANGE:
            return TickResult.UNCHANGED
        if decision.action is ScheduleAction.TRACK_MATCH:
            self.session = decision.new_session
            return TickResult.TRACKED
        if decision.action is ScheduleAction.END:
            self.session = None
            return TickResult.ENDED
        profile_id = decision.profile_id
        assert profile_id is not None
        expected = self._profiles[profile_id]
        if not expected:
            return TickResult.UNVERIFIED
        self._generation += 1  # Each dispatch has its own non-reusable request identity.
        request = PresetRequest(decision.action, profile_id, self._endpoint, self._generation, expected)
        self._busy = True
        try:
            try:
                result = self._callback(request)
            except Exception:
                result = None
        finally:
            self._busy = False
        if request.generation != self._generation or request.endpoint != self._endpoint:
            return TickResult.STALE
        if not isinstance(result, FixtureResult) or not _verified(request, result):
            # A partial apply can change hardware despite no confirmation.
            self.active_profile_id = None
            self.application_incomplete = True
            self.session = None
            return TickResult.UNVERIFIED
        self.active_profile_id = profile_id
        self.application_incomplete = False
        self.session = decision.new_session
        return TickResult.RESTORED if decision.action is ScheduleAction.RESTORE else TickResult.APPLIED
