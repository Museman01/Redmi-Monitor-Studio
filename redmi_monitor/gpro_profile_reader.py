"""Scoped, read-only capture for GProCopilot profile creation."""
from __future__ import annotations
from typing import Protocol

from .gpro_codec import InputSource, MonitorCodec, MonitorField as F, MonitorSnapshot
from .gpro_profile_capture import CaptureIncomplete, capture_profile
from .gpro_profiles import _HDR_MODES
from .gpro_refresh import PICTURE_JNI_KEYS, PICTURE_SETTINGS_KEYS, SOURCE_SETTINGS_KEYS

_TONE = "g_video__vid_hdr_tone_mapping_mode"
_DYN = "g_video__vid_insert_black"
_GAINS = ("g_video__clr_gain_r","g_video__clr_gain_g","g_video__clr_gain_b")
_FIELDS = (F.RED_GAIN,F.GREEN_GAIN,F.BLUE_GAIN)

class ProfileReader(Protocol):
    @property
    def connected(self) -> bool: ...
    def capability(self,key:str)->bool: ...
    async def read_settings(self,keys:list[str],*,namespace:str="global")->dict[str,str]: ...
    async def read_jni_settings(self,keys:list[str])->dict[str,str]: ...

def _integer(raw: str | None) -> int | None:
    if not isinstance(raw,str):
        return None
    try:
        return int(raw)
    except ValueError:
        return None

async def capture_live_reads(reader:ProfileReader, *, expected_source:InputSource,
                             include_backlight:bool)->dict[str,object]:
    """Capture for the already selected session, using only allowlisted read calls."""
    if not reader.connected or not reader.capability("jniExec"):
        raise CaptureIncomplete(("verifiedJniReadPath",))
    settings = await reader.read_settings([*PICTURE_SETTINGS_KEYS,*SOURCE_SETTINGS_KEYS])
    values = MonitorCodec.decode_settings(settings)
    if not reader.connected or values.get(F.INPUT_SOURCE) != expected_source.value:
        raise CaptureIncomplete(("inputSource",))
    fs = ("g_video__freesync_switch" if expected_source in (InputSource.HDMI1,InputSource.HDMI2)
          else "g_video__dp_adaptive_sync")
    keys = [*PICTURE_JNI_KEYS,_DYN,fs]
    mode = values.get(F.PICTURE_MODE)
    if mode is not None and mode not in _HDR_MODES:
        keys.remove(_TONE)
    if _integer(settings.get("picture_color_temperature")) == 0:
        keys += _GAINS
    raw = await reader.read_jni_settings(keys)
    if not reader.connected:
        raise CaptureIncomplete(("connection",))
    if _integer(raw.get("g_video__clr_temp")) == 0 and _GAINS[0] not in keys:
        raw.update(await reader.read_jni_settings(list(_GAINS)))
        if not reader.connected:
            raise CaptureIncomplete(("connection",))
    values.update(MonitorCodec.decode_jni(raw,expected_source.value))
    dynamic = _integer(raw.get(_DYN))
    if dynamic is not None:
        values[F.DYNAMIC_DEFINITION]=dynamic
    for key,field in zip(_GAINS,_FIELDS):
        v=_integer(raw.get(key))
        if v is not None:
            values[field]=v
    ended = MonitorCodec.decode_settings(await reader.read_settings(list(SOURCE_SETTINGS_KEYS)))
    if not reader.connected or ended.get(F.INPUT_SOURCE) != expected_source.value:
        raise CaptureIncomplete(("inputSourceChanged",))
    return capture_profile(MonitorSnapshot().with_updates(values),expected_source=expected_source,
                           include_backlight=include_backlight)

