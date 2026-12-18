"""UI-ready fixture-only ambient light exercises; no monitor operations.

Run python -m redmi_monitor.gpro_light_preview --list or --case CASE --json.
"""
from dataclasses import asdict, dataclass, replace
import argparse
import json

from .gpro_lighting_plan import ConfirmedLighting, LightingGate, MODE_LABELS
from .gpro_light_sim import (
    LightAck, LightReadback, ReadbackSource, RequestKey, accept_ack, begin_trial,
    decode_mirror, verify_observation,
)

NOTICE = "SIMULATION ONLY: synthetic ambient-light fixtures; no monitor connected."
_GATE = LightingGate(monitor_control_allowed=True, colorful_led=True)
_INITIAL = ConfirmedLighting(mode=0, illumination=9, color_temp=1, color_value=3)
_KEY = RequestKey("fake-light-session", 1)


@dataclass(frozen=True)
class ExerciseOption:
    id: str
    title: str


@dataclass(frozen=True)
class ExerciseStep:
    event: str
    evidence: str
    request_mode: str
    requested_field: str
    requested_value: int
    observed_mode: str | None
    independently_confirmed: ConfirmedLighting | None
    proposed_setting_mirror: tuple[str, str] | None


@dataclass(frozen=True)
class LightExercise:
    notice: str
    simulation_only: bool
    case: str
    title: str
    steps: tuple[ExerciseStep, ...]


_OPTIONS = (
    ExerciseOption("mode-switch", "Lighting → solid → lighting; verify color and temperature"),
    ExerciseOption("ack-only", "Acknowledgment and settings echo are not independent readback"),
    ExerciseOption("wrong-target", "Independent fixture reports the wrong active color"),
    ExerciseOption("wrong-session", "Matching data arrives from the wrong session"),
    ExerciseOption("rejected", "Fake command is rejected"),
)


def options() -> tuple[ExerciseOption, ...]:
    return _OPTIONS


def _read(key: RequestKey, *, mode: int, temp: int | None = None,
          color: int | None = None) -> LightReadback:
    return LightReadback(key, ReadbackSource.INDEPENDENT_FIXTURE, mode, 9, temp, color)


def run_case(case: str = "mode-switch") -> LightExercise:
    option = next((entry for entry in _OPTIONS if entry.id == case), None)
    if option is None:
        raise ValueError("unknown ambient-light exercise")
    steps: list[ExerciseStep] = []

    def exercise(label: str, baseline: ConfirmedLighting, key: RequestKey, field: str, value: int,
                 readback: LightReadback | None, *, accepted: bool = True):
        request = begin_trial(key, _GATE, baseline, baseline.mode, field, value)
        assert request is not None
        ack = accept_ack(request, LightAck(key, accepted), current=key)
        steps.append(ExerciseStep(label + " / command acknowledgment", ack.evidence.value, ack.plan.mode,
                                  ack.plan.field, ack.plan.value, None, None, ack.mirror_proposal))
        if readback is None:
            return ack
        checked = verify_observation(ack, readback, current=key)
        source_label = ("independent fixture" if readback.source is ReadbackSource.INDEPENDENT_FIXTURE
                        else "settings echo")
        mode_label = (MODE_LABELS[readback.mode] if type(readback.mode) is int and
                      0 <= readback.mode < len(MODE_LABELS) else None)
        steps.append(ExerciseStep(label + " / " + source_label, checked.evidence.value, checked.plan.mode,
                                  checked.plan.field, checked.plan.value, mode_label,
                                  checked.independently_confirmed, checked.mirror_proposal))
        return checked

    if case == "mode-switch":
        solid = exercise("Switch to solid", _INITIAL, _KEY, "mode", 2, _read(_KEY, mode=2, color=3))
        assert solid.independently_confirmed is not None
        key = replace(_KEY, revision=2)
        colored = exercise("Select another color", solid.independently_confirmed, key, "color_value", 4,
                           _read(key, mode=2, color=4))
        assert colored.independently_confirmed is not None
        key = replace(_KEY, revision=3)
        lighting = exercise("Return to lighting", colored.independently_confirmed, key, "mode", 0,
                            _read(key, mode=0, temp=1))
        assert lighting.independently_confirmed is not None
        key = replace(_KEY, revision=4)
        exercise("Select another temperature", lighting.independently_confirmed, key, "color_temp", 2,
                 _read(key, mode=0, temp=2))
    elif case == "ack-only":
        echo = decode_mirror(_KEY, {"atmosphere_light_switcher_pm2": "2", "atmosphere_light_illumination": "9",
                                   "atmosphere_light_color_value": "3"})
        exercise("Switch to solid", _INITIAL, _KEY, "mode", 2, echo)
    elif case == "wrong-target":
        exercise("Switch to solid", _INITIAL, _KEY, "mode", 2, _read(_KEY, mode=2, color=4))
    elif case == "wrong-session":
        exercise("Switch to solid", _INITIAL, _KEY, "mode", 2,
                 _read(replace(_KEY, session="wrong-fake-session"), mode=2, color=3))
    else:
        exercise("Switch to solid", _INITIAL, _KEY, "mode", 2, None, accepted=False)
    return LightExercise(NOTICE, True, option.id, option.title, tuple(steps))


def render_text(model: LightExercise) -> str:
    return "\n".join([model.notice, model.title, *[
        f"{step.event}: {step.evidence}; target {step.request_mode}/{step.requested_field}={step.requested_value}"
        + (f"; observed mode {step.observed_mode}" if step.observed_mode else "")
        for step in model.steps
    ]])


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=NOTICE)
    operation = parser.add_mutually_exclusive_group()
    operation.add_argument("--list", action="store_true")
    operation.add_argument("--case", choices=[entry.id for entry in options()], default="mode-switch")
    parser.add_argument("--json", action="store_true")
    args = parser.parse_args(argv)
    if args.list:
        print(json.dumps({"notice": NOTICE, "simulation_only": True,
                          "cases": [asdict(choice) for choice in options()]}, indent=2) if args.json
              else "\n".join([NOTICE, *[f"{choice.id}: {choice.title}" for choice in options()]]))
    else:
        model = run_case(args.case)
        print(json.dumps(asdict(model), ensure_ascii=False, indent=2) if args.json else render_text(model))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
