"""Edit portable shortcut drafts without registering keys or controlling devices."""
from __future__ import annotations

import argparse
import json
import sys
from typing import Sequence
from uuid import UUID

from .gpro_local_path import local_path
from .gpro_profile_backup import _write_new
from .gpro_profile_store import _read_existing
from .gpro_shortcut_policy import (
    ACTION_CHOICES, ShortcutBinding, add_binding, decode_bindings, encode_bindings, remove_binding,
)

_ACTIONS = tuple(value for value, _ in ACTION_CHOICES)
_MODS = ("Ctrl", "Alt", "Shift", "Win")
_MAX_ENTRIES = 128


def _load(path):
    if path is None:
        return ()
    raw = _read_existing(path)
    if len(raw) > 64 * 1024:
        raise ValueError("draft too large")
    data = json.loads(raw)
    if isinstance(data, dict) and set(data) == {"bindings"}:
        data = data["bindings"]
    if not isinstance(data, list) or len(data) > _MAX_ENTRIES:
        raise ValueError("invalid shortcut draft")
    bindings = decode_bindings(json.dumps(data))
    if len(bindings) != len(data) or len({binding.id for binding in bindings}) != len(bindings):
        raise ValueError("invalid shortcut draft")
    return bindings


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--file", type=local_path, help="existing draft, or omit for an empty draft")
    actions = parser.add_subparsers(dest="action", required=True)
    actions.add_parser("list", help="show saved drafts, not active OS bindings")
    add = actions.add_parser("add", help="create a new draft with one additional binding")
    add.add_argument("binding_id", type=UUID)
    add.add_argument("operation", choices=_ACTIONS)
    add.add_argument("key")
    add.add_argument("--mod", action="append", choices=_MODS, default=[])
    add.add_argument("--out", required=True, type=local_path)
    delete = actions.add_parser("remove", help="create a new draft without one saved binding")
    delete.add_argument("binding_id", type=UUID)
    delete.add_argument("--out", required=True, type=local_path)
    args = parser.parse_args(argv)
    try:
        bindings = _load(args.file)
        if args.action == "add":
            if len(bindings) >= _MAX_ENTRIES or len(args.key) > 16:
                raise ValueError("invalid binding")
            modifier = "+".join(mod for mod in _MODS if mod in args.mod) or "无"
            binding = ShortcutBinding(args.binding_id, args.operation, modifier, args.key)
            bindings = add_binding(bindings, binding)
        elif args.action == "remove":
            before = len(bindings)
            bindings = remove_binding(bindings, args.binding_id)
            if len(bindings) == before:
                raise ValueError("unknown binding")
        encoded = json.loads(encode_bindings(bindings))
        if args.action != "list":
            if len(json.dumps(encoded, ensure_ascii=True).encode("ascii")) > 64 * 1024:
                raise ValueError("draft too large")
            _write_new(args.out, {"bindings": encoded})
        print(json.dumps({"local_only": True, "os_registered": False, "bindings": encoded}, ensure_ascii=True))
    except (OSError, ValueError, TypeError, RecursionError):
        print("Could not update or inspect the shortcut draft; original files unchanged.", file=sys.stderr)
        return 2
    return 0
