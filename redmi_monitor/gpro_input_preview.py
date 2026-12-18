"""Selectable headless input/VRR scenario cards. No real monitor or transport.

python -m redmi_monitor.gpro_input_preview --list
python -m redmi_monitor.gpro_input_preview --case hdmi-safe --json
"""
from dataclasses import asdict, dataclass
import argparse
import json

from .gpro_codec import InputSource
from .gpro_input_plan import InputPolicy, RawVrr, RegisterIntent, SourceSwitchIntent
from .gpro_input_sim import LinkCapture, simulate_input_vrr

NOTICE = "SIMULATION ONLY: scripted input/VRR captures; no monitor connected."


@dataclass(frozen=True)
class _Scenario:
    name: str
    source: InputSource
    target: InputSource
    captures: tuple[LinkCapture | None, ...]
    reject_step: int | None = None
    qualified_revision: bool = True


def _capture(revision: int, source: InputSource, edid: int, sync: int,
             hdr: bool | None, *, generation: int = 1) -> LinkCapture:
    return LinkCapture(generation, revision, source, False, hdr, RawVrr(edid, sync))


_HDMI = InputSource.HDMI1
_DP = InputSource.DP
_HDMI_FIRST = (_capture(10, _HDMI, 1, 0, True), _capture(20, _HDMI, 3, 3, True))
_CASES = {
    "hdmi-safe": _Scenario("DP to HDMI; independent registers and HDR agree", _DP, _HDMI,
                           (*_HDMI_FIRST, _capture(30, _HDMI, 5, 3, True))),
    "dp-safe": _Scenario("HDMI to DP; independent registers and SDR agree", _HDMI, _DP,
                         (_capture(10, _DP, 2, 0, False), _capture(20, _DP, 3, 1, False))),
    "ack-only": _Scenario("All requests acknowledged; final capture missing", _DP, _HDMI, (*_HDMI_FIRST, None)),
    "stale": _Scenario("Final capture came from a different session", _DP, _HDMI,
                       (*_HDMI_FIRST, _capture(30, _HDMI, 5, 3, True, generation=2))),
    "signal-changed": _Scenario("Registers match; HDR independently lost", _DP, _HDMI,
                                (*_HDMI_FIRST, _capture(30, _HDMI, 5, 3, False))),
    "wrong-register": _Scenario("HDMI returns unsafe alternate EDID", _DP, _HDMI,
                                (*_HDMI_FIRST, _capture(30, _HDMI, 6, 3, True))),
    "rejected": _Scenario("Fake firmware rejects First VRR request", _DP, _HDMI, _HDMI_FIRST, reject_step=2),
    "unsupported": _Scenario("Older-revision gate refuses modeled requests", _DP, _HDMI, (), qualified_revision=False),
}


@dataclass(frozen=True)
class ScenarioOption:
    id: str
    title: str


@dataclass(frozen=True)
class ScenarioEvent:
    kind: str
    observed_or_requested: str
    acknowledged: bool | None = None
    source: str | None = None
    hdr: bool | None = None
    edid: int | None = None
    freesync: int | None = None
    generation: int | None = None
    revision: int | None = None


@dataclass(frozen=True)
class InputVrrPreview:
    notice: str
    simulation_only: bool
    case: str
    title: str
    source: str
    target: str
    status: str
    source_confirmed: bool
    registers_confirmed: bool
    signal: str
    events: tuple[ScenarioEvent, ...]
    error: str | None = None


def options() -> tuple[ScenarioOption, ...]:
    return tuple(ScenarioOption(key, case.name) for key, case in _CASES.items())


def run_case(case: str = "hdmi-safe") -> InputVrrPreview:
    selected = _CASES.get(case)
    if selected is None:
        raise ValueError("unknown simulation case")
    baseline = (_capture(0, _HDMI, 1, 0, True) if selected.source == _HDMI
                else _capture(0, _DP, 2, 0, False))
    policy = InputPolicy("XMI3009" if selected.qualified_revision else "XMI27B3",
                         selected.qualified_revision, False, True, True, True)
    queued = iter(selected.captures)
    events: list[ScenarioEvent] = []
    requests = 0

    def apply(intent: SourceSwitchIntent | RegisterIntent) -> bool:
        nonlocal requests
        requests += 1
        ack = requests != selected.reject_step
        name = (f"source.switch → {intent.target.label}" if isinstance(intent, SourceSwitchIntent)
                else f"{intent.key} = {intent.value}")
        events.append(ScenarioEvent("fixture_request", name, acknowledged=ack))
        return ack

    def read_capture() -> LinkCapture | None:
        observed = next(queued, None)
        events.append(ScenarioEvent("independent_fixture",
                                    "captured" if observed is not None else "missing",
                                    source=observed.source.label if observed else None,
                                    hdr=observed.signal_hdr if observed else None,
                                    edid=observed.raw.edid if observed else None,
                                    freesync=observed.raw.freesync if observed else None,
                                    generation=observed.generation if observed else None,
                                    revision=observed.revision if observed else None))
        return observed

    common = (NOTICE, True, case, selected.name, selected.source.label, selected.target.label)
    try:
        result = simulate_input_vrr(policy, baseline, target=selected.target, mode320=True, freesync=True,
                                    apply=apply, barrier=lambda: requests, capture=read_capture)
    except ValueError as error:
        return InputVrrPreview(*common, "blocked", False, False, "unconfirmed", tuple(events), str(error))
    return InputVrrPreview(*common, result.status, result.source_confirmed, result.registers_confirmed,
                           result.signal.value, tuple(events))


def render_text(model: InputVrrPreview) -> str:
    lines = [model.notice, f"{model.title}: {model.status}",
             f"Source confirmed: {model.source_confirmed}; registers confirmed: {model.registers_confirmed}; "
             f"signal: {model.signal}."]
    for event in model.events:
        if event.kind == "fixture_request":
            lines.append(f"  Fake request: {event.observed_or_requested} (ack: {event.acknowledged})")
        else:
            lines.append(f"  Independent fixture: {event.observed_or_requested}; source={event.source}, "
                         f"HDR={event.hdr}, EDID={event.edid}, VRR={event.freesync}, "
                         f"session={event.generation}, revision={event.revision}")
    if model.error:
        lines.append(model.error)
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=NOTICE)
    operation = parser.add_mutually_exclusive_group()
    operation.add_argument("--list", action="store_true")
    operation.add_argument("--case", choices=tuple(_CASES), default="hdmi-safe")
    parser.add_argument("--json", action="store_true")
    arguments = parser.parse_args(argv)
    if arguments.list:
        entries = options()
        print(json.dumps({"notice": NOTICE, "simulation_only": True,
                          "cases": [asdict(entry) for entry in entries]}, indent=2) if arguments.json
              else "\n".join([NOTICE, *[f"{entry.id}: {entry.title}" for entry in entries]]))
    else:
        model = run_case(arguments.case)
        print(json.dumps(asdict(model), indent=2) if arguments.json else render_text(model))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
