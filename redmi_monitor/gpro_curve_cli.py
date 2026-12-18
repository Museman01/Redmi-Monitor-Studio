"""Review, reset, or add a sample to a saved local brightness curve without a monitor or OS settings."""
from __future__ import annotations

import argparse
import json
from math import isfinite
import sys
from typing import Sequence

from .gpro_brightness_policy import add_sample, calibrated_backlight, decode_store, encode_store, set_curve
from .gpro_local_path import local_path
from .gpro_profile_backup import _write_new
from .gpro_profile_store import _read_existing


def _unique(pairs):
    data = {}
    for name, value in pairs:
        if name in data:
            raise ValueError("duplicate curve field")
        data[name] = value
    return data


def _curves(raw: bytes):
    source = json.loads(raw, object_pairs_hook=_unique)
    store = decode_store(raw.decode("utf-8"))
    # The app decoder intentionally falls back to empty for corrupt data. A
    # transfer command must refuse that input instead of discarding its curves.
    if source != json.loads(encode_store(store)):
        raise ValueError("invalid or unsupported curve data")
    if any(bucket not in ("sdr", "hdr") for curves in store.values() for bucket in curves):
        raise ValueError("unsupported curve bucket")
    return store


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="gpro-copilot brightness-curve", description=__doc__)
    parser.add_argument("--file", required=True, type=local_path, help="explicit saved curve JSON file")
    parser.add_argument("--display", required=True, help="exact display key in the selected file")
    parser.add_argument("--bucket", required=True, choices=("sdr", "hdr"))
    commands = parser.add_subparsers(dest="action", required=True)
    commands.add_parser("show", help="compare the saved and default curve at five brightness points")
    reset = commands.add_parser("reset", help="make a new copy with only the selected curve reset")
    reset.add_argument("destination", type=local_path, help="explicit new JSON file (never overwrite)")
    sample = commands.add_parser("add-sample", help="merge an explicit sample into a new local copy")
    sample.add_argument("destination", type=local_path, help="explicit new JSON file (never overwrite)")
    sample.add_argument("--internal-percent", type=float, required=True)
    sample.add_argument("--backlight", type=int, required=True, help="external backlight 1–100")
    args = parser.parse_args(argv)
    try:
        store = _curves(_read_existing(args.file))
        if args.display not in store or args.bucket not in store[args.display]:
            raise ValueError("selected curve not present")
        curve = store[args.display][args.bucket]
        positions = (0, 25, 50, 75, 100)
        result = {"bucket": args.bucket, "saved_sample_count": len(curve)}
        defaults = [{"internal_percent": pct,
                     "default": calibrated_backlight((), pct / 100, args.bucket)}
                    for pct in positions]
        if args.action == "reset":
            # Reset can recover a structurally valid curve that cannot be
            # interpolated reliably, without evaluating its saved samples.
            updated = set_curve(store, args.display, args.bucket, ())
            _write_new(args.destination, json.loads(encode_store(updated)))
            result.update(reset_copy_saved=True, new_sample_count=0, default_curve=defaults)
        elif args.action == "add-sample":
            pct, backlight = args.internal_percent, args.backlight
            if not isfinite(pct) or not 0 <= pct <= 100 or not 1 <= backlight <= 100:
                raise ValueError("sample outside brightness domain")
            position = pct / 100
            learned = add_sample(curve, position, backlight)
            try:
                before = calibrated_backlight(curve, position, args.bucket)
            except (ValueError, ArithmeticError):
                # The sample may repair a numerically unstable old spline.
                before = None
            after = calibrated_backlight(learned, position, args.bucket)
            if after != backlight:
                raise ValueError("selected curve does not preserve the requested calibration point")
            result.update(sample_copy_saved=True, new_sample_count=len(learned),
                          sample={"internal_percent": pct, "before": before, "after": after})
            updated = set_curve(store, args.display, args.bucket, learned)
            _write_new(args.destination, json.loads(encode_store(updated)))
        else:
            result["comparison"] = [
                {**row, "saved": calibrated_backlight(curve, pct / 100, args.bucket)}
                for pct, row in zip(positions, defaults)
            ]
    except (OSError, ValueError, TypeError, RecursionError, ArithmeticError):
        print("Could not process the selected local curve. No existing file was changed.", file=sys.stderr)
        return 2
    print(json.dumps(result, ensure_ascii=True, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
