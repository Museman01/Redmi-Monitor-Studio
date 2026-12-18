"""Headless audio-page feedback driven only by synthetic monitor fixtures.

There is no live target selector, transport, command dispatch, or GUI. The
fictional session is fixed to a simulation identity; its generation can change.
"""
from __future__ import annotations

from dataclasses import dataclass, replace
from enum import Enum
import json
from typing import Sequence

from .gpro_audio_plan import AudioCapabilities, DapParameter
from .gpro_audio_runtime import AudioOffer, AudioRuntime, FixtureReadback, FixtureReceipt
from .gpro_audio_sim import AudioCapture
from .gpro_codec import InputSource, MonitorSnapshot
from .gpro_write_context import WriteLease, WriteTarget, authorize
from .gprocopilot import DeviceState, SoundEffectState


class FeedbackCode(str, Enum):
    READY = "ready"
    SELECTED = "fixture_selected"
    PENDING = "awaiting_confirmation"
    ACCEPTED = "awaiting_fixture_readback"
    CONFIRMED = "confirmed_fixture"
    REJECTED = "rejected_fixture"
    STALE = "stale_fixture"
    MISMATCH = "mismatch_fixture"
    PARTIAL = "partial_fixture"
    UNAVAILABLE = "readback_unavailable"


@dataclass(frozen=True)
class AudioFeedback:
    code: FeedbackCode
    snapshot: MonitorSnapshot
    detail: str
    simulation_only: bool = True


# Identifiers obtain the existing pure runtime's compatibility gate behavior,
# but there is no real endpoint, credential, dispatch callback or device handle.
_FIXTURE = WriteTarget("audio-preview-fixture", "XMI3009", "1.0.1.33", 1,
                       InputSource.DP, False, True, True, True)
_CAPS = AudioCapabilities(connected=True, sound_effect=True)


class AudioPagePreview:
    """Stage one action, require simulated approval, then take separate evidence."""
    def __init__(self):
        self._runtime = AudioRuntime(read_only=False)
        self._target = _FIXTURE
        self._runtime.select(self._target, _CAPS, confirmed=MonitorSnapshot(volume=20, muted=True))
        self._offer: AudioOffer | None = None
        self._receipt: FixtureReceipt | None = None
        self._feedback = self._result(FeedbackCode.READY, "Simulation ready. No hardware access.")

    @property
    def feedback(self) -> AudioFeedback:
        return self._feedback

    def _result(self, code: FeedbackCode, detail: str) -> AudioFeedback:
        self._feedback = AudioFeedback(code, self._runtime.confirmed, detail)
        return self._feedback

    def replace_fixture(self, *, baseline: MonitorSnapshot) -> AudioFeedback:
        self._target = replace(self._target, session_generation=self._target.session_generation + 1)
        self._runtime.select(self._target, _CAPS, confirmed=baseline)
        self._offer = None
        self._receipt = None
        return self._result(FeedbackCode.SELECTED, "New simulated session; old offers are invalid.")

    def _require_idle(self) -> None:
        if self._offer is not None or self._receipt is not None:
            raise ValueError("finish or discard the current simulated preview first")

    def _offered(self, now_ms: int) -> AudioOffer:
        (offer,) = self._runtime.offer_due(now_ms)
        self._offer = offer
        self._result(FeedbackCode.PENDING, "Simulated action needs explicit confirmation.")
        return offer

    def stage_volume(self, value: int, *, now_ms: int) -> AudioOffer:
        self._require_idle()
        self._runtime.queue_volume(value, now_ms)
        return self._offered(now_ms)

    def stage_mute(self, muted: bool, *, now_ms: int) -> AudioOffer:
        self._require_idle()
        self._runtime.queue_mute(muted, now_ms)
        return self._offered(now_ms)

    def stage_sound_mode(self, mode: int, *, now_ms: int) -> AudioOffer:
        self._require_idle()
        self._runtime.queue_sound_mode(mode, now_ms)
        return self._offered(now_ms)

    def stage_audio_output(self, output: int, *, now_ms: int) -> AudioOffer:
        self._require_idle()
        self._runtime.queue_audio_output(output, now_ms)
        return self._offered(now_ms)

    def stage_dap(self, parameter: DapParameter, value: int, *, now_ms: int) -> AudioOffer:
        self._require_idle()
        self._runtime.queue_dap(parameter, value, now_ms, debounce_ms=0)
        return self._offered(now_ms)

    def stage_eq(self, index: int, value: int, *, now_ms: int) -> AudioOffer:
        self._require_idle()
        self._runtime.queue_eq_band(index, value, now_ms, debounce_ms=0)
        return self._offered(now_ms)

    def stage_eq_reset(self, *, now_ms: int) -> AudioOffer:
        self._require_idle()
        self._runtime.queue_eq_reset(now_ms)
        return self._offered(now_ms)

    def confirm(self, offer: AudioOffer, *, now_ms: int, explicit_confirmation: bool,
                fixture_accepts: bool = True) -> tuple[AudioFeedback, FixtureReceipt | None]:
        if offer != self._offer:
            return self._result(FeedbackCode.STALE, "This simulated offer is no longer current."), None
        if explicit_confirmation is not True:
            self._discard_offer()
            return self._result(FeedbackCode.REJECTED, "Simulated action was not approved."), None
        now = now_ms / 1000
        auth = authorize(offer.selection, explicit_confirmation=True, now=now,
                         deadline=now + 1, require_signal=False)
        receipt = self._runtime.accept_fixture(
            offer, WriteLease(auth, require_signal=False), now_ms=now_ms, accept=fixture_accepts)
        self._offer = None
        self._receipt = receipt
        if receipt is None:
            return self._result(FeedbackCode.REJECTED, "The simulated receiver rejected the action."), None
        return self._result(FeedbackCode.ACCEPTED, "Accepted in simulation; awaiting a separate read."), receipt

    def _discard_offer(self) -> None:
        # Invalidate the unused intent without authorizing it or losing confirmed state.
        self._runtime.select(self._target, _CAPS, confirmed=self._runtime.confirmed)
        self._offer = None

    def feed(self, receipt: FixtureReceipt, state: DeviceState | SoundEffectState | None,
             *, read_ms: int, now_ms: int) -> AudioFeedback:
        if receipt != self._receipt:
            return self._result(FeedbackCode.STALE, "Readback belongs to an obsolete simulated action.")
        if state is None:
            return self._result(FeedbackCode.UNAVAILABLE, "No separate simulated reading yet.")
        d = receipt.offer.dispatch
        capture = FixtureReadback(receipt, receipt.offer.selection.target, read_ms,
                                  AudioCapture(d.generation, d.revision, state))
        result = self._runtime.deliver_fixture(capture, now_ms=now_ms)
        if result.consumed:
            self._receipt = None
        by_status = {
            "matched": (FeedbackCode.CONFIRMED, "Separate simulated read matched the action."),
            "mismatch": (FeedbackCode.MISMATCH, "Simulated read differs; showing the observed values."),
            "partial": (FeedbackCode.PARTIAL, "Simulated read confirmed only part of the action."),
            "stale_readback": (FeedbackCode.STALE, "Reading was not fresh enough for this simulated action."),
        }
        code, detail = by_status.get(result.status, (FeedbackCode.UNAVAILABLE,
                                                    "Simulated reading could not confirm the action."))
        return self._result(code, detail)

    def abandon(self) -> AudioFeedback:
        if self._offer is not None:
            self._discard_offer()
        if self._receipt is not None:
            self._runtime.abandon_fixture(self._receipt)
            self._receipt = None
        return self._result(FeedbackCode.UNAVAILABLE, "Simulated action cleared without applying values.")


def demo() -> tuple[dict[str, object], ...]:
    page = AudioPagePreview()
    volume = page.stage_volume(44, now_ms=0)
    _, receipt = page.confirm(volume, now_ms=1, explicit_confirmation=True)
    assert receipt is not None
    good = page.feed(receipt, DeviceState(volume=44, muted=False), read_ms=2, now_ms=2)
    mute = page.stage_mute(True, now_ms=3)
    denied, _ = page.confirm(mute, now_ms=4, explicit_confirmation=True, fixture_accepts=False)
    old = page.stage_sound_mode(4, now_ms=5)
    changed = page.replace_fixture(baseline=MonitorSnapshot(volume=18, muted=False))
    stale, _ = page.confirm(old, now_ms=6, explicit_confirmation=True)
    return tuple({
        "simulation_only": event.simulation_only,
        "status": event.code.value,
        "volume": event.snapshot.volume,
        "muted": event.snapshot.muted,
    } for event in (good, denied, changed, stale))


def main(argv: Sequence[str] = ()) -> int:
    if argv:
        raise ValueError("this module only runs its fixed, headless fixture demo")
    print(json.dumps(demo(), separators=(",", ":")))
    return 0


if __name__ == "__main__":
    import sys
    raise SystemExit(main(sys.argv[1:]))
