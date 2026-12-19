"""Offline on-screen game-control plans from GProCopilot v1.0.6 (MIT)."""
from dataclasses import dataclass
from enum import IntEnum
from types import MappingProxyType

class GamePreset(IntEnum):
    INDIVIDUAL=0
    FPS=1
    RPG=2
    RTS=3
    MOBA=4
    SPT=5

    def raw_mtk(self,is_hdr: bool) -> int:
        return _PRESET_RAW[is_hdr][self]

    @classmethod
    def from_raw_mtk(cls,raw: int) -> "GamePreset | None":
        if type(raw) is int:
            for values in _PRESET_RAW.values():
                if raw in values:
                    return cls(values.index(raw))
        return None

_PRESET_RAW={False:(10,64,65,66,67,68),True:(16,25,26,27,28,29)}
FEATURES=MappingProxyType({
    "dynamic_crosshair":("mt_game_dynamic_ft",(0,1)),
    "scope":("mt_game_scope",(0,1,3,5,7,10)),
    "scope_night":("mt_game_scope_night",(0,1)),
    "fps_counter":("monitor_menu_fps_counter",(0,1,2)),
    "stopwatch":("monitor_menu_stopwatch",(0,1)),
    "timer":("monitor_menu_timer",(0,60,300,1800,3600)),
})
CROSSHAIR_VALUES=tuple(range(6))
_PRESET_KEY="g_video__preset_picture_mode"

@dataclass(frozen=True)
class Step:
    kind:str
    key:str=""
    value:str | int | None=None
    update:int | None=None
    best_effort:bool=False

@dataclass(frozen=True)
class PresetPlan:
    ui_mode:int
    raw_mode:int
    signal_is_hdr:bool
    steps:tuple[Step,...]
    confirm_key:str=_PRESET_KEY
    confirm_attempts:int=8
    confirm_interval_ms:int=100

    def confirms(self,raw:str | int | None)->bool:
        try:
            return type(raw) in (str,int) and int(raw)==self.raw_mode
        except ValueError:
            return False

def _setting(key:str,raw:int,best_effort:bool=True)->Step:
    return Step("setting",key,str(raw),best_effort=best_effort)

def _preset_steps(raw:int,best_effort:bool)->tuple[Step,...]:
    return (Step("jni",_PRESET_KEY,raw,3,best_effort),
            _setting("picture_preset_scenario",raw),_setting("picture_mode",raw))

def preset_plan(preset:GamePreset,*,cached_hdr:bool,signal_hdr:bool | None)->PresetPlan:
    hdr=cached_hdr if signal_hdr is None else signal_hdr
    raw=preset.raw_mtk(hdr)
    return PresetPlan(15 if hdr else 4,raw,hdr,(*_preset_steps(raw,False),Step("pq_refresh",best_effort=True)))

def _validate(value:int,choices:tuple[int,...])->None:
    if type(value) is not int or value not in choices:
        raise ValueError("value is not an upstream on-screen option")

def game_feature_plan(feature:str,value:int)->tuple[Step,...]:
    key,choices=FEATURES[feature]
    _validate(value,choices)
    return _setting(key,value,False),Step("pq_refresh",best_effort=True)

def crosshair_plan(style:int,*,native_refresh:bool,in_game_mode:bool=False,
                   cached_hdr:bool=False,signal_hdr:bool | None=None,retrigger:bool=True,
                   vrr_transition:bool=False,retrigger_delay_ms:int=450)->tuple[Step,...]:
    """Plan a display overlay change; the caller makes validated restore decisions."""
    _validate(style,CROSSHAIR_VALUES)
    write=_setting("front_sight_index",style,False)
    if native_refresh:
        return write,Step("front_sight_refresh",best_effort=True)
    if not retrigger or not in_game_mode or vrr_transition or (
        signal_hdr is not None and signal_hdr!=cached_hdr
    ):
        return write,Step("pq_refresh",best_effort=True)
    hdr=cached_hdr if signal_hdr is None else signal_hdr
    delay=(Step("delay_ms",value=retrigger_delay_ms),) if retrigger_delay_ms>0 else ()
    return write,_setting("picture_mode",18 if hdr else 14),*delay,Step("restore_game")

def crosshair_restore_plan(preset:GamePreset | None,*,cached_hdr:bool,
                           initial_signal_hdr:bool | None,latest_signal_hdr:bool | None,
                           request_valid:bool=True)->tuple[Step,...]:
    if not request_valid:
        return ()
    hdr=latest_signal_hdr
    if hdr is None:
        hdr=cached_hdr if initial_signal_hdr is None else initial_signal_hdr
    if preset is not None:
        return _preset_steps(preset.raw_mtk(hdr),True)
    raw=GamePreset.INDIVIDUAL.raw_mtk(hdr)
    return _setting("picture_mode",raw),Step("jni","g_video__picture_mode",raw,3,True)

