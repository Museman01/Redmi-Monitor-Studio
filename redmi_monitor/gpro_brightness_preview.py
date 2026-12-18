"""Deterministic fake brightness/HDR preview, not a device controller.

Run python -m redmi_monitor.gpro_brightness_preview [--json].
No timers, hardware, OS-derived user state, or network. CLI only writes stdout.
"""
from dataclasses import asdict, dataclass, replace
import argparse
import json

from .gpro_brightness_runner import Context, FixtureBrightnessRunner, FixtureOutcome, FixtureRequest
from .gpro_hdr_policy import DimmingMemory

TITLE = "SIMULATION ONLY: synthetic brightness/HDR fixtures; no monitor connected."


@dataclass(frozen=True)
class PreviewStep:
    event: str
    source: str
    signal: str
    result: str
    requested: int | None
    confirmed_backlight: int | None
    confirmed_local_dimming: int | None


@dataclass(frozen=True)
class BrightnessPreview:
    title: str
    simulation_only: bool
    steps: tuple[PreviewStep, ...]


def preview() -> BrightnessPreview:
    time = 0.0
    requests: list[FixtureRequest] = []
    independent = True

    def deliver(request: FixtureRequest) -> FixtureOutcome:
        requests.append(request)
        return FixtureOutcome(request, True, independent, request.target)

    runner = FixtureBrightnessRunner(clock=lambda: time, callback=deliver,
                                     dimming=DimmingMemory(enabled=True))
    steps: list[PreviewStep] = []

    def step(label, perform):
        nonlocal time
        time += 1.0
        count = len(requests)
        result = perform()
        context = runner.context
        assert context is not None
        signal = "HDR" if context.signal_hdr is True else "SDR" if context.signal_hdr is False else "unknown"
        steps.append(PreviewStep(label, context.input_source, signal, result,
                                 requests[-1].target if len(requests) > count else None,
                                 runner.observed_backlight, runner.display_dimming.local_dimming))

    context = Context("simulated-session", "HDMI 1", "synthetic-display", False)
    runner.set_context(context)
    step("Binding on", lambda: runner.dimming_event(False).value)
    step("Brightness follows slider", lambda: runner.brightness_event(.50).value)
    context = replace(context, input_source="DP", signal_hdr=None)
    runner.set_context(context)
    step("Input changed; signal not yet known", lambda: runner.dimming_event(False).value)
    context = replace(context, signal_hdr=True)
    runner.set_context(context)
    independent = False
    step("HDR acknowledged without independent observation", lambda: runner.dimming_event(True).value)
    independent = True
    step("HDR with independent synthetic observation", lambda: runner.dimming_event(True).value)
    step("Manual local dimming override", lambda: "manual_confirmed_offline" if
         runner.manual_observation("dimming", 1, independent_fixture=True,
                                   expected_context=context) else "unverified")
    step("Same HDR signal leaves manual value alone", lambda: runner.dimming_event(True).value)
    context = replace(context, input_source="HDMI 1", signal_hdr=False)
    runner.set_context(context)
    step("Back on HDMI; SDR binding resumes", lambda: runner.dimming_event(False).value)
    return BrightnessPreview(TITLE, True, tuple(steps))


def render_text(model: BrightnessPreview) -> str:
    def value(raw: int | None) -> str:
        return "—" if raw is None else str(raw)

    return "\n".join([model.title, *[
        f"{step.source} [{step.signal}] {step.event}: {step.result}; "
        f"requested {value(step.requested)}; last confirmed backlight {value(step.confirmed_backlight)}, "
        f"local dimming {value(step.confirmed_local_dimming)}."
        for step in model.steps
    ]])


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=TITLE)
    parser.add_argument("--json", action="store_true", help="emit stable view model for a UI action")
    args = parser.parse_args(argv)
    model = preview()
    print(json.dumps(asdict(model), ensure_ascii=False, indent=2) if args.json else render_text(model))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
