"""Disposable Tk/presenter bridge for the explicitly labeled volume simulation."""
from .gpro_audio_adapter import FakeAudioDevice
from .gpro_audio_roundtrip_view import RoundtripAction, RoundtripPresentation, VolumeRoundtripPresenter
from .gpro_codec import InputSource
from .gpro_write_context import WriteLease, WriteTarget, authorize
from .gprocopilot import DeviceState


class FixtureVolumePanel:
    def __init__(self) -> None:
        target = WriteTarget("roundtrip-ui-fixture", "XMI3009", "1.0.1.33", 1, InputSource.DP,
                             False, True, True, True)
        self._presenter = VolumeRoundtripPresenter(FakeAudioDevice(target))
        self._tick = 0

    @property
    def view(self) -> RoundtripPresentation:
        return self._presenter.view

    def advance(self, *, simulate_manual_change: bool = False) -> RoundtripPresentation:
        state = self.view
        self._tick += 1
        at = self._tick
        action = state.action
        if action in (RoundtripAction.CHECK_BASELINE, RoundtripAction.CHECK_RESTORE):
            volume = 23 if action is RoundtripAction.CHECK_BASELINE else (31 if simulate_manual_change else 27)
            self._presenter.supply_fixture_sample(DeviceState(volume=volume, muted=False), read_ms=at)
            return self._presenter.request_preflight(now_ms=at)
        if state.consent is not None:
            # Each invocation represents a separate user click on this fixture button.
            grant = authorize(state.consent.offer.selection, explicit_confirmation=True,
                              now=at / 1000, deadline=(at / 1000) + 10, require_signal=False)
            return self._presenter.approve(state.consent, WriteLease(grant, require_signal=False), now_ms=at)
        if action in (RoundtripAction.CONFIRM_APPLY, RoundtripAction.CONFIRM_RESTORE):
            volume = 27 if action is RoundtripAction.CONFIRM_APPLY else 23
            self._presenter.supply_fixture_sample(DeviceState(volume=volume, muted=False), read_ms=at)
            return self._presenter.check_readback(now_ms=at)
        return state


def build_volume_panel(parent, fixture: FixtureVolumePanel):
    import tkinter as tk
    from tkinter import ttk

    panel = ttk.Frame(parent, padding=12)
    ttk.Label(panel, text="音量调整和恢复 · 仅模拟").pack(anchor="w")
    title = tk.StringVar()
    detail = tk.StringVar()
    value = tk.StringVar()
    manual = tk.BooleanVar(value=False)
    ttk.Label(panel, textvariable=title).pack(anchor="w")
    ttk.Label(panel, textvariable=detail, wraplength=400).pack(anchor="w", pady=5)
    ttk.Label(panel, textvariable=value).pack(anchor="w")
    simulate = ttk.Checkbutton(panel, text="模拟恢复前被手动调到 31", variable=manual)
    simulate.pack(anchor="w")

    def update() -> None:
        state = fixture.view
        title.set(state.title)
        detail.set(state.detail)
        volume = "未知" if state.last_confirmed_volume is None else str(state.last_confirmed_volume)
        value.set("上次确认的模拟音量：" + volume)
        simulate.state(["!disabled"] if state.action is RoundtripAction.CHECK_RESTORE else ["disabled"])
        apply.configure(text=state.action_label or "演练结束")
        apply.state(["!disabled"] if state.action is not None else ["disabled"])

    def clicked() -> None:
        fixture.advance(simulate_manual_change=manual.get())
        update()

    apply = ttk.Button(panel, command=clicked)
    apply.pack(anchor="w", pady=(8, 0))
    update()
    return panel
