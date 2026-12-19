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
from .gpro_profile_backup import _SETTINGS, _write_new
from .gpro_profiles import ScheduleWindow, format_minute, parse_minute, validate_profile_settings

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


_COMPARE_MAX_BYTES = 64 * 1024


def _compare_json(config: dict, left_id: str, right_id: str) -> str:
    def lookup(id):
        found = [row["settings"] for row in config["profiles"] if row["id"] == id]
        if len(found) != 1:
            raise ProfileError("profile ID must match exactly one profile")
        return found[0]

    encoder = json.JSONEncoder(ensure_ascii=True, sort_keys=True, allow_nan=False,
                               separators=(",", ":"))
    left, right = lookup(left_id), lookup(right_id)
    chunks = ['{"differences":{']
    size = len(chunks[0]) + len("}}\r\n")  # Allow for translated Windows stdout.
    for key in sorted(left.keys() | right.keys()):
        before, after = key in left, key in right
        # JSON encodings preserve bool vs number, including inside RGB or
        # forward-compatible nested fields; ordinary Python equality does not.
        if before and after and encoder.encode(left[key]) == encoder.encode(right[key]):
            continue
        both = {"left": {"present": before}, "right": {"present": after}}
        if before:
            both["left"]["value"] = left[key]
        if after:
            both["right"]["value"] = right[key]

        def append(chunk):
            nonlocal size
            size += len(chunk)
            if size > _COMPARE_MAX_BYTES:
                raise ProfileError("comparison exceeds 64 KiB")
            chunks.append(chunk)

        if len(chunks) > 1:
            append(",")
        append(encoder.encode(key))
        append(":")
        for chunk in encoder.iterencode(both):
            append(chunk)
    return "".join(chunks) + "}}"


_EDITABLE_SETTINGS = (
    "backlight", "brightness", "contrast", "saturation", "hue", "sharpness",
    "localDimming", "dynamicDefinition", "responseTime", "colorSpace",
    "lowBlueLight", "gamma", "gammaOffset", "blackStretch", "hdmiRgbRange",
    "lightSensor",
)


def _edit_settings(store: ProfileStore, id: str, edits: Sequence[tuple[str, str]], *, now: float) -> dict:
    if not 1 <= len(edits) <= len(_EDITABLE_SETTINGS):
        raise ProfileError("expected a bounded list of saved setting assignments")
    config = store.config
    rows = [row for row in config["profiles"] if row["id"] == id]
    if len(rows) != 1:
        raise ProfileError("profile ID must match exactly one saved profile")
    values = {}
    for field, raw in edits:
        if field not in _EDITABLE_SETTINGS or field in values or len(raw) > 16:
            raise ProfileError("unsupported, duplicate or invalid saved setting assignment")
        value = json.loads(raw)
        expected = bool if field == "lightSensor" else int
        if type(value) is not expected:
            raise ProfileError("value has the wrong JSON type for the selected setting")
        values[field] = value
    row = rows[0]
    settings = row["settings"]
    changed = any(field not in settings or settings[field] != value for field, value in values.items())
    settings.update(values)
    validate_profile_settings(settings, require_backlight=False)
    if changed:
        row["updatedAt"] = now
        store.save(config)
    return {"saved": True, "changed": changed, "settings": values}


def _edit_setting(store: ProfileStore, id: str, field: str, raw: str, *, now: float) -> dict:
    result = _edit_settings(store, id, [(field, raw)], now=now)
    return {"saved": result["saved"], "changed": result["changed"],
            "field": field, "value": result["settings"][field]}


def _remove_preview(config: dict, profile_id: str) -> str:
    if sum(row["id"] == profile_id for row in config["profiles"]) != 1:
        raise ProfileError("profile ID must match exactly one saved profile")
    active = config.get("activeProfileID") == profile_id
    session = config.get("session") or {}
    session_action = ("clear_session" if session.get("appliedTargetID") == profile_id
                      else "clear_previous_profile" if session.get("previousProfileID") == profile_id
                      else "unchanged")
    report = {
        "dry_run": True,
        "remove_rule_ids": [row["id"] for row in config["rules"] if row["profileID"] == profile_id],
        "clear_active_profile": active,
        "clear_active_device_binding": active and config.get("activeDeviceIdentity") is not None,
        "reset_application_incomplete": active and config["applicationIncomplete"],
        "session_action": session_action,
    }
    encoded = json.dumps(report, ensure_ascii=True, sort_keys=True)
    if len(encoded) + 2 > 64 * 1024:
        raise ProfileError("deletion preview exceeds 64 KiB")
    return encoded


def _explain_profile_at(config: dict, winner, profile_id: str, minute: int) -> str:
    ids = [row["id"] for row in config["profiles"]]
    if ids.count(profile_id) != 1 or (winner is not None and ids.count(winner.profile_id) != 1):
        raise ProfileError("selected or winning profile is missing or ambiguous")
    rules = config["rules"]
    if len({row["id"] for row in rules}) != len(rules):
        raise ProfileError("saved rule identifiers must be unique")
    rows = []
    for priority, row in enumerate(rules, 1):
        if row["profileID"] != profile_id:
            continue
        window = ScheduleWindow(row["window"]["startMinute"], row["window"]["endMinute"])
        if not row["enabled"]:
            status = "disabled"
        elif not window.contains(minute):
            status = "outside_window"
        elif winner is not None and row["id"] == winner.id:
            status = "winner"
        else:
            status = "shadowed_by_later_rule"
        rows.append({"rule_id": row["id"], "priority": priority, "status": status})
    result = {
        "dry_run": True, "time": format_minute(minute),
        "selected_profile_wins": winner is not None and winner.profile_id == profile_id,
        "winning_rule_id": winner.id if winner else None,
        "winning_profile_id": winner.profile_id if winner else None,
        "selected_profile_rules": rows,
    }
    encoded = json.dumps(result, ensure_ascii=True, sort_keys=True)
    if len(encoded) + len("\r\n") > 64 * 1024:  # Allow for Windows stdout.
        raise ProfileError("selected-profile rule preview exceeds 64 KiB")
    return encoded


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
    compare = sub.add_parser("compare", help="show only differences in saved settings; never write")
    compare.add_argument("left_id")
    compare.add_argument("right_id")
    export = sub.add_parser("export", help="export only one profile's settings to a new JSON file")
    export.add_argument("profile_id")
    export.add_argument("destination", type=local_path, help="explicit new settings JSON file")
    setting = sub.add_parser("set-setting", help="change one validated saved picture value (does not apply it)")
    setting.add_argument("profile_id")
    setting.add_argument("field", choices=_EDITABLE_SETTINGS)
    setting.add_argument("value", help="JSON integer, or true/false for lightSensor")
    batch = sub.add_parser("set-settings", help="atomically edit saved settings; never apply them")
    batch.add_argument("profile_id")
    batch.add_argument("--set", dest="assignments", action="append", required=True, metavar="FIELD=VALUE")
    rename = sub.add_parser("rename")
    rename.add_argument("profile_id")
    rename.add_argument("name")
    preview = sub.add_parser("preview-remove", help="show deletion effects without changing the local file")
    preview.add_argument("profile_id")
    remove = sub.add_parser("remove", help="remove a local profile and its dependent rules")
    remove.add_argument("profile_id")
    remove.add_argument("--yes", action="store_true", required=True)
    rule = sub.add_parser("save-rule")
    rule.add_argument("rule_id")
    rule.add_argument("profile_id")
    rule.add_argument("start", help="HH:MM")
    rule.add_argument("end", help="HH:MM")
    rule.add_argument("--disabled", action="store_true")
    edit_rule = sub.add_parser("edit-rule", help="edit a saved rule without changing its priority or enabled state")
    edit_rule.add_argument("rule_id")
    edit_rule.add_argument("--profile", help="saved target profile ID")
    edit_rule.add_argument("--start", metavar="HH:MM")
    edit_rule.add_argument("--end", metavar="HH:MM")
    for command in ("enable-rule", "disable-rule", "remove-rule"):
        opt = sub.add_parser(command)
        opt.add_argument("rule_id")
        if command == "remove-rule":
            opt.add_argument("--yes", action="store_true", required=True)
    move = sub.add_parser("move-rule", help="move a saved rule without running it; later matching rules win")
    move.add_argument("rule_id")
    move.add_argument("direction", choices=("higher", "lower"),
                      help="higher moves later in saved order; lower moves earlier")
    winner = sub.add_parser("rule-at", help="inspect which saved rule would win; never execute it")
    winner.add_argument("time", help="HH:MM")
    winner.add_argument("--profile", help="explain how this saved profile fares at the selected time")
    args = parser.parse_args(argv)
    try:
        if args.command == "preview-remove" or (args.command == "rule-at" and args.profile is not None):
            store = ProfileStore(args.file, readonly_existing=True)
        else:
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
            if args.profile is not None:
                print(_explain_profile_at(store.config, selected, args.profile, minute))
                return 0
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
        elif args.command == "compare":
            try:
                encoded = _compare_json(store.config, args.left_id, args.right_id)
            except ProfileError as error:
                print(f"Could not compare profiles: {error}. No changes made.", file=sys.stderr)
                return 2
            print(encoded)
            return 0
        elif args.command == "export":
            matches = [profile for profile in store.config["profiles"] if profile["id"] == args.profile_id]
            if len(matches) != 1:
                print("Could not export: select exactly one saved profile by ID.", file=sys.stderr)
                return 2
            settings = {key: value for key, value in matches[0]["settings"].items() if key in _SETTINGS}
            if settings.get("rgbGains") is not None:
                settings["rgbGains"] = {key: settings["rgbGains"][key] for key in ("red", "green", "blue")}
            validate_profile_settings(settings, require_backlight=False)
            _write_new(args.destination, settings)
            result = {"exported": True}
        elif args.command == "set-setting":
            result = _edit_setting(store, args.profile_id, args.field, args.value, now=now)
        elif args.command == "set-settings":
            assignments = []
            for item in args.assignments:
                field, separator, value = item.partition("=")
                if not separator:
                    raise ProfileError("expected FIELD=VALUE")
                assignments.append((field, value))
            result = _edit_settings(store, args.profile_id, assignments, now=now)
        elif args.command == "rename":
            result = {"saved": editor.rename_profile(args.profile_id, args.name, updated_at=now)}
        elif args.command == "preview-remove":
            print(_remove_preview(store.config, args.profile_id))
            return 0
        elif args.command == "remove":
            result = {"saved": editor.remove_profile(args.profile_id)}
        elif args.command == "save-rule":
            editor.save_rule(args.rule_id, args.profile_id, args.start, args.end, enabled=not args.disabled)
            result = {"saved": True, "rule_id": args.rule_id}
        elif args.command == "edit-rule":
            result = editor.edit_rule(args.rule_id, profile_id=args.profile, start=args.start, end=args.end)
        elif args.command == "move-rule":
            matches = [rule for rule in store.config["rules"] if rule["id"] == args.rule_id]
            if len(matches) != 1:
                print("Could not move: rule ID must match exactly one saved rule.", file=sys.stderr)
                return 2
            offset = 1 if args.direction == "higher" else -1
            result = {"saved": editor.move_rule(args.rule_id, offset)}
        elif args.command == "remove-rule":
            result = {"saved": editor.remove_rule(args.rule_id)}
        else:
            result = {"saved": editor.enable_rule(args.rule_id, args.command == "enable-rule")}
    except (OSError, ValueError, TypeError, RecursionError):
        print("Could not apply the requested local change; check the inputs and selected file.", file=sys.stderr)
        return 2
    print(json.dumps(result, ensure_ascii=args.command == "edit-rule", sort_keys=True))
    return 1 if result.get("saved") is False else 0


if __name__ == "__main__":
    raise SystemExit(main())
