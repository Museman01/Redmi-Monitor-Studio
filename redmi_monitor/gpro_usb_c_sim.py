"""Offline USB-C scenarios against the pinned v1.0.6 plan.

Sources: Core/ControlPipeline.swift setUsbCType/setUsbPowerSupply and refresh
(.source/.picture), Infrastructure/Session/MonitorSession.swift usbCSet and
MonitorSessionTests.testSystemSettingsNamespaceAndUsbCEncoding at
silence1422/GProCopilot 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d.
Copyright (c) 2026 silenceLee (MIT). No requests, real device, or OS APIs.
"""
from dataclasses import dataclass, replace
from typing import Literal, Mapping

from .gpro_usb_c_plan import (
    UsbCField, UsbCGates, UsbCStatus, after_write, decode_readback, plan_read, plan_write,
)

Scope = Literal["source", "picture"]
Outcome = Literal["confirmed", "mismatch", "readback_unavailable", "rejected",
                  "stale", "blocked", "unsupported"]


@dataclass(frozen=True)
class ReplayEvent:
    kind: str
    fields: tuple[tuple[str, str | int], ...] = ()


@dataclass(frozen=True)
class UsbCReplay:
    status: UsbCStatus
    events: tuple[ReplayEvent, ...]
    outcome: Outcome


def replay_usb_c_write(gates: UsbCGates, baseline: UsbCStatus, field: UsbCField,
                       value: int, *, ack: bool,
                       system_readback: Mapping[str, str] | None = None,
                       scope: Scope = "source", refresh_available: bool = True,
                       same_session: bool = True, current_revision: bool = True) -> UsbCReplay:
    """Replay an injected ACK and independent settings response.

    Results show the verified baseline, never optimistic values. For source
    scope, upstream gets Global settings first: failure means the subsequent
    System batch does not run. Picture's System batch is independent of the
    later Global picture refresh. No attached-cable/current-input requirement
    appears in the upstream USB-C write gate.
    """
    if scope not in ("source", "picture"):
        raise ValueError("unknown refresh scope")
    try:
        intent = plan_write(gates, field, value)
    except ValueError:
        return UsbCReplay(baseline, (), "unsupported")
    if intent is None:
        return UsbCReplay(baseline, (), "blocked")
    events = (ReplayEvent(intent.command, tuple(intent.params().items())),)
    disposition = after_write(success=ack, same_session=same_session,
                              current_revision=current_revision)
    if disposition == "ignored":
        return UsbCReplay(baseline, events + (ReplayEvent("stale"),), "stale")
    if disposition == "rollback":
        return UsbCReplay(baseline, events + (ReplayEvent("rollback"),), "rejected")

    # The write requests a source refresh; a later picture refresh is modeled
    # independently if caller explicitly elects that readback scope.
    events += (ReplayEvent("refreshSource"),)
    if scope == "source":
        events += (ReplayEvent("readGlobalSource"),)
        if not refresh_available:
            return UsbCReplay(baseline, events, "readback_unavailable")
    else:
        events += (ReplayEvent("independentPictureRefresh"),)

    read = plan_read(gates)
    if read is None:
        return UsbCReplay(baseline, events, "readback_unavailable")
    events += (ReplayEvent(read.command, (("ns", read.namespace),
                                          *(("key", key) for key in read.keys))),)
    if system_readback is None:
        return UsbCReplay(baseline, events, "readback_unavailable")

    observation = decode_readback(system_readback)
    observed = getattr(observation, field)
    status = replace(baseline, **{name: observed_value for name, observed_value in (
        ("transfer", observation.transfer), ("power", observation.power)) if observed_value is not None})
    if observed is None:
        return UsbCReplay(status, events, "readback_unavailable")
    return UsbCReplay(status, events, "confirmed" if observed == value else "mismatch")
