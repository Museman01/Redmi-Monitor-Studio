"""In-memory audio policy acceptance; this module uses fixture callbacks only."""
from dataclasses import dataclass
from typing import Callable
from .gpro_audio_policy import AudioDispatch, AudioPolicy
from .gprocopilot import DeviceState, SoundEffectState

@dataclass(frozen=True)
class AudioCapture:
    generation: int
    after_revision: int
    state: DeviceState | SoundEffectState

@dataclass(frozen=True)
class AudioResult:
    consumed: bool
    status: str

_SOUND_FIELDS = {
    "modeId": "active_mode_id", "outputDevice": "output_device",
    "dapSurround": "surround", "dapDialogueEnhance": "dialogue_enhance",
    "dapBassEnhance": "bass_enhance", "eqLevels": "eq_levels",
}

class AudioSimulation:
    def __init__(self, policy: AudioPolicy, accept: Callable[[AudioDispatch], bool]) -> None:
        self.policy = policy
        self._accept = accept
        self._awaiting: dict[tuple[int,int],AudioDispatch] = {}

    @staticmethod
    def _id(dispatch: AudioDispatch) -> tuple[int,int]:
        return dispatch.generation,dispatch.revision

    def send_due(self, now_ms: int) -> tuple[AudioDispatch, ...]:
        self._awaiting = {k:d for k,d in self._awaiting.items() if k[0] == self.policy.generation}
        accepted = []
        for dispatch in self.policy.take_due(now_ms):
            if dispatch.generation != self.policy.generation:
                break
            if self._accept(dispatch) is not True:
                self.policy.fail(dispatch)
            elif dispatch.generation == self.policy.generation:
                self._awaiting[self._id(dispatch)]=dispatch
                accepted.append(dispatch)
        return tuple(d for d in accepted if d.generation==self.policy.generation)

    def deliver(self, dispatch: AudioDispatch, capture: AudioCapture | None) -> AudioResult:
        key=self._id(dispatch)
        if dispatch.generation!=self.policy.generation:
            self._awaiting.pop(key,None)
            return AudioResult(False,"stale_generation")
        if self._awaiting.get(key) != dispatch:
            return AudioResult(False,"duplicate_or_unknown")
        if capture is None:
            return AudioResult(False,"no_readback")
        if capture.generation!=dispatch.generation or capture.after_revision!=dispatch.revision:
            return AudioResult(False,"stale_readback")
        cmd,state=dispatch.command,capture.state
        params=dict(cmd.parameters)
        if cmd.command=="soundEffectSet" and isinstance(state,SoundEffectState):
            wanted={field:params[key] for key,field in _SOUND_FIELDS.items() if key in params}
        elif cmd.command=="volume.mute" and isinstance(state,DeviceState):
            wanted={"muted":params["muted"]}
        elif cmd.command=="volume.set" and isinstance(state,DeviceState):
            wanted={"volume":params["value"]}
            if params.get("unmute") is True:
                wanted["muted"]=False
        else:
            return AudioResult(False,"wrong_readback_type")
        if not wanted:
            return AudioResult(False,"unknown_intent")
        observed={field:getattr(state,field) for field in wanted}
        if all(v is None for v in observed.values()):
            return AudioResult(False,"no_relevant_values")
        mismatch=any(observed[k] is not None and
                     (type(observed[k]) is not type(v) or observed[k]!=v) for k,v in wanted.items())
        partial=any(v is None for v in observed.values())
        if not self.policy.confirm(dispatch,state):
            return AudioResult(False,"retired")
        self._awaiting.pop(key,None)
        return AudioResult(True,"mismatch" if mismatch else "partial" if partial else "matched")

