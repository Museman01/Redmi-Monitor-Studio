"""Compare a saved read snapshot with separately recorded operator observations."""
from __future__ import annotations

import argparse
from datetime import datetime
import json
import sys
from typing import Sequence

from .gpro_local_path import local_path
from .gpro_profile_store import _read_existing
from .gpro_read_evidence import Scope, capture


def _unique(rows):
    result = {}
    for key, value in rows:
        if key in result:
            raise ValueError("duplicate field")
        result[key] = value
    return result


def _read(path):
    return json.loads(_read_existing(path), object_pairs_hook=_unique)


def compare_saved_read(report: object, expected: object) -> dict[str, object]:
    if type(report) is not dict or type(report.get("format_version")) is not int:
        raise ValueError("not a supported snapshot")
    if report["format_version"] != 1:
        raise ValueError("not a supported snapshot")
    if type(expected) is not dict or not expected:
        raise ValueError("supply at least one independent comparison value")
    scope = Scope(report["scope"])
    raw_time = report["observed_at_utc"]
    if type(raw_time) is not str or len(raw_time) != 20 or not raw_time.endswith("Z"):
        raise ValueError("not a UTC observation timestamp")
    stamp = datetime.fromisoformat(raw_time[:-1] + "+00:00")
    rows = report["fields"]
    if type(rows) is not list or len(rows) > 16:
        raise ValueError("not a supported field list")
    observed, previous = {}, {}
    for row in rows:
        if type(row) is not dict or type(row.get("field")) is not str or row["field"] in observed:
            raise ValueError("not a unique observed field")
        field = row["field"]
        observed[field] = row["observed"]
        if row["expected"] is not None:
            previous[field] = row["expected"]
    # Recreate the current export version to reject extra keys, forged
    # comparisons, unsupported values, reordered or missing schema fields.
    original = capture(scope, observed, observed_at=stamp, expected=previous).to_dict()
    if original != report:
        raise ValueError("snapshot does not match the exported v1 schema")
    compared = capture(scope, observed, observed_at=stamp, expected=expected).to_dict()
    return {
        "scope": compared["scope"],
        "observed_at_utc": compared["observed_at_utc"],
        "comparison": compared["comparison"],
        "fields": [row for row in compared["fields"] if row["field"] in expected],
        "physical_acceptance_verified": False,
        "provenance": "saved_file_and_operator_values_not_independently_verified",
    }


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="gpro-copilot compare-read", description=__doc__)
    parser.add_argument("--report", required=True, type=local_path, help="existing exported read report")
    parser.add_argument("--expected", required=True, type=local_path,
                        help="local JSON object of separately observed field values")
    args = parser.parse_args(argv)
    try:
        result = compare_saved_read(_read(args.report), _read(args.expected))
    except (OSError, ValueError, KeyError, TypeError, RecursionError, OverflowError):
        print("Could not compare the selected read snapshot and expected values.", file=sys.stderr)
        return 2
    print(json.dumps(result, ensure_ascii=True, sort_keys=True, allow_nan=False))
    return 0
