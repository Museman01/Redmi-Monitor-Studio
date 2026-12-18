"""GUI-neutral copy and actions for the fake-only 23→27→23 volume demo.

Nothing here displays a window, requests real consent, holds credentials, or
sends hardware commands. A UI can render the returned immutable view model.
"""
from __future__ import annotations

from dataclasses import dataclass
from enum import Enum

from .gpro_audio_adapter import FakeAudioDevice
from .gpro_audio_reversible import ReversibleVolumeFixture, VolumePhase, VolumeWorkflowView
from .gpro_audio_runtime import AudioOffer
from .gpro_write_context import WriteLease
from .gprocopilot import DeviceState


class RoundtripAction(str, Enum):
    CHECK_BASELINE = "check_baseline"
    APPROVE_APPLY = "approve_apply"
    CONFIRM_APPLY = "check_apply_readback"
    CHECK_RESTORE = "check_restore_preflight"
    APPROVE_RESTORE = "approve_restore"
    CONFIRM_RESTORE = "check_restore_readback"


@dataclass(frozen=True)
class PresentedConsent:
    action: RoundtripAction
    offer: AudioOffer
    proposed_volume: int


@dataclass(frozen=True)
class RoundtripPresentation:
    phase: VolumePhase
    title: str
    detail: str
    action: RoundtripAction | None
    action_label: str | None
    last_confirmed_volume: int | None
    consent: PresentedConsent | None = None
    simulated: bool = True
    badge: str = "仅模拟 · 不控制实际设备"


_PHASE_COPY = {
    VolumePhase.BASELINE: ("模拟预检", "读取模拟音量，确认是 23 且未静音。",
                           RoundtripAction.CHECK_BASELINE, "检查初始读数"),
    VolumePhase.FORWARD_CONSENT: ("授权模拟调高", "本次仅授权将模拟音量从 23 调到 27。",
                                  RoundtripAction.APPROVE_APPLY, "授权调到 27"),
    VolumePhase.FORWARD_READ: ("等待独立回读", "模拟接收方已接收请求；尚未确认音量是 27。",
                               RoundtripAction.CONFIRM_APPLY, "检查 27 的回读"),
    VolumePhase.APPLIED: ("已回读确认 27", "恢复前需要一条新读数，确认没有手动改动或切换目标。",
                           RoundtripAction.CHECK_RESTORE, "检查恢复条件"),
    VolumePhase.RESTORE_CONSENT: ("单独授权模拟恢复", "这项授权只用于把模拟音量从 27 恢复到 23。",
                                  RoundtripAction.APPROVE_RESTORE, "授权恢复到 23"),
    VolumePhase.RESTORE_READ: ("等待独立恢复回读", "恢复请求已被模拟接收；尚未确认音量回到 23。",
                               RoundtripAction.CONFIRM_RESTORE, "检查 23 的回读"),
    VolumePhase.COMPLETE: ("模拟往返已确认", "两次独立回读分别确认了 27 和恢复后的 23。",
                           None, None),
    VolumePhase.BLOCKED: ("模拟流程已停止", "条件已变化，不再发出模拟操作。",
                          None, None),
}

_REASON_COPY = {
    "baseline_read_unavailable": "还没有新鲜的模拟初始读数。",
    "baseline_is_not_23_unmuted": "模拟起始音量不是 23，或处于静音，已跳过。",
    "awaiting_independent_readback": "只有模拟接收回执，没有足够新的独立读数。",
    "fresh_restore_preflight_required": "还没有调到 27 之后的新读数，暂不能授权恢复。",
    "intervening_manual_change": "检测到音量或静音状态改变，已跳过，保留手动设置。",
    "fixture_target_changed": "模拟设备或会话已变更，旧操作作废，不对新目标执行恢复。",
    "preflight_changed_after_offer": "授权前的模拟读数已被更新，旧恢复操作已停止。",
    "preflight_read_unavailable": "预检读数已失效，无法使用这次模拟授权。",
    "fixture_consent_rejected": "没有适用于当前步骤的有效授权。调高的授权不用于恢复。",
    "fixture_action_rejected": "模拟接收方拒绝了操作，未确认任何变化。",
    "unknown_or_stale_offer": "该模拟操作已过期或不属于当前步骤。",
    "unconfirmed_volume_or_mute_changed": "新读数无法确认音量，或静音状态已有变化。",
    "observed_volume_did_not_match": "模拟回读与目标值不同，已停止，不自动执行恢复。",
}


def present_volume_roundtrip(view: VolumeWorkflowView,
                             consent: PresentedConsent | None = None) -> RoundtripPresentation:
    title, detail, action, label = _PHASE_COPY[view.phase]
    if view.reason == "intervening_manual_change":
        title = "已跳过：检测到手动改动"
    if view.reason is not None:
        detail = _REASON_COPY.get(view.reason, "尚未确认当前模拟步骤。")
    if consent is None or consent.action is not action:
        consent = None
    # Approval controls are only available when an exact current offer exists.
    if action in (RoundtripAction.APPROVE_APPLY, RoundtripAction.APPROVE_RESTORE) and consent is None:
        action = label = None
    return RoundtripPresentation(view.phase, title, detail, action, label,
                                 view.confirmed_volume, consent)


class VolumeRoundtripPresenter:
    """Consumes explicit UI events, never issues automatic approval or restores."""
    def __init__(self, fake: FakeAudioDevice):
        self._fake = fake
        self._workflow = ReversibleVolumeFixture(fake)
        self._consent: PresentedConsent | None = None

    @property
    def view(self) -> RoundtripPresentation:
        return present_volume_roundtrip(self._workflow.view, self._consent)

    def supply_fixture_sample(self, value: DeviceState, *, read_ms: int) -> None:
        if type(value) is not DeviceState:
            raise TypeError("independent fixture device state required")
        self._fake.observe(value, read_ms=read_ms)

    def request_preflight(self, *, now_ms: int) -> RoundtripPresentation:
        if self._workflow.view.phase is VolumePhase.BASELINE:
            offer = self._workflow.prepare_forward(now_ms=now_ms)
            if offer is not None:
                self._consent = PresentedConsent(RoundtripAction.APPROVE_APPLY, offer, 27)
        elif self._workflow.view.phase is VolumePhase.APPLIED:
            offer = self._workflow.prepare_restore(now_ms=now_ms)
            if offer is not None:
                self._consent = PresentedConsent(RoundtripAction.APPROVE_RESTORE, offer, 23)
        return self.view

    def approve(self, choice: PresentedConsent, lease: WriteLease, *,
                now_ms: int) -> RoundtripPresentation:
        # A stale click cannot be repurposed for the later restore prompt.
        if self._consent is None or choice != self._consent:
            raise ValueError("stale_simulated_approval")
        state = self._workflow.accept(choice.offer, lease, now_ms=now_ms)
        if state.phase not in (VolumePhase.FORWARD_CONSENT, VolumePhase.RESTORE_CONSENT):
            self._consent = None
        return self.view

    def check_readback(self, *, now_ms: int) -> RoundtripPresentation:
        state = self._workflow.read_back(now_ms=now_ms)
        if state.phase not in (VolumePhase.FORWARD_CONSENT, VolumePhase.RESTORE_CONSENT):
            self._consent = None
        return self.view
