"""Pure scheduling reconciliation from GProCopilot v1.0.6 ProfileCoordinator.

Copyright (c) 2026 silenceLee; MIT, see third_party/gprocopilot/LICENSE.
A decision never applies a preset or persists state. The caller must perform
and verify the requested action and only then commit the new session state.
"""
from dataclasses import dataclass
from datetime import datetime
from enum import Enum
from typing import AbstractSet, Iterable

from .gpro_profiles import ScheduleRule, active_rule


class ScheduleAction(Enum):
    NO_CHANGE = "no_change"
    TRACK_MATCH = "track_match"
    APPLY = "apply"
    RESTORE = "restore"
    END = "end"


@dataclass(frozen=True)
class ActiveSchedule:
    rule_id: str
    previous_profile_id: str | None
    applied_profile_id: str
    started_at: datetime


@dataclass(frozen=True)
class ScheduleDecision:
    action: ScheduleAction
    profile_id: str | None = None
    new_session: ActiveSchedule | None = None


def decide_schedule(
    rules: Iterable[ScheduleRule],
    minute: int,
    now: datetime,
    *,
    known_profile_ids: AbstractSet[str],
    active_profile_id: str | None,
    session: ActiveSchedule | None = None,
    application_incomplete: bool = False,
    write_gate_open: bool,
    busy: bool = False,
) -> ScheduleDecision:
    """Return one intent under the caller's connection, identity and control gate."""
    if busy or not write_gate_open:
        return ScheduleDecision(ScheduleAction.NO_CHANGE, new_session=session)
    wanted = active_rule(rules, minute)
    if wanted is None:
        if session is None:
            return ScheduleDecision(ScheduleAction.NO_CHANGE)
        previous = session.previous_profile_id
        if previous is not None and previous in known_profile_ids:
            return ScheduleDecision(ScheduleAction.RESTORE, profile_id=previous)
        return ScheduleDecision(ScheduleAction.END)
    target = wanted.profile_id
    if (session is not None and session.rule_id == wanted.id
            and session.applied_profile_id == target):
        return ScheduleDecision(ScheduleAction.NO_CHANGE, new_session=session)
    if target not in known_profile_ids:
        return ScheduleDecision(ScheduleAction.NO_CHANGE, new_session=session)
    previous = session.previous_profile_id if session is not None else active_profile_id
    next_session = ActiveSchedule(wanted.id, previous, target, now)
    if active_profile_id != target or application_incomplete:
        return ScheduleDecision(ScheduleAction.APPLY, target, next_session)
    return ScheduleDecision(ScheduleAction.TRACK_MATCH, new_session=next_session)

