"""Summarize an explicitly selected GProCopilot runtime log without showing text.

Uses pinned AppLogger conventions from gpro_log_policy. Only fixed aggregate
counts leave the reader; it never exports messages, tags, paths or timestamps.
No log discovery, writing, monitoring, or application network requests.
"""
from __future__ import annotations

import argparse
import json
import os
import re
import stat
import sys
from typing import Sequence

from .gpro_local_path import local_path
from .gpro_log_policy import ARCHIVE_LOG, CURRENT_LOG, MAX_FILE_BYTES, LogLevel, is_time_only_legacy

_HEADER = re.compile(rb"^\[\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}\.\d{3}\] \[(INFO|WARN|ERROR)\] \[")


def summarize(payload: bytes, *, discard_leading: bool = False) -> dict:
    counts = {level.value: 0 for level in LogLevel}
    unknown = legacy = 0
    start = 0
    if discard_leading:
        first = payload.find(b"\n")
        if first < 0:
            return {"levels": counts, "legacy_lines": 0, "unclassified_lines": 0,
                    "partial_tail_omitted": bool(payload)}
        start = first + 1
    while (end := payload.find(b"\n", start)) >= 0:
        # Check only the fixed header prefix; no decoding or copying messages. Check the tag delimiter in place.
        prefix = payload[start:min(end, start + 40)]
        match = _HEADER.match(prefix)
        if match and payload.find(b"] ", start + match.end(), end) >= 0:
            counts[match[1].decode("ascii")] += 1
        elif is_time_only_legacy(prefix):
            legacy += 1
        else:
            unknown += 1
        start = end + 1
    return {"levels": counts, "legacy_lines": legacy, "unclassified_lines": unknown,
            "partial_tail_omitted": start < len(payload)}


def read_summary(path) -> dict:
    if path.name not in (CURRENT_LOG, ARCHIVE_LOG):
        raise ValueError("not a runtime log name")
    before = path.lstat()
    if not stat.S_ISREG(before.st_mode):
        raise ValueError("not a regular file")
    flags = os.O_RDONLY | getattr(os, "O_BINARY", 0) | getattr(os, "O_NOFOLLOW", 0)
    flags |= getattr(os, "O_NONBLOCK", 0)
    fd = os.open(path, flags)
    with os.fdopen(fd, "rb") as stream:
        opened = os.fstat(stream.fileno())
        if not os.path.samestat(before, opened) or not stat.S_ISREG(opened.st_mode):
            raise ValueError("selected file changed before open")
        skip = max(opened.st_size - MAX_FILE_BYTES, 0)
        if skip:
            stream.seek(skip)
        payload = stream.read(min(opened.st_size, MAX_FILE_BYTES))
        after = path.lstat()
        if (not os.path.samestat(opened, after) or opened.st_mtime_ns != after.st_mtime_ns
                or opened.st_size != after.st_size or len(payload) != opened.st_size - skip):
            raise ValueError("selected file changed while reading")
    return {"tail_only": skip > 0, **summarize(payload, discard_leading=skip > 0)}


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="gpro-copilot log-summary", description=__doc__)
    parser.add_argument("--file", type=local_path, required=True, help="explicit runtime.log or runtime.1.log")
    args = parser.parse_args(argv)
    try:
        result = read_summary(args.file)
    except (OSError, ValueError, OverflowError):
        print("Could not summarize the selected local runtime log.", file=sys.stderr)
        return 2
    print(json.dumps(result, ensure_ascii=True, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
