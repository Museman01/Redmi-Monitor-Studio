"""Pure capture of a reusable profile from one typed, fresh device read.

Based on GProCopilot v1.0.6 DisplayProfileApplier.capture. Copyright (c) 2026
silenceLee, MIT; see third_party/gprocopilot/LICENSE. Acquisition and firmware
eligibility are outside this module.
"""
from .gpro_codec import InputSource, MonitorSnapshot
from .gpro_profiles import _HDR_MODES, validate_profile_settings

_REQUIRED = {
    "pictureMode":"picture_mode","lightSensor":"light_sensor","brightness":"brightness",
    "contrast":"contrast","saturation":"saturation","hue":"hue","sharpness":"sharpness",
    "colorTemp":"color_temp","localDimming":"local_dimming","dynamicDefinition":"dynamic_definition",
    "responseTime":"response_time","colorSpace":"color_space","freesync":"freesync",
}
_OPTIONAL = {
    "lowBlueLight":"low_blue_light","gamma":"gamma","gammaOffset":"gamma_offset",
    "blackStretch":"black_stretch","hdmiRgbRange":"hdmi_rgb_range",
}

class CaptureIncomplete(ValueError):
    def __init__(self,fields):
        self.fields=tuple(fields)
        super().__init__("profile capture is missing: "+", ".join(self.fields))

def capture_profile(
    snapshot:MonitorSnapshot, *, expected_source:InputSource,
    include_backlight:bool,
) -> dict[str,object]:
    """Use one newly acquired scope; no fallback to stale item values."""
    if not isinstance(expected_source,InputSource) or snapshot.input_source != expected_source.value:
        raise CaptureIncomplete(("inputSource",))
    data={key:getattr(snapshot,attr) for key,attr in _REQUIRED.items()}
    absent=[key for key,value in data.items() if value is None]
    if include_backlight:
        if snapshot.backlight is None:
            absent.append("backlight")
        else:
            data["backlight"]=snapshot.backlight
    if data["colorTemp"]==3:
        gains=dict(red=snapshot.red_gain,green=snapshot.green_gain,blue=snapshot.blue_gain)
        if any(value is None for value in gains.values()):
            absent.extend("rgbGains."+key for key,value in gains.items() if value is None)
        else:
            data["rgbGains"]=gains
    if data["pictureMode"] in _HDR_MODES:
        if snapshot.hdr_tone_mapping is None:
            absent.append("hdrToneMapping")
        else:
            data["hdrToneMapping"]=snapshot.hdr_tone_mapping
    if absent:
        raise CaptureIncomplete(absent)
    data.update({k:v for k,a in _OPTIONAL.items() if (v:=getattr(snapshot,a)) is not None})
    validate_profile_settings(data,require_backlight=include_backlight)
    return data

