"""Portable local transfer of named picture profiles and schedule rules.

Separate from profile editing and the launcher. Backup/restore/import always
create a new file, never overwrite or merge into the source or active file.
A transferred library excludes device baseline/active session bindings and
never applies rules or runs a schedule. No OS or monitor integration.
"""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import stat
import sys
import tempfile
from typing import Mapping, Sequence

from .gpro_local_path import local_path, require_regular_or_missing
from .gpro_profile_store import ProfileStoreError, _read_existing, validate_config

_FORMAT = "redmi-monitor-studio.profile-library"
_VERSION = 1
_MAX_BYTES = 1024 * 1024
_SETTINGS = frozenset({
    "pictureMode", "lightSensor", "backlight", "brightness", "contrast", "saturation", "hue",
    "sharpness", "colorTemp", "rgbGains", "localDimming", "dynamicDefinition", "responseTime",
    "colorSpace", "hdrToneMapping", "freesync", "lowBlueLight", "gamma", "gammaOffset",
    "blackStretch", "hdmiRgbRange",
})


def _unique(pairs):
    value = {}
    for key, item in pairs:
        if key in value:
            raise ProfileStoreError("duplicate JSON keys")
        value[key] = item
    return value


def _invalid_constant(_: str):
    raise ProfileStoreError("nonfinite JSON number")


def _read(path: Path) -> object:
    require_regular_or_missing(path, missing=False)
    flags = os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
    flags |= getattr(os, "O_BINARY", 0)
    fd = os.open(path, flags)
    with os.fdopen(fd, "rb") as source:
        opened = os.fstat(source.fileno())
        selected = path.lstat()
        if not stat.S_ISREG(opened.st_mode) or not stat.S_ISREG(selected.st_mode):
            raise ProfileStoreError("input must be a regular file")
        if (opened.st_dev, opened.st_ino) != (selected.st_dev, selected.st_ino):
            raise ProfileStoreError("selected file changed while opening")
        raw = source.read(_MAX_BYTES + 1)
    if len(raw) > _MAX_BYTES:
        raise ProfileStoreError("file exceeds 1 MiB")
    return json.loads(raw, object_pairs_hook=_unique, parse_constant=_invalid_constant)


def _shape(path: Path) -> None:
    require_regular_or_missing(path)
    try:
        path.lstat()
    except FileNotFoundError:
        return
    raise ProfileStoreError("destination already exists; select a new file")


def _write_new(path: Path, data: Mapping[str, object]) -> None:
    """Write complete bytes to a sibling, then link once without replacing."""
    _shape(path)
    raw = (json.dumps(data, ensure_ascii=False, allow_nan=False, sort_keys=True) + "\n").encode()
    if len(raw) > _MAX_BYTES:
        raise ProfileStoreError("output exceeds 1 MiB")
    fd, name = tempfile.mkstemp(prefix=".gpro-library-", dir=path.parent)
    draft = Path(name)
    try:
        with os.fdopen(fd, "wb") as output:
            output.write(raw)
            output.flush()
            os.fsync(output.fileno())
        # Unlike replace() or checking then rename, this fails if another process
        # has claimed the destination. A file system without hard links fails safely.
        os.link(draft, path)
    finally:
        draft.unlink(missing_ok=True)


def _portable(raw: object, *, strict: bool) -> dict[str, object]:
    config = validate_config(raw)
    profiles = []
    rules = []
    names: set[str] = set()
    profile_ids: set[str] = set()
    rule_ids: set[str] = set()
    for row in config["profiles"]:
        id = row["id"]
        name = row["name"].strip()
        folded = name.casefold()
        if id in profile_ids or folded in names or id != id.strip():
            raise ProfileStoreError("duplicate or non-canonical profile id/name")
        profile_ids.add(id)
        names.add(folded)
        settings = {key: item for key, item in row["settings"].items() if key in _SETTINGS}
        if settings.get("rgbGains") is not None:
            settings["rgbGains"] = {key: settings["rgbGains"][key] for key in ("red", "green", "blue")}
        profiles.append({"id": id, "name": name, "updatedAt": row["updatedAt"], "settings": settings})
    for row in config["rules"]:
        id = row["id"]
        if id in rule_ids or id != id.strip():
            raise ProfileStoreError("duplicate or non-canonical rule id")
        if row["profileID"] not in profile_ids:
            raise ProfileStoreError("schedule references a missing profile")
        rule_ids.add(id)
        rules.append({"id": id, "profileID": row["profileID"], "enabled": row["enabled"],
                      "window": {key: row["window"][key] for key in ("startMinute", "endMinute")}})
    projected = {"profiles": profiles, "rules": rules, "applicationIncomplete": False}
    if strict and projected != config:
        raise ProfileStoreError("unexpected or nonportable data in archive")
    return projected


def _unpack(raw: object) -> dict[str, object]:
    if (not isinstance(raw, dict) or set(raw) != {"format", "version", "library"}
            or raw["format"] != _FORMAT or type(raw["version"]) is not int or raw["version"] != _VERSION):
        raise ProfileStoreError("unsupported backup format")
    return _portable(raw["library"], strict=True)


def _result(command: str, library: dict[str, object]) -> dict[str, object]:
    return {"action": command, "profiles": len(library["profiles"]), "rules": len(library["rules"]),
            "device_state_transferred": False}


def backup(source: Path, destination: Path) -> dict[str, object]:
    _shape(destination)
    library = _portable(_read(source), strict=False)
    _write_new(destination, {"format": _FORMAT, "version": _VERSION, "library": library})
    return _result("backup", library)


def restore(source: Path, destination: Path) -> dict[str, object]:
    _shape(destination)
    library = _unpack(_read(source))
    _write_new(destination, library)
    return _result("restore", library)


def import_config(source: Path, destination: Path) -> dict[str, object]:
    _shape(destination)
    library = _portable(_read(source), strict=False)
    _write_new(destination, library)
    return _result("import-config", library)


def inspect(source: Path) -> dict[str, object]:
    return _result("inspect", _unpack(_read(source)))


class _NonportableMergeBase(ProfileStoreError):
    """Merging would discard saved fields other than documented runtime state."""


def _read_merge_input(path: Path) -> object:
    return json.loads(_read_existing(path), object_pairs_hook=_unique,
                      parse_constant=_invalid_constant)


def _merge_base(path: Path) -> dict[str, object]:
    raw = validate_config(_read_merge_input(path))
    base = _portable(raw, strict=False)
    runtime_fields = {"activeProfileID", "activeDeviceIdentity", "baseline", "session"}
    expected_base = {key: value for key, value in raw.items() if key not in runtime_fields}
    expected_base["applicationIncomplete"] = False
    if base != expected_base:
        raise _NonportableMergeBase("merge base contains nonportable saved data")
    return base


def _ordered_rules(saved: list, added: list, priority: str) -> list:
    if priority == "higher":
        return [*saved, *added]
    if priority == "lower":
        return [*added, *saved]
    raise ProfileStoreError("expected higher or lower rule priority")


def merge_profile(base_path: Path, archive_path: Path, destination: Path,
                  profile_id: str, *, priority: str) -> dict[str, object]:
    """Copy one archived profile and its rules into a new portable library."""
    _shape(destination)
    base = _merge_base(base_path)
    incoming = _unpack(_read_merge_input(archive_path))
    selected = [row for row in incoming["profiles"] if row["id"] == profile_id]
    if len(selected) != 1:
        raise ProfileStoreError("selected profile not found in archive")
    added = [rule for rule in incoming["rules"] if rule["profileID"] == profile_id]
    rules = _ordered_rules(base["rules"], added, priority)
    combined = _portable({"profiles": [*base["profiles"], *selected], "rules": rules,
                          "applicationIncomplete": False}, strict=True)
    _write_new(destination, combined)
    result = _result("merge-profile", combined)
    result.update(added_profiles=1, added_rules=len(added), imported_rule_priority=priority)
    return result


def merge_rule(base_path: Path, archive_path: Path, destination: Path,
               rule_id: str, target_id: str, *, priority: str) -> dict[str, object]:
    """Copy one archived rule to an existing target profile, never its settings."""
    _shape(destination)
    base = _merge_base(base_path)
    incoming = _unpack(_read_merge_input(archive_path))
    selected = [rule for rule in incoming["rules"] if rule["id"] == rule_id]
    if len(selected) != 1 or not any(row["id"] == target_id for row in base["profiles"]):
        raise ProfileStoreError("select an archived rule and an existing base profile")
    added = [{**selected[0], "profileID": target_id}]
    combined = _portable({**base, "rules": _ordered_rules(base["rules"], added, priority)}, strict=True)
    _write_new(destination, combined)
    result = _result("merge-rule", combined)
    result.update(added_profiles=0, added_rules=1, imported_rule_priority=priority)
    return result


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    actions = {"backup": backup, "restore": restore, "import-config": import_config}
    for name in actions:
        action = commands.add_parser(name, help=f"{name} to a new local file; never overwrite")
        action.add_argument("source", type=local_path, help="explicit existing source")
        action.add_argument("destination", type=local_path, help="explicit new destination")
    view = commands.add_parser("inspect", help="validate an archive and print counts without writing")
    view.add_argument("source", type=local_path)
    merge = commands.add_parser("merge-profile", help="copy one archived profile and its rules into a new local library")
    merge.add_argument("base", type=local_path, help="existing saved base library")
    merge.add_argument("archive", type=local_path, help="an existing portable archive")
    merge.add_argument("profile_id", help="exact profile ID in archive")
    merge.add_argument("destination", type=local_path, help="explicit new output file (never overwrite)")
    merge.add_argument("--priority", required=True, choices=("higher", "lower"),
                       help="place imported rules after or before all base rules")
    rule = commands.add_parser("merge-rule", help="copy one archived schedule to an existing base profile")
    rule.add_argument("base", type=local_path, help="existing saved base library")
    rule.add_argument("archive", type=local_path, help="an existing portable archive")
    rule.add_argument("rule_id", help="exact rule ID in archive")
    rule.add_argument("destination", type=local_path, help="explicit new output file (never overwrite)")
    rule.add_argument("--target-profile", required=True, help="exact existing profile ID in base")
    rule.add_argument("--priority", required=True, choices=("higher", "lower"),
                      help="place the imported rule after or before all base rules")
    args = parser.parse_args(argv)
    try:
        if args.action == "inspect":
            result = inspect(args.source)
        elif args.action == "merge-profile":
            result = merge_profile(args.base, args.archive, args.destination, args.profile_id,
                                   priority=args.priority)
        elif args.action == "merge-rule":
            result = merge_rule(args.base, args.archive, args.destination, args.rule_id,
                                args.target_profile, priority=args.priority)
        else:
            result = actions[args.action](args.source, args.destination)
    except _NonportableMergeBase:
        print("Base library has unsupported saved data. Neither input was changed.", file=sys.stderr)
        return 2
    except (OSError, ValueError, TypeError, OverflowError, RecursionError):
        print("No destination was written. Check the source format and use a new local destination.", file=sys.stderr)
        return 2
    print(json.dumps(result, ensure_ascii=False, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
