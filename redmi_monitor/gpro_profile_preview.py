"""Interactive-fixture seam for the read-only desktop preview.

Run python -m redmi_monitor.gpro_profile_preview --headless --scenario reject --recover
to replay the guarded runtime against an in-memory fake. This module never has
a real target, credentials, sockets, settings file, or device dispatch.
"""
from __future__ import annotations

import argparse
import asyncio
from dataclasses import asdict, dataclass, replace
import json
from typing import Literal, Sequence

from .gpro_codec import InputSource, MonitorSnapshot
from .gpro_picture_plan import PictureCommand
from .gpro_picture_verify import Readback
from .gpro_profile_runtime import ProfileCapture, ProfileRuntime, prepare_profile
from .gpro_write_context import WriteTarget, authorize

Scenario = Literal["verified", "reject", "stale", "wrong_input", "reconnect"]
SCENARIOS = ("verified", "reject", "stale", "wrong_input", "reconnect")
FIXTURE_LABEL = "仅模拟：不会连接、修改显示器或保存配置"
_SETTINGS = dict(
    pictureMode=0, lightSensor=False, brightness=13, contrast=51, saturation=52,
    hue=53, sharpness=54, colorTemp=1, localDimming=1, dynamicDefinition=2,
    responseTime=3, colorSpace=2,
)
_OBSERVED = MonitorSnapshot(
    input_source=29, signal_is_hdr=False, picture_mode=0, light_sensor=False,
    brightness=13, contrast=51, saturation=52, hue=53, sharpness=54,
    color_temp=1, local_dimming=1, dynamic_definition=2, response_time=3, color_space=2,
)
_TARGET = WriteTarget("offline-preview-fixture", "XMI3009", "1.0.1.33", 1,
                      InputSource.DP, False, True, True, True)
_STATUS = {
    "idle": "尚未运行模拟",
    "verified": "模拟应用已由同输入源的新回读验证",
    "command_rejected": "模拟命令被拒绝；已停止，未验证",
    "readback_unconfirmed": "模拟确认已收到，但回读过期或不匹配",
    "unconfirmed_readback_context": "模拟回读来自别的输入源；未验证",
    "context_changed": "模拟连接已变化；已停止，未验证",
    "authorization_already_used": "此模拟确认已使用，没有重复执行",
    "no_failed_attempt": "没有需要恢复的失败模拟",
}


@dataclass(frozen=True)
class FixtureActionStatus:
    label: str = FIXTURE_LABEL
    scenario: str = "idle"
    status: str = "idle"
    message: str = _STATUS["idle"]
    commands_attempted: int = 0
    fake_dispatches: int = 0
    fake_readbacks: int = 0
    synthetic_generation: int = 1
    verified: bool = False
    recovery_available: bool = False


class ProfileActionPreview:
    """Reusable read-only UI status for repeatable fake apply/recover actions."""
    def __init__(self) -> None:
        self.status = FixtureActionStatus()
        self._generation = 0

    async def run(self, scenario: Scenario) -> FixtureActionStatus:
        if scenario not in SCENARIOS:
            raise ValueError("unknown profile fixture scenario")
        self._generation += 1
        target = replace(_TARGET, session_generation=self._generation)
        command_count = read_count = 0

        async def dispatch(_: PictureCommand) -> bool:
            nonlocal target, command_count
            command_count += 1
            if scenario == "reconnect":
                target = replace(target, session_generation=target.session_generation + 1)
                self._generation = target.session_generation
            return scenario != "reject"

        async def readback() -> ProfileCapture:
            nonlocal read_count
            read_count += 1
            snapshot = replace(_OBSERVED, input_source=23) if scenario == "wrong_input" else _OBSERVED
            return ProfileCapture(target.device_id, target.session_generation,
                                  Readback(snapshot, 1 if scenario == "stale" else 2))

        runtime = ProfileRuntime(current_target=lambda: target, dispatch=dispatch, readback=readback,
                                 revision=lambda: 1, now=lambda: 1)
        prepared = prepare_profile(_SETTINGS, target, include_backlight=False)
        # This synthetic confirmation is scoped to an offline fake target and discarded after the run.
        approval = authorize(prepared.selection, explicit_confirmation=True,
                             now=0, deadline=10, require_signal=True)
        result = await runtime.apply(prepared, approval)
        self.status = FixtureActionStatus(
            scenario=scenario, status=result.status, message=_STATUS.get(result.status, result.status),
            commands_attempted=result.commands_attempted, fake_dispatches=command_count,
            fake_readbacks=read_count, synthetic_generation=target.session_generation,
            verified=result.ok, recovery_available=not result.ok,
        )
        return self.status

    async def recover(self) -> FixtureActionStatus:
        if not self.status.recovery_available:
            return replace(self.status, status="no_failed_attempt", message=_STATUS["no_failed_attempt"])
        # Recovery uses a fresh fixture target, approved plan and verification, not a retry of an old lease.
        return await self.run("verified")


async def _scenario(scenario: Scenario, recover: bool) -> dict[str, object]:
    preview = ProfileActionPreview()
    initial = await preview.run(scenario)
    replay = await preview.recover() if recover else None
    return {"first_attempt": asdict(initial), "recovery": asdict(replay) if replay is not None else None}


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=FIXTURE_LABEL)
    parser.add_argument("--headless", action="store_true", required=True,
                        help="emit deterministic JSON instead of starting a GUI")
    parser.add_argument("--scenario", choices=SCENARIOS, default="verified")
    parser.add_argument("--recover", action="store_true")
    args = parser.parse_args(argv)
    print(json.dumps(asyncio.run(_scenario(args.scenario, args.recover)), ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
