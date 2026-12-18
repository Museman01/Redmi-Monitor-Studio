"""Read-only report of saved rule priority for a specified local calendar day."""
from __future__ import annotations

import argparse
from datetime import date, datetime, time, timedelta
import json
import sys
from typing import Sequence

from .gpro_local_path import local_path, require_regular_or_missing
from .gpro_profile_store import ProfileStore, validate_config
from .gpro_profiles import ScheduleRule, ScheduleWindow, format_minute
from .gpro_schedule import ScheduleAction, decide_schedule


REPORT_MAX_BYTES = 256 * 1024


class ReportTooLarge(ValueError):
    pass


def _encode(report: dict) -> str:
    return json.dumps(report, ensure_ascii=True, separators=(",", ":"))


def evaluate_day(config: dict, day: date, *, starting_profile: str | None = None) -> dict:
    """Evaluate nominal wall-clock labels; no DST, clock, device, or apply logic."""
    config = validate_config(config)
    profiles = {row["id"]: row["name"] for row in config["profiles"]}
    if len(profiles) != len(config["profiles"]):
        raise ValueError("duplicate profile identifiers")
    rules = tuple(ScheduleRule(row["id"], row["profileID"], ScheduleWindow(
        row["window"]["startMinute"], row["window"]["endMinute"]), row["enabled"])
        for row in config["rules"])
    if len({rule.id for rule in rules}) != len(rules):
        raise ValueError("duplicate rule identifiers")
    if any(rule.profile_id not in profiles for rule in rules):
        raise ValueError("a rule references an unavailable profile")

    if starting_profile is not None and starting_profile not in profiles:
        raise ValueError("unknown starting profile")
    known_profiles = frozenset(profiles)
    current = starting_profile
    session = None
    midnight = datetime.combine(day, time.min)

    starts: dict[int, list[int]] = {}
    ends: dict[int, list[int]] = {}
    for index, rule in enumerate(rules):
        if not rule.enabled:
            continue
        start, end = rule.window.start_minute, rule.window.end_minute
        intervals = ((0, end), (start, 1440)) if rule.window.is_overnight else ((start, end),)
        for low, high in intervals:
            if low < high:
                starts.setdefault(low, []).append(index)
                ends.setdefault(high, []).append(index)
    cuts = sorted({0, 1440, *starts, *ends})
    active: set[int] = set()
    active_id_chars = 0
    segments = []
    count = 0
    report = {"day": day.isoformat(), "basis": "nominal_local_wall_clock", "dry_run": True,
              "matched_minutes": 0, "unmatched_minutes": 1440, "segments": segments}
    if starting_profile is not None:
        report["transition_assumptions"] = "starts_at_midnight_without_session_assumes_success_never_runs"
    # Reserve enough for both counters to have four digits and a possible CRLF.
    remaining = REPORT_MAX_BYTES - len(_encode(report)) - 5
    for start, end in zip(cuts, cuts[1:]):
        for index in ends.get(start, ()):
            active.remove(index)
            active_id_chars -= len(rules[index].id)
        for index in starts.get(start, ()):
            active.add(index)
            active_id_chars += len(rules[index].id)
        winner = rules[max(active)] if active else None
        name = profiles[winner.profile_id] if winner else None
        # Every character occupies at least one ASCII byte, and a Unicode
        # character needs at most twelve escaped bytes. Bound before encoding.
        lower = active_id_chars + 3 * len(active)
        if winner is not None:
            lower += len(winner.id) + len(name)
        if lower > remaining:
            raise ReportTooLarge
        row = {
            "start": format_minute(start), "end": "24:00" if end == 1440 else format_minute(end),
            "winner": winner.id if winner else None, "profile": name,
            "enabled_matches_in_saved_order": [rules[index].id for index in sorted(active)],
        }
        if starting_profile is not None:
            # The sweep already established the same last-enabled winner that
            # decide_schedule would select from the full rule array.
            transition = decide_schedule(
                (winner,) if winner is not None else (), start,
                midnight + timedelta(minutes=start), known_profile_ids=known_profiles,
                active_profile_id=current, session=session, write_gate_open=True,
            )
            session = transition.new_session
            if transition.action in (ScheduleAction.APPLY, ScheduleAction.RESTORE):
                current = transition.profile_id
            if transition.action is not ScheduleAction.NO_CHANGE:
                lower += len(transition.profile_id or "") + len(current or "")
                if lower > remaining:
                    raise ReportTooLarge
                row["hypothetical_transition"] = {
                    "action": transition.action.value, "profile_id": transition.profile_id,
                    "assumed_active_profile_id": current,
                }
        remaining -= len(_encode(row)) + bool(segments)
        if remaining < 0:
            raise ReportTooLarge
        count += end - start if winner else 0
        segments.append(row)
    report.update(matched_minutes=count, unmatched_minutes=1440 - count)
    return report


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--file", type=local_path, required=True)
    parser.add_argument("--day", type=date.fromisoformat, required=True, metavar="YYYY-MM-DD")
    parser.add_argument("--assume-starting-profile", metavar="PROFILE_ID",
                        help="simulate apply/restore from this active profile, assuming every action succeeds")
    args = parser.parse_args(argv)
    try:
        require_regular_or_missing(args.file, missing=False)
        store = ProfileStore(args.file, readonly_existing=True)
        if store.load_error is not None:
            raise ValueError("invalid profile store")
        encoded = _encode(evaluate_day(store.config, args.day, starting_profile=args.assume_starting_profile))
        if len(encoded) + 2 > REPORT_MAX_BYTES:
            raise ReportTooLarge
        print(encoded)
    except ReportTooLarge:
        print(f"Dry-run report exceeds {REPORT_MAX_BYTES // 1024} KiB. No output written.", file=sys.stderr)
        return 2
    except (OSError, ValueError, TypeError, OverflowError, RecursionError):
        print("Could not read a valid local profile library. No changes made.", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
