"""Edit a deliberately selected local profile file; no monitor connection or scheduler."""
from __future__ import annotations

import argparse
from dataclasses import asdict
from datetime import datetime, timezone
import json
from pathlib import Path
import sys
from typing import Sequence

from .gpro_automation_view import AutomationPreferencesModel, ProfileError
from .gpro_local_path import local_path, require_regular_or_missing
from .gpro_profile_store import ProfileStore
from .gpro_profiles import parse_minute

_MAX_BYTES = 1024 * 1024
_REFERENCE_DATE = datetime(2001, 1, 1, tzinfo=timezone.utc)


def _load_settings(path: Path) -> dict[str, object]:
    def unique(pairs):
        obj = {}
        for key, value in pairs:
            if key in obj:
                raise ValueError("duplicate settings fields")
            obj[key] = value
        return obj

    require_regular_or_missing(path, missing=False)
    with path.open("rb") as stream:
        data = stream.read(_MAX_BYTES + 1)
    if len(data) > _MAX_BYTES:
        raise ValueError("settings file exceeds 1 MiB")
    settings = json.loads(data, object_pairs_hook=unique)
    if not isinstance(settings, dict):
        raise ValueError("settings file must contain one object")
    return settings


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="gpro-copilot profiles", description=__doc__)
    parser.add_argument("--file", type=local_path, required=True, help="explicit local profile JSON destination")
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("list", help="list profiles and rules without editing")
    imp = sub.add_parser("import", help="add an existing local settings JSON as a profile")
    imp.add_argument("profile_id")
    imp.add_argument("name")
    imp.add_argument("settings", type=local_path)
    clone = sub.add_parser("clone", help="copy a saved profile's settings to a new ID and name, without copying its rules")
    clone.add_argument("source_id")
    clone.add_argument("profile_id", help="new local profile ID")
    clone.add_argument("name", help="new profile name")
    rename = sub.add_parser("rename")
    rename.add_argument("profile_id")
    rename.add_argument("name")
    remove = sub.add_parser("remove", help="remove a local profile and its dependent rules")
    remove.add_argument("profile_id")
    remove.add_argument("--yes", action="store_true", required=True)
    rule = sub.add_parser("save-rule")
    rule.add_argument("rule_id")
    rule.add_argument("profile_id")
    rule.add_argument("start", help="HH:MM")
    rule.add_argument("end", help="HH:MM")
    rule.add_argument("--disabled", action="store_true")
    for command in ("enable-rule", "disable-rule", "remove-rule"):
        opt = sub.add_parser(command)
        opt.add_argument("rule_id")
        if command == "remove-rule":
            opt.add_argument("--yes", action="store_true", required=True)
    winner = sub.add_parser("rule-at", help="inspect which saved rule would win; never execute it")
    winner.add_argument("time", help="HH:MM")
    args = parser.parse_args(argv)
    try:
        require_regular_or_missing(args.file)
        store = ProfileStore(args.file)
    except (OSError, ValueError):
        print("The selected path is not a writable local profile file.", file=sys.stderr)
        return 2
    editor = AutomationPreferencesModel(store)
    if store.load_error is not None:
        print("Could not load the selected profile file; it was left unchanged.", file=sys.stderr)
        return 2
    now = (datetime.now(timezone.utc) - _REFERENCE_DATE).total_seconds()
    try:
        if args.command == "list":
            result = asdict(editor.view(chronological=True))
            result.pop("load_error")
        elif args.command == "rule-at":
            minute = parse_minute(args.time)
            if minute is None:
                raise ProfileError("time must be HH:MM")
            selected = editor.winning_rule(minute)
            result = {"matched": selected is not None, "rule_id": selected.id if selected else None,
                      "profile_id": selected.profile_id if selected else None}
        elif args.command == "import":
            if args.file.resolve() == args.settings.resolve():
                raise ProfileError("settings source must differ from the profile destination")
            editor.add_profile(args.profile_id, args.name, _load_settings(args.settings), updated_at=now)
            result = {"saved": True, "profile_id": args.profile_id}
        elif args.command == "clone":
            matches = [profile for profile in store.config["profiles"] if profile["id"] == args.source_id]
            if len(matches) != 1:
                print("Could not clone: the source profile ID must match exactly one saved profile.", file=sys.stderr)
                return 2
            editor.add_profile(args.profile_id, args.name, matches[0]["settings"], updated_at=now)
            result = {"saved": True, "profile_id": args.profile_id}
        elif args.command == "rename":
            result = {"saved": editor.rename_profile(args.profile_id, args.name, updated_at=now)}
        elif args.command == "remove":
            result = {"saved": editor.remove_profile(args.profile_id)}
        elif args.command == "save-rule":
            editor.save_rule(args.rule_id, args.profile_id, args.start, args.end, enabled=not args.disabled)
            result = {"saved": True, "rule_id": args.rule_id}
        elif args.command == "remove-rule":
            result = {"saved": editor.remove_rule(args.rule_id)}
        else:
            result = {"saved": editor.enable_rule(args.rule_id, args.command == "enable-rule")}
    except (OSError, ValueError, TypeError):
        print("Could not apply the requested local change; check the inputs and selected file.", file=sys.stderr)
        return 2
    print(json.dumps(result, ensure_ascii=False, sort_keys=True))
    return 1 if result.get("saved") is False else 0


if __name__ == "__main__":
    raise SystemExit(main())
