"""Evaluate a saved upstream macOS release manifest locally; never fetch or install."""
from __future__ import annotations

import argparse
import json
import sys
import time
from typing import Sequence

from .gpro_local_path import local_path
from .gpro_profile_store import _read_existing
from .gpro_update_manifest import asset_metadata_eligible, parse_manifest
from .gpro_update_policy import AppVersion, UpdatePolicy, allows_automatic_check, is_ignored


def _version(raw: str) -> str:
    parsed = AppVersion.parse(raw) if len(raw) <= 128 else None
    if parsed is None:
        raise argparse.ArgumentTypeError("invalid build version")
    return parsed.display_string


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="gpro-copilot update-check", description=__doc__)
    parser.add_argument("--manifest", required=True, type=local_path, help="explicit saved upstream manifest JSON")
    parser.add_argument("--current-version", required=True, type=_version, help="version to compare (not auto-detected)")
    parser.add_argument("--automatic", action="store_true", help="evaluate automatic policy rather than a manual check")
    parser.add_argument("--auto-disabled", action="store_true")
    parser.add_argument("--ignored-version", type=_version)
    parser.add_argument("--last-checked-at", type=float, metavar="UNIX_SECONDS")
    parser.add_argument("--rate-limit-until", type=float, metavar="UNIX_SECONDS")
    parser.add_argument("--now", type=float, metavar="UNIX_SECONDS", help="deterministic policy time")
    args = parser.parse_args(argv)
    now = time.time() if args.now is None else args.now
    policy = UpdatePolicy(args.current_version, auto_check_enabled=not args.auto_disabled,
                          ignored_version=args.ignored_version, last_checked_at=args.last_checked_at,
                          rate_limit_until=args.rate_limit_until)
    try:
        # Validate optional clocks even when a manual check ignores those gates.
        allows_automatic_check(now=now, last_checked_at=args.last_checked_at,
                               rate_limit_until=args.rate_limit_until)
        state, request = policy.begin(now, user_initiated=not args.automatic)
        result = {"offline": True, "channel": "upstream_macos_metadata",
                  "checked": request is not None, "current_version": args.current_version}
        if request is None:
            if args.auto_disabled:
                reason = "automatic_disabled"
            elif args.rate_limit_until is not None and now < args.rate_limit_until:
                reason = "rate_limit"
            else:
                reason = "check_interval"
            result.update(status="skipped", reason=reason)
        else:
            manifest = parse_manifest(_read_existing(args.manifest))
            if manifest is not None and len(manifest.version) > 128:
                raise ValueError("release version too long")
            release_version = manifest.version if manifest else None
            state = state.succeeded(request, release_version)
            result.update(status=state.status.value, release_version=release_version,
                          asset_has_eligible_metadata=asset_metadata_eligible(manifest) if manifest else False)
            if manifest is None:
                result["reason"] = "no_stable_release"
            else:
                latest = AppVersion.parse(manifest.version)
                current = AppVersion.parse(args.current_version)
                if (args.automatic and latest is not None and current is not None
                        and latest > current and is_ignored(latest, args.ignored_version)):
                    result["reason"] = "ignored_version"
    except (OSError, ValueError, TypeError, OverflowError, RecursionError):
        print("Could not evaluate the selected local release manifest or policy arguments.", file=sys.stderr)
        return 2
    print(json.dumps(result, ensure_ascii=True, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
