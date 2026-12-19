"""Pure fixture orchestration for independent source and VRR readback."""
from dataclasses import dataclass
from typing import Callable

from .gpro_codec import InputSource
from .gpro_input_plan import (
    InputPolicy, RawVrr, RegisterIntent, SignalDomainCheck, SourceSwitchIntent,
    compare_signal_domain, plan_source_switch, plan_vrr,
)


@dataclass(frozen=True)
class LinkCapture:
    generation: int
    revision: int
    source: InputSource
    desktop: bool | None
    signal_hdr: bool | None
    raw: RawVrr


@dataclass(frozen=True)
class TransitionResult:
    status: str
    source_confirmed: bool = False
    registers_confirmed: bool = False
    signal: SignalDomainCheck = SignalDomainCheck.UNCONFIRMED

    @property
    def ok(self) -> bool:
        return self.status == "matched"


def simulate_input_vrr(
    policy: InputPolicy, baseline: LinkCapture, *,
    target: InputSource, mode320: bool, freesync: bool,
    apply: Callable[[SourceSwitchIntent | RegisterIntent], bool],
    barrier: Callable[[], int], capture: Callable[[], LinkCapture | None],
) -> TransitionResult:
    """Process fixture acknowledgments, but confirm only via separately captured evidence."""
    switch = plan_source_switch(policy, target)
    revision = baseline.revision

    def observation() -> LinkCapture | None:
        nonlocal revision
        marker = max(revision, barrier())
        observed = capture()
        if (observed is None or observed.generation != baseline.generation
                or observed.revision <= marker):
            return None
        revision = observed.revision
        return observed

    if apply(switch) is not True:
        return TransitionResult("source_rejected")
    selected = observation()
    if selected is None:
        return TransitionResult("source_unconfirmed")
    if not switch.confirms_source(selected.source, desktop=selected.desktop):
        return TransitionResult("source_mismatch")
    if type(selected.signal_hdr) is not bool:
        return TransitionResult("initial_signal_unconfirmed", True)

    intent = plan_vrr(policy, selected.source, selected.raw, mode320=mode320, freesync=freesync)
    for command in intent.first:
        if apply(command) is not True:
            return TransitionResult("vrr_rejected", True)
    if intent.recheck_edid_key is not None:
        interim = observation()
        if interim is None:
            return TransitionResult("hdmi_recheck_unconfirmed", True)
        if not switch.confirms_source(interim.source, desktop=interim.desktop):
            return TransitionResult("source_changed", True)
        for command in intent.after_edid_read(interim.raw.edid):
            if apply(command) is not True:
                return TransitionResult("vrr_rejected", True)

    final = observation()
    if final is None:
        return TransitionResult("final_unconfirmed", True)
    if not switch.confirms_source(final.source, desktop=final.desktop):
        return TransitionResult("source_changed", True)
    registers = intent.confirms_registers(final.source, final.raw)
    signal = compare_signal_domain(source=target, observed_source=final.source,
                                   before_hdr=selected.signal_hdr, after_hdr=final.signal_hdr)
    status = ("register_mismatch" if not registers else
              "signal_unconfirmed" if signal is SignalDomainCheck.UNCONFIRMED else
              "signal_changed" if signal is SignalDomainCheck.CHANGED else "matched")
    return TransitionResult(status, True, registers, signal)
