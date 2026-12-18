"""Explain a saved profile under a hypothetical input and signal, without applying it."""
from __future__ import annotations

import argparse
import json
import sys
from typing import Sequence

from .gpro_codec import InputSource
from .gpro_local_path import local_path
from .gpro_picture_plan import plan_profile
from .gpro_profile_store import ProfileStore

_INPUTS = {"dp": InputSource.DP, "hdmi1": InputSource.HDMI1,
           "hdmi2": InputSource.HDMI2, "usb-c": InputSource.USB_C}


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--file", required=True, type=local_path)
    parser.add_argument("--profile", required=True)
    parser.add_argument("--source", choices=tuple(_INPUTS), required=True, help="hypothetical input")
    parser.add_argument("--signal", choices=("sdr", "hdr"), required=True, help="hypothetical signal")
    parser.add_argument("--include-backlight", action="store_true", help="include backlight in the explanation")
    args = parser.parse_args(argv)
    try:
        store = ProfileStore(args.file, readonly_existing=True)
        if store.load_error is not None:
            raise ValueError("invalid selected file")
        rows = [row for row in store.config["profiles"] if row["id"] == args.profile]
        if len(rows) != 1:
            raise ValueError("select exactly one profile")
        plan = plan_profile(rows[0]["settings"], source=_INPUTS[args.source],
                            include_backlight=args.include_backlight)
        matches = plan.picture_hdr == (args.signal == "hdr")
        report = {
            "simulation_only": True, "hardware_verified": False,
            "assumed_source": args.source, "assumed_signal": args.signal,
            "saved_mode_signal_family": "hdr" if plan.picture_hdr else "sdr",
            "profile_matches_assumed_signal": matches,
            "ordered_fields": [step.field for step in plan.steps] if matches else [],
            "skipped_fields": list(plan.skipped) if matches else [],
        }
        print(json.dumps(report, ensure_ascii=True))
        return 0
    except (OSError, ValueError, TypeError, KeyError, RecursionError):
        print("Could not read or plan the selected saved profile; no changes made.", file=sys.stderr)
        return 2
