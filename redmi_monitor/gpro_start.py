"""Portable entry point for Redmi Monitor Studio's Python GProCopilot checkpoint."""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
import json
import sys
import time
from typing import Sequence


def offline_check() -> dict[str, object]:
    """Run the installed client with a strictly in-memory peer and no Tk."""
    from .gpro_live_read import reply_view
    from .gpro_read_evidence import Scope, from_reply
    from .gpro_live_read_fixture import (
        _FIXTURE_ADDRESS, _FIXTURE_CREDENTIALS, _FIXTURE_PORT, fixture_bridge,
    )

    bridge = fixture_bridge()
    scope_results = []
    closed = False

    def get_reply():
        deadline = time.monotonic() + 3
        while time.monotonic() < deadline:
            results = bridge.poll()
            if results:
                return results[-1]
            time.sleep(.005)
        raise RuntimeError("offline peer did not respond")

    try:
        bridge.connect(_FIXTURE_ADDRESS, _FIXTURE_PORT, _FIXTURE_CREDENTIALS)
        if not reply_view(get_reply())[1]:
            raise RuntimeError("fixture authentication failed")
        for page, field, expected in (
            ("overview", "is_desktop_source", True), ("picture", "brightness", 46),
            ("audio", "volume", 42), ("game", "signal_is_hdr", False),
            ("light", "light_mode", 2),
        ):
            revision = bridge.request(page)
            response = get_reply()
            _, ok, values, _ = reply_view(response)
            observed = values.get(field)
            if (not ok or response.state is None or response.state.selected != page
                    or type(observed) is not type(expected) or observed != expected):
                raise RuntimeError("offline scoped page check failed")
            if page == "overview" and "input_source" in values:
                raise RuntimeError("offline Desktop fixture exposed a stale connector")
            evidence = from_reply(response, Scope(page), observed_at=datetime.now(timezone.utc),
                                  current_revision=revision)
            safe = evidence.to_dict()
            if safe["scope"] != page or not any(row["observed"] is not None for row in safe["fields"]):
                raise RuntimeError("offline scoped evidence was not usable")
            if set(safe) != {"format_version", "scope", "observed_at_utc", "comparison", "fields"}:
                raise RuntimeError("offline evidence schema changed")
            scope_results.append(page)
        bridge.disconnect()
        response = get_reply()
        if response.action != "disconnect" or reply_view(response)[1:3] != (False, {}):
            raise RuntimeError("offline disconnect check failed")
    finally:
        bridge.close()
        closed = bridge.wait_closed(3)
    if not closed:
        raise RuntimeError("offline worker did not shut down")
    return {"ok": True, "simulation_only": True, "authentication": "fixture",
            "read_scopes": scope_results, "disconnect": "cleared"}


def main(argv: Sequence[str] | None = None) -> int:
    actual = list(sys.argv[1:] if argv is None else argv)
    if actual and actual[0] == "verify-agent-apk":
        from .gpro_agent_apk_cli import main as verify_apk_main
        return verify_apk_main(actual[1:])
    if actual and actual[0] == "identify-edid":
        from .gpro_edid_cli import main as edid_main
        return edid_main(actual[1:])
    if actual and actual[0] == "picture-wire-fixture":
        from .gpro_picture_wire_fixture import main as fixture_main
        return fixture_main(actual[1:])
    if actual and actual[0] == "inspect":
        from .gpro_inspect import main as inspect_main
        return inspect_main(actual[1:])
    if actual and actual[0] == "log-summary":
        from .gpro_log_summary import main as log_main
        return log_main(actual[1:])
    if actual and actual[0] == "compare-read":
        from .gpro_evidence_cli import main as compare_main
        return compare_main(actual[1:])
    if actual and actual[0] == "update-check":
        from .gpro_update_cli import main as update_main
        return update_main(actual[1:])
    if actual and actual[0] == "brightness-curve":
        from .gpro_curve_cli import main as curve_main
        return curve_main(actual[1:])
    if actual and actual[0] == "capture-profile-fixture":
        from .gpro_profile_capture_cli import main as capture_main
        return capture_main(actual[1:])
    if actual and actual[0] == "profiles":
        from .gpro_profiles_cli import main as profiles_main
        return profiles_main(actual[1:])
    if actual and actual[0] == "profile-backup":
        from .gpro_profile_backup import main as backup_main
        return backup_main(actual[1:])
    if actual and actual[0] == "rule-day":
        from .gpro_rule_day import main as rule_day_main
        return rule_day_main(actual[1:])
    if actual and actual[0] == "preferences":
        from .gpro_preferences_cli import main as preferences_main
        return preferences_main(actual[1:])
    if actual and actual[0] == "profile-plan":
        from .gpro_profile_plan_cli import main as profile_plan_main
        return profile_plan_main(actual[1:])
    if actual and actual[0] == "shortcuts":
        from .gpro_shortcuts_cli import main as shortcuts_main
        return shortcuts_main(actual[1:])
    if actual and actual[0] == "local-view":
        from .gpro_local_view import main as view_main
        return view_main(actual[1:])
    if actual and actual[0] == "exercise":
        from .gpro_exercise_cli import main as exercise_main
        return exercise_main(actual[1:])
    if actual and actual[0] == "demo":
        from .gpro_preview import main as demo_main
        return demo_main(actual[1:])
    parser = argparse.ArgumentParser(
        epilog="Commands: verify-agent-apk, picture-wire-fixture, identify-edid, inspect, log-summary, compare-read, brightness-curve, update-check, capture-profile-fixture, profiles, profile-backup, rule-day, preferences, demo, exercise, local-view, shortcuts, profile-plan. Use COMMAND --help for options.",
        description="Redmi Monitor Studio | portable Python GProCopilot checkpoint (no automatic discovery or writes).")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--demo", action="store_true", help="open the clearly labeled offline desktop demo")
    mode.add_argument("--read-only", action="store_true", help="open the manually selected already-paired monitor reader")
    mode.add_argument("--offline-check", action="store_true", help="check the installed read-only stack without a monitor")
    args = parser.parse_args(actual)
    if args.offline_check:
        try:
            result = offline_check()
        except (OSError, RuntimeError):
            print("Offline check failed; no monitor was contacted.", file=sys.stderr)
            return 2
        print(json.dumps(result, ensure_ascii=False, sort_keys=True))
        return 0
    if args.demo or args.read_only:
        if args.demo:
            from .gpro_preview import main as launch
        else:
            from .gpro_live_read import main as launch
        try:
            return launch([])
        except ImportError:
            print("Tk is not available; use --offline-check.", file=sys.stderr)
            return 2
        except Exception as exc:
            if exc.__class__.__name__ != "TclError":
                raise
            print("Tk could not open; use --offline-check.", file=sys.stderr)
            return 2
    parser.print_help()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
