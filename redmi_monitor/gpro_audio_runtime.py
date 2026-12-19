"""In-memory single-target audio orchestration; no live sender or adapter.

Composes the pinned GProCopilot audio planner/policy, typed AudioCapture fixtures,
and the existing single-use write authorization model. Time, target identity
and readback are supplied by the fixture; no device, command, GUI or OS I/O.
"""
from __future__ import annotations

from dataclasses import dataclass
import hashlib
import json

from .gpro_audio_plan import AudioCapabilities, DapParameter
from .gpro_audio_policy import AudioDispatch, AudioPolicy, valid_audio_readback
from .gpro_audio_sim import AudioCapture, AudioResult
from .gpro_codec import MonitorSnapshot
from .gpro_write_context import WriteLease, WriteSelection, WriteTarget, eligibility
from .gprocopilot import DeviceState, SoundEffectState

_SOUND_FIELD = {
    "modeId": "active_mode_id", "outputDevice": "output_device",
    "dapSurround": "surround", "dapDialogueEnhance": "dialogue_enhance",
    "dapBassEnhance": "bass_enhance", "eqLevels": "eq_levels",
}


@dataclass(frozen=True)
class AudioOffer:
    dispatch: AudioDispatch
    selection: WriteSelection


@dataclass(frozen=True)
class FixtureReceipt:
    offer: AudioOffer
    accepted_ms: int


@dataclass(frozen=True)
class FixtureReadback:
    receipt: FixtureReceipt
    target: WriteTarget
    read_ms: int
    capture: AudioCapture


def _offer(dispatch: AudioDispatch, target: WriteTarget) -> AudioOffer:
    cmd = dispatch.command
    payload = {
        "command": cmd.command,
        "params": cmd.parameter_map(),
        "timeout": cmd.timeout_seconds,
        "generation": dispatch.generation,
        "revision": dispatch.revision,
    }
    raw = json.dumps(payload, sort_keys=True, separators=(",", ":")).encode("utf-8")
    selection = WriteSelection(target, "audio:" + cmd.command, hashlib.sha256(raw).hexdigest())
    return AudioOffer(dispatch, selection)


def _scope(dispatch: AudioDispatch) -> str:
    if dispatch.command.command in ("volume.set", "volume.mute"):
        return "basic"
    return dispatch.command.parameters[0][0]


class AudioRuntime:
    """A recording-only runtime with one accepted intent awaiting evaluation."""
    def __init__(self, *, read_only: bool = True):
        if type(read_only) is not bool:
            raise TypeError("read_only must be explicitly boolean")
        self._read_only = read_only
        self._policy = AudioPolicy()
        self._target: WriteTarget | None = None
        self._offers: dict[int, AudioOffer] = {}
        self._awaiting: FixtureReceipt | None = None
        self._awaiting_superseded = False
        self._record: list[FixtureReceipt] = []
        self._clock = 0

    @property
    def confirmed(self) -> MonitorSnapshot:
        return self._policy.confirmed

    @property
    def fixture_record(self) -> tuple[FixtureReceipt, ...]:
        return tuple(self._record)

    def select(self, target: WriteTarget | None, caps: AudioCapabilities,
               *, confirmed: MonitorSnapshot | None = None) -> None:
        # Explicit selection always creates a new local generation, even if the
        # transport generation or target object is accidentally reused by a fixture.
        self._target = target
        self._offers.clear()
        self._awaiting = None
        self._awaiting_superseded = False
        effective = caps if target is not None and target.connected is True else AudioCapabilities()
        self._policy.start_generation(effective, confirmed)

    def _time(self, now_ms: int) -> None:
        if type(now_ms) is not int or now_ms < self._clock:
            raise ValueError("fixture time must be nondecreasing integer milliseconds")
        self._clock = now_ms

    def _retire_offers(self, scopes: set[str]) -> None:
        if self._awaiting is not None and _scope(self._awaiting.offer.dispatch) in scopes:
            self._awaiting_superseded = True
        for revision, offer in tuple(self._offers.items()):
            if _scope(offer.dispatch) in scopes:
                self._policy.fail(offer.dispatch)
                del self._offers[revision]

    def queue_volume(self, value: int, now_ms: int, *, debounce_ms: int = 0) -> None:
        self._time(now_ms)
        self._policy.queue_volume(value, now_ms, debounce_ms=debounce_ms)
        self._retire_offers({"basic"})

    def queue_mute(self, muted: bool, now_ms: int) -> None:
        self._time(now_ms)
        self._policy.queue_mute(muted, now_ms)
        self._retire_offers({"basic"})

    def queue_eq_band(self, index: int, value: int, now_ms: int, *, debounce_ms: int = 150) -> None:
        self._time(now_ms)
        self._policy.queue_eq_band(index, value, now_ms, debounce_ms=debounce_ms)
        self._retire_offers({"eqLevels"})

    def queue_eq_reset(self, now_ms: int) -> None:
        self._time(now_ms)
        self._policy.queue_eq_reset(now_ms)
        self._retire_offers({"eqLevels"})

    def queue_sound_mode(self, mode: int, now_ms: int) -> None:
        self._time(now_ms)
        self._policy.queue_sound_mode(mode, now_ms)
        # A mode change and an unaccepted advanced sound edit have no authorized
        # ordering relation. The previous offers are not safe to carry forward.
        self._retire_offers({"modeId", "eqLevels", "dapSurround",
                             "dapDialogueEnhance", "dapBassEnhance"})

    def queue_audio_output(self, output: int, now_ms: int) -> None:
        self._time(now_ms)
        self._policy.queue_audio_output(output, now_ms)
        self._retire_offers({"outputDevice"})

    def queue_dap(self, param: DapParameter, value: int, now_ms: int,
                  *, debounce_ms: int = 120) -> None:
        self._time(now_ms)
        self._policy.queue_dap(param, value, now_ms, debounce_ms=debounce_ms)
        self._retire_offers({param.value})

    def offer_due(self, now_ms: int) -> tuple[AudioOffer, ...]:
        self._time(now_ms)
        if self._target is None:
            return ()
        found = tuple(_offer(d, self._target) for d in self._policy.take_due(now_ms))
        self._offers.update((offer.dispatch.revision, offer) for offer in found)
        return found

    def accept_fixture(self, offer: AudioOffer, lease: WriteLease, *,
                       now_ms: int, accept: bool = True) -> FixtureReceipt | None:
        """Consume an exact simulated authorization; output only a memory receipt."""
        self._time(now_ms)
        if self._read_only:
            raise ValueError("read_only_scope")
        if type(lease) is not WriteLease:
            raise TypeError("a WriteLease is required")
        if self._awaiting is not None:
            raise ValueError("prior_fixture_readback_pending")
        if (self._target is None or self._offers.get(offer.dispatch.revision) != offer
                or offer.dispatch.generation != self._policy.generation
                or offer.selection != _offer(offer.dispatch, self._target).selection):
            raise ValueError("obsolete_or_unknown_offer")
        if reason := eligibility(self._target, require_signal=False):
            raise ValueError(reason)
        lease.begin(offer.selection, now_ms / 1000)
        del self._offers[offer.dispatch.revision]
        if accept is not True:
            self._policy.fail(offer.dispatch)
            return None
        receipt = FixtureReceipt(offer, now_ms)
        self._record.append(receipt)
        self._awaiting = receipt
        self._awaiting_superseded = False
        return receipt

    def deliver_fixture(self, observation: FixtureReadback | None, *, now_ms: int) -> AudioResult:
        """Use separately supplied readback; accepting intent alone never confirms."""
        self._time(now_ms)
        if observation is None:
            return AudioResult(False, "no_readback")
        receipt = observation.receipt
        dispatch = receipt.offer.dispatch
        if self._target != observation.target or dispatch.generation != self._policy.generation:
            return AudioResult(False, "stale_generation_or_target")
        if self._awaiting != receipt:
            return AudioResult(False, "duplicate_or_unknown")
        capture = observation.capture
        if (type(observation.read_ms) is not int
                or not receipt.accepted_ms < observation.read_ms <= now_ms
                or capture.generation != dispatch.generation
                or capture.after_revision != dispatch.revision):
            return AudioResult(False, "stale_readback")
        state, cmd = capture.state, dispatch.command
        params = dict(cmd.parameters)
        if cmd.command == "soundEffectSet" and isinstance(state, SoundEffectState):
            desired = {_SOUND_FIELD[k]: val for k, val in params.items()}
        elif cmd.command == "volume.set" and isinstance(state, DeviceState):
            desired = {"volume": params["value"]}
            if params["unmute"] is True:
                desired["muted"] = False
        elif cmd.command == "volume.mute" and isinstance(state, DeviceState):
            desired = {"muted": params["muted"]}
        else:
            return AudioResult(False, "wrong_readback_type")
        observed = {key: getattr(state, key) for key in desired}
        if all(val is None for val in observed.values()):
            return AudioResult(False, "no_relevant_values")
        if not valid_audio_readback(state):
            return AudioResult(False, "invalid_readback_value")
        if self._awaiting_superseded:
            self.abandon_fixture(receipt)
            return AudioResult(True, "superseded")
        if not self._policy.confirm(dispatch, state):
            return AudioResult(False, "retired")
        self._awaiting = None
        mismatch = any(val is not None and val != desired[key] for key, val in observed.items())
        partial = any(val is None for val in observed.values())
        return AudioResult(True, "mismatch" if mismatch else "partial" if partial else "matched")

    def abandon_fixture(self, receipt: FixtureReceipt) -> bool:
        if self._awaiting != receipt:
            return False
        self._awaiting = None
        self._awaiting_superseded = False
        return self._policy.fail(receipt.offer.dispatch)
