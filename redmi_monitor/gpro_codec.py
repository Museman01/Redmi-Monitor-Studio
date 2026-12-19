"""Portable, read-only GProCopilot monitor snapshot and decoders.

Adapted from GProCopilot v1.0.6 (6786a876f9ee5fbd31fbb037bb026ab93da6ca9d),
MonitorCodec, MonitorSnapshot, MonitorHardwareSpec, MonitorInputPlan, GamePreset,
ControlOptionCatalog and the read paths in ControlPipeline.
Copyright (c) 2026 silenceLee (MIT); see third_party/gprocopilot/LICENSE.
"""
from __future__ import annotations

from collections.abc import Callable, Mapping
from dataclasses import dataclass, replace
from enum import Enum, IntEnum
import re
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from .gprocopilot import DeviceState, SoundEffectState, VideoSignalInfo


class MonitorField(str, Enum):
    PICTURE_MODE = "picture_mode"
    PRESET_SCENARIO = "preset_scenario"
    GAME_PRESET_RAW = "game_preset_raw"
    BACKLIGHT = "backlight"
    BRIGHTNESS = "brightness"
    CONTRAST = "contrast"
    SATURATION = "saturation"
    HUE = "hue"
    SHARPNESS = "sharpness"
    COLOR_TEMP = "color_temp"
    RED_GAIN = "red_gain"
    GREEN_GAIN = "green_gain"
    BLUE_GAIN = "blue_gain"
    LOCAL_DIMMING = "local_dimming"
    HDR_TONE_MAPPING = "hdr_tone_mapping"
    DYNAMIC_DEFINITION = "dynamic_definition"
    RESPONSE_TIME = "response_time"
    COLOR_SPACE = "color_space"
    LIGHT_SENSOR = "light_sensor"
    LOW_BLUE_LIGHT = "low_blue_light"
    GAMMA = "gamma"
    GAMMA_OFFSET = "gamma_offset"
    BLACK_STRETCH = "black_stretch"
    HDMI_RGB_RANGE = "hdmi_rgb_range"
    VOLUME = "volume"
    VOLUME_MAX = "volume_max"
    STATE_BACKLIGHT = "state_backlight"
    XIAOMI_BACKLIGHT = "xiaomi_backlight"
    MUTED = "muted"
    SOUND_MODE = "sound_mode"
    AUDIO_OUTPUT_DEVICE = "audio_output_device"
    DAP_SURROUND = "dap_surround"
    DAP_DIALOGUE_ENHANCE = "dap_dialogue_enhance"
    DAP_BASS_ENHANCE = "dap_bass_enhance"
    EQ_BAND120 = "eq_band120"
    EQ_BAND500 = "eq_band500"
    EQ_BAND1500 = "eq_band1500"
    EQ_BAND4500 = "eq_band4500"
    EQ_BAND10000 = "eq_band10000"
    CROSSHAIR = "crosshair"
    DYNAMIC_CROSSHAIR = "dynamic_crosshair"
    SCOPE = "scope"
    SCOPE_NIGHT = "scope_night"
    FPS_COUNTER = "fps_counter"
    STOPWATCH = "stopwatch"
    TIMER = "timer"
    MODE320HZ = "mode320hz"
    FREESYNC = "freesync"
    INPUT_SOURCE = "input_source"
    USB_C_TYPE = "usb_c_type"
    USB_POWER_SUPPLY = "usb_power_supply"
    IS_DESKTOP_SOURCE = "is_desktop_source"
    SIGNAL_IS_HDR = "signal_is_hdr"
    LIGHT_MODE = "light_mode"
    LIGHT_ILLUMINATION = "light_illumination"
    LIGHT_COLOR_TEMP = "light_color_temp"
    LIGHT_COLOR_VALUE = "light_color_value"


MonitorValue = int | bool
Updates = dict[MonitorField, MonitorValue]
F = MonitorField
_BOOL_FIELDS = frozenset({
    F.LIGHT_SENSOR, F.MUTED, F.MODE320HZ, F.FREESYNC,
    F.IS_DESKTOP_SOURCE, F.SIGNAL_IS_HDR,
})
_HDR_MODES = frozenset({7, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 22, 23, 24})
_GAME_MODES = frozenset({4, 15, 19})
_PICTURE_MODE = {0: 1, 1: 0, 2: 6, 3: 5, 4: 24, 5: 18, 6: 12, 7: 0, 8: 0,
    9: 3, 10: 4, 11: 0, 12: 0, 13: 19, 14: 2, 15: 7, 16: 15,
    17: 17, 18: 22, 19: 16, 20: 0, 21: 0, 22: 20, 23: 0, 24: 0,
    25: 15, 26: 15, 27: 15, 28: 15, 29: 15,
    30: 22, 31: 22, 32: 22, 33: 22, 34: 22,
    35: 10, 55: 14, 59: 11, 61: 13,
    64: 4, 65: 4, 66: 4, 67: 4, 68: 4,
    69: 2, 70: 2, 71: 2, 72: 2, 73: 2,
    75: 21, 76: 23}
_COLOR_TEMP = {1: 0, 2: 1, 3: 2, 0: 3, 4: 4, 5: 5, 6: 8, 8: 8}
_HDR_TONE = {5: 0, 0: 1, 2: 2, 1: 3}
_GAMMA_OFFSET = {4: -4, 5: -3, 3: -2, 6: -1, 2: 0, 7: 1, 1: 2, 8: 3, 9: 4}
_DECIMAL = re.compile(r"[+-]?[0-9]+")


class GamePreset(IntEnum):
    INDIVIDUAL = 0
    FPS = 1
    RPG = 2
    RTS = 3
    MOBA = 4
    SPT = 5

    @classmethod
    def from_mtk(cls, raw: int | None) -> GamePreset | None:
        if raw in (10, 16):
            return cls.INDIVIDUAL
        if raw is not None and 25 <= raw <= 29:
            return cls(raw - 24)
        if raw is not None and 64 <= raw <= 68:
            return cls(raw - 63)
        return None


class InputKind(str, Enum):
    HDMI = "hdmi"
    DISPLAY_PORT = "display_port"
    UNKNOWN = "unknown"


class InputSource(IntEnum):
    HDMI1 = 23
    HDMI2 = 24
    DP = 29
    USB_C = 30

    @property
    def kind(self) -> InputKind:
        return (InputKind.HDMI if self in (InputSource.HDMI1, InputSource.HDMI2)
                else InputKind.DISPLAY_PORT)

    @property
    def label(self) -> str:
        return {23: "HDMI 1", 24: "HDMI 2", 29: "DP", 30: "USB-C"}[self.value]


class SoundMode(IntEnum):
    STANDARD = 0
    CINEMA = 1
    NEWS = 2
    MUSIC = 3
    OPERA = 4
    CUSTOM = 100


class AudioOutputDevice(IntEnum):
    INTERNAL_SPEAKERS = 0
    HEADPHONES = 5
    HDMI_EARC = 8


class UsbCTransferMode(IntEnum):
    VIDEO_PRIORITY = 3
    DATA_PRIORITY = 4


class UsbCPowerSupply(IntEnum):
    WATTS_90 = 5
    WATTS_65 = 6
    DATA_ONLY = 7


EQ_FREQUENCIES_HZ = (120, 500, 1500, 4500, 10000)
_EQ_FIELDS = (F.EQ_BAND120, F.EQ_BAND500, F.EQ_BAND1500, F.EQ_BAND4500, F.EQ_BAND10000)


@dataclass(frozen=True)
class ReadCapabilities:
    jni_read: bool
    sound_effect: bool
    system_settings: bool
    video_signal: bool

    @classmethod
    def from_query(cls, capability: Callable[[str], bool]) -> ReadCapabilities:
        """Adapt the session's negotiated capability method, without I/O."""
        return cls(*(capability(key) for key in (
            "jniExec", "soundEffect", "systemSettings", "videoSignal"
        )))


@dataclass(frozen=True)
class MonitorSnapshot:
    picture_mode: int | None = None
    preset_scenario: int | None = None
    game_preset_raw: int | None = None
    backlight: int | None = None
    brightness: int | None = None
    contrast: int | None = None
    saturation: int | None = None
    hue: int | None = None
    sharpness: int | None = None
    color_temp: int | None = None
    red_gain: int | None = None
    green_gain: int | None = None
    blue_gain: int | None = None
    local_dimming: int | None = None
    hdr_tone_mapping: int | None = None
    dynamic_definition: int | None = None
    response_time: int | None = None
    color_space: int | None = None
    light_sensor: bool | None = None
    low_blue_light: int | None = None
    gamma: int | None = None
    gamma_offset: int | None = None
    black_stretch: int | None = None
    hdmi_rgb_range: int | None = None
    volume: int | None = None
    muted: bool | None = None
    sound_mode: int | None = None
    audio_output_device: int | None = None
    dap_surround: int | None = None
    dap_dialogue_enhance: int | None = None
    dap_bass_enhance: int | None = None
    eq_band120: int | None = None
    eq_band500: int | None = None
    eq_band1500: int | None = None
    eq_band4500: int | None = None
    eq_band10000: int | None = None
    crosshair: int | None = None
    dynamic_crosshair: int | None = None
    scope: int | None = None
    scope_night: int | None = None
    fps_counter: int | None = None
    stopwatch: int | None = None
    timer: int | None = None
    mode320hz: bool | None = None
    freesync: bool | None = None
    input_source: int | None = None
    usb_c_type: int | None = None
    usb_power_supply: int | None = None
    is_desktop_source: bool | None = None
    signal_is_hdr: bool | None = None
    light_mode: int | None = None
    light_illumination: int | None = None
    light_color_temp: int | None = None
    light_color_value: int | None = None

    volume_max: int | None = None
    state_backlight: int | None = None
    xiaomi_backlight: int | None = None

    def __getitem__(self, field: MonitorField) -> MonitorValue | None:
        return getattr(self, field.value)

    def with_updates(self, updates: Mapping[MonitorField, MonitorValue | None]) -> MonitorSnapshot:
        result: dict[str, MonitorValue | None] = {}
        for field, value in updates.items():
            expected_type = bool if field in _BOOL_FIELDS else int
            if value is not None and type(value) is not expected_type:
                raise TypeError(f"{field.value} requires {expected_type.__name__}")
            result[field.value] = value
        return replace(self, **result)

    @property
    def is_hdr(self) -> bool:
        return (self.signal_is_hdr if self.signal_is_hdr is not None
                else self.picture_mode in _HDR_MODES)

    @property
    def is_game_mode(self) -> bool:
        mode = self.picture_mode
        if mode is None and self.preset_scenario is not None:
            mode = _picture_mode(self.preset_scenario)
        return mode in _GAME_MODES

    @property
    def game_mode_known(self) -> bool:
        return self.picture_mode is not None or self.preset_scenario is not None

    @property
    def game_preset(self) -> GamePreset | None:
        if not self.is_game_mode:
            return None
        preset = GamePreset.from_mtk(self.game_preset_raw)
        return preset if preset is not None else GamePreset.from_mtk(self.preset_scenario)

    @property
    def active_source_name(self) -> str:
        if self.is_desktop_source:
            return "桌面"
        if self.input_source is None:
            return "未知"
        try:
            return InputSource(self.input_source).label
        except ValueError:
            return f"输入 {self.input_source}"

    @property
    def eq_levels(self) -> tuple[int | None, ...]:
        return (self.eq_band120, self.eq_band500, self.eq_band1500,
                self.eq_band4500, self.eq_band10000)


def _parse_int(raw: str | None) -> int | None:
    if not isinstance(raw, str):
        return None
    token = raw.strip()
    if not _DECIMAL.fullmatch(token):
        return None
    # Preserve the upstream Swift Int64 domain; strip leading zeros first.
    digits = token.lstrip("+-").lstrip("0")
    if len(digits) > 19:
        return None
    n = int(digits or "0")
    if token.startswith("-"):
        n = -n
    return n if -(1 << 63) <= n < (1 << 63) else None


def _picture_mode(value: int) -> int:
    return _PICTURE_MODE.get(value, value)


def _backlight(value: int) -> int | None:
    return value if 1 <= value <= 100 else None


def _gamma(value: int) -> int:
    return value & 0xFF


def _flag(value: int) -> bool:
    return value == 1


def _identity(value: int) -> int:
    return value


GLOBAL = (
    (F.PICTURE_MODE, ("picture_mode",), _picture_mode),
    (F.PRESET_SCENARIO, ("picture_preset_scenario",), _identity),
    (F.BACKLIGHT, ("picture_backlight", "xiaomi_picture_backlight"), _backlight),
    (F.BRIGHTNESS, ("picture_brightness",), _identity),
    (F.CONTRAST, ("picture_contrast",), _identity),
    (F.SATURATION, ("picture_saturation",), _identity),
    (F.HUE, ("picture_hue",), _identity),
    (F.SHARPNESS, ("picture_sharpness",), _identity),
    (F.COLOR_TEMP, ("picture_color_temperature",), _COLOR_TEMP.get),
    (F.RED_GAIN, ("picture_red_gain",), _identity),
    (F.GREEN_GAIN, ("picture_green_gain",), _identity),
    (F.BLUE_GAIN, ("picture_blue_gain",), _identity),
    (F.LOCAL_DIMMING, ("picture_local_dimming", "tv_picture_video_local_dimming"), _identity),
    (F.HDR_TONE_MAPPING, ("settings_display_hdr_color_tone",), _identity),
    (F.DYNAMIC_DEFINITION, ("picture_dynamic_definition",), _identity),
    (F.RESPONSE_TIME, ("picture_response_time",), _identity),
    (F.COLOR_SPACE, ("tv_picture_advanced_video_color_space", "tv_picture_video_color_space"), _identity),
    (F.LIGHT_SENSOR, ("tv_picture_light_sensor",), _flag),
    (F.LOW_BLUE_LIGHT, ("picture_blue_light",), _identity),
    (F.GAMMA, ("picture_gamma_mode",), _gamma),
    (F.GAMMA_OFFSET, ("picture_gamma",), _GAMMA_OFFSET.get),
    (F.BLACK_STRETCH, ("picture_black_stretch",), _identity),
    (F.HDMI_RGB_RANGE, ("tv_picture_video_hdmi_rgb_range",), _identity),
    (F.CROSSHAIR, ("front_sight_index",), _identity),
    (F.DYNAMIC_CROSSHAIR, ("mt_game_dynamic_ft",), _identity),
    (F.SCOPE, ("mt_game_scope",), _identity),
    (F.SCOPE_NIGHT, ("mt_game_scope_night",), _identity),
    (F.FPS_COUNTER, ("monitor_menu_fps_counter",), _identity),
    (F.STOPWATCH, ("monitor_menu_stopwatch",), _identity),
    (F.TIMER, ("monitor_menu_timer",), _identity),
    (F.INPUT_SOURCE, ("mitv.tvplayer.hdmi.last.source",), _identity),
    (F.LIGHT_MODE, ("atmosphere_light_switcher_pm2",), _identity),
    (F.LIGHT_ILLUMINATION, ("atmosphere_light_illumination",), _identity),
    (F.LIGHT_COLOR_TEMP, ("atmosphere_light_color_temp",), _identity),
    (F.LIGHT_COLOR_VALUE, ("atmosphere_light_color_value",), _identity),
)

SYSTEM = (
    (F.USB_C_TYPE, ("current_usb_c_type",), _identity),
    (F.USB_POWER_SUPPLY, ("current_usb_power_supply",), _identity),
)

JNI = (
    (F.PICTURE_MODE, ("g_video__picture_mode",), _picture_mode),
    (F.PRESET_SCENARIO, ("g_video__preset_picture_mode",), _identity),
    (F.BACKLIGHT, ("g_disp__disp_back_light",), _backlight),
    (F.COLOR_TEMP, ("g_video__clr_temp",), _COLOR_TEMP.get),
    (F.LOCAL_DIMMING, ("g_video__vid_local_dimming",), _identity),
    (F.HDR_TONE_MAPPING, ("g_video__vid_hdr_tone_mapping_mode",), _HDR_TONE.get),
    (F.COLOR_SPACE, ("g_video__vid_gamut_mapping_mode",), _identity),
    (F.RESPONSE_TIME, ("g_video__vid_od_response_time",), _identity),
    (F.LIGHT_SENSOR, ("g_video__light_sensor_switch",), _flag),
    (F.LOW_BLUE_LIGHT, ("g_video__vid_blue_light",), _identity),
    (F.GAMMA, ("g_video__vid_gamma_mode",), _gamma),
    (F.GAMMA_OFFSET, ("g_disp__disp_gamma",), _GAMMA_OFFSET.get),
    (F.BLACK_STRETCH, ("g_video__vid_black_stretch",), _identity),
    (F.HDMI_RGB_RANGE, ("g_fusion_picture__hdmi_rgb_range",), _identity),
)


def input_kind(source: int | None) -> InputKind:
    try:
        return InputSource(source).kind
    except ValueError:
        return InputKind.UNKNOWN


# Table entries pair each read-only register with raw values for on and off.
_INPUT_READ = {
    InputKind.DISPLAY_PORT: (
        (F.MODE320HZ, "g_fusion_picture__dp_edid_version", {3}, {2}),
        (F.FREESYNC, "g_video__dp_adaptive_sync", {1}, {0}),
    ),
    InputKind.HDMI: (
        (F.MODE320HZ, "g_fusion_picture__hdmi_edid_version", {5, 6}, {1, 3}),
        (F.FREESYNC, "g_video__freesync_switch", {1, 3}, {0, 2}),
    ),
}


def input_read_keys(source: int | None) -> tuple[str, ...]:
    return tuple(key for _, key, _, _ in _INPUT_READ.get(input_kind(source), ()))


def _decode(raw: Mapping[str, str], table: tuple) -> Updates:
    updates: Updates = {}
    for field, keys, transform in table:
        for key in keys:
            value = _parse_int(raw.get(key))
            if value is not None:
                decoded = transform(value)
                if decoded is not None:
                    updates[field] = decoded
                # Upstream coalesces before applying the numeric range check.
                break
    if F.PRESET_SCENARIO in updates:
        # Record non-game values too so they can clear a previous game preset.
        updates[F.GAME_PRESET_RAW] = updates[F.PRESET_SCENARIO]
    return updates


class MonitorCodec:
    @staticmethod
    def decode_settings(raw: Mapping[str, str]) -> Updates:
        return _decode(raw, GLOBAL)

    @staticmethod
    def decode_system_settings(raw: Mapping[str, str]) -> Updates:
        return _decode(raw, SYSTEM)

    @staticmethod
    def decode_jni(raw: Mapping[str, str], source: int | None = None) -> Updates:
        updates = _decode(raw, JNI)
        for field, key, on, off in _INPUT_READ.get(input_kind(source), ()):
            value = _parse_int(raw.get(key))
            if value in on:
                updates[field] = True
            elif value in off:
                updates[field] = False
        return updates

    @staticmethod
    def decode_audio(state: SoundEffectState) -> Updates:
        # DAP sliders use 0–10; EQ gains use -10–10 in v1.0.6. Unknown
        # readings are omitted, not clamped into apparently verified values.
        values: Updates = {
            F.SOUND_MODE: state.active_mode_id,
            F.AUDIO_OUTPUT_DEVICE: state.output_device,
        }
        values.update({field: value for field, value in (
            (F.DAP_SURROUND, state.surround),
            (F.DAP_DIALOGUE_ENHANCE, state.dialogue_enhance),
            (F.DAP_BASS_ENHANCE, state.bass_enhance),
        ) if type(value) is int and 0 <= value <= 10})
        if len(state.eq_levels) == len(_EQ_FIELDS):
            values.update({field: value for field, value in zip(_EQ_FIELDS, state.eq_levels)
                           if type(value) is int and -10 <= value <= 10})
        return values

    @staticmethod
    def decode_state(state: DeviceState) -> Updates:
        # Match volume's 0–100 and the picture decoder's 1–100 backlight
        # domains so malformed device state cannot replace a valid PQ read.
        return {field: value for field, value in (
            (F.VOLUME, state.volume if type(state.volume) is int and 0 <= state.volume <= 100 else None),
            (F.MUTED, state.muted if type(state.muted) is bool else None),
            (F.BACKLIGHT, _backlight(state.backlight) if type(state.backlight) is int else None),
            (F.IS_DESKTOP_SOURCE, state.desktop_active if type(state.desktop_active) is bool else None),
        ) if value is not None}

    @staticmethod
    def decode_state_diagnostics(state: DeviceState) -> Updates:
        """Keep supplemental Agent.state values apart from canonical fields."""
        native_max = state.volume_max
        if (type(native_max) is not int or not 1 <= native_max <= 100
                or (type(state.volume) is int and not 0 <= state.volume <= native_max)):
            native_max = None
        return {field: value for field, value in (
            (F.VOLUME_MAX, native_max),
            (F.STATE_BACKLIGHT, _backlight(state.backlight) if type(state.backlight) is int else None),
            (F.XIAOMI_BACKLIGHT, _backlight(state.xiaomi_backlight) if type(state.xiaomi_backlight) is int else None),
        ) if value is not None}

    @staticmethod
    def decode_video_signal(info: VideoSignalInfo) -> Updates:
        return {F.SIGNAL_IS_HDR: info.is_hdr}
