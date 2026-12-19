"""Explain a saved profile under a hypothetical input and signal, without applying it."""
from __future__ import annotations

import argparse
import json
import sys
from typing import Mapping, Sequence

from .gpro_codec import InputSource
from .gpro_local_path import local_path
from .gpro_picture_plan import plan_profile
from .gpro_profile_store import ProfileStore

_INPUTS = {"dp": InputSource.DP, "hdmi1": InputSource.HDMI1,
           "hdmi2": InputSource.HDMI2, "usb-c": InputSource.USB_C}


def _saved_profile(config: dict, id: str) -> Mapping[str, object]:
    rows = [row for row in config["profiles"] if row["id"] == id]
    if len(rows) != 1:
        raise ValueError("select exactly one profile")
    return rows[0]["settings"]


def _field_value(settings: Mapping[str, object], field: str) -> object:
    value = settings[field]
    if field == "rgbGains":
        # Compare and show only the raw channels this step actually uses.
        return {key: value[key] for key in ("red", "green", "blue")}
    return value


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--file", required=True, type=local_path)
    parser.add_argument("--profile", required=True, help="saved target profile")
    parser.add_argument("--from-profile", help="compare applicable fields against this saved baseline")
    parser.add_argument("--source", choices=tuple(_INPUTS), required=True, help="hypothetical input")
    parser.add_argument("--signal", choices=("sdr", "hdr"), required=True, help="hypothetical signal")
    parser.add_argument("--include-backlight", action="store_true", help="include backlight in the explanation")
    args = parser.parse_args(argv)
    try:
        store = ProfileStore(args.file, readonly_existing=True)
        if store.load_error is not None:
            raise ValueError("invalid selected file")
        config = store.config
        target = _saved_profile(config, args.profile)
        plan = plan_profile(target, source=_INPUTS[args.source], include_backlight=args.include_backlight)
        matches = plan.picture_hdr == (args.signal == "hdr")
        report = {
            "simulation_only": True, "hardware_verified": False,
            "assumed_source": args.source, "assumed_signal": args.signal,
            "saved_mode_signal_family": "hdr" if plan.picture_hdr else "sdr",
            "profile_matches_assumed_signal": matches,
            "ordered_fields": [step.field for step in plan.steps] if matches else [],
            "skipped_fields": list(plan.skipped) if matches else [],
        }
        if args.from_profile is not None:
            baseline = _saved_profile(config, args.from_profile)
            baseline_plan = plan_profile(
                baseline, source=_INPUTS[args.source], include_backlight=args.include_backlight)
            baseline_fields = {step.field for step in baseline_plan.steps}
            comparisons = []
            for step in plan.steps if matches else ():
                field = step.field
                desired = _field_value(target, field)
                if field not in baseline_fields:
                    comparisons.append({"field": field, "status": "baseline_not_applicable_or_unset",
                                        "saved_target": desired})
                else:
                    previous = _field_value(baseline, field)
                    comparisons.append({"field": field, "status": "unchanged" if previous == desired else "changed",
                                        "saved_baseline": previous, "saved_target": desired})
            report.update(
                comparison_basis="saved_values_only_not_a_write_filter",
                baseline_saved_mode_signal_family="hdr" if baseline_plan.picture_hdr else "sdr",
                field_comparisons=comparisons,
            )
        print(json.dumps(report, ensure_ascii=True))
        return 0
    except (OSError, ValueError, TypeError, KeyError, RecursionError):
        print("Could not read or plan the selected saved profile; no changes made.", file=sys.stderr)
        return 2
