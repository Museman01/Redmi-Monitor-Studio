"""UI-facing mock exercise results. Every observation is supplied by a fixture."""
from dataclasses import dataclass, replace

from .gpro_agent_preview import AgentWorkflowPreview, FixtureProvision, FixtureTarget, Phase
from .gpro_audio_preview import demo as audio_demo
from .gpro_brightness_preview import preview as brightness_demo
from .gpro_input_preview import run_case
from .gpro_light_preview import run_case as light_demo
from .gpro_codec import InputSource
from .gpro_light_approved import ApprovedLightFixture, FakeLightDevice, FakeLightSample
from .gpro_light_sim import LightReadback, ReadbackSource, RequestKey
from .gpro_write_context import WriteLease, WriteTarget, authorize


@dataclass(frozen=True)
class Exercise:
    title: str
    rows: tuple[tuple[str, str], ...]
    simulation_only: bool = True


def audio_exercise() -> Exercise:
    labels = {
        "confirmed_fixture": "模拟回读确认", "rejected_fixture": "模拟命令被拒绝",
        "fixture_selected": "切换到另一个模拟设备", "stale_fixture": "旧模拟设备的结果被忽略",
    }
    return Exercise("音量与静音回读演练", tuple(
        (labels[event["status"]], f"音量 {event['volume']}%")
        for event in audio_demo()
    ))


def agent_exercise(*, wrong_version: bool = False) -> Exercise:
    agent = AgentWorkflowPreview()
    agent.select(FixtureTarget.FIRST)
    ticket = agent.begin_pairing(FixtureProvision(True, True, True, True, True, 11))
    agent.observe_paired_session(ticket, authenticated=True, version=11)
    rows = [("模拟会话已配对", str(agent.view.confirmed_version))]
    upgrade = agent.begin_upgrade(artifact_verified=True)
    if upgrade is None:
        raise RuntimeError("fixture could not begin the expected upgrade")
    agent.observe_adb_baseline(upgrade, reported_adb="0")
    agent.observe_readiness(upgrade, adb_ready=True)
    agent.observe_artifact_result(upgrade, success=True)
    rows.append(("模拟安装报告", f"版本 {agent.view.reported_version}，尚未确认"))
    agent.observe_reconnect(upgrade, authenticated=True, version=11 if wrong_version else 12)
    rows.append(("重连后实际读到的模拟版本", str(agent.view.confirmed_version)))
    agent.observe_restore(upgrade, authenticated=True, reported_adb="0")
    rows.append(("恢复模拟 ADB 初始状态", "待恢复" if agent.view.restore_pending else "已确认"))
    rows.append(("模拟升级结果", "已确认" if agent.view.phase is Phase.UPGRADED else "未通过版本验证"))
    return Exercise("Agent 配对与升级演练", tuple(rows))


def input_exercise(case: str) -> Exercise:
    result = run_case(case)
    return Exercise("信号源与 VRR 演练", (
        ("切换方向", f"{result.source} → {result.target}"),
        ("模拟输入源回读", "已确认" if result.source_confirmed else "未确认"),
        ("模拟寄存器回读", "已确认" if result.registers_confirmed else "未确认"),
        ("信号检测", result.signal),
        ("结果", result.status),
    ))


def brightness_exercise() -> Exercise:
    result = brightness_demo()
    return Exercise("亮度跟随与 HDR 控光演练", tuple(
        (step.event, step.result) for step in result.steps
    ))


def light_exercise(case: str) -> Exercise:
    if case == "exact-approved":
        return _approved_light_exercise()
    result = light_demo(case)
    return Exercise("氛围灯模式与色温演练", tuple(
        (step.event, step.evidence) for step in result.steps
    ))

def _approved_light_exercise() -> Exercise:
    target = WriteTarget("preview-fixture", "XMI3009", "1.0.1.33", 1, InputSource.DP,
                         False, True, True, True)
    read = LightReadback(RequestKey("1", 10), ReadbackSource.INDEPENDENT_FIXTURE,
                         0, 9, 1, None)
    device = FakeLightDevice(FakeLightSample(target, read))
    flow = ApprovedLightFixture(device)
    offer = flow.prepare(2)
    approval = authorize(offer.selection, explicit_confirmation=True, now=0,
                         deadline=10, require_signal=True)
    lease = WriteLease(approval, require_signal=True)
    ack = flow.accept(offer, lease, now=1)
    newer = replace(read, key=RequestKey("1", 11), color_temp=2)
    device.sample = FakeLightSample(target, replace(newer, source=ReadbackSource.SETTINGS_MIRROR))
    mirror = flow.verify(now=2)
    device.sample = FakeLightSample(target, newer)
    observed = flow.verify(now=3)
    return Exercise("氛围灯色温变更验证演练", (
        ("色温样例", "1 → 2"),
        ("模拟指令确认", ack.status),
        ("设置回显不算验证", mirror.status),
        ("独立模拟回读", observed.status),
    ))
