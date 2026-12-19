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
_PICTURE_FIELDS = (
    F.PICTURE_MODE, F.PRESET_SCENARIO, F.GAME_PRESET_RAW, F.BACKLIGHT,
    F.BRIGHTNESS, F.CONTRAST, F.SATURATION, F.HUE, F.SHARPNESS, F.COLOR_TEMP,
    F.RED_GAIN, F.GREEN_GAIN, F.BLUE_GAIN, F.LOCAL_DIMMING, F.HDR_TONE_MAPPING,
    F.DYNAMIC_DEFINITION, F.RESPONSE_TIME, F.COLOR_SPACE, F.LIGHT_SENSOR,
    F.LOW_BLUE_LIGHT, F.GAMMA, F.GAMMA_OFFSET, F.BLACK_STRETCH, F.HDMI_RGB_RANGE,
)
_GAME_FIELDS = (
    F.PICTURE_MODE, F.PRESET_SCENARIO, F.GAME_PRESET_RAW, F.CROSSHAIR,
    F.DYNAMIC_CROSSHAIR, F.SCOPE, F.SCOPE_NIGHT, F.FPS_COUNTER, F.STOPWATCH, F.TIMER,
    *_INPUT_FIELDS,
)
_LIGHT_FIELDS = (F.LIGHT_MODE, F.LIGHT_ILLUMINATION, F.LIGHT_COLOR_TEMP, F.LIGHT_COLOR_VALUE)
_SOURCE_FIELDS = frozenset((*_PICTURE_FIELDS, *_GAME_FIELDS,
                            F.SIGNAL_IS_HDR, F.IS_DESKTOP_SOURCE))
_DEVICE_STATE_FIELDS = (F.VOLUME, F.MUTED, F.BACKLIGHT, F.VOLUME_MAX, F.STATE_BACKLIGHT, F.XIAOMI_BACKLIGHT)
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
    RefreshScope.PICTURE: PICTURE_SETTINGS_KEYS + SOURCE_SETTINGS_KEYS,
    RefreshScope.GAME: GAME_SETTINGS_KEYS,
    RefreshScope.SOURCE: SOURCE_SETTINGS_KEYS,
    RefreshScope.LIGHT: LIGHT_SETTINGS_KEYS,
}


_SCOPE_FIELDS = {
    RefreshScope.OVERVIEW: (*_PICTURE_FIELDS, *_DEVICE_STATE_FIELDS, F.SIGNAL_IS_HDR,
                            F.IS_DESKTOP_SOURCE),
    RefreshScope.PICTURE: (*_PICTURE_FIELDS, F.SIGNAL_IS_HDR, F.USB_C_TYPE, F.USB_POWER_SUPPLY),
    RefreshScope.GAME: (*_GAME_FIELDS, F.SIGNAL_IS_HDR, F.IS_DESKTOP_SOURCE),
    RefreshScope.SOURCE: (F.USB_C_TYPE, F.USB_POWER_SUPPLY, F.IS_DESKTOP_SOURCE),
    RefreshScope.LIGHT: _LIGHT_FIELDS,
    RefreshScope.AUDIO: (*_DEVICE_STATE_FIELDS, *_AUDIO_FIELDS),
}
_ANCHORED_SCOPES = (RefreshScope.OVERVIEW, RefreshScope.PICTURE, RefreshScope.GAME, RefreshScope.SOURCE)


class ReadSession(Protocol):
    @property
    def connected(self) -> bool: ...
    @property
    def generation(self) -> int: ...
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
        self._generation = 0
        self._published_generation: int | None = None

    @classmethod
    def for_target(cls, host: str, port: int, credentials: Credentials) -> MonitorRefresher:
        return cls(AgentClient(host, port, credentials))

    @property
    def connected(self) -> bool:
        return self._session.connected

    @property
    def generation(self) -> int:
        return self._session.generation

    @property
    def snapshot(self) -> MonitorSnapshot:
        if (not self._session.connected
                or self._published_generation != self._session.generation):
            self._snapshot = MonitorSnapshot()
        return self._snapshot

    async def connect(self) -> None:
        async with self._lock:
            if not self._session.connected:
                self._generation += 1
                self._snapshot = MonitorSnapshot()
                await self._session.connect()

    async def close(self) -> None:
        # Invalidate in-flight reads immediately; serialize the actual session close.
        self._generation += 1
        self._snapshot = MonitorSnapshot()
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
            generation = self._generation
            transport_generation = self._session.generation
            if type(transport_generation) is not int or transport_generation <= 0:
                self._snapshot = MonitorSnapshot()
                raise AgentError("agent session generation is unconfirmed")
            try:
                result = await self._refresh(scope)
                self._require_connected()
                if (generation != self._generation
                        or transport_generation != self._session.generation):
                    self._snapshot = MonitorSnapshot()
                    raise AgentError("agent session changed during refresh")
            except BaseException:
                if not self._session.connected:
                    self._snapshot = MonitorSnapshot()
                raise
            self._snapshot = result.snapshot
            self._published_generation = transport_generation
            return result

    def _require_connected(self) -> None:
        if not self._session.connected:
            self._snapshot = MonitorSnapshot()
            raise AgentError("agent is not connected")

    async def _refresh(self, scope: RefreshScope) -> RefreshResult:
        session = self._session
        caps = ReadCapabilities.from_query(session.capability)
        # Requested fields are fresh-or-unknown, while unrelated domains can survive.
        # Upstream separates field versions and guards the session epoch; this offline
        # reader also checks source before publishing any source-bound result.
        before = self.snapshot
        updates: dict[F, MonitorValue | None] = dict.fromkeys(_SCOPE_FIELDS[scope])
        unavailable: list[str] = []
        anchored = scope in _ANCHORED_SCOPES
        source: int | None = None
        game_port_sampled = False

        async def optional(name: str, read: Callable[[], Awaitable[_TYPE]]) -> _TYPE | None:
            try:
                return await read()
            except (AgentError, OSError, asyncio.TimeoutError):
                self._require_connected()
                unavailable.append(name)
                return None

        def source_number(value: MonitorValue | None) -> int | None:
            return value if type(value) is int else None

        def requested(raw: dict[str, str] | None, keys: tuple[str, ...]) -> dict[str, str]:
            # A batch reply may contain extra keys. Only this request's keys
            # carry provenance for the current refresh scope.
            return {key: raw[key] for key in keys if raw is not None and key in raw}

        global_keys = _GLOBAL_KEYS.get(scope)
        if global_keys is not None:
            raw = await optional("global_settings", lambda: session.read_settings(list(global_keys)))
            decoded = MonitorCodec.decode_settings(requested(raw, global_keys))
            if anchored:
                source = source_number(decoded.pop(F.INPUT_SOURCE, None))
                if source != before.input_source:
                    updates.update(dict.fromkeys(_SOURCE_FIELDS))
                updates[F.INPUT_SOURCE] = source
            updates.update(decoded)

        if scope in (RefreshScope.OVERVIEW, RefreshScope.PICTURE) and caps.jni_read:
            jni_raw = await optional("picture_jni", lambda: session.read_jni_settings(list(PICTURE_JNI_KEYS)))
            if jni_raw is not None:
                updates.update(MonitorCodec.decode_jni(requested(jni_raw, PICTURE_JNI_KEYS)))

        if scope in (RefreshScope.GAME, RefreshScope.SOURCE):
            state = await optional("desktop_state", lambda: session.read_state(include_desktop=True))
            if state is not None:
                updates[F.IS_DESKTOP_SOURCE] = MonitorCodec.decode_state(state).get(F.IS_DESKTOP_SOURCE)

        if scope is RefreshScope.GAME and caps.jni_read and source is not None:
            # Use per-connector settings only if this read confirms the monitor
            # is not on Desktop. An absent/failed Desktop observation is unknown.
            port = source if updates[F.IS_DESKTOP_SOURCE] is False else None
            channel_keys = input_read_keys(port) if port is not None else ()
            game_port_sampled = bool(channel_keys)
            raw_jni = await optional("game_jni", lambda: session.read_jni_settings(
                [*channel_keys, _SOURCE_PRESET_KEY]))
            if raw_jni is not None:
                updates.update(MonitorCodec.decode_jni(requested(raw_jni, (*channel_keys, _SOURCE_PRESET_KEY)), port))

        if scope in (RefreshScope.PICTURE, RefreshScope.SOURCE) and caps.system_settings:
            system_raw = await optional("system_settings", lambda: session.read_settings(
                list(SOURCE_SYSTEM_SETTINGS_KEYS), namespace="system"))
            if system_raw is not None:
                updates.update(MonitorCodec.decode_system_settings(requested(system_raw, SOURCE_SYSTEM_SETTINGS_KEYS)))

        if scope in (RefreshScope.AUDIO, RefreshScope.OVERVIEW):
            desktop = scope is RefreshScope.OVERVIEW
            state = await optional("device_state", lambda: session.read_state(include_desktop=desktop))
            if state is not None:
                decoded_state = MonitorCodec.decode_state(state)
                if not desktop:
                    decoded_state.pop(F.IS_DESKTOP_SOURCE, None)
                updates.update(decoded_state)
                updates.update(MonitorCodec.decode_state_diagnostics(state))

        if scope is RefreshScope.AUDIO:
            if not caps.sound_effect:
                unavailable.append("sound_effect_not_advertised")
            else:
                sound = await optional("sound_effect", session.read_sound_effect)
                if sound is not None:
                    decoded_audio = MonitorCodec.decode_audio(sound)
                    if any(field not in decoded_audio for field in _AUDIO_FIELDS):
                        unavailable.append("sound_effect")
                    updates.update(decoded_audio)

        if scope in (RefreshScope.OVERVIEW, RefreshScope.PICTURE, RefreshScope.GAME) and caps.video_signal:
            video = await optional("video_signal", session.video_signal_info)
            if video is not None:
                updates.update(MonitorCodec.decode_video_signal(video))

        if game_port_sampled:
            state = await optional("desktop_recheck", lambda: session.read_state(include_desktop=True))
            desktop_latest = MonitorCodec.decode_state(state).get(F.IS_DESKTOP_SOURCE) if state is not None else None
            if desktop_latest is not False:
                # The last external connector id won't reveal a move to Desktop.
                # Drop dependent observations when the sampled source can't be confirmed.
                updates.update(dict.fromkeys(_SOURCE_FIELDS))
                updates[F.IS_DESKTOP_SOURCE] = desktop_latest
                unavailable.append("game_desktop_changed" if desktop_latest is True else "game_desktop_unconfirmed")

        if scope in (RefreshScope.OVERVIEW, RefreshScope.GAME, RefreshScope.SOURCE):
            desktop_now = updates[F.IS_DESKTOP_SOURCE]
            if desktop_now is not before.is_desktop_source:
                # Desktop can change without a change to the stored last connector.
                # Never carry over old source-specific fields; preserve actual reads
                # for this scope, subject to the subsequent connector recheck.
                for field in _SOURCE_FIELDS:
                    updates.setdefault(field, None)

        if anchored:
            # Read after the last source-dependent operation, including video.info.
            confirmed = await optional("source_recheck", lambda: session.read_settings(
                list(SOURCE_SETTINGS_KEYS)))
            latest = source_number(MonitorCodec.decode_settings(requested(confirmed, SOURCE_SETTINGS_KEYS)).get(F.INPUT_SOURCE))
            if source is None or latest != source:
                desktop = updates.get(F.IS_DESKTOP_SOURCE)
                updates.update(dict.fromkeys(_SOURCE_FIELDS))
                if source is None and latest is None and desktop is True:
                    # The desktop is a separately observed source, not an HDMI id.
                    updates[F.IS_DESKTOP_SOURCE] = True
                updates[F.INPUT_SOURCE] = latest
                prefix = "game_source" if scope is RefreshScope.GAME else "input_source"
                unavailable.append(f"{prefix}_changed" if source is not None and latest is not None
                                   else f"{prefix}_unconfirmed")

        return RefreshResult(before.with_updates(updates), tuple(unavailable))
