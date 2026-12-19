"""Allowlisted, privacy-minimal export model for a selected read-only page.

Inputs are already projected by gpro_dashboard following gpro_live_read_bridge.
This module neither requests data nor writes a file. A UI can call to_json only
from its explicit save flow and write the result to a user-selected destination.
No target identifiers, mode/port IDs, capabilities, endpoints, raw payloads,
credentials, filenames, error text, or session counters are exported.
"""
from __future__ import annotations

from dataclasses import dataclass
from datetime import datetime, timezone
from enum import Enum
import json
from typing import TYPE_CHECKING, Mapping

from .gpro_read_controller import Connection

if TYPE_CHECKING:
    from .gpro_live_read_bridge import Reply


class Scope(str, Enum):
    OVERVIEW = "overview"
    PICTURE = "picture"
    AUDIO = "audio"
    GAME = "game"
    LIGHT = "light"


class Comparison(str, Enum):
    PASS = "pass"
    UNKNOWN = "unknown"
    MISMATCH = "mismatch"


# A None bound denotes a true boolean, not its numerical representation.
_RANGE = {
    Scope.OVERVIEW: {
        "signal_is_hdr": None, "backlight": (1, 100), "volume": (0, 100), "muted": None,
    },
    Scope.PICTURE: {
        "backlight": (1, 100), "brightness": (0, 100), "contrast": (0, 100),
        "saturation": (0, 100), "local_dimming": (0, 3),
    },
    Scope.AUDIO: {
        "volume": (0, 100), "muted": None, "dap_surround": (0, 10),
        "eq_band120": (-10, 10), "eq_band500": (-10, 10),
        "eq_band1500": (-10, 10), "eq_band4500": (-10, 10), "eq_band10000": (-10, 10),
    },
    Scope.GAME: {"freesync": None, "signal_is_hdr": None},
    Scope.LIGHT: {"light_illumination": (0, 14)},
}


def _validated(value: object, limits: tuple[int, int] | None) -> bool | int | None:
    if limits is None:
        return value if type(value) is bool else None
    return value if type(value) is int and limits[0] <= value <= limits[1] else None


def _check(observed: bool | int | None, expected: bool | int | None) -> Comparison:
    if observed is None or expected is None:
        return Comparison.UNKNOWN
    return Comparison.PASS if observed == expected else Comparison.MISMATCH


@dataclass(frozen=True)
class FieldEvidence:
    field: str
    observed: int | bool | None
    expected: int | bool | None

    @property
    def comparison(self) -> Comparison:
        return _check(self.observed, self.expected)


@dataclass(frozen=True)
class ReadEvidence:
    scope: Scope
    observed_at: datetime
    fields: tuple[FieldEvidence, ...]

    def to_dict(self) -> dict[str, object]:
        """Whitelist again at serialization; do not serialize dataclasses generically."""
        scope = Scope(self.scope)
        timestamp = _utc(self.observed_at)
        slots = _RANGE[scope]
        values = {row.field: (row.observed, row.expected)
                  for row in self.fields if type(row.field) is str and row.field in slots}
        rows = []
        assessed = []
        for field, bounds in slots.items():
            value, expectation = values.get(field, (None, None))
            observed = _validated(value, bounds)
            expected = _validated(expectation, bounds)
            comparison = _check(observed, expected)
            if expected is not None:
                assessed.append(comparison)
            rows.append({"field": field, "observed": observed, "expected": expected,
                         "comparison": comparison.value})
        aggregate = (
            Comparison.MISMATCH if Comparison.MISMATCH in assessed else
            Comparison.PASS if assessed and all(status is Comparison.PASS for status in assessed)
            else Comparison.UNKNOWN
        )
        return {
            "format_version": 1,
            "scope": scope.value,
            "observed_at_utc": timestamp.isoformat(timespec="seconds").replace("+00:00", "Z"),
            "comparison": aggregate.value,
            "fields": rows,
        }

    def to_json(self) -> str:
        return json.dumps(self.to_dict(), ensure_ascii=False, indent=2, allow_nan=False) + "\n"


def _utc(value: datetime) -> datetime:
    if not isinstance(value, datetime) or value.utcoffset() is None:
        raise ValueError("observation timestamp must have an explicit UTC offset")
    return value.astimezone(timezone.utc)


def capture(scope: Scope, observed: Mapping[str, object], *, observed_at: datetime,
            expected: Mapping[str, object] | None = None) -> ReadEvidence:
    """Create evidence from one caller-selected, already scoped observation."""
    scope = Scope(scope)
    offsets = _utc(observed_at)
    goals = expected if expected is not None else {}
    if any(key not in _RANGE[scope] for key in goals):
        raise ValueError("comparison includes a field not allowed in this scope")
    if any(_validated(value, _RANGE[scope][key]) is None for key, value in goals.items()):
        raise ValueError("comparison includes an invalid expectation")
    rows = tuple(FieldEvidence(field, _validated(observed.get(field), bounds),
                               _validated(goals.get(field), bounds))
                 for field, bounds in _RANGE[scope].items())
    return ReadEvidence(scope, offsets, rows)


def from_reply(reply: Reply, selected: Scope, *, observed_at: datetime,
               expected: Mapping[str, object] | None = None,
               current_revision: tuple[int, int]) -> ReadEvidence:
    """Use only a current, completed refresh for the selected scope.

    The generation/revision stamp stays in memory only. Stale, disconnected or
    failed replies create unknown rows and never preserve prior measurements.
    """
    selected = Scope(selected)
    state = reply.state
    current = (
        current_revision == (reply.generation, reply.revision)
        and reply.action == "page"
        and reply.error is None and state is not None
        and state.connection is Connection.CONNECTED
        and state.selected == selected.value and state.page.view.page == selected.value
        and not state.refreshing and state.error is None
    )
    projected = state.page.values if current else {}
    return capture(selected, projected, observed_at=observed_at, expected=expected)

