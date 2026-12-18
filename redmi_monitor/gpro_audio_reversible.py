"""Fixed 23→27→23 volume round trip, executable only on the exact in-memory fake.

Consent and readback are separate for each leg. This reversible demonstration
intentionally rejects a muted or unknown baseline (it would not restore mute).
There is no endpoint, hardware adapter, polling, or command path.
"""
from __future__ import annotations

from dataclasses import dataclass
from enum import Enum

from .gpro_audio_adapter import AudioAdapter, AudioScope, FakeAudioDevice, SetVolume
from .gpro_audio_policy import valid_audio_readback
from .gpro_audio_runtime import AudioOffer, FixtureReceipt
from .gpro_codec import MonitorSnapshot
from .gpro_write_context import WriteLease
from .gprocopilot import DeviceState


class VolumePhase(str, Enum):
    BASELINE = "await_baseline"
    FORWARD_CONSENT = "await_forward_consent"
    FORWARD_READ = "await_forward_readback"
    APPLIED = "forward_confirmed"
    RESTORE_CONSENT = "await_restore_consent"
    RESTORE_READ = "await_restore_readback"
    COMPLETE = "round_trip_confirmed"
    BLOCKED = "blocked"


@dataclass(frozen=True)
class VolumeWorkflowView:
    phase: VolumePhase
    confirmed_volume: int | None
    reason: str | None
    simulation_only: bool = True


class ReversibleVolumeFixture:
    def __init__(self, device: FakeAudioDevice, *, max_sample_age_ms: int = 5000):
        if type(device) is not FakeAudioDevice:
            raise TypeError("an in-memory audio fixture is required")
        if type(max_sample_age_ms) is not int or max_sample_age_ms <= 0:
            raise ValueError("sample freshness window must be a positive integer")
        self._max_sample_age_ms = max_sample_age_ms
        self._device = device
        self._adapter = AudioAdapter(device, scope=AudioScope.FIXTURE_WRITES)
        with device._lock:
            self._target = device._target
            self._epoch = device._epoch
        self._phase = VolumePhase.BASELINE
        self._offer: AudioOffer | None = None
        self._receipt: FixtureReceipt | None = None
        self._reason: str | None = None
        self._confirmed: int | None = None
        self._applied_read_ms: int | None = None
        self._preflight_ms: int | None = None
        self._now_ms = 0

    @property
    def view(self) -> VolumeWorkflowView:
        return VolumeWorkflowView(self._phase, self._confirmed, self._reason)

    def _clock(self, now_ms: int) -> None:
        if type(now_ms) is not int or now_ms < self._now_ms:
            raise ValueError("fixture time must be nondecreasing integer milliseconds")
        self._now_ms = now_ms

    def _block(self, reason: str) -> VolumeWorkflowView:
        if self._receipt is not None:
            self._adapter.abandon(self._receipt)
        self._phase = VolumePhase.BLOCKED
        self._offer = self._receipt = None
        self._reason = reason
        if reason == "fixture_target_changed":
            self._confirmed = None
        return self.view

    def _same_target(self) -> bool:
        return self._device._epoch == self._epoch and self._device._target == self._target

    def _current_read(self, *, now_ms: int, newer_than: int | None = None
                      ) -> tuple[DeviceState, int] | None:
        # Read the independently supplied fake sample; never derive it from a
        # receipt or an optimistic adapter snapshot. The exact concrete fake's
        # lock also makes the preflight/lease check atomic within the simulation.
        sample = self._device._basic
        if (not self._same_target() or sample is None or sample.target != self._target
                or not 0 <= now_ms - sample.read_ms <= self._max_sample_age_ms
                or (newer_than is not None and sample.read_ms <= newer_than)):
            return None
        value = sample.value
        if not isinstance(value, DeviceState) or not valid_audio_readback(value):
            return None
        return value, sample.read_ms

    def prepare_forward(self, *, now_ms: int) -> AudioOffer | None:
        self._clock(now_ms)
        with self._device._lock:
            if self._phase is not VolumePhase.BASELINE:
                return None
            if not self._same_target():
                self._block("fixture_target_changed")
                return None
            reading = self._current_read(now_ms=now_ms)
            if reading is None:
                self._reason = "baseline_read_unavailable"
                return None
            state, stamp = reading
            if state.volume != 23 or state.muted is not False:
                self._block("baseline_is_not_23_unmuted")
                return None
            self._adapter.select(baseline=MonitorSnapshot(volume=23, muted=False))
            self._confirmed = 23
            self._offer = self._adapter.prepare(SetVolume(27), now_ms=now_ms)
            self._preflight_ms = stamp
            self._phase = VolumePhase.FORWARD_CONSENT
            self._reason = None
            return self._offer

    def prepare_restore(self, *, now_ms: int) -> AudioOffer | None:
        self._clock(now_ms)
        with self._device._lock:
            if self._phase is not VolumePhase.APPLIED:
                return None
            if not self._same_target():
                self._block("fixture_target_changed")
                return None
            reading = self._current_read(now_ms=now_ms, newer_than=self._applied_read_ms)
            if reading is None:
                self._reason = "fresh_restore_preflight_required"
                return None
            state, stamp = reading
            if state.volume != 27 or state.muted is not False:
                self._block("intervening_manual_change")
                return None
            self._offer = self._adapter.prepare(SetVolume(23), now_ms=now_ms)
            self._preflight_ms = stamp
            self._phase = VolumePhase.RESTORE_CONSENT
            self._reason = None
            return self._offer

    def accept(self, offer: AudioOffer, consent: WriteLease, *, now_ms: int) -> VolumeWorkflowView:
        self._clock(now_ms)
        with self._device._lock:
            if not self._same_target():
                return self._block("fixture_target_changed")
            if (self._phase not in (VolumePhase.FORWARD_CONSENT, VolumePhase.RESTORE_CONSENT)
                    or offer != self._offer):
                self._reason = "unknown_or_stale_offer"
                return self.view
            reading = self._current_read(now_ms=now_ms)
            forward = self._phase is VolumePhase.FORWARD_CONSENT
            expected = 23 if forward else 27
            if reading is None:
                self._reason = "preflight_read_unavailable"
                return self.view
            state, stamp = reading
            if state.volume != expected or state.muted is not False:
                return self._block("intervening_manual_change")
            if stamp != self._preflight_ms:
                return self._block("preflight_changed_after_offer")
            try:
                receipt = self._adapter.accept(offer, consent, now_ms=now_ms)
            except (TypeError, ValueError):
                self._reason = "fixture_consent_rejected"
                return self.view
            if receipt is None:
                return self._block("fixture_action_rejected")
            self._receipt = receipt
            self._offer = None
            self._phase = VolumePhase.FORWARD_READ if forward else VolumePhase.RESTORE_READ
            self._reason = "awaiting_independent_readback"
            return self.view

    def read_back(self, *, now_ms: int) -> VolumeWorkflowView:
        self._clock(now_ms)
        with self._device._lock:
            if not self._same_target():
                return self._block("fixture_target_changed")
            if self._receipt is None:
                return self.view
            reading = self._current_read(now_ms=now_ms, newer_than=self._receipt.accepted_ms)
            if reading is None:
                self._reason = "awaiting_independent_readback"
                return self.view
            state, stamp = reading
            if state.volume is None or state.muted is not False:
                # Current audio evidence is not sufficient for the round trip.
                return self._block("unconfirmed_volume_or_mute_changed")
            result = self._adapter.read_back(self._receipt, now_ms=now_ms)
            if not result.consumed:
                self._reason = result.status
                return self.view
            self._receipt = None
            self._confirmed = self._adapter.confirmed.volume
            if result.status != "matched":
                return self._block("observed_volume_did_not_match")
            if self._phase is VolumePhase.FORWARD_READ:
                self._applied_read_ms = stamp
                self._phase = VolumePhase.APPLIED
            else:
                self._phase = VolumePhase.COMPLETE
            self._reason = None
            return self.view
