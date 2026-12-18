"""Offline profile application ordering from GProCopilot v1.0.6.

Adapted from DisplayProfileApplier.swift and MonitorHardwareSpec.swift,
Copyright (c) 2026 silenceLee; MIT, see third_party/gprocopilot/LICENSE.
Produces data for tests and later orchestration; nothing is sent to a monitor.
"""
from dataclasses import dataclass
from typing import Mapping

from .gpro_codec import InputSource
from .gpro_profiles import validate_profile_settings

_PICTURE_TO_MTK = (7, 0, 14, 9, 10, 3, 2, 15, 15, 4, 35, 59, 6, 61, 55, 16, 19, 17, 5, 13, 22, 75, 18, 76, 4)
_IS_HDR = frozenset({7, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 22, 23, 24})
_COLOR_TO_MTK = {0:1, 1:2, 2:3, 3:0, 4:4, 5:5, 8:6}
_TONE_TO_MTK = (5, 0, 2, 1)
_GAMMA_TO_MTK = (4, 5, 3, 6, 2, 7, 1, 8, 9)

@dataclass(frozen=True)
class PictureCommand:
    kind: str
    key: str | None = None
    value: str | int | tuple[int, int, int] | None = None
    update: int | None = None

@dataclass(frozen=True)
class PictureStep:
    field: str
    commands: tuple[PictureCommand, ...]

@dataclass(frozen=True)
class PicturePlan:
    steps: tuple[PictureStep, ...]
    skipped: tuple[str, ...]
    picture_hdr: bool

def plan_profile(
    settings: Mapping[str, object], *, source: InputSource, include_backlight: bool,
) -> PicturePlan:
    """Generate ordered values from the upstream v1.0.6 profile contract.

    Signal, firmware identity and user consent must be checked separately
    before any future executor could be allowed to send an operation.
    """
    if not isinstance(source, InputSource):
        raise ValueError("profile plan requires an explicit upstream input enum")
    validate_profile_settings(settings, require_backlight=include_backlight and settings.get("backlight") is not None)
    mode = settings["pictureMode"]
    if mode >= len(_PICTURE_TO_MTK):
        raise ValueError("picture mode has no upstream MTK mapping")
    is_hdr = mode in _IS_HDR
    mode_mtk = _PICTURE_TO_MTK[mode]
    refresh = PictureCommand("refresh_pq")
    steps: list[PictureStep] = []
    skipped = []

    def step(name, *cmds):
        steps.append(PictureStep(name, cmds))
    def raw(key, val, update=3):
        return PictureCommand("jni",key,val,update)
    def mirror(key,val):
        return PictureCommand("setting",key,str(val))

    fs = settings.get("freesync")
    if fs is None:
        skipped.append("freesync")
    elif source in (InputSource.DP, InputSource.USB_C):
        step("freesync",raw("g_video__dp_adaptive_sync",1 if fs else 0),refresh)
    else:
        step("freesync",raw("g_video__freesync_switch",3 if fs else 0),refresh)
    step("pictureMode",raw("g_video__picture_mode",mode_mtk),mirror("picture_mode",mode_mtk))
    sensor = 1 if settings["lightSensor"] else 0
    step("lightSensor",raw("g_video__light_sensor_switch",sensor,1),mirror("tv_picture_light_sensor",sensor))
    backlight = settings.get("backlight")
    if include_backlight and backlight is not None:
        step("backlight",raw("g_disp__disp_back_light",backlight),refresh,
             mirror("picture_backlight",backlight),mirror("xiaomi_picture_backlight",backlight))
    else:
        skipped.append("backlight")
    for k in ("brightness","contrast","saturation","hue","sharpness"):
        step(k,mirror("picture_"+k,settings[k]))
    color = settings["colorTemp"]
    temp_mtk = _COLOR_TO_MTK[color]
    step("colorTemp",raw("g_video__clr_temp",temp_mtk),mirror("picture_color_temperature",temp_mtk),refresh)
    if color == 3:
        rgb = settings["rgbGains"]
        r,g,b = (rgb[k] for k in ("red","green","blue"))
        step("rgbGains",raw("g_video__clr_temp",0),mirror("picture_color_temperature",0),
             PictureCommand("color_gains",value=(r,g,b)),mirror("picture_red_gain",r),
             mirror("picture_green_gain",g),mirror("picture_blue_gain",b),refresh)
    else:
        skipped.append("rgbGains")
    for key, jni, setting in (
        ("lowBlueLight","g_video__vid_blue_light","picture_blue_light"),
        ("gamma","g_video__vid_gamma_mode","picture_gamma_mode"),
        ("gammaOffset","g_disp__disp_gamma","picture_gamma"),
        ("blackStretch","g_video__vid_black_stretch","picture_black_stretch"),
        ("hdmiRgbRange","g_fusion_picture__hdmi_rgb_range","tv_picture_video_hdmi_rgb_range"),
    ):
        val = settings.get(key)
        if val is not None:
            if key == "gammaOffset":
                val = _GAMMA_TO_MTK[val+4]
            step(key,raw(jni,val),mirror(setting,val))
    val = settings["localDimming"]
    step("localDimming",raw("g_video__vid_local_dimming",val),mirror("picture_local_dimming",val),
         mirror("tv_picture_video_local_dimming",val),refresh)
    tone = settings.get("hdrToneMapping")
    if is_hdr and tone is not None:
        mt = _TONE_TO_MTK[tone]
        step("hdrToneMapping",PictureCommand("hdr_tone_mapping",value=mt,update=3),
             mirror("picture_hdr_tone_mapping",mt),mirror("settings_display_hdr_color_tone",tone),refresh)
    else:
        skipped.append("hdrToneMapping")
    for key, jni, setting in (
        ("dynamicDefinition","g_video__vid_insert_black","picture_dynamic_definition"),
        ("responseTime","g_video__vid_od_response_time","picture_response_time")
    ):
        val = settings[key]
        step(key,raw(jni,val),mirror(setting,val),refresh)
    val = settings["colorSpace"]
    step("colorSpace",raw("g_video__vid_gamut_mapping_mode",val),
         mirror("tv_picture_advanced_video_color_space",val),mirror("tv_picture_video_color_space",val),refresh)
    return PicturePlan(tuple(steps), tuple(skipped), is_hdr)

