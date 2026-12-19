"""Run selected GProCopilot fixture exercises without a window or monitor."""
from __future__ import annotations

import argparse
from dataclasses import asdict
import json
from typing import Sequence

from .gpro_preview_exercises import (
    agent_exercise, audio_exercise, brightness_exercise, input_exercise, light_exercise,
)

from .gpro_schedule_exercise import schedule_wake_exercise


_CASES = {
    "audio": audio_exercise,
    "brightness": brightness_exercise,
    "input-hdmi": lambda: input_exercise("hdmi-safe"),
    "light-mode": lambda: light_exercise("mode-switch"),
    "light-ack-only": lambda: light_exercise("ack-only"),
    "agent-upgrade": agent_exercise,
    "agent-wrong-version": lambda: agent_exercise(wrong_version=True),
    "schedule-wake": schedule_wake_exercise,
}


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("case", choices=(*_CASES, "all"))
    args = parser.parse_args(argv)
    cases = tuple(_CASES) if args.case == "all" else (args.case,)
    results = []
    for name in cases:
        result = _CASES[name]()
        if result.simulation_only is not True or not result.rows:
            raise RuntimeError("exercise must return only labeled fixture observations")
        results.append({"case": name, **asdict(result)})
    print(json.dumps({"simulation_only": True, "cases": results}, ensure_ascii=True))
    return 0
