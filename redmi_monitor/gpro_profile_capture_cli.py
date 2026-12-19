"""Capture fixed simulated picture settings into a new portable settings file."""
from __future__ import annotations

import argparse
import asyncio
import json
import sys
from typing import Sequence

from .gpro_codec import InputSource
from .gpro_local_path import local_path
from .gpro_profile_backup import _write_new
from .gpro_profile_capture import CaptureIncomplete
from .gpro_profile_reader import capture_live_reads

_SOURCE_KEY = "mitv.tvplayer.hdmi.last.source"
_SCENARIOS = ("hdr-custom", "incomplete", "source-changed")


class _CaptureFixture:
    connected = True
    generation = 1

    def __init__(self, scenario: str):
        self._scenario = scenario

    def capability(self, key: str) -> bool:
        return key == "jniExec"

    async def read_settings(self, keys: list[str], *, namespace: str = "global") -> dict[str, str]:
        if namespace != "global":
            raise ValueError("fixture has only a global picture scope")
        source = str(InputSource.DP.value)
        if keys == [_SOURCE_KEY]:
            return {_SOURCE_KEY: str(InputSource.HDMI1.value) if self._scenario == "source-changed" else source}
        # Stale SDR/non-custom mirrors; the capture must read the authoritative
        # mode, then obtain the newly required tone map and custom gains.
        data = {
            _SOURCE_KEY: source, "picture_mode": "7", "picture_backlight": "75",
            "picture_brightness": "42", "picture_contrast": "51", "picture_saturation": "52",
            "picture_hue": "53", "picture_sharpness": "54", "picture_color_temperature": "2",
            "picture_local_dimming": "2", "picture_dynamic_definition": "1",
            "picture_response_time": "2", "tv_picture_video_color_space": "0",
            "tv_picture_light_sensor": "0", "settings_display_hdr_color_tone": "2",
        }
        return {key: data[key] for key in keys if key in data}

    async def read_jni_settings(self, keys: list[str]) -> dict[str, str]:
        data = {
            "g_video__dp_adaptive_sync": "1", "g_video__clr_temp": "0",
            "g_video__picture_mode": "25", "g_video__vid_hdr_tone_mapping_mode": "5",
            "g_video__vid_insert_black": "3", "g_video__clr_gain_r": "600",
            "g_video__clr_gain_g": "700", "g_video__clr_gain_b": "800",
        }
        if self._scenario == "incomplete":
            data.pop("g_video__clr_gain_b")
        return {key: data[key] for key in keys if key in data}


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="gpro-copilot capture-profile-fixture", description=__doc__)
    parser.add_argument("destination", type=local_path, help="explicit new settings file; never overwrite")
    parser.add_argument("--scenario", choices=_SCENARIOS, default="hdr-custom")
    parser.add_argument("--include-backlight", action="store_true")
    args = parser.parse_args(argv)
    try:
        settings = asyncio.run(capture_live_reads(_CaptureFixture(args.scenario),
                                                   expected_source=InputSource.DP,
                                                   include_backlight=args.include_backlight))
        _write_new(args.destination, settings)
    except CaptureIncomplete:
        print("Simulated capture was incomplete or stale; no settings file written.", file=sys.stderr)
        return 2
    except (OSError, ValueError):
        print("Could not save simulated settings to a fresh destination.", file=sys.stderr)
        return 2
    print(json.dumps({"simulation_only": True, "settings_file_written": True,
                      "scenario": args.scenario, "backlight_included": "backlight" in settings},
                     ensure_ascii=True, sort_keys=True))
    return 0
