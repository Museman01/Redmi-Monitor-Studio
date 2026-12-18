"""Reversible, exact-consent backlight change on a typed synthetic target.

Pinned GProCopilot v1.0.6 (6786a876f9ee5fbd31fbb037bb026ab93da6ca9d):
MonitorSession.setBacklight and ControlPipeline.commitBacklight.
Copyright (c) 2026 silenceLee (MIT); see third_party/gprocopilot/LICENSE.
This fixture models immediate backlight.set (1–100, 10s). It does not ramp,
send a request, run an event loop, use automatic sync, or access hardware.
"""
from __future__ import annotations

from dataclasses import dataclass
from enum import Enum
import hashlib
import json
from threading import RLock

from .gpro_write_context import WriteLease, WriteSelection, WriteTarget, eligibility


def _percent(value: object) -> bool:
    return type(value) is int and 1 <= value <= 100


@dataclass(frozen=True)
class SetBacklight:
    percent: int

    def __post_init__(self) -> None:
        if not _percent(self.percent):
            raise ValueError("backlight must be an integer from 1 to 100")

    def parameter_map(self) -> dict[str, int]:
        return {"value": self.percent}

    @property
    def wire_name(self) -> str:
        return "backlight.set"

    @property
    def timeout_seconds(self) -> float:
        return 10.0


@dataclass(frozen=True)
class BacklightSample:
    percent: int
    read_ms: int
    serial: int
    manual_revision: int
    value_revision: int


class BacklightPhase(str, Enum):
    PREFLIGHT = "preflight"
    APPLY_CONSENT = "apply_consent"
    APPLY_READBACK = "apply_readback"
    APPLIED = "applied"
    RESTORE_CONSENT = "restore_consent"
    RESTORE_READBACK = "restore_readback"
    COMPLETE = "complete"
    BLOCKED = "blocked"


@dataclass(frozen=True)
class BacklightOffer:
    selection: WriteSelection
    request: SetBacklight
    phase: BacklightPhase
    preflight: BacklightSample


@dataclass(frozen=True)
class FixtureBacklightReceipt:
    offer: BacklightOffer
    acknowledged_ms: int


@dataclass(frozen=True)
class BacklightView:
    phase: BacklightPhase
    last_confirmed_percent: int | None
    reason: str | None = None
    simulation_only: bool = True


class FakeBacklightDevice:
    """Holds observations separately from accepted synthetic operation receipts."""
    def __init__(self, target: WriteTarget):
        self._lock = RLock()
        self._target = target
        self._epoch = 0
        self._operation = 0
        self._active_operation: int | None = None
        self._serial = 0
        self._sample: BacklightSample | None = None
        self._accepts = True
        self._receipts: list[FixtureBacklightReceipt] = []

    def reselect(self, target: WriteTarget) -> None:
        with self._lock:
            self._target = target
            self._epoch += 1
            self._sample = None
            self._active_operation = None

    def reject_fixture_requests(self, reject: bool) -> None:
        if type(reject) is not bool:
            raise TypeError("fixture rejection flag must be boolean")
        with self._lock:
            self._accepts = not reject

    @property
    def receipts(self) -> tuple[FixtureBacklightReceipt, ...]:
        with self._lock:
            return tuple(self._receipts)

    def observe(self, percent: int, *, read_ms: int, manual: bool = False) -> None:
        """A fixture sample may mark a manual intervention even at the same value."""
        if not _percent(percent) or type(read_ms) is not int or read_ms < 0 or type(manual) is not bool:
            raise ValueError("invalid independently observed fixture backlight")
        with self._lock:
            old = self._sample
            if old is not None and read_ms <= old.read_ms:
                raise ValueError("out-of-order fixture observation")
            self._serial += 1
            self._sample = BacklightSample(
                percent, read_ms, self._serial,
                (old.manual_revision if old else 0) + manual,
                (old.value_revision if old else 0) + (old is not None and old.percent != percent),
            )


class BacklightRoundtrip:
    """Two separate exact approvals and two independent readbacks on one fake."""
    def __init__(self, fake: FakeBacklightDevice, requested_percent: int, *,
                 read_only: bool = True, max_sample_age_ms: int = 5000):
        if type(fake) is not FakeBacklightDevice:
            raise TypeError("a concrete in-memory backlight fixture is required")
        if (type(read_only) is not bool or type(max_sample_age_ms) is not int
                or max_sample_age_ms <= 0):
            raise ValueError("explicit scope and positive sample age are required")
        self._request = SetBacklight(requested_percent)
        self._fake = fake
        with fake._lock:
            self._target = fake._target
            self._epoch = fake._epoch
            fake._operation += 1
            self._operation = fake._operation
        self._read_only = read_only
        self._age = max_sample_age_ms
        self._now = 0
        self._baseline: BacklightSample | None = None
        self._applied: BacklightSample | None = None
        self._offer: BacklightOffer | None = None
        self._receipt: FixtureBacklightReceipt | None = None
        self._state = BacklightView(BacklightPhase.PREFLIGHT, None)

    @property
    def view(self) -> BacklightView:
        return self._state

    def _time(self, now_ms: int) -> None:
        if type(now_ms) is not int or now_ms < self._now:
            raise ValueError("fixture time must be nondecreasing integer milliseconds")
        self._now = now_ms

    def _set(self, phase: BacklightPhase, reason: str | None = None, *,
             confirmed: int | None = None, clear: bool = False) -> BacklightView:
        self._state = BacklightView(
            phase, (None if clear else self._state.last_confirmed_percent if confirmed is None else confirmed),
            reason)
        if phase in (BacklightPhase.COMPLETE, BacklightPhase.BLOCKED):
            if self._fake._active_operation == self._operation:
                self._fake._active_operation = None
            self._offer = self._receipt = None
        return self._state

    def _same(self) -> bool:
        return self._target == self._fake._target and self._epoch == self._fake._epoch

    def _fresh(self, after: int | None = None) -> BacklightSample | None:
        sample = self._fake._sample
        if (sample is None or not 0 <= self._now - sample.read_ms <= self._age
                or (after is not None and sample.read_ms <= after)):
            return None
        return sample

    def _plan(self, phase: BacklightPhase, request: SetBacklight,
              sample: BacklightSample) -> BacklightOffer:
        body = {
            "context_epoch": self._epoch, "operation_serial": self._operation,
            "phase": phase.value, "command": request.wire_name, "parameters": request.parameter_map(),
            "preflight_serial": sample.serial, "preflight_percent": sample.percent,
        }
        digest = hashlib.sha256(json.dumps(body, sort_keys=True,
                                          separators=(",", ":")).encode("utf-8")).hexdigest()
        selection = WriteSelection(self._target, request.wire_name + ":" + phase.value, digest)
        self._offer = BacklightOffer(selection, request, phase, sample)
        self._set(phase, confirmed=sample.percent)
        return self._offer

    def prepare_apply(self, *, now_ms: int) -> BacklightOffer | None:
        with self._fake._lock:
            self._time(now_ms)
            if self._state.phase is not BacklightPhase.PREFLIGHT:
                return None
            if not self._same():
                self._set(BacklightPhase.BLOCKED, "target_changed", clear=True)
                return None
            if self._read_only or (reason := eligibility(self._target, require_signal=True)):
                self._set(BacklightPhase.BLOCKED, "read_only_scope" if self._read_only else reason)
                return None
            sample = self._fresh()
            if sample is None:
                self._set(BacklightPhase.PREFLIGHT, "fresh_baseline_required")
                return None
            self._baseline = sample
            if sample.percent == self._request.percent:
                self._set(BacklightPhase.BLOCKED, "already_at_target", confirmed=sample.percent)
                return None
            return self._plan(BacklightPhase.APPLY_CONSENT, self._request, sample)

    def prepare_restore(self, *, now_ms: int) -> BacklightOffer | None:
        with self._fake._lock:
            self._time(now_ms)
            if self._state.phase is not BacklightPhase.APPLIED:
                return None
            if not self._same():
                self._set(BacklightPhase.BLOCKED, "target_changed", clear=True)
                return None
            assert self._applied is not None and self._baseline is not None
            latest = self._fake._sample
            if latest is not None and (
                latest.manual_revision != self._applied.manual_revision
                or latest.value_revision != self._applied.value_revision
            ):
                self._set(BacklightPhase.BLOCKED, "manual_or_intervening_change")
                return None
            sample = self._fresh(self._applied.read_ms)
            if sample is None:
                self._set(BacklightPhase.APPLIED, "fresh_restore_preflight_required")
                return None
            if sample.percent != self._request.percent:
                self._set(BacklightPhase.BLOCKED, "manual_or_intervening_change")
                return None
            return self._plan(BacklightPhase.RESTORE_CONSENT, SetBacklight(self._baseline.percent), sample)

    def accept(self, offer: BacklightOffer, lease: WriteLease, *, now_ms: int) -> BacklightView:
        with self._fake._lock:
            self._time(now_ms)
            if not self._same():
                return self._set(BacklightPhase.BLOCKED, "target_changed", clear=True)
            if (self._offer is None or offer != self._offer
                    or self._state.phase is not offer.phase):
                return self._set(self._state.phase, "stale_offer")
            sample = self._fresh()
            if sample is None or sample != offer.preflight:
                return self._set(BacklightPhase.BLOCKED, "preflight_changed")
            if (self._fake._active_operation is not None
                    and self._fake._active_operation != self._operation):
                return self._set(self._state.phase, "another_fixture_operation_active")
            if type(lease) is not WriteLease:
                return self._set(self._state.phase, "consent_rejected")
            try:
                lease.begin(offer.selection, now_ms / 1000)
            except ValueError:
                return self._set(self._state.phase, "consent_rejected")
            if not self._fake._accepts:
                return self._set(BacklightPhase.BLOCKED, "fixture_rejected")
            self._fake._active_operation = self._operation
            self._receipt = FixtureBacklightReceipt(offer, now_ms)
            self._fake._receipts.append(self._receipt)
            self._offer = None
            next_phase = (BacklightPhase.APPLY_READBACK if offer.phase is BacklightPhase.APPLY_CONSENT
                          else BacklightPhase.RESTORE_READBACK)
            return self._set(next_phase, "independent_readback_required")

    def confirm_readback(self, *, now_ms: int) -> BacklightView:
        with self._fake._lock:
            self._time(now_ms)
            if not self._same():
                return self._set(BacklightPhase.BLOCKED, "target_changed", clear=True)
            receipt = self._receipt
            if receipt is None:
                return self._state
            latest = self._fake._sample
            if latest is not None and latest.manual_revision != receipt.offer.preflight.manual_revision:
                return self._set(BacklightPhase.BLOCKED, "manual_or_intervening_change")
            sample = self._fresh(receipt.acknowledged_ms)
            if sample is None:
                return self._set(self._state.phase, "independent_readback_required")
            if sample.percent != receipt.offer.request.percent:
                return self._set(BacklightPhase.BLOCKED, "readback_mismatch", confirmed=sample.percent)
            # The expected single transition may occur once. More observations of
            # the same value are fine, but an observed excursion cannot be hidden.
            if sample.value_revision != receipt.offer.preflight.value_revision + 1:
                return self._set(BacklightPhase.BLOCKED, "manual_or_intervening_change")
            if self._state.phase is BacklightPhase.APPLY_READBACK:
                self._applied = sample
                self._receipt = None
                return self._set(BacklightPhase.APPLIED, confirmed=sample.percent)
            return self._set(BacklightPhase.COMPLETE, confirmed=sample.percent)


    def abandon(self) -> BacklightView:
        """Explicitly release the fixture reservation without a restore command."""
        with self._fake._lock:
            if self._state.phase in (BacklightPhase.COMPLETE, BacklightPhase.BLOCKED):
                return self._state
            return self._set(BacklightPhase.BLOCKED, "abandoned_without_restore")
