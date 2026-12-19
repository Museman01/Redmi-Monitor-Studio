"""Read-only desktop fixture preview for the existing GProCopilot port.

Run `python -m redmi_monitor.gpro_preview` for Tk, or add `--headless`
for the same presentation model as JSON. No device connection, config store,
or monitor commands. The paired scenarios mean synthetic pairing only.
"""
from __future__ import annotations

import argparse
import asyncio
from dataclasses import asdict, dataclass
import json
import sys
from typing import Sequence

from .gpro_audio_roundtrip_preview import FixtureVolumePanel, build_volume_panel
from .gpro_automation_preview import FixtureAutomation, build_automation_panel
from .gpro_codec import MonitorSnapshot
from .gpro_input_preview import options as input_options
from .gpro_light_preview import options as light_options
from .gpro_dashboard import page_scope, project_page
from .gpro_preferences_preview import FixturePreferences, build_preferences_panel
from .gpro_profile_preview import FIXTURE_LABEL, ProfileActionPreview
from .gpro_preview_exercises import (
    Exercise, agent_exercise, audio_exercise, brightness_exercise, input_exercise, light_exercise,
)
from .gpro_refresh import RefreshResult
from .gpro_view_state import PAGES, Page, ViewInputs, sidebar_sections, sidebar_status

SCENARIOS = {
    "offline": ("未连接（模拟）", ViewInputs()),
    "paired": ("已配对（完整能力模拟）", ViewInputs(
        connected=True, attached=True, has_presets=True, sound_effect=True,
        colorful_led=True, usb_c_control=True, brightness_controller=True,
        builtin_brightness_available=True, can_switch_source=True,
        show_hdr_tone_mapping=True, hdr_dimming_binding_enabled=True, light_mode=2,
    )),
    "limited": ("已配对（部分能力模拟）", ViewInputs(connected=True, attached=False)),
}
_PAGE_LABELS = {spec.id: spec.title for spec in PAGES}
_SECTION_LABELS = {
    "connection": "设备连接", "brightnessVolume": "亮度与音量", "displayMode": "显示模式",
    "colorSettings": "色彩设置", "imageEnhancement": "画质增强", "inputSource": "输入源",
    "automation": "自动化", "version": "版本", "currentPreset": "当前预设", "mode": "模式",
    "brightnessDimming": "亮暗与控光", "brightnessFollow": "亮度跟随", "color": "色彩",
    "clarityPro": "清晰度与专业画质", "usbC": "USB-C 专业设置", "basicAudio": "基础音频",
    "enhancement": "音效增强", "equalizer": "均衡器", "gamePresets": "游戏子模式",
    "crosshair": "准星", "competitiveDisplay": "竞技显示", "screenAssist": "屏幕辅助",
    "colorfulLed": "炫彩灯", "preview": "预览", "picturePresets": "画质预设",
    "scheduledTasks": "定时任务", "connectionDeviceInformation": "设备与连接",
    "update": "更新", "appearanceStartup": "外观与启动", "keyboardShortcuts": "键盘与快捷键",
}
_VALUE_LABELS = {
    "input_source": "输入源 ID", "signal_is_hdr": "真实信号 HDR", "backlight": "背光",
    "volume": "音量", "muted": "静音", "picture_mode": "画面模式 ID", "brightness": "黑色级别",
    "contrast": "对比度", "saturation": "饱和度", "color_temp": "色温 ID",
    "hdr_tone_mapping": "HDR 色调映射 ID", "local_dimming": "精密控光 ID",
    "usb_c_type": "USB-C 传输速率 ID", "usb_power_supply": "USB-C 充电设置 ID",
    "sound_mode": "音效模式 ID", "audio_output_device": "音频输出 ID", "dap_surround": "声场展宽",
    "game_preset_raw": "游戏子模式 ID", "freesync": "FreeSync", "response_time": "灰阶响应时间 ID",
    "light_mode": "氛围灯模式 ID", "light_illumination": "氛围灯亮度（设备值）",
    "light_color_temp": "氛围灯照明色温 ID", "light_color_value": "氛围灯纯色 ID",
}
_CONTROL_LABELS = {
    "monitor_backlight": "外接背光", "monitor_volume": "外接音量", "mute": "静音",
    "picture_mode": "画面模式", "source": "信号源切换", "system_hdr": "系统 HDR",
    "manage_presets": "管理预设", "picture_controls": "画质控件", "follow": "亮度跟随",
    "reset_curve": "恢复默认曲线", "hdr_dimming_levels": "HDR/SDR 控光档位",
    "hdr_tone_mapping": "HDR 色调映射", "rgb_gain": "自定义 RGB 增益",
    "usb_c_transfer": "USB-C 传输速率", "usb_c_power": "USB-C 供电",
    "volume": "音量", "sound_effects": "音效控件", "game_controls": "游戏控件",
    "sync_vrr_switches": "同步 VRR 开关", "mode": "氛围灯模式",
    "illumination": "氛围灯亮度", "color_temp": "照明色温", "solid_color": "纯色",
    "new_preset": "新建预设", "new_task": "新增任务",
}
_BANNERS = {
    "control_paused": "显示器控制已暂停",
    "agent_sound_upgrade": "此模拟 Agent 不支持扩展音效",
    "picture_mode_unconfirmed": "画面模式未确认",
    "media_key_permission": "未启用媒体键（本预览不调用系统权限）",
}


@dataclass(frozen=True)
class PreviewModel:
    scenario: str
    status: str
    status_level: str
    requested_page: Page
    page: Page
    sidebar: tuple[tuple[str | None, tuple[tuple[Page, str, bool], ...]], ...]
    sections: tuple[str, ...]
    values: dict[str, int | bool]
    unavailable: tuple[str, ...]
    banners: tuple[str, ...]
    controls: tuple[tuple[str, bool], ...]


def _fixture(scenario: str, page: Page) -> RefreshResult | None:
    if scenario == "offline" or page_scope(page) is None:
        return None
    if scenario == "limited":
        return RefreshResult(MonitorSnapshot(
            input_source=23, backlight=42, volume=0, muted=False,
        ), ("videoSignal", "soundEffect", "colorfulLed", "usbCControl"))
    return RefreshResult(MonitorSnapshot(
        input_source=23, signal_is_hdr=True, backlight=62, volume=38, muted=False,
        picture_mode=15, brightness=50, contrast=76, saturation=48, color_temp=1,
        hdr_tone_mapping=1, local_dimming=3, usb_c_type=4, usb_power_supply=6,
        sound_mode=0, audio_output_device=0, dap_surround=1,
        eq_band120=0, eq_band500=-2, eq_band1500=1, eq_band4500=0, eq_band10000=2,
        game_preset_raw=25, freesync=True, response_time=2, light_mode=2,
        light_illumination=8, light_color_value=3,
    ))


def preview_model(scenario: str = "offline", requested: Page = "overview") -> PreviewModel:
    if scenario not in SCENARIOS:
        raise ValueError("unknown fixture scenario")
    if requested not in _PAGE_LABELS:
        raise ValueError("unknown preview page")
    label, state = SCENARIOS[scenario]
    # First use the dashboard to resolve offline navigation; never expose the old page snapshot.
    resolved = project_page(requested, state, None).view.page
    result = _fixture(scenario, resolved)
    scope = page_scope(resolved)
    projection = project_page(resolved, state, (scope, result) if scope is not None and result is not None else None)
    sidebar = tuple((s.heading, tuple((p.id, p.title, enabled) for p, enabled in s.entries))
                    for s in sidebar_sections(connected=state.connected))
    return PreviewModel(scenario, label, sidebar_status(state).level, requested, resolved, sidebar,
                        projection.view.sections, dict(projection.values), projection.unavailable,
                        projection.view.banners, tuple((c.id, c.enabled) for c in projection.view.controls))


def format_value(field: str, value: int | bool) -> str:
    """Keep booleans distinct from integer zero and label fixture identifiers as IDs."""
    if type(value) is bool:
        return "开启" if value else "关闭"
    if field in ("backlight", "volume"):
        return f"{value}%"
    return str(value)


def run_tk(scenario: str, page: Page, *, smoke: bool = False) -> None:
    # Tk is optional on some Python distributions; the headless CLI does not import it.
    import tkinter as tk
    from tkinter import ttk

    root = tk.Tk()
    if smoke:
        root.withdraw()
    root.title("Redmi Monitor Studio · GProCopilot 离线预览")
    root.minsize(660, 500)
    root.geometry("850x650")
    root.columnconfigure(1, weight=1)
    root.rowconfigure(1, weight=1)
    header = ttk.Frame(root, padding=12)
    header.grid(row=0, column=0, columnspan=2, sticky="ew")
    ttk.Label(header, text="Redmi Monitor Studio", font=("TkDefaultFont", 17, "bold")).pack(side="left")
    ttk.Label(header, text="离线样例 · 只读").pack(side="left", padx=16)
    scenario_var = tk.StringVar(value=SCENARIOS[scenario][0])
    selector = ttk.Combobox(header, state="readonly", textvariable=scenario_var, width=28,
                            values=[label for label, _ in SCENARIOS.values()])
    selector.pack(side="right")
    nav = ttk.Frame(root, padding=(12, 10))
    nav.grid(row=1, column=0, sticky="nsw")
    detail = ttk.Frame(root, padding=(10, 8))
    detail.grid(row=1, column=1, sticky="nsew")
    detail.columnconfigure(0, weight=1)
    detail.rowconfigure(2, weight=1)
    title = ttk.Label(detail, font=("TkDefaultFont", 16, "bold"))
    title.grid(row=0, column=0, sticky="w")
    status = ttk.Label(detail)
    status.grid(row=1, column=0, sticky="w", pady=(4, 10))
    rows = ttk.Treeview(detail, columns=("value",), show="tree headings")
    rows.heading("#0", text="项目")
    rows.heading("value", text="状态 / 样例值")
    rows.column("#0", minwidth=180, width=230)
    rows.column("value", minwidth=180, width=300)
    rows.grid(row=2, column=0, sticky="nsew")
    scrollbar = ttk.Scrollbar(detail, orient="vertical", command=rows.yview)
    scrollbar.grid(row=2, column=1, sticky="ns")
    rows.configure(yscrollcommand=scrollbar.set)
    current_page = page
    automation_fixture = FixtureAutomation()
    preference_fixture = FixturePreferences()
    preference_window = None
    volume_window = None

    def cleanup(event):
        if event.widget is root:
            automation_fixture.close()
            preference_fixture.close()

    root.bind("<Destroy>", cleanup)
    automation_panel = build_automation_panel(detail, automation_fixture)
    automation_panel.grid(row=2, column=0, columnspan=2, sticky="nsew")
    automation_panel.grid_remove()
    exercise = ttk.LabelFrame(detail, text="操作演练（仅使用模拟数据）", padding=8)
    exercise.grid(row=3, column=0, columnspan=2, sticky="ew", pady=(8, 0))
    exercise.grid_remove()
    exercise_choice = tk.StringVar(value="hdmi-safe")
    choices = ttk.Combobox(exercise, state="readonly", textvariable=exercise_choice,
                           values=tuple(option.id for option in input_options()), width=16)
    demo_result: Exercise | None = None

    def show_exercise() -> None:
        nonlocal demo_result
        if current_page == "audio":
            demo_result = audio_exercise()
        elif current_page == "game":
            demo_result = input_exercise(exercise_choice.get())
        elif current_page == "picture":
            demo_result = brightness_exercise()
        elif current_page == "light":
            demo_result = light_exercise(exercise_choice.get())
        elif current_page == "settings":
            demo_result = agent_exercise(wrong_version=exercise_choice.get() == "wrong-version")
        else:
            return
        if rows.exists("exercise"):
            rows.delete("exercise")
        group = rows.insert("", "end", iid="exercise", text=demo_result.title, open=True)
        for title, explanation in demo_result.rows:
            rows.insert(group, "end", text=title, values=(explanation,))
        rows.see(group)

    exercise_button = ttk.Button(exercise, text="运行离线演练", command=show_exercise)
    exercise_button.pack(side="left")

    def show_preferences() -> None:
        nonlocal preference_window
        if preference_window is not None and preference_window.winfo_exists():
            if not smoke:
                preference_window.lift()
            return
        preference_window = tk.Toplevel(root)
        if smoke:
            preference_window.withdraw()
        preference_window.title("应用偏好 · 仅离线样例")
        build_preferences_panel(preference_window, preference_fixture).pack(fill="both", expand=True)

    preference_button = ttk.Button(exercise, text="偏好设置演练", command=show_preferences)

    def show_volume() -> None:
        nonlocal volume_window
        if volume_window is not None and volume_window.winfo_exists():
            if not smoke:
                volume_window.lift()
            return
        volume_window = tk.Toplevel(root)
        if smoke:
            volume_window.withdraw()
        volume_window.title("音量恢复 · 仅离线样例")
        build_volume_panel(volume_window, FixtureVolumePanel()).pack(fill="both", expand=True)

    volume_button = ttk.Button(exercise, text="音量恢复演练", command=show_volume)


    action = ProfileActionPreview()
    cases = {
        "正常回读": "verified", "命令被拒绝": "reject", "过期回读": "stale",
        "输入源改变": "wrong_input", "连接被替换": "reconnect",
    }
    lab = ttk.LabelFrame(detail, text="预设操作演练（与真实设备无关）", padding=8)
    lab.grid(row=3, column=0, columnspan=2, sticky="ew", pady=(8, 0))
    ttk.Label(lab, text=FIXTURE_LABEL).pack(anchor="w")
    bar = ttk.Frame(lab)
    bar.pack(fill="x", pady=5)
    demo_case = tk.StringVar(value="正常回读")
    ttk.Combobox(bar, state="readonly", textvariable=demo_case, width=13,
                 values=tuple(cases)).pack(side="left")
    demo_out = ttk.Label(lab, text=action.status.message, wraplength=420)
    demo_out.pack(anchor="w")

    def update_action(recover: bool) -> None:
        result = asyncio.run(action.recover() if recover else action.run(cases[demo_case.get()]))
        demo_out.configure(text=f"{result.message}（模拟操作 {result.fake_dispatches}，回读 {result.fake_readbacks}）")
        recover_demo.state(["!disabled"] if result.recovery_available else ["disabled"])

    apply_demo = ttk.Button(bar, text="模拟应用", command=lambda: update_action(False))
    apply_demo.pack(side="left", padx=6)
    recover_demo = ttk.Button(bar, text="模拟恢复", command=lambda: update_action(True), state="disabled")
    recover_demo.pack(side="left")

    def render(requested: Page) -> None:
        nonlocal current_page
        key = next(key for key, (label, _) in SCENARIOS.items() if label == scenario_var.get())
        model = preview_model(key, requested)
        current_page = model.page
        if current_page == "automation":
            lab.grid()
            rows.grid_remove()
            scrollbar.grid_remove()
            automation_panel.grid()
        else:
            lab.grid_remove()
            automation_panel.grid_remove()
            rows.grid()
            scrollbar.grid()
        choices.pack_forget()
        preference_button.pack_forget()
        volume_button.pack_forget()
        if current_page == "audio":
            volume_button.pack(side="left", padx=8)
        if current_page == "settings":
            preference_button.pack(side="left", padx=8)
        if current_page in {"audio", "game", "picture", "light", "settings"}:
            exercise.grid()
            variants = {
                "game": tuple(option.id for option in input_options()),
                "light": ("exact-approved", *[option.id for option in light_options()]),
                "settings": ("verified", "wrong-version"),
            }.get(current_page)
            if variants:
                choices.configure(values=variants)
                exercise_choice.set(variants[0])
                choices.pack(side="left", padx=8)
        else:
            exercise.grid_remove()
        title.configure(text=_PAGE_LABELS[model.page])
        status.configure(text=f"{model.status}  /  不连接、不写入显示器")
        for widget in nav.winfo_children():
            widget.destroy()
        for heading, entries in model.sidebar:
            if heading:
                ttk.Label(nav, text=heading).pack(anchor="w", pady=(12, 2))
            for id, label, accessible in entries:
                button = ttk.Button(nav, text=("●  " if id == model.page else "") + label,
                                    command=lambda id=id: render(id))
                button.pack(fill="x", pady=2)
                if not accessible:
                    button.state(["disabled"])
        for item in rows.get_children():
            rows.delete(item)
        structure = rows.insert("", "end", text="页面分区", open=True)
        for segment in model.sections:
            rows.insert(structure, "end", text=_SECTION_LABELS.get(segment, segment))
        observations = rows.insert("", "end", text="模拟观测", open=True)
        if not model.values:
            rows.insert(observations, "end", text="没有设备观测值")
        for field, value in model.values.items():
            label = _VALUE_LABELS.get(field)
            if label is None and field.startswith("eq_band"):
                label = f"均衡器 {field[7:]} Hz"
            rows.insert(observations, "end", text=label or field, values=(format_value(field, value),))
        if model.unavailable or model.banners:
            messages = rows.insert("", "end", text="状态说明", open=True)
            for unavailable in model.unavailable:
                rows.insert(messages, "end", text=unavailable, values=("能力不可用（模拟）",))
            for banner in model.banners:
                rows.insert(messages, "end", text=_BANNERS.get(banner, banner))
        if model.controls:
            controls = rows.insert("", "end", text="控件（仅展示，不可操作）")
            for id, _ in model.controls:
                rows.insert(controls, "end", text=_CONTROL_LABELS.get(id, id), values=("只读预览",))

    selector.bind("<<ComboboxSelected>>", lambda _: render(current_page))
    render(current_page)
    if not smoke:
        root.mainloop()
        return
    try:
        # Exercise actual widgets without displaying a window or requiring a user click.
        for key, (label, _) in SCENARIOS.items():
            scenario_var.set(label)
            for spec in PAGES:
                render(spec.id)
                root.update_idletasks()
                preview = preview_model(key, spec.id)
                if title.cget("text") != _PAGE_LABELS[preview.page] or len(rows.get_children()) < 2:
                    raise RuntimeError("preview widgets did not reflect selected page")
        render("automation")
        demo_case.set("命令被拒绝")
        apply_demo.invoke()
        if action.status.verified or not action.status.recovery_available:
            raise RuntimeError("preview did not report fixture rejection")
        recover_demo.invoke()
        if not action.status.verified:
            raise RuntimeError("preview did not verify fresh fixture recovery")
        created = automation_fixture.add_profile("Tk smoke profile")
        if not created.ok or not automation_fixture.reload().ok:
            raise RuntimeError("automation editor did not persist its fixture profile")
        scenario_var.set(SCENARIOS["paired"][0])
        for exercised_page in ("audio", "game", "picture", "light", "settings"):
            render(exercised_page)
            exercise_button.invoke()
            if demo_result is None or not demo_result.simulation_only or not rows.get_children("exercise"):
                raise RuntimeError("exercise did not create labeled fixture results")
        preference_button.invoke()
        if preference_window is None or not preference_window.winfo_children():
            raise RuntimeError("preferences fixture did not mount")
        preference_window.destroy()
        render("audio")
        volume_button.invoke()
        if volume_window is None or not volume_window.winfo_children():
            raise RuntimeError("volume roundtrip fixture did not mount")
        volume_window.destroy()
    finally:
        root.destroy()
    print("Tk smoke passed: 7 pages × 3 offline scenarios, plus profile reject/recover and 6 workflow panels; preferences and volume panels mounted")


def shell_preview(launch: str, close: str, scenario: str, page: Page) -> dict[str, object]:
    """Exercise the portable shell policy, never native lifecycle hooks."""
    from . import gpro_shell_policy as shell

    mode = shell.launch_mode((shell.LOGIN_ARGUMENT,) if launch == "login" else ())
    plan = shell.plan_launch(mode)
    visible = plan.show_main_window
    running = True
    events: list[dict[str, object]] = []

    def record(event: str, decision: str) -> None:
        events.append({"event": event, "decision": decision, "window_visible": visible,
                       "running_in_model": running,
                       "dock_visible_in_model": shell.dock_visible((shell.WindowVisibility(visible),)),
                       "desktop_preview": asdict(preview_model(scenario, page)) if visible else None})

    def reopen() -> None:
        nonlocal visible
        if not running:
            record("reopen", "process_exited")
            return
        decision = shell.plan_reopen(has_visible_window=visible)
        visible |= decision.show_main_window
        record("reopen", "show_window" if decision.show_main_window else "defer_to_os")

    record("launch", "show_window" if visible else "start_hidden")
    reopen()
    action = shell.close_action("quitApp" if close == "quit" else "closeWindow")
    visible = False
    running = action is not shell.CloseAction.QUIT
    record("close", action.value)
    reopen()
    return {"simulation_only": True, "launch_mode": mode.value,
            "status_menu_planned": plan.install_status_bar, "close_preference": close, "events": events}


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="GPro Copilot offline desktop fixture preview")
    display = parser.add_mutually_exclusive_group()
    display.add_argument("--headless", action="store_true", help="print the read-only model as JSON, without Tk")
    display.add_argument("--smoke", action="store_true", help="exercise Tk widgets without a visible window")
    display.add_argument("--shell-preview", action="store_true",
                         help="print the offline launch, close, and reopen sequence without Tk")
    parser.add_argument("--shell-launch", choices=("manual", "login"), help="simulated launch mode")
    parser.add_argument("--shell-close", choices=("hide", "quit"), help="simulated window-close preference")
    parser.add_argument("--scenario", choices=tuple(SCENARIOS), default="offline")
    parser.add_argument("--page", choices=tuple(_PAGE_LABELS), default="overview")
    options = parser.parse_args(argv)
    if options.shell_preview:
        result = shell_preview(options.shell_launch or "manual", options.shell_close or "hide",
                               options.scenario, options.page)
        print(json.dumps(result, ensure_ascii=True, indent=2))
        return 0
    if options.shell_launch is not None or options.shell_close is not None:
        parser.error("--shell-launch and --shell-close require --shell-preview")
    if options.headless:
        result = asdict(preview_model(options.scenario, options.page))
        result["simulation_only"] = True
        print(json.dumps(result, ensure_ascii=True, indent=2))
        return 0
    try:
        run_tk(options.scenario, options.page, smoke=options.smoke)
    except ImportError:
        print("Tk is not available; run with --headless for the offline preview.", file=sys.stderr)
        return 2
    except Exception as error:
        # Do not conceal unrelated programming or fixture errors.
        if error.__class__.__name__ != "TclError" or not any(
                text in str(error).lower() for text in ("display", "initialize", "init.tcl")):
            raise
        print(f"Tk could not start ({error}); use --headless to inspect the preview.", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
