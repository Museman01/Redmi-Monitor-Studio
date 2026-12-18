"""Portable profile rules adapted from GProCopilot v1.0.6.

Upstream: silence1422/GProCopilot, 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d.
Copyright (c) 2026 silenceLee. MIT; see third_party/gprocopilot/LICENSE.
These functions do not open a session, persist a profile, or write a device.
"""
from dataclasses import dataclass
from datetime import datetime, tzinfo
import re
from typing import Iterable, Mapping

_HDR_MODES = frozenset({7, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 22, 23, 24})
_COLOR_TEMP = frozenset({0, 1, 2, 3, 4, 5, 8})
_TONE_MAPPING = frozenset({0, 1, 2, 3})
_INT = re.compile(r"[+-]?[0-9]+")

def _in_range(value: object, lo: int, hi: int) -> bool:
    return type(value) is int and lo <= value <= hi

def parse_minute(text: str) -> int | None:
    parts = [p for p in text.strip().split(":") if p]
    if len(parts) != 2 or not all(_INT.fullmatch(p) and len(p) <= 20 for p in parts):
        return None
    h, m = map(int, parts)
    return h * 60 + m if 0 <= h < 24 and 0 <= m < 60 else None

def format_minute(minute: int) -> str:
    h, m = divmod(min(1439, max(0, minute)), 60)
    return f"{h:02d}:{m:02d}"

def local_minute(moment: datetime, zone: tzinfo) -> int:
    if moment.utcoffset() is None:
        raise ValueError("an offset-aware instant is required")
    local = moment.astimezone(zone)
    return 60 * local.hour + local.minute

@dataclass(frozen=True)
class ScheduleWindow:
    start_minute: int
    end_minute: int

    @classmethod
    def from_text(cls, start: str, end: str) -> "ScheduleWindow | None":
        a, b = parse_minute(start), parse_minute(end)
        return None if a is None or b is None else cls(a, b)

    @property
    def is_valid(self) -> bool:
        return (_in_range(self.start_minute, 0, 1439) and
                _in_range(self.end_minute, 0, 1439) and
                self.start_minute != self.end_minute)

    @property
    def is_overnight(self) -> bool:
        return self.is_valid and self.start_minute > self.end_minute

    def contains(self, minute: int) -> bool:
        if not self.is_valid or not _in_range(minute, 0, 1439):
            return False
        if self.is_overnight:
            return minute >= self.start_minute or minute < self.end_minute
        return self.start_minute <= minute < self.end_minute

@dataclass(frozen=True)
class ScheduleRule:
    id: str
    profile_id: str
    window: ScheduleWindow
    enabled: bool = True

def active_rule(rules: Iterable[ScheduleRule], at_minute: int) -> ScheduleRule | None:
    """The last enabled match wins; this function has no hardware side effects."""
    result = None
    for rule in rules:
        if rule.enabled and rule.window.contains(at_minute):
            result = rule
    return result

def validate_profile_settings(settings: Mapping[str, object], *, require_backlight: bool) -> None:
    """Validate the pinned upstream JSON field names and documented value domain.

    Optional fields absent in older profiles mean retain the current value.
    This validates a snapshot, not whether a target supports applying it.
    """
    def require_range(key: str, low: int, high: int, *, optional: bool = False):
        value = settings.get(key)
        if not (optional and value is None) and not _in_range(value, low, high):
            raise ValueError(f"{key} must be between {low} and {high}")

    require_range("pictureMode", 0, 100)
    if type(settings.get("lightSensor")) is not bool:
        raise ValueError("lightSensor must be Boolean")
    require_range("backlight", 1, 100, optional=not require_backlight)
    for key in ("brightness", "contrast", "saturation", "hue", "sharpness"):
        require_range(key, 0, 100)
    color = settings.get("colorTemp")
    if type(color) is not int or color not in _COLOR_TEMP:
        raise ValueError("unknown colorTemp")
    gains = settings.get("rgbGains")
    if gains is not None and (not isinstance(gains, Mapping) or
                              any(type(gains.get(channel)) is not int for channel in ("red", "green", "blue"))):
        raise ValueError("rgbGains must be an RGB integer triple")
    if color == 3 and (gains is None or
                       any(not _in_range(gains.get(channel), 524, 1524) for channel in ("red", "green", "blue"))):
        raise ValueError("custom colorTemp requires RGB gains in 524–1524")
    for key, low, high in (("localDimming", 0, 3), ("dynamicDefinition", 0, 3),
                           ("responseTime", 1, 3), ("colorSpace", 0, 7)):
        require_range(key, low, high)
    tone = settings.get("hdrToneMapping")
    if tone is not None and type(tone) is not int:
        raise ValueError("hdrToneMapping must be an integer")
    if settings["pictureMode"] in _HDR_MODES and tone not in _TONE_MAPPING:
        raise ValueError("HDR picture mode requires hdrToneMapping in 0–3")
    if settings.get("freesync") is not None and type(settings["freesync"]) is not bool:
        raise ValueError("freesync must be Boolean")
    for key, low, high in (("lowBlueLight", 0, 100), ("gamma", 0, 1), ("gammaOffset", -4, 4),
                           ("blackStretch", 0, 3), ("hdmiRgbRange", 0, 1)):
        require_range(key, low, high, optional=True)

