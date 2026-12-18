"""Typed audio control boundary with only an in-memory device implementation.

The allowlist is volume, mute, and sound mode. No generic command sender/reader,
network endpoint, hardware, OS adapter, credentials, or raw JNI is reachable.
"""
from __future__ import annotations

from dataclasses import dataclass
from enum import Enum
from threading import RLock

from .gpro_audio_plan import AudioCapabilities
from .gpro_audio_runtime import AudioOffer, AudioRuntime, FixtureReadback, FixtureReceipt
from .gpro_audio_sim import AudioCapture, AudioResult
from .gpro_codec import MonitorSnapshot, SoundMode
from .gpro_write_context import WriteLease, WriteTarget, eligibility
from .gprocopilot import DeviceState, SoundEffectState


class AudioScope(str, Enum):
    READ_ONLY = "read_only"
    FIXTURE_WRITES = "fixture_writes"


@dataclass(frozen=True)
class SetVolume:
    volume: int


@dataclass(frozen=True)
class SetMute:
    muted: bool


@dataclass(frozen=True)
class SetSoundMode:
    mode: SoundMode


AudioRequest = SetVolume | SetMute | SetSoundMode


@dataclass(frozen=True)
class _FixtureObservation:
    target: WriteTarget
    read_ms: int
    value: DeviceState | SoundEffectState


class FakeAudioDevice:
    """Recording-only fake. It never derives its read observations from commands."""
    def __init__(self, target: WriteTarget, *, sound_effect: bool = False):
        self._lock = RLock()
        self._target = target
        self._epoch = 0
        self._sound_effect = sound_effect
        self._accepts = True
        self._basic: _FixtureObservation | None = None
        self._sound: _FixtureObservation | None = None
        self._completed: list[FixtureReceipt] = []

    @property
    def target(self) -> WriteTarget:
        with self._lock:
            return self._target

    @property
    def recorded_receipts(self) -> tuple[FixtureReceipt, ...]:
        with self._lock:
            return tuple(self._completed)

    def change_target(self, target: WriteTarget, *, sound_effect: bool = False) -> None:
        with self._lock:
            self._target = target
            self._epoch += 1
            self._sound_effect = sound_effect
            self._basic = self._sound = None

    def reject_fixture_requests(self, reject: bool) -> None:
        if type(reject) is not bool:
            raise TypeError("the fixture rejection flag must be boolean")
        with self._lock:
            self._accepts = not reject

    def observe(self, value: DeviceState | SoundEffectState, *, read_ms: int) -> None:
        if type(read_ms) is not int or read_ms < 0:
            raise ValueError("invalid observation time")
        with self._lock:
            sample = _FixtureObservation(self._target, read_ms, value)
            if isinstance(value, DeviceState):
                if self._basic is not None and read_ms <= self._basic.read_ms:
                    raise ValueError("out-of-order device observation")
                self._basic = sample
            elif isinstance(value, SoundEffectState):
                if self._sound is not None and read_ms <= self._sound.read_ms:
                    raise ValueError("out-of-order sound observation")
                self._sound = sample
            else:
                raise TypeError("typed fixture observation required")


class AudioAdapter:
    """Scoped façade; real adapters intentionally cannot be passed to this class."""
    def __init__(self, device: FakeAudioDevice, *, scope: AudioScope = AudioScope.READ_ONLY):
        if type(device) is not FakeAudioDevice or not isinstance(scope, AudioScope):
            raise TypeError("this adapter requires an in-memory fake and an explicit audio scope")
        self._device = device
        self._scope = scope
        self._runtime = AudioRuntime(read_only=scope is AudioScope.READ_ONLY)
        self._selected: WriteTarget | None = None
        self._selected_epoch: int | None = None
        self._accepted: FixtureReceipt | None = None

    @property
    def confirmed(self) -> MonitorSnapshot:
        with self._device._lock:
            self._invalidate_changed_target()
            return self._runtime.confirmed

    def select(self, *, baseline: MonitorSnapshot | None = None) -> None:
        """Select the current fixture identity, not a host or network target."""
        with self._device._lock:
            self._selected = self._device._target
            self._selected_epoch = self._device._epoch
            self._accepted = None
            caps = AudioCapabilities(connected=self._selected.connected is True,
                                    sound_effect=self._device._sound_effect is True)
            self._runtime.select(self._selected, caps, confirmed=baseline)

    def _invalidate_changed_target(self) -> bool:
        if self._selected is None:
            return False
        if self._device._target != self._selected or self._device._epoch != self._selected_epoch:
            self._selected = None
            self._selected_epoch = None
            self._accepted = None
            self._runtime.select(None, AudioCapabilities())
            return True
        return False

    def prepare(self, request: AudioRequest, *, now_ms: int) -> AudioOffer:
        with self._device._lock:
            self._invalidate_changed_target()
            if self._selected is None:
                raise ValueError("fixture_target_not_selected")
            if self._scope is not AudioScope.FIXTURE_WRITES:
                raise ValueError("read_only_scope")
            if reason := eligibility(self._selected, require_signal=False):
                raise ValueError(reason)
            if type(request) is SetVolume:
                if type(request.volume) is not int:
                    raise TypeError("typed volume request required")
                self._runtime.queue_volume(request.volume, now_ms)
            elif type(request) is SetMute:
                self._runtime.queue_mute(request.muted, now_ms)
            elif type(request) is SetSoundMode:
                if not isinstance(request.mode, SoundMode):
                    raise TypeError("typed sound mode is required")
                self._runtime.queue_sound_mode(request.mode, now_ms)
            else:
                raise TypeError("unsupported audio request")
            (offer,) = self._runtime.offer_due(now_ms)
            return offer

    def accept(self, offer: AudioOffer, consent: WriteLease, *, now_ms: int) -> FixtureReceipt | None:
        with self._device._lock:
            if self._scope is not AudioScope.FIXTURE_WRITES:
                raise ValueError("read_only_scope")
            if self._invalidate_changed_target() or self._selected is None:
                raise ValueError("fixture_identity_changed")
            receipt = self._runtime.accept_fixture(offer, consent, now_ms=now_ms,
                                                    accept=self._device._accepts)
            if receipt is not None:
                self._device._completed.append(receipt)
                self._accepted = receipt
            return receipt

    def read_back(self, receipt: FixtureReceipt, *, now_ms: int) -> AudioResult:
        with self._device._lock:
            if self._invalidate_changed_target() or self._selected is None:
                return AudioResult(False, "stale_generation_or_target")
            if receipt != self._accepted:
                return AudioResult(False, "duplicate_or_unknown")
            dispatch = receipt.offer.dispatch
            if dispatch.command.command == "soundEffectSet":
                observation = self._device._sound
            else:
                observation = self._device._basic
            if observation is None:
                return self._runtime.deliver_fixture(None, now_ms=now_ms)
            reading = FixtureReadback(
                receipt, observation.target, observation.read_ms,
                AudioCapture(dispatch.generation, dispatch.revision, observation.value),
            )
            result = self._runtime.deliver_fixture(reading, now_ms=now_ms)
            if result.consumed:
                self._accepted = None
            return result

    def abandon(self, receipt: FixtureReceipt) -> bool:
        with self._device._lock:
            if self._invalidate_changed_target() or receipt != self._accepted:
                return False
            self._accepted = None
            return self._runtime.abandon_fixture(receipt)
