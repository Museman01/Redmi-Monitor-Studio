"""Pure host-media routing from GProCopilot v1.0.6.

Source: silence1422/GProCopilot, 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d:
Core/Coordinators/InputCoordinator.swift; Platform/MediaKeyInterception.swift,
MediaKeyLevels.swift, MediaKeyTap.swift, MonitorAutoMatch.swift, SystemAudioRoute.swift.
Copyright (c) 2026 silenceLee (MIT). No OS hooks, runtime permission probes or I/O.
"""
from dataclasses import dataclass
from typing import Iterable, Literal

MediaKey = Literal["brightnessUp", "brightnessDown", "volumeUp", "volumeDown", "mute"]
BRIGHTNESS_PREFERENCE = "gpro.input.mediaBrightness"
VOLUME_PREFERENCE = "gpro.input.mediaVolume"
NOTCH_COUNT = 16
_BRIGHTNESS_KEYS = frozenset({"brightnessUp", "brightnessDown"})
_VOLUME_KEYS = frozenset({"volumeUp", "volumeDown", "mute"})
_SYSTEM_KIND = {0: "volumeUp", 1: "volumeDown", 2: "brightnessUp", 3: "brightnessDown", 7: "mute"}
_KEYDOWN_KIND = {72: "volumeUp", 73: "volumeDown", 74: "mute", 144: "brightnessUp", 145: "brightnessDown"}


def matching_keywords(*names: str | None) -> tuple[str, ...]:
    """Supply EDID product, model and registry product names in upstream order."""
    dedup: dict[str, str] = {}
    for name in names:
        text = (name or "").strip()
        if text:
            dedup.setdefault(text.casefold(), text)
    return tuple(dedup.values())


def name_matches(candidate: str | None, keywords: Iterable[str]) -> bool:
    """Empty keywords defer filtering to the attached-display and connection gates."""
    names = tuple(keywords)
    return not names or bool(candidate and any(n.casefold() in candidate.casefold() for n in names))


def pointer_matches(*, screen_present: bool, screen_id: int, is_builtin: bool,
                    screen_name: str | None, target_id: int | None, keywords: Iterable[str]) -> bool:
    if not screen_present or is_builtin:
        return False
    if target_id and screen_id:
        return target_id == screen_id
    return name_matches(screen_name, keywords)


@dataclass(frozen=True)
class MediaOptions:
    brightness_enabled: bool = False
    volume_enabled: bool = False
    brightness_follow_active: bool = False

    @property
    def candidates(self) -> frozenset[str]:
        return ((_BRIGHTNESS_KEYS if self.brightness_enabled and not self.brightness_follow_active
                 else frozenset()) | (_VOLUME_KEYS if self.volume_enabled else frozenset()))

    def permission_banner(self, effective_tap_available: bool) -> bool:
        return bool(self.candidates) and not effective_tap_available


@dataclass(frozen=True)
class MediaRoute:
    can_control: bool = False
    target_attached: bool = False
    pointer_on_target: bool = False
    audio_output_matches: bool = False


def should_handle(kind: str, options: MediaOptions, route: MediaRoute, *,
                  effective_tap: bool = True, key_down: bool = True) -> bool:
    if not effective_tap or not key_down or not route.can_control or not route.target_attached:
        return False
    if kind not in options.candidates:
        return False
    return route.pointer_on_target if kind in _BRIGHTNESS_KEYS else route.audio_output_matches


def parse_system_defined(data1: int) -> tuple[str | None, bool]:
    return _SYSTEM_KIND.get((data1 >> 16) & 0xFFFF), (data1 >> 8) & 0xFF == 0xA


def key_down_kind(code: int) -> str | None:
    return _KEYDOWN_KIND.get(code)


def step_level(current: int, direction: int, *, backlight: bool = False) -> int:
    """Upstream 16 notches with Swift's positive half-up rounding (integer form)."""
    low = 1 if backlight else 0
    clamped = min(max(current, low), 100)
    notch = (clamped * NOTCH_COUNT + 50) // 100
    next_notch = min(max(notch + (1 if direction >= 0 else -1), 0), NOTCH_COUNT)
    return min(max((next_notch * 100 + NOTCH_COUNT // 2) // NOTCH_COUNT, low), 100)


def level_fraction(value: int) -> float:
    return min(max(value, 0), 100) / 100


def volume_symbol(value: int, muted: bool) -> str:
    if muted or value <= 0:
        return "speaker.slash.fill"
    if value <= 33:
        return "speaker.wave.1.fill"
    if value <= 66:
        return "speaker.wave.2.fill"
    return "speaker.wave.3.fill"


@dataclass(frozen=True)
class MediaIntent:
    control: Literal["backlight", "volume", "mute"]
    value: int | bool
    symbol: str
    hud_title: str
    hud_fraction: float
    hud_value: str
    ramp_ms: int | None = None
    debounce_ms: int = 0
    user_backlight_adjusted: bool = False


def plan_media_key(kind: str, options: MediaOptions, route: MediaRoute, *,
                   backlight: int | None = None, volume: int | None = None,
                   muted: bool | None = None, effective_tap: bool = True,
                   key_down: bool = True) -> MediaIntent | None:
    if not should_handle(kind, options, route, effective_tap=effective_tap, key_down=key_down):
        return None
    if kind in _BRIGHTNESS_KEYS:
        value = step_level(50 if backlight is None else backlight,
                           1 if kind == "brightnessUp" else -1, backlight=True)
        return MediaIntent("backlight", value, "sun.max.fill", "背光",
                           level_fraction(value), f"{value}%", 220, 40, True)
    current = 50 if volume is None else volume
    if kind == "mute":
        next_muted = not muted
        return MediaIntent("mute", next_muted, volume_symbol(current, next_muted),
                           "静音", 0 if next_muted else level_fraction(current),
                           "静音" if next_muted else f"{current}%")
    value = step_level(current, 1 if kind == "volumeUp" else -1)
    return MediaIntent("volume", value, volume_symbol(value, False), "音量",
                       level_fraction(value), f"{value}%", debounce_ms=40)
