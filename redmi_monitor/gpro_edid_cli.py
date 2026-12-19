"""Identify registry candidates from one explicitly selected saved binary EDID."""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import stat
import sys
from typing import Sequence

from .gpro_identity import G_PRO_27U, G_PRO_27U_2026, parse_edid_identity, resolve_model
from .gpro_local_path import local_path

_BLOCK = 128
_MAX_EDID = 256 * _BLOCK
_HEADER = bytes.fromhex("00 ff ff ff ff ff ff 00")


def read_saved_edid(path: Path) -> bytes:
    before = path.lstat()
    if not stat.S_ISREG(before.st_mode) or not _BLOCK <= before.st_size <= _MAX_EDID:
        raise ValueError("expected a bounded regular file")
    flags = os.O_RDONLY | getattr(os, "O_BINARY", 0) | getattr(os, "O_NOFOLLOW", 0)
    flags |= getattr(os, "O_NONBLOCK", 0)
    with os.fdopen(os.open(path, flags), "rb") as source:
        opened = os.fstat(source.fileno())
        if (not stat.S_ISREG(opened.st_mode) or not os.path.samestat(before, opened)
                or not _BLOCK <= opened.st_size <= _MAX_EDID):
            raise ValueError("selected file changed before open")
        raw = source.read(_MAX_EDID + 1)
        after = os.fstat(source.fileno())
        latest = path.lstat()
        if (after.st_mtime_ns != opened.st_mtime_ns or after.st_size != opened.st_size
                or len(raw) != opened.st_size or not os.path.samestat(after, latest)):
            raise ValueError("selected file changed while reading")
    return raw


def classify_edid(raw: bytes) -> dict[str, object]:
    if (not _BLOCK <= len(raw) <= _MAX_EDID or not raw.startswith(_HEADER)
            or len(raw) != (1 + raw[126]) * _BLOCK
            or any(sum(raw[offset:offset + _BLOCK]) % 256 for offset in range(0, len(raw), _BLOCK))):
        raise ValueError("saved binary EDID has invalid header, block count or checksum")
    identity = parse_edid_identity(raw_edid=raw[:_BLOCK])
    resolved = resolve_model(identity)
    if resolved.identifier is None:
        raise ValueError("saved EDID does not contain a valid vendor/product identifier")
    model = resolved.model
    if model is G_PRO_27U_2026:
        qualification = "reference_model_only"
    elif model is G_PRO_27U:
        qualification = "older_model_read_only"
    else:
        qualification = "unrecognized"
    # Do not export the raw bytes, descriptor names, serial or any path.
    return {"input": "saved_binary_edid", "edid_identifier": resolved.identifier,
            "registry_model": model.id if model else None, "qualification": qualification,
            "live_identity_verified": False, "firmware_verified": False,
            "write_compatibility_verified": False}


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="gpro-copilot identify-edid", description=__doc__)
    parser.add_argument("--file", required=True, type=local_path, help="existing binary EDID file")
    args = parser.parse_args(argv)
    try:
        result = classify_edid(read_saved_edid(args.file))
    except (OSError, ValueError):
        print("Could not classify the selected binary EDID.", file=sys.stderr)
        return 2
    print(json.dumps(result, ensure_ascii=True, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
