"""Platform-neutral GProCopilot logger decisions; no filesystem or clock I/O.

GProCopilot v1.0.6 commit 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d,
AppLogger.swift blob 19a67a9a7a768be5790d402336ec81ec69e6777b.
Adapted under MIT, copyright (c) 2026 silenceLee. See
docs/GPROCOPILOT_IDENTITY_LICENSE.txt (upstream MIT notice).

Unlike upstream, appends keep a valid UTF-8 suffix newline even at the byte
cap. Optional literal masking is caller-directed, not a general secret
detector. Do not include credentials in events; unmodified existing logs are
not safe to export on the basis of this module alone.
"""
from dataclasses import dataclass
from datetime import datetime
from enum import Enum
import re
from typing import Iterable

CURRENT_LOG = "runtime.log"
ARCHIVE_LOG = "runtime.1.log"
MAX_FILE_BYTES = 2 * 1024 * 1024
MAX_BUFFER_LINES = 400
_LEGACY_PREFIX = re.compile(rb"^\[[0-9]{2}:[0-9]{2}:[0-9]{2}\] ")
# Also neutralize Unicode line separators, invisible controls and terminal escapes.
_UNSAFE = re.compile(r"[\x00-\x1f\x7f-\x9f\u2028\u2029]")


class LogLevel(str, Enum):
    INFO = "INFO"
    WARN = "WARN"
    ERROR = "ERROR"


def _single_line(value: str) -> str:
    return _UNSAFE.sub(" ", value)


def _masked(value: str, literals: tuple[str, ...]) -> str:
    if not literals:
        return value
    pattern = "|".join(re.escape(literal) for literal in literals)
    return re.sub(pattern, lambda _: "[REDACTED]", value)


def format_line(
    level: LogLevel, module: str, message: str, *, at: datetime,
    redact_literals: Iterable[str] = (),
) -> str:
    """Build one log line in the supplied datetime's time zone, with no newline."""
    if not isinstance(level, LogLevel):
        raise ValueError("invalid log level")
    literals = tuple(sorted({lit for lit in redact_literals if lit}, key=lambda s: (-len(s), s)))
    timestamp = (f"{at.year:04d}-{at.month:02d}-{at.day:02d} "
                 f"{at.hour:02d}:{at.minute:02d}:{at.second:02d}.{at.microsecond // 1000:03d}")
    tag = _single_line(_masked(module, literals)).replace("[", "(").replace("]", ")")
    return f"[{timestamp}] [{level.value}] [{tag}] {_single_line(_masked(message, literals))}"


def _single_line_bytes(line: str, limit: int) -> bytes:
    if type(limit) is not int or limit < 1:
        raise ValueError("log byte limit must be positive")
    data = _single_line(line).encode("utf-8", errors="replace")
    return data[:limit - 1].decode("utf-8", errors="ignore").encode("utf-8") + b"\n"


@dataclass(frozen=True)
class AppendPlan:
    rotate: bool
    payload: bytes
    resulting_size: int


def plan_append(current_size: int, line: str, *, limit: int = MAX_FILE_BYTES) -> AppendPlan:
    """Return whether to replace the one archive and then append the payload."""
    if type(current_size) is not int or current_size < 0:
        raise ValueError("invalid current log size")
    payload = _single_line_bytes(line, limit)
    rotate = current_size + len(payload) > limit
    return AppendPlan(rotate, payload, (0 if rotate else current_size) + len(payload))


def take_legacy_tail(tail: bytes, *, original_size: int, limit: int = MAX_FILE_BYTES) -> bytes:
    """Normalize only a caller-supplied tail; caller need not load an oversized file.

    The final limit bytes are required (whole contents for in-range files).
    On truncation, discard through the first newline as upstream does; unlike
    upstream, drop incomplete trailing fragments from a trimmed legacy log.
    """
    if (type(limit) is not int or limit < 1 or type(original_size) is not int
            or original_size < 0 or len(tail) != min(original_size, limit)):
        raise ValueError("tail size must match the observed file size and limit")
    if original_size <= limit:
        return tail
    start = tail.find(b"\n")
    end = tail.rfind(b"\n")
    return tail[start + 1:end + 1] if 0 <= start < end else b""


def is_time_only_legacy(prefix: bytes) -> bool:
    """Run on the start of normalized runtime.log before the first append."""
    return _LEGACY_PREFIX.match(prefix[:11]) is not None


def remember_line(lines: tuple[str, ...], line: str) -> tuple[str, ...]:
    """Remember one formatted line; formatting bounds each entry to disk limit."""
    bounded = _single_line_bytes(line, MAX_FILE_BYTES)[:-1].decode("utf-8")
    return (*lines[-(MAX_BUFFER_LINES - 1):], bounded)


def export_log(lines: tuple[str, ...]) -> bytes:
    """Format a recent in-memory snapshot, including upstream's final newline."""
    return ("\n".join(lines[-MAX_BUFFER_LINES:]) + "\n").encode("utf-8")
