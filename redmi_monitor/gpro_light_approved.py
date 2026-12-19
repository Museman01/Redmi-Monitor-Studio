"""Single exact-approved fake color-temperature request, no live adapter.

Authorization binds full target, independent preflight mode/illumination/temp
and exact intended payload. A fake ACK never modifies the observation.
"""
from dataclasses import dataclass
from hashlib import sha256
import json

from .gpro_lighting_plan import ConfirmedLighting, LightingGate
from .gpro_light_sim import (
    Evidence, LightAck, LightReadback, LightTrial, ReadbackSource, RequestKey,
    accept_ack, begin_trial, verify_observation,
)
from .gpro_write_context import WriteLease, WriteSelection, WriteTarget, eligibility


@dataclass(frozen=True)
class FakeLightSample:
    target: WriteTarget
    observation: LightReadback


@dataclass(frozen=True)
class LightOffer:
    selection: WriteSelection
    baseline: FakeLightSample
    temperature_index: int


@dataclass(frozen=True)
class LightView:
    status: str
    confirmed_color_temp: int | None = None
    simulation_only: bool = True


class FakeLightDevice:
    """The recording object deliberately has no endpoint or dispatch method."""
    def __init__(self, sample: FakeLightSample):
        self.sample = sample
        self.acknowledge = True
        self.requests: list[tuple[tuple[str, str | int], ...]] = []


def _baseline_valid(sample: FakeLightSample) -> bool:
    read = sample.observation
    return (eligibility(sample.target, require_signal=True) is None
            and read.source is ReadbackSource.INDEPENDENT_FIXTURE
            and read.key.session == str(sample.target.session_generation)
            and type(read.key.revision) is int and read.key.revision >= 0
            and type(read.mode) is int and read.mode == 0
            and type(read.illumination) is int and 0 <= read.illumination <= 14
            and type(read.color_temp) is int and 0 <= read.color_temp <= 2)


class ApprovedLightFixture:
    def __init__(self, device: FakeLightDevice):
        if type(device) is not FakeLightDevice:
            raise TypeError("an exact in-memory light fixture is required")
        self._device = device
        self._offer: LightOffer | None = None
        self._trial: LightTrial | None = None
        self._lease: WriteLease | None = None
        self._view = LightView("awaiting_preflight")

    @property
    def view(self) -> LightView:
        return self._view

    def prepare(self, temperature_index: int) -> LightOffer:
        if self._offer is not None or self._trial is not None:
            raise ValueError("fixture_operation_already_prepared")
        sample = self._device.sample
        if not _baseline_valid(sample):
            raise ValueError("lighting_mode_and_baseline_must_be_independently_confirmed")
        obs = sample.observation
        if type(temperature_index) is not int or not 0 <= temperature_index <= 2 or temperature_index == obs.color_temp:
            raise ValueError("different_valid_color_temperature_required")
        baseline = ConfirmedLighting(obs.mode, obs.illumination, obs.color_temp, obs.color_value)
        trial = begin_trial(obs.key, LightingGate(True, False, True), baseline,
                            obs.mode, "color_temp", temperature_index)
        assert trial is not None
        encoded = json.dumps({
            "baseline_revision": obs.key.revision,
            "baseline_temp": obs.color_temp,
            "plan": trial.plan.payload(),
        }, sort_keys=True, separators=(",", ":")).encode()
        selection = WriteSelection(sample.target, "fixture.light.color_temperature",
                                   sha256(encoded).hexdigest())
        self._offer = LightOffer(selection, sample, temperature_index)
        self._trial = trial
        self._view = LightView("awaiting_exact_consent")
        return self._offer

    def accept(self, offer: LightOffer, lease: WriteLease, *, now: float) -> LightView:
        if offer is not self._offer or self._trial is None or self._view.status != "awaiting_exact_consent":
            raise ValueError("unknown_or_stale_offer")
        if type(lease) is not WriteLease:
            raise TypeError("an exact authorization lease is required")
        if self._device.sample != offer.baseline:
            lease.revoke()
            self._view = LightView("preflight_changed")
            return self._view
        lease.begin(offer.selection, now)
        self._lease = lease
        self._device.requests.append(tuple(sorted(self._trial.plan.payload().items())))
        ack = LightAck(self._trial.key, self._device.acknowledge)
        self._trial = accept_ack(self._trial, ack, current=self._trial.key)
        self._view = LightView(self._trial.evidence.value)
        return self._view

    def verify(self, *, now: float) -> LightView:
        if (self._trial is None or self._offer is None or self._lease is None
                or self._view.status not in ("acknowledged_only", "awaiting_newer_independent_readback",
                                             "unavailable", "mismatch")):
            return self._view
        sample = self._device.sample
        if sample.target != self._offer.selection.target:
            self._lease.revoke()
            self._view = LightView("target_or_session_changed")
            return self._view
        try:
            self._lease.recheck(self._offer.selection, now)
        except ValueError:
            self._view = LightView("authorization_no_longer_current")
            return self._view
        obs = sample.observation
        baseline = self._offer.baseline.observation
        if obs.key.session != baseline.key.session:
            self._lease.revoke()
            self._view = LightView("target_or_session_changed")
            return self._view
        if type(obs.mode) is int and obs.mode != baseline.mode and obs.source is ReadbackSource.INDEPENDENT_FIXTURE:
            self._lease.revoke()
            self._view = LightView("lighting_mode_changed")
            return self._view
        if (obs.source is not ReadbackSource.INDEPENDENT_FIXTURE
                or type(obs.key.revision) is not int or obs.key.revision <= baseline.key.revision):
            self._view = LightView("awaiting_newer_independent_readback")
            return self._view
        # Only project request correlation after checking the separately sampled freshness.
        correlated = LightReadback(self._trial.key, obs.source, obs.mode, obs.illumination,
                                   obs.color_temp, obs.color_value)
        self._trial = verify_observation(self._trial, correlated, current=self._trial.key)
        confirmed = self._trial.independently_confirmed if self._trial.evidence is Evidence.VERIFIED_OFFLINE else None
        self._view = LightView(self._trial.evidence.value, confirmed.color_temp if confirmed else None)
        return self._view
