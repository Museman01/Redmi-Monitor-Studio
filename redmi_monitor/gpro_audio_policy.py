"""Deterministic, offline v1.0.6 audio orchestration above the command planner.

Adapted from GProCopilot ControlPipeline (6786a876f9ee5fbd31fbb037bb026ab93da6ca9d).
Copyright (c) 2026 silenceLee, MIT; see third_party/gprocopilot/LICENSE.
Callers provide time, capabilities and readback. No timer, I/O, or command execution.
"""
from __future__ import annotations

from dataclasses import dataclass

from .gpro_audio_plan import (
    AudioCapabilities, AudioCommand, AudioPlanUnavailable, DapParameter, plan_audio_output, plan_dap,
    plan_equalizer, plan_equalizer_reset, plan_mute, plan_sound_mode, plan_volume,
)
from .gpro_codec import AudioOutputDevice, MonitorCodec, MonitorField as F, MonitorSnapshot, SoundMode
from .gprocopilot import DeviceState, SoundEffectState

_EQ = (F.EQ_BAND120, F.EQ_BAND500, F.EQ_BAND1500, F.EQ_BAND4500, F.EQ_BAND10000)
_DAP = {DapParameter.SURROUND: F.DAP_SURROUND,
        DapParameter.DIALOGUE_ENHANCE: F.DAP_DIALOGUE_ENHANCE,
        DapParameter.BASS_ENHANCE: F.DAP_BASS_ENHANCE}
_BASIC = {F.VOLUME, F.MUTED}
_SOUND_MODES = frozenset(mode.value for mode in SoundMode)
_AUDIO_OUTPUTS = frozenset(device.value for device in AudioOutputDevice)


def _bounded(value: object, low: int, high: int) -> bool:
    return type(value) is int and low <= value <= high


def valid_audio_readback(state: DeviceState | SoundEffectState) -> bool:
    """Validate the entire audio readback before any part can be published."""
    if isinstance(state, DeviceState):
        return ((state.volume is None or _bounded(state.volume, 0, 100))
                and (state.muted is None or type(state.muted) is bool))
    if isinstance(state, SoundEffectState):
        return (type(state.active_mode_id) is int and state.active_mode_id in _SOUND_MODES
                and type(state.output_device) is int and state.output_device in _AUDIO_OUTPUTS
                and all(_bounded(value, 0, 10) for value in (
                    state.surround, state.dialogue_enhance, state.bass_enhance))
                and type(state.eq_levels) is tuple and len(state.eq_levels) == len(_EQ)
                and all(_bounded(level, -10, 10) for level in state.eq_levels))
    return False


@dataclass(frozen=True)
class AudioDispatch:
    generation: int
    revision: int
    command: AudioCommand


@dataclass(frozen=True)
class _Intent:
    command: AudioCommand
    fields: tuple[F, ...]
    revision: int
    due_ms: int


@dataclass(frozen=True)
class _InFlight:
    dispatch: AudioDispatch
    fields: tuple[F, ...]
    versions: dict[F, int]


class AudioPolicy:
    """A generation-scoped intent ledger with a confirmed-only public snapshot."""
    def __init__(self) -> None:
        self.generation = 0
        self._confirmed = MonitorSnapshot()
        self._caps = AudioCapabilities()
        self._pending: dict[F, _Intent] = {}
        self._inflight: dict[int, _InFlight] = {}
        self._versions: dict[F, int] = {}
        self._next_revision = 0
        self._now_ms = 0
        self._volume_baseline: bool | None = None
        self._eq_edits: dict[int, int] = {}

    @property
    def confirmed(self) -> MonitorSnapshot:
        return self._confirmed

    def start_generation(self, caps: AudioCapabilities,
                         confirmed: MonitorSnapshot | None = None) -> int:
        self.generation += 1
        self._caps = caps
        self._confirmed = (confirmed or MonitorSnapshot()) if caps.connected else MonitorSnapshot()
        self._pending.clear()
        self._inflight.clear()
        self._versions.clear()
        self._volume_baseline = None
        self._eq_edits.clear()
        return self.generation

    def _advance(self, now_ms: int, delay_ms: int = 0) -> int:
        if type(now_ms) is not int or now_ms < self._now_ms:
            raise ValueError("caller time must be a nondecreasing integer")
        if type(delay_ms) is not int or delay_ms < 0:
            raise ValueError("debounce must be a nonnegative integer")
        self._now_ms = now_ms
        return now_ms + delay_ms

    def _queue(self, key: F, command: AudioCommand, fields: tuple[F, ...], due: int) -> None:
        self._next_revision += 1
        for field in fields:
            self._versions[field] = self._next_revision
        self._pending[key] = _Intent(command, fields, self._next_revision, due)

    def queue_volume(self, value: int, now_ms: int, *, debounce_ms: int = 0) -> None:
        baseline = (self._volume_baseline if self._has_active(F.VOLUME)
                    else self._confirmed.muted)
        command = plan_volume(self._caps, value, baseline_muted=baseline)
        due = self._advance(now_ms, debounce_ms)
        self._volume_baseline = baseline
        self._queue(F.VOLUME, command, (F.VOLUME, F.MUTED), due)

    def queue_mute(self, muted: bool, now_ms: int) -> None:
        command = plan_mute(self._caps, muted)
        due = self._advance(now_ms)
        self._pending.pop(F.VOLUME, None)
        self._volume_baseline = None
        self._queue(F.MUTED, command, (F.MUTED,), due)

    def queue_dap(self, parameter: DapParameter, value: int, now_ms: int,
                  *, debounce_ms: int = 120) -> None:
        self._require_settled_sound_mode()
        command = plan_dap(self._caps, parameter, value)
        key = _DAP[parameter]
        self._queue(key, command, (key,), self._advance(now_ms, debounce_ms))

    def queue_sound_mode(self, mode: int, now_ms: int) -> None:
        command = plan_sound_mode(self._caps, mode)
        due = self._advance(now_ms)
        self.cancel_sound_adjustments()
        self._queue(F.SOUND_MODE, command, (F.SOUND_MODE,), due)

    def cancel_sound_adjustments(self) -> None:
        """Drop both debounced and issued EQ/DAP intents before a preset change."""
        scoped = frozenset((*_EQ, *_DAP.values()))
        for key in tuple(self._pending):
            if key in scoped:
                del self._pending[key]
        for revision, flight in tuple(self._inflight.items()):
            if not scoped.isdisjoint(flight.fields):
                self._retire(revision)
        self._eq_edits.clear()

    def _require_settled_sound_mode(self) -> None:
        if self._has_active(F.SOUND_MODE):
            raise AudioPlanUnavailable("wait for the sound preset before editing EQ or DAP")


    def queue_audio_output(self, output: int, now_ms: int) -> None:
        command = plan_audio_output(self._caps, output)
        self._queue(F.AUDIO_OUTPUT_DEVICE, command, (F.AUDIO_OUTPUT_DEVICE,),
                    self._advance(now_ms))

    def queue_eq_band(self, index: int, value: int, now_ms: int,
                      *, debounce_ms: int = 150) -> None:
        self._require_settled_sound_mode()
        edits = (*self._eq_edits.items(), (index, value))
        command = plan_equalizer(self._caps, self._confirmed.eq_levels, edits)
        due = self._advance(now_ms, debounce_ms)
        self._eq_edits[index] = value
        self._queue(_EQ[0], command, _EQ, due)

    def queue_eq_reset(self, now_ms: int) -> None:
        self._require_settled_sound_mode()
        command = plan_equalizer_reset(self._caps)
        due = self._advance(now_ms)
        self._eq_edits = dict.fromkeys(range(len(_EQ)), 0)
        self._queue(_EQ[0], command, _EQ, due)

    def take_due(self, now_ms: int) -> tuple[AudioDispatch, ...]:
        self._advance(now_ms)
        ready = sorted(((key, intent) for key, intent in self._pending.items()
                        if intent.due_ms <= now_ms),
                       key=lambda item: (item[1].due_ms, item[1].revision))
        result = []
        for key, intent in ready:
            del self._pending[key]
            dispatch = AudioDispatch(self.generation, intent.revision, intent.command)
            self._inflight[intent.revision] = _InFlight(dispatch, intent.fields, self._versions.copy())
            result.append(dispatch)
        return tuple(result)

    def _has_active(self, field: F) -> bool:
        return (any(field in intent.fields for intent in self._pending.values())
                or any(field in flight.fields for flight in self._inflight.values()))

    def _retire(self, revision: int) -> None:
        del self._inflight[revision]
        if not self._has_active(F.VOLUME):
            self._volume_baseline = None
        if not self._has_active(_EQ[0]):
            self._eq_edits.clear()

    def confirm(self, dispatch: AudioDispatch, state: DeviceState | SoundEffectState) -> bool:
        flight = self._inflight.get(dispatch.revision)
        if (dispatch.generation != self.generation or flight is None
                or flight.dispatch != dispatch):
            return False
        is_sound = dispatch.command.command == "soundEffectSet"
        if is_sound:
            if not isinstance(state, SoundEffectState):
                raise TypeError("expected sound effect readback")
            if not valid_audio_readback(state):
                return False
            updates = MonitorCodec.decode_audio(state)
        else:
            if not isinstance(state, DeviceState):
                raise TypeError("expected device readback")
            if not valid_audio_readback(state):
                return False
            # A mute acknowledgement only confirms mute; a volume reply may confirm both.
            updates = {f: v for f, v in MonitorCodec.decode_state(state).items()
                       if f in flight.fields and f in _BASIC}
        blocked = {field for i in self._pending.values() for field in i.fields}
        blocked |= {field for i in self._inflight.values()
                    if i.dispatch.revision != dispatch.revision for field in i.fields}
        filtered = {field: value for field, value in updates.items()
                    if field not in blocked
                    and self._versions.get(field, 0) == flight.versions.get(field, 0)
                    and (field not in flight.fields
                         or self._versions.get(field) == dispatch.revision)}
        self._confirmed = self._confirmed.with_updates(filtered)
        self._retire(dispatch.revision)
        # A newer complete readback prevents older cross-field confirmations.
        for field in filtered:
            self._versions[field] = max(self._versions.get(field, 0), dispatch.revision)
        return True

    def fail(self, dispatch: AudioDispatch) -> bool:
        flight = self._inflight.get(dispatch.revision)
        if flight is None or flight.dispatch != dispatch or dispatch.generation != self.generation:
            return False
        self._retire(dispatch.revision)
        return True
