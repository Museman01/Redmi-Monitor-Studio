"""In-memory picture profile acceptance harness; never sends device commands."""
from dataclasses import dataclass
from typing import Callable, Mapping

from .gpro_codec import InputSource
from .gpro_picture_plan import PictureCommand, plan_profile
from .gpro_picture_verify import PictureVerification, Readback, verify_profile

@dataclass(frozen=True)
class SimulationContext:
    target: str
    generation: int
    source: InputSource
    signal_hdr: bool | None
    connected: bool = True

@dataclass(frozen=True)
class SimulationResult:
    completed: frozenset[str]
    attempted: int
    abort_reason: str | None
    verification: PictureVerification | None

    @property
    def ok(self) -> bool:
        return self.abort_reason is None and self.verification is not None and self.verification.ok

def simulate_profile(
    expected: Mapping[str, object], *, initial: SimulationContext,
    include_backlight: bool, context: Callable[[], SimulationContext],
    apply: Callable[[PictureCommand], bool], barrier: Callable[[], int],
    capture: Callable[[], Readback | None],
) -> SimulationResult:
    """Use fixture callbacks only; compare independent capture, not acknowledgments."""
    plan = plan_profile(expected, source=initial.source, include_backlight=include_backlight)
    completed: set[str] = set()
    attempted = 0

    def stop(reason: str) -> SimulationResult:
        return SimulationResult(frozenset(completed), attempted, reason, None)

    def context_error() -> str | None:
        current = context()
        if not current.connected or not initial.connected:
            return "disconnected"
        if current.generation != initial.generation:
            return "connection_changed"
        if current.target != initial.target:
            return "target_changed"
        if current.source != initial.source:
            return "source_changed"
        if current.signal_hdr is None:
            return "signal_unknown"
        if current.signal_hdr != initial.signal_hdr or current.signal_hdr != plan.picture_hdr:
            return "signal_changed"
        return None

    for step in plan.steps:
        for command in step.commands:
            if reason := context_error():
                return stop(reason)
            attempted += 1
            accepted = apply(command)
            if reason := context_error():
                return stop(reason)
            if accepted is not True:
                return stop("command_rejected")
        completed.add(step.field)

    if reason := context_error():
        return stop(reason)
    write_revision = barrier()
    if reason := context_error():
        return stop(reason)
    readback = capture()
    if reason := context_error():
        return stop(reason)
    verification = verify_profile(expected, plan, readback, write_revision=write_revision,
                                  completed=frozenset(completed))
    return SimulationResult(frozenset(completed), attempted, None, verification)

