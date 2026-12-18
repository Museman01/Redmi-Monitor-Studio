"""Offline command intent for GProCopilot audio controls, not a sender.

Adapted from v1.0.6 (6786a876f9ee5fbd31fbb037bb026ab93da6ca9d):
ControlPipeline, MonitorSession, AgentClient, and ControlOptionCatalog.
Copyright (c) 2026 silenceLee (MIT); see third_party/gprocopilot/LICENSE.
No transport, scheduling, optimistic snapshots, credentials, or device access.
"""
from __future__ import annotations

from collections.abc import Iterable, Sequence
from dataclasses import dataclass
from enum import Enum, IntEnum

from .gpro_codec import AudioOutputDevice, EQ_FREQUENCIES_HZ, SoundMode


class AudioPlanUnavailable(ValueError):
    """The modeled session gate does not allow forming this operation."""


@dataclass(frozen=True)
class AudioCapabilities:
    connected: bool = False
    preset_exclusive: bool = False
    sound_effect: bool = False

    def require(self, *, advanced: bool = False) -> None:
        if self.connected is not True:
            raise AudioPlanUnavailable("agent is not connected")
        if self.preset_exclusive is not False:
            raise AudioPlanUnavailable("a preset transaction holds the write gate")
        if advanced and self.sound_effect is not True:
            raise AudioPlanUnavailable("soundEffect is unavailable")


class DapParameter(str, Enum):
    SURROUND = "dapSurround"
    DIALOGUE_ENHANCE = "dapDialogueEnhance"
    BASS_ENHANCE = "dapBassEnhance"


_Param = int | bool | tuple[int, ...]
_JSONParam = int | bool | list[int]


@dataclass(frozen=True)
class AudioCommand:
    command: str
    parameters: tuple[tuple[str, _Param], ...]
    timeout_seconds: float

    def parameter_map(self) -> dict[str, _JSONParam]:
        # Fresh JSON values prevent downstream editing from changing a plan.
        return {key: list(value) if isinstance(value, tuple) else value
                for key, value in self.parameters}

    def request_map(self, request_id: int) -> dict[str, object]:
        """Return the v3 envelope as data only; no serialization or transmission."""
        if type(request_id) is not int or not 0 < request_id < (1 << 63):
            raise ValueError("request ID must be a positive signed 64-bit integer")
        return {"t": "req", "id": request_id, "cmd": self.command, "p": self.parameter_map()}


def _int(value: int, name: str) -> int:
    if type(value) is not int and not isinstance(value, IntEnum):
        raise TypeError(f"{name} must be an integer")
    return int(value)


def _clamped(value: int, lower: int, upper: int, name: str) -> int:
    return min(max(_int(value, name), lower), upper)


def _sound_command(caps: AudioCapabilities, parameter: str, value: _Param) -> AudioCommand:
    caps.require(advanced=True)
    return AudioCommand("soundEffectSet", ((parameter, value),), 12.0)


def plan_volume(caps: AudioCapabilities, value: int, *,
                baseline_muted: bool | None) -> AudioCommand:
    """Use the pre-edit mute baseline, not optimistic state from subsequent edits."""
    caps.require()
    if baseline_muted is not None and type(baseline_muted) is not bool:
        raise TypeError("baseline_muted must be a bool or None")
    bounded = _clamped(value, 0, 100, "volume")
    # A muted baseline changes the volume command itself; no extra mute request.
    return AudioCommand("volume.set", (("value", bounded), ("unmute", baseline_muted is True)), 10.0)


def plan_mute(caps: AudioCapabilities, muted: bool) -> AudioCommand:
    caps.require()
    if type(muted) is not bool:
        raise TypeError("muted must be a bool")
    return AudioCommand("volume.mute", (("muted", muted),), 10.0)


def plan_sound_mode(caps: AudioCapabilities, mode: int) -> AudioCommand:
    caps.require(advanced=True)
    return _sound_command(caps, "modeId", SoundMode(_int(mode, "sound mode")).value)


def plan_audio_output(caps: AudioCapabilities, output: int) -> AudioCommand:
    caps.require(advanced=True)
    value = AudioOutputDevice(_int(output, "audio output")).value
    return _sound_command(caps, "outputDevice", value)


def plan_dap(caps: AudioCapabilities, parameter: DapParameter, value: int) -> AudioCommand:
    caps.require(advanced=True)
    if not isinstance(parameter, DapParameter):
        raise TypeError("parameter must be a DapParameter")
    return _sound_command(caps, parameter.value, _clamped(value, 0, 10, "DAP level"))


def plan_equalizer(caps: AudioCapabilities, current_levels: Sequence[int | None],
                   edits: Iterable[tuple[int, int]]) -> AudioCommand:
    """Form one five-band packet after caller-supplied edits, last edit wins.

    A caller may pass one edit or a batch already coalesced upstream. The
    band order is 120, 500, 1500, 4500, 10000 Hz; unknown values become zero.
    """
    caps.require(advanced=True)
    if len(current_levels) != len(EQ_FREQUENCIES_HZ):
        raise ValueError("exactly five current EQ bands are required")
    levels = [0 if level is None else _clamped(level, -10, 10, "EQ level")
              for level in current_levels]
    edited = False
    for index, value in edits:
        if type(index) is not int or not 0 <= index < len(levels):
            raise ValueError("EQ band index must be in [0, 4]")
        levels[index] = _clamped(value, -10, 10, "EQ level")
        edited = True
    if not edited:
        raise ValueError("at least one EQ band edit is required")
    return _sound_command(caps, "eqLevels", tuple(levels))


def plan_equalizer_reset(caps: AudioCapabilities) -> AudioCommand:
    return _sound_command(caps, "eqLevels", (0,) * len(EQ_FREQUENCIES_HZ))
