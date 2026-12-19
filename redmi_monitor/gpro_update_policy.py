"""Offline update availability policy adapted from GProCopilot v1.0.6.

Pinned 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d: AppVersion,
AppUpdatePolicy and availability transitions from AppUpdateService.
Copyright (c) 2026 silenceLee (MIT); see third_party/gprocopilot/LICENSE.
No fetching, URL handling, installation, filesystem, or system clock.
"""
from __future__ import annotations

from dataclasses import dataclass, replace
from enum import Enum
from functools import total_ordering
from math import isfinite
import re


AUTO_CHECK_INTERVAL_SECONDS = 86_400
_CORE = re.compile(r"[0-9]+(?:\.[0-9]+)*")
_SUFFIX = re.compile(r"[0-9a-zA-Z.-]+")
_NUMERIC_RUN = re.compile(r"[0-9]+|[^0-9]")
_INT_MAX = (1 << 63) - 1


def _suffix_key(suffix: str) -> tuple[tuple[str, int, str], ...]:
    # ASCII-only case-insensitive natural ordering for upstream release tags.
    result = []
    for token in _NUMERIC_RUN.findall(suffix.lower()):
        if token[0].isdigit():
            digits = token.lstrip("0") or "0"
            result.append(("0", len(digits), digits))
        else:
            result.append((token, 0, ""))
    return tuple(result)


@total_ordering
@dataclass(frozen=True, eq=False)
class AppVersion:
    components: tuple[int, ...]
    prerelease: str | None = None

    @classmethod
    def parse(cls, raw: str) -> AppVersion | None:
        if not isinstance(raw, str):
            return None
        if raw.startswith(("v", "V")):
            raw = raw[1:]
        core, dash, suffix = raw.partition("-")
        if not _CORE.fullmatch(core) or (dash and not _SUFFIX.fullmatch(suffix)):
            return None
        pieces = []
        for part in core.split("."):
            significant = part.lstrip("0") or "0"
            if len(significant) > 19:
                return None
            value = int(significant)
            if value > _INT_MAX:
                return None
            pieces.append(value)
        return cls(tuple(pieces), suffix if dash else None)

    @property
    def display_string(self) -> str:
        core = ".".join(map(str, self.components))
        return core if self.prerelease is None else f"{core}-{self.prerelease}"

    @property
    def is_prerelease(self) -> bool:
        return self.prerelease is not None

    def _key(self) -> tuple[tuple[int, ...], bool, tuple[tuple[str, int, str], ...]]:
        end = len(self.components)
        while end and self.components[end - 1] == 0:
            end -= 1
        return (self.components[:end], self.prerelease is None,
                _suffix_key(self.prerelease or ""))

    def __eq__(self, other: object) -> bool:
        if not isinstance(other, AppVersion):
            return NotImplemented
        return self._key() == other._key()

    def __lt__(self, other: object) -> bool:
        if not isinstance(other, AppVersion):
            return NotImplemented
        return self._key() < other._key()

    def __hash__(self) -> int:
        return hash(self._key())


def _check_time(value: float) -> None:
    if type(value) not in (int, float) or not isfinite(value):
        raise ValueError("provide a finite seconds timestamp")


def allows_automatic_check(*, now: float, last_checked_at: float | None = None,
                           rate_limit_until: float | None = None,
                           auto_check_enabled: bool = True) -> bool:
    _check_time(now)
    for value in (last_checked_at, rate_limit_until):
        if value is not None:
            _check_time(value)
    if not auto_check_enabled:
        return False
    if rate_limit_until is not None and now < rate_limit_until:
        return False
    if last_checked_at is not None and now < last_checked_at + AUTO_CHECK_INTERVAL_SECONDS:
        return False
    return True


def is_ignored(version: AppVersion, ignored_version: str | None) -> bool:
    return ignored_version is not None and version == AppVersion.parse(ignored_version)


def should_present(version: AppVersion, ignored_version: str | None, *,
                   user_initiated: bool) -> bool:
    return user_initiated or not is_ignored(version, ignored_version)


class Availability(str, Enum):
    IDLE = "idle"
    CHECKING = "checking"
    UP_TO_DATE = "up_to_date"
    AVAILABLE = "available"
    FAILED = "failed"


class CheckError(str, Enum):
    INVALID_VERSION = "invalid_version"
    RATE_LIMITED = "rate_limited"
    UNAVAILABLE = "unavailable"


@dataclass(frozen=True)
class CheckRequest:
    attempt: int
    started_at: float
    user_initiated: bool


@dataclass(frozen=True)
class UpdatePolicy:
    current_version: str
    auto_check_enabled: bool = True
    ignored_version: str | None = None
    last_checked_at: float | None = None
    rate_limit_until: float | None = None
    status: Availability = Availability.IDLE
    version: AppVersion | None = None
    error: CheckError | None = None
    attempt: int = 0
    active: CheckRequest | None = None

    @property
    def has_unignored_update(self) -> bool:
        return (self.status is Availability.AVAILABLE and self.version is not None
                and not is_ignored(self.version, self.ignored_version))

    def begin(self, now: float, *, user_initiated: bool) -> tuple[UpdatePolicy, CheckRequest | None]:
        _check_time(now)
        if self.active is not None:
            return self, None
        if not user_initiated and not allows_automatic_check(
            now=now, last_checked_at=self.last_checked_at, rate_limit_until=self.rate_limit_until,
            auto_check_enabled=self.auto_check_enabled,
        ):
            return self, None
        request = CheckRequest(self.attempt + 1, now, user_initiated)
        return replace(self, status=Availability.CHECKING, version=None, error=None,
                       attempt=request.attempt, active=request), request

    def succeeded(self, request: CheckRequest, release_version: str | None) -> UpdatePolicy:
        """Consume the parsed stable release version, or None for no stable release."""
        if self.active != request:
            return self
        clean = replace(self, active=None, last_checked_at=request.started_at,
                        rate_limit_until=None)
        latest = AppVersion.parse(release_version) if release_version is not None else None
        up_to_date = Availability.UP_TO_DATE if request.user_initiated else Availability.IDLE
        if release_version is None or (latest is not None and latest.is_prerelease):
            return replace(clean, status=up_to_date)
        current = AppVersion.parse(self.current_version)
        if current is None or latest is None:
            return clean._failure(request, CheckError.INVALID_VERSION)
        if latest <= current:
            return replace(clean, status=up_to_date)
        if not should_present(latest, self.ignored_version, user_initiated=request.user_initiated):
            return replace(clean, status=Availability.IDLE)
        return replace(clean, status=Availability.AVAILABLE, version=latest)

    def failed(self, request: CheckRequest, error: CheckError,
               *, rate_limit_until: float | None = None) -> UpdatePolicy:
        if self.active != request:
            return self
        state = self
        if error is CheckError.RATE_LIMITED:
            if rate_limit_until is None:
                raise ValueError("rate limit response must supply a backoff deadline")
            _check_time(rate_limit_until)
            state = replace(state, rate_limit_until=rate_limit_until)
        return state._failure(request, error)

    def _failure(self, request: CheckRequest, error: CheckError) -> UpdatePolicy:
        if request.user_initiated:
            return replace(self, active=None, status=Availability.FAILED, error=error)
        return replace(self, active=None, status=Availability.IDLE, error=None)

    def ignore(self, raw: str) -> UpdatePolicy:
        if self.active is not None:
            return self
        parsed = AppVersion.parse(raw)
        ignored = raw if parsed is None else parsed.display_string
        if self.status is Availability.AVAILABLE and self.version == parsed:
            return replace(self, ignored_version=ignored, status=Availability.IDLE, version=None)
        return replace(self, ignored_version=ignored)
