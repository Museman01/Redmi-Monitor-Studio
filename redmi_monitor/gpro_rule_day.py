"""Read-only report of saved rule priority for a specified local calendar day."""
from __future__ import annotations

import argparse
from datetime import date
from itertools import groupby
import json
import sys
from typing import Sequence

from .gpro_local_path import local_path, require_regular_or_missing
from .gpro_profile_store import ProfileStore, validate_config
from .gpro_profiles import ScheduleRule, ScheduleWindow, active_rule, format_minute


def evaluate_day(config: dict, day: date) -> dict:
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

    def outcomes(minute):
        winner = active_rule(rules, minute)
        enabled_matches = tuple(r.id for r in rules if r.enabled and r.window.contains(minute))
        return winner, enabled_matches

    segments = []
    count = 0
    for (winner, matches), group in groupby(range(1440), outcomes):
        start = next(group)
        end = start + 1 + sum(1 for _ in group)
        count += end - start if winner else 0
        segments.append({
            "start": format_minute(start), "end": "24:00" if end == 1440 else format_minute(end),
            "winner": winner.id if winner else None,
            "profile": profiles[winner.profile_id] if winner else None,
            "enabled_matches_in_saved_order": list(matches),
        })
    return {"day": day.isoformat(), "basis": "nominal_local_wall_clock", "dry_run": True,
            "matched_minutes": count, "unmatched_minutes": 1440 - count, "segments": segments}


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--file", type=local_path, required=True)
    parser.add_argument("--day", type=date.fromisoformat, required=True, metavar="YYYY-MM-DD")
    args = parser.parse_args(argv)
    try:
        require_regular_or_missing(args.file, missing=False)
        store = ProfileStore(args.file)
        if store.load_error is not None:
            raise ValueError("invalid profile store")
        print(json.dumps(evaluate_day(store.config, args.day), ensure_ascii=False, indent=2))
    except (OSError, ValueError, TypeError, OverflowError, RecursionError):
        print("Could not read a valid local profile library. No changes made.", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
