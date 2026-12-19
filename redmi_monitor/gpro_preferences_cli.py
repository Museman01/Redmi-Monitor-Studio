"""Local JSON preference CLI; no OS apply, auto-connect or device operations.

Examples (path is always explicit):
  python -m redmi_monitor.gpro_preferences_cli --path prefs.json show
  python -m redmi_monitor.gpro_preferences_cli --path prefs.json set --theme dark
"""
from __future__ import annotations

import argparse
from dataclasses import replace
import json
import sys
from typing import Sequence

from .gpro_local_path import local_path, require_regular_or_missing
from .gpro_preferences import AppPreferences, Appearance, CloseBehavior, PreferenceError, PreferenceStore

_BOOL = {"on": True, "off": False}
_INTENT = {**_BOOL, "unset": None}


def _output(preferences: AppPreferences) -> str:
    return json.dumps({
        "theme": preferences.appearance.value,
        "close_behavior": preferences.close_behavior.value,
        "restore_on_connect": preferences.restore_on_connect,
        "autostart_intent": preferences.autostart_desired,
    }, ensure_ascii=False, sort_keys=True)


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Read or update an explicitly selected local preferences file (no OS or monitor changes).")
    parser.add_argument("--path", required=True, type=local_path, help="local JSON file to inspect or update")
    actions = parser.add_subparsers(dest="action", required=True)
    actions.add_parser("show", help="print stored preferences or defaults without writing")
    write = actions.add_parser("set", help="update one or more preferences in the selected file")
    write.add_argument("--theme", choices=[option.value for option in Appearance])
    write.add_argument("--close-behavior", choices=[option.value for option in CloseBehavior])
    write.add_argument("--restore-on-connect", choices=tuple(_BOOL))
    write.add_argument("--autostart-intent", choices=tuple(_INTENT))
    args = parser.parse_args(argv)
    edits: dict[str, object] = {}
    if args.action == "set":
        if args.theme is not None:
            edits["appearance"] = Appearance(args.theme)
        if args.close_behavior is not None:
            edits["close_behavior"] = CloseBehavior(args.close_behavior)
        if args.restore_on_connect is not None:
            edits["restore_on_connect"] = _BOOL[args.restore_on_connect]
        if args.autostart_intent is not None:
            edits["autostart_desired"] = _INTENT[args.autostart_intent]
        if not edits:
            parser.error("set requires at least one preference option")

    try:
        require_regular_or_missing(args.path)
        store = PreferenceStore(args.path)
        if store.load_error is not None:
            raise PreferenceError("could not load the selected preferences file; original retained")
        preferences = store.preferences
        if args.action == "set":
            preferences = replace(preferences, **edits)
            store.save(preferences)
    except (PreferenceError, ValueError) as error:
        print(f"Preferences unchanged: {error}", file=sys.stderr)
        return 2
    except OSError:
        print("Preferences unchanged: could not access the selected local file.", file=sys.stderr)
        return 2
    print(_output(preferences))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
