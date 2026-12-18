"""Scoped, read-only refresh of an explicitly configured Agent session.

Adapted from ControlPipeline and MonitorHardwareSpec in GProCopilot v1.0.6
(6786a876f9ee5fbd31fbb037bb026ab93da6ca9d), copyright (c) 2026 silenceLee,
MIT; see third_party/gprocopilot/LICENSE.
"""
from __future__ import annotations

import asyncio
from collections.abc import Awaitable, Callable
from dataclasses import dataclass
from enum import Enum
from typing import Protocol, TypeVar

from .gpro_codec import (
    MonitorCodec, MonitorField as F, MonitorSnapshot, MonitorValue,
    ReadCapabilities, input_read_keys,
)
from .gprocopilot import (
    AgentClient, AgentError, Credentials, DeviceState, SoundEffectState, VideoSignalInfo,
)


PICTURE_SETTINGS_KEYS = ("picture_mode", "picture_backlight", "xiaomi_picture_backlight",
    "picture_preset_scenario", "picture_brightness", "picture_contrast",
    "picture_saturation", "picture_hue", "picture_sharpness",
    "picture_color_temperature", "picture_red_gain", "picture_green_gain",
    "picture_blue_gain", "picture_local_dimming",
    "tv_picture_video_local_dimming", "picture_hdr_tone_mapping",
    "settings_display_hdr_color_tone", "picture_dynamic_definition",
    "picture_response_time", "tv_picture_advanced_video_color_space",
    "tv_picture_video_color_space", "tv_picture_light_sensor",
    "picture_blue_light", "picture_gamma", "picture_gamma_mode",
    "picture_black_stretch",
    "tv_picture_video_hdmi_rgb_range",
)

PICTURE_JNI_KEYS = ("g_disp__disp_back_light", "g_video__vid_gamut_mapping_mode",
    "g_video__clr_temp", "g_video__vid_local_dimming",
    "g_video__vid_hdr_tone_mapping_mode",
    "g_video__vid_od_response_time",
    "g_video__light_sensor_switch",
    "g_video__vid_blue_light",
    "g_video__vid_gamma_mode",
    "g_disp__disp_gamma",
    "g_video__vid_black_stretch",
    "g_video__picture_mode",
    "g_video__preset_picture_mode",
    "g_fusion_picture__hdmi_rgb_range",
)

GAME_SETTINGS_KEYS = ("picture_mode", "picture_preset_scenario", "front_sight_index",
    "mt_game_dynamic_ft", "mt_game_scope", "mt_game_scope_night",
    "monitor_menu_fps_counter", "monitor_menu_stopwatch", "monitor_menu_timer",
    "mitv.tvplayer.hdmi.last.source",
)

SOURCE_SETTINGS_KEYS = ("mitv.tvplayer.hdmi.last.source",
)

SOURCE_SYSTEM_SETTINGS_KEYS = ("current_usb_c_type", "current_usb_power_supply",
)

LIGHT_SETTINGS_KEYS = ("atmosphere_light_switcher_pm2", "atmosphere_light_illumination",
    "atmosphere_light_color_temp", "atmosphere_light_color_value",
)

_SOURCE_PRESET_KEY = "g_video__preset_picture_mode"
_TYPE = TypeVar("_TYPE")
_INPUT_FIELDS = (F.MODE320HZ, F.FREESYNC)
_AUDIO_FIELDS = (
    F.SOUND_MODE, F.AUDIO_OUTPUT_DEVICE, F.DAP_SURROUND, F.DAP_DIALOGUE_ENHANCE,
    F.DAP_BASS_ENHANCE, F.EQ_BAND120, F.EQ_BAND500, F.EQ_BAND1500,
    F.EQ_BAND4500, F.EQ_BAND10000,
)


class RefreshScope(str, Enum):
    OVERVIEW = "overview"
    PICTURE = "picture"
    GAME = "game"
    SOURCE = "source"
    LIGHT = "light"
    AUDIO = "audio"


_GLOBAL_KEYS = {
    RefreshScope.OVERVIEW: PICTURE_SETTINGS_KEYS + SOURCE_SETTINGS_KEYS,
    RefreshScope.PICTURE: PICTURE_SETTINGS_KEYS,
    RefreshScope.GAME: GAME_SETTINGS_KEYS,
    RefreshScope.SOURCE: SOURCE_SETTINGS_KEYS,
    RefreshScope.LIGHT: LIGHT_SETTINGS_KEYS,
}


class ReadSession(Protocol):
    @property
    def connected(self) -> bool: ...
    def capability(self, key: str) -> bool: ...
    async def connect(self) -> None: ...
    async def close(self) -> None: ...
    async def read_settings(self, keys: list[str], *, namespace: str = "global") -> dict[str, str]: ...
    async def read_jni_settings(self, keys: list[str]) -> dict[str, str]: ...
    async def read_state(self, *, include_desktop: bool = False) -> DeviceState: ...
    async def read_sound_effect(self) -> SoundEffectState: ...
    async def video_signal_info(self) -> VideoSignalInfo: ...


@dataclass(frozen=True)
class RefreshResult:
    snapshot: MonitorSnapshot
    unavailable: tuple[str, ...] = ()


class MonitorRefresher:
    """Own a dedicated session; connect explicitly and serialize all snapshots.

    No discovery, polling, writes, or automatic reconnection. A refresh publishes
    atomically, independent optional reads degrade without suppressing other data,
    and connection loss invalidates the entire last snapshot.
    """
    def __init__(self, session: ReadSession):
        self._session = session
        self._snapshot = MonitorSnapshot()
        self._lock = asyncio.Lock()

    @classmethod
    def for_target(cls, host: str, port: int, credentials: Credentials) -> MonitorRefresher:
        return cls(AgentClient(host, port, credentials))

    @property
    def snapshot(self) -> MonitorSnapshot:
        if not self._session.connected:
            self._snapshot = MonitorSnapshot()
        return self._snapshot

    async def connect(self) -> None:
        async with self._lock:
            if not self._session.connected:
                self._snapshot = MonitorSnapshot()
                await self._session.connect()

    async def close(self) -> None:
        async with self._lock:
            try:
                await self._session.close()
            finally:
                self._snapshot = MonitorSnapshot()

    async def refresh(self, scope: RefreshScope) -> RefreshResult:
        if not isinstance(scope, RefreshScope):
            raise TypeError("expected RefreshScope")
        async with self._lock:
            self._require_connected()
            try:
                result = await self._refresh(scope)
                self._require_connected()
            except BaseException:
                if not self._session.connected:
                    self._snapshot = MonitorSnapshot()
                raise
            self._snapshot = result.snapshot
            return result

    def _require_connected(self) -> None:
        if not self._session.connected:
            self._snapshot = MonitorSnapshot()
            raise AgentError("agent is not connected")

    async def _refresh(self, scope: RefreshScope) -> RefreshResult:
        session = self._session
        caps = ReadCapabilities.from_query(session.capability)
        updates: dict[F, MonitorValue | None] = {}
        unavailable: list[str] = []

        async def optional(name: str, read: Callable[[], Awaitable[_TYPE]]) -> _TYPE | None:
            try:
                return await read()
            except (AgentError, OSError, TimeoutError):
                self._require_connected()
                unavailable.append(name)
                return None

        def observe_source(source: int | None) -> None:
            before = updates.get(F.INPUT_SOURCE, self._snapshot.input_source)
            updates[F.INPUT_SOURCE] = source
            if source != before:
                updates.update(dict.fromkeys((*_INPUT_FIELDS, F.SIGNAL_IS_HDR, F.IS_DESKTOP_SOURCE)))

        def source_number(value: MonitorValue | None) -> int | None:
            return value if type(value) is int else None

        global_keys = _GLOBAL_KEYS.get(scope)
        if global_keys is not None:
            raw = await session.read_settings(list(global_keys))
            decoded = MonitorCodec.decode_settings(raw)
            if scope in (RefreshScope.OVERVIEW, RefreshScope.GAME, RefreshScope.SOURCE):
                observe_source(source_number(decoded.pop(F.INPUT_SOURCE, None)))
            updates.update(decoded)

        if scope in (RefreshScope.OVERVIEW, RefreshScope.PICTURE) and caps.jni_read:
            jni_raw = await optional("picture_jni", lambda: session.read_jni_settings(list(PICTURE_JNI_KEYS)))
            if jni_raw is not None:
                updates.update(MonitorCodec.decode_jni(jni_raw))

        if scope is RefreshScope.GAME:
            # Never select port-specific reads using a source from an earlier refresh.
            source = source_number(updates[F.INPUT_SOURCE])
            updates.update(dict.fromkeys(_INPUT_FIELDS))
            if caps.jni_read and source is not None:
                channel_keys = input_read_keys(source)
                raw_jni = await optional("game_jni", lambda: session.read_jni_settings(
                    [*channel_keys, _SOURCE_PRESET_KEY]))
                if raw_jni is not None:
                    if channel_keys:
                        # An input switch during JNI reads invalidates that entire batch.
                        confirmed = await optional("source_recheck", lambda: session.read_settings(
                            list(SOURCE_SETTINGS_KEYS)))
                        latest = source_number(MonitorCodec.decode_settings(confirmed or {}).get(F.INPUT_SOURCE))
                        if latest != source:
                            observe_source(latest)
                            updates.update(dict.fromkeys((F.PICTURE_MODE, F.PRESET_SCENARIO,
                                                          F.GAME_PRESET_RAW)))
                            unavailable.append("game_source_changed" if latest is not None
                                               else "game_source_unconfirmed")
                            raw_jni = None
                    if raw_jni is not None:
                        updates.update(MonitorCodec.decode_jni(raw_jni, source))

        if scope in (RefreshScope.PICTURE, RefreshScope.SOURCE):
            updates.update(dict.fromkeys((F.USB_C_TYPE, F.USB_POWER_SUPPLY)))
            if caps.system_settings:
                system_raw = await optional("system_settings", lambda: session.read_settings(
                    list(SOURCE_SYSTEM_SETTINGS_KEYS), namespace="system"))
                if system_raw is not None:
                    updates.update(MonitorCodec.decode_system_settings(system_raw))

        if scope in (RefreshScope.AUDIO, RefreshScope.OVERVIEW):
            read = session.read_state
            state = (await read() if scope is RefreshScope.AUDIO
                     else await optional("device_state", read))
            if state is not None:
                updates.update(MonitorCodec.decode_state(state))

        if scope is RefreshScope.SOURCE:
            updates[F.IS_DESKTOP_SOURCE] = None
            state = await optional("desktop_state", lambda: session.read_state(include_desktop=True))
            if state is not None:
                updates[F.IS_DESKTOP_SOURCE] = state.desktop_active

        if scope is RefreshScope.AUDIO:
            updates.update(dict.fromkeys(_AUDIO_FIELDS))
            if caps.sound_effect:
                sound = await optional("sound_effect", session.read_sound_effect)
                if sound is not None:
                    updates.update(MonitorCodec.decode_audio(sound))

        if scope in (RefreshScope.OVERVIEW, RefreshScope.PICTURE, RefreshScope.GAME):
            updates[F.SIGNAL_IS_HDR] = None
            if caps.video_signal:
                video = await optional("video_signal", session.video_signal_info)
                if video is not None:
                    updates.update(MonitorCodec.decode_video_signal(video))

        return RefreshResult(self._snapshot.with_updates(updates), tuple(unavailable))
