"""Opt-in Tk panel for an already-paired monitor. Read-only; nothing is saved."""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
from pathlib import Path
from typing import Sequence

from .gpro_codec import InputSource
from .gpro_lighting_plan import COLOR_LABELS, MODE_LABELS, TEMPERATURE_K
from .gpro_live_read_bridge import LiveReadBridge, Reply
from .gpro_read_controller import Connection
from .gpro_read_evidence import Scope, from_reply
from .gpro_usb_c_plan import PowerOptions, TransferOptions
from .gprocopilot import Credentials

PAGES = {
    "overview": "概览", "picture": "显示", "audio": "声音", "game": "游戏", "light": "氛围灯",
}
_ERRORS = {
    "connect_failed": "连接未建立。请核对已配对的地址和配对信息。",
    "connection_lost": "连接已断开，已清除旧数据。",
    "disconnect_failed": "连接关闭未确认，可再次点断开。",
    "refresh_failed": "该页面没有取得新的有效读数。",
    "read_failed": "读取失败，已清除旧数据。",
    "not_connected": "未连接。",
}


_MISSING_LABELS = {
    "global_settings": "显示器设置",
    "picture_jni": "画质硬件读数",
    "game_jni": "游戏硬件读数",
    "system_settings": "USB-C 设置",
    "device_state": "当前设备状态",
    "desktop_state": "桌面模式状态",
    "sound_effect": "音效设置",
    "sound_effect_not_advertised": "当前 Agent 未声明音效读取能力",
    "video_signal": "HDR / SDR 信号",
    "source_recheck": "输入源复核",
    "input_source_changed": "读取期间输入源已变化",
    "game_source_changed": "读取期间输入源已变化",
    "input_source_unconfirmed": "未确认输入源",
    "game_source_unconfirmed": "未确认输入源",
    "desktop_recheck": "桌面模式复核",
    "game_desktop_changed": "读取期间已切换到桌面模式",
    "game_desktop_unconfirmed": "未能复核桌面模式",
}


def reply_view(reply: Reply) -> tuple[str, bool, dict[str, object], tuple[str, ...]]:
    """Keep failure details/values from any non-current or unverified read out of the panel."""
    state = reply.state
    error = reply.error or (state.error if state else None)
    connected = state is not None and state.connection is Connection.CONNECTED
    if error:
        return _ERRORS.get(error, "操作未完成。"), connected, {}, ()
    if not connected:
        return "未连接。", False, {}, ()
    assert state is not None
    status = "Agent 已接受配对认证。物理显示器型号未独立确认。"
    if state.refreshing:
        return status + "正在读取当前页面。", True, {}, ()
    if reply.action != "page":
        return status, True, {}, ()
    if state.page.view.page != state.selected:
        return status + "本次读数不属于当前页面，已忽略。", True, {}, ()
    values = dict(state.page.values)
    missing = tuple(dict.fromkeys(
        _MISSING_LABELS.get(reason, "部分读数不可用") for reason in state.page.unavailable
    ))
    if not values:
        status += "本次没有取得有效读数。"
    elif missing:
        status += "本次仅取得部分读数。"
    return status, True, values, missing


def display_observation(field: str, value: object) -> tuple[str, str]:
    """Format verified values for the UI, never for evidence or state updates."""
    if field == "is_desktop_source" and value is True:
        return "当前输入源", "桌面"
    if field in ("input_source", "last_external_source") and type(value) is int:
        try:
            name = InputSource(value).label
        except ValueError:
            name = f"未知输入源（{value}）"
        return ("当前输入源" if field == "input_source" else "上次外部输入"), name
    if field == "usb_c_type" and type(value) is int:
        choice = dict(TransferOptions).get(value)
        return "USB-C 传输偏好（设备设置）", choice or f"未知设置（{value}）"
    if field == "usb_power_supply" and type(value) is int:
        choice = dict(PowerOptions).get(value)
        return "USB-C 供电档位（设备设置，非实测功率）", choice or f"未知设置（{value}）"
    if field == "hue" and type(value) is int:
        return "色调", str(value)
    if field == "sharpness" and type(value) is int:
        return "锐度", str(value)
    if field == "dynamic_definition" and type(value) is int:
        return "动态清晰度", {0: "关", 1: "低", 2: "中", 3: "高"}.get(value, "未知")
    if field == "response_time" and type(value) is int:
        return "灰阶响应时间（设备设置）", {1: "普通", 2: "快速", 3: "高速"}.get(value, "未知")
    if field == "light_mode" and type(value) is int:
        return "氛围灯模式", MODE_LABELS[value] if 0 <= value < len(MODE_LABELS) else f"未知模式（{value}）"
    if field == "light_illumination" and type(value) is int and 0 <= value <= 14:
        # AmbientLightView presents firmware 0–14 as operator levels 1–15.
        return "氛围灯亮度挡位", f"{value + 1}/15"
    if field == "light_color_temp" and type(value) is int and 0 <= value < len(TEMPERATURE_K):
        return "氛围灯照明色温", f"{TEMPERATURE_K[value]} K"
    if field == "light_color_value" and type(value) is int and 0 <= value < len(COLOR_LABELS):
        return "氛围灯纯色", COLOR_LABELS[value]
    if field == "volume_max" and type(value) is int:
        return "设备音量上限（Agent 回读，非音量百分比）", str(value)
    if field == "xiaomi_backlight" and type(value) is int:
        return "小米背光镜像（Agent 设置读数）", str(value)
    if field == "backlight_mirror_status" and type(value) is str:
        return "背光设置对照（非实测亮度）", {"match": "一致", "mismatch": "不一致", "unknown": "未能比对"}.get(value, "未知")
    if field == "signal_is_hdr" and type(value) is bool:
        return "输入信号（Agent 回读）", "HDR" if value else "SDR"
    if field == "mode320hz" and type(value) is bool:
        return "320 Hz 模式（设备设置，非实测刷新率）", "开" if value else "关"
    return field, ("开" if value else "关") if type(value) is bool else str(value)


def run_tk(*, bridge_factory=LiveReadBridge, smoke: bool = False, fixture_smoke: bool = False) -> None:
    import tkinter as tk
    from tkinter import filedialog, ttk

    root = tk.Tk()
    if smoke or fixture_smoke:
        root.withdraw()
    root.title("Redmi Monitor Studio · 已配对显示器只读")
    root.minsize(720, 470)
    if fixture_smoke:
        from .gpro_live_read_fixture import (
            _FIXTURE_ADDRESS, _FIXTURE_CREDENTIALS, _FIXTURE_PORT, fixture_bridge,
        )
        bridge_factory = fixture_bridge
    bridge = bridge_factory()
    smoke_pages = ("overview", "picture", "audio", "game", "light")
    smoke_index = 0
    smoke_stage = "connect"
    smoke_error: str | None = None
    closing = False
    connected = False
    current_revision: tuple[int, int] | None = None
    evidence = None
    target_input = ttk.Frame(root, padding=12)
    target_input.pack(fill="x")
    ttk.Label(target_input, text="只读模式。仅手动连接已知、已配对的局域网显示器。").grid(
        column=0, row=0, columnspan=4, sticky="w", pady=(0, 8))
    address, port = tk.StringVar(), tk.StringVar(value="39876")
    identity, token = tk.StringVar(), tk.StringVar()
    for index, (label, value) in enumerate((("局域网 IPv4", address), ("端口", port),
                                            ("配对设备 ID", identity), ("配对令牌", token)), start=1):
        ttk.Label(target_input, text=label).grid(column=0, row=index, sticky="w", pady=2)
        ttk.Entry(target_input, textvariable=value, width=43, show="*" if value is token else "").grid(
            column=1, row=index, sticky="ew", padx=8)
    target_input.columnconfigure(1, weight=1)
    controls = ttk.Frame(root, padding=(12, 4))
    controls.pack(fill="x")
    page = tk.StringVar(value=PAGES["overview"])
    status = tk.StringVar(value="未连接。配对令牌仅在本会话使用，不写入磁盘。")
    ttk.Label(root, textvariable=status, padding=12).pack(fill="x")
    readback = ttk.Frame(root, padding=(12, 0, 12, 12))
    readback.pack(fill="both", expand=True)
    table = ttk.Treeview(readback, columns=("value",), show="tree headings", selectmode="none")
    table.heading("#0", text="只读字段")
    table.heading("value", text="本次回读")
    scrollbar = ttk.Scrollbar(readback, orient="vertical", command=table.yview)
    table.configure(yscrollcommand=scrollbar.set)
    scrollbar.pack(side="right", fill="y")
    table.pack(side="left", fill="both", expand=True)

    def wipe_table() -> None:
        nonlocal evidence
        evidence = None
        export.state(["disabled"])
        for item in table.get_children():
            table.delete(item)

    def set_connected(value: bool) -> None:
        nonlocal connected
        connected = value
        refresh.state(["!disabled"] if value else ["disabled"])
        selector.configure(state="readonly" if value else "disabled")

    def open_pairing() -> None:
        nonlocal current_revision
        if closing:
            return
        trying = token.get().strip()
        token.set("")
        try:
            credentials = Credentials(identity.get().strip(), trying)
            current_revision = bridge.connect(address.get().strip(), int(port.get().strip()), credentials)
        except (ValueError, argparse.ArgumentTypeError):
            status.set("请填写有效的私有 IPv4、端口、配对设备 ID 和令牌。")
            return
        wipe_table()
        set_connected(False)
        connect_button.state(["disabled"])
        disconnect_button.state(["!disabled"])
        status.set("正在连接已选的配对地址……")

    def request() -> None:
        nonlocal current_revision
        if connected and not closing:
            chosen = next(key for key, label in PAGES.items() if label == page.get())
            wipe_table()
            current_revision = bridge.request(chosen)
            status.set("正在读取所选页面……")

    def disconnect() -> None:
        nonlocal current_revision
        if not closing:
            wipe_table()
            set_connected(False)
            connect_button.state(["disabled"])
            current_revision = bridge.disconnect()
            status.set("正在关闭连接……")

    def save_evidence() -> None:
        if evidence is None or closing:
            return
        evidence_before_dialog = evidence
        revision_before_dialog = current_revision
        destination = filedialog.asksaveasfilename(
            parent=root, title="导出脱敏 JSON", initialfile="gpro-read-evidence.json",
            defaultextension=".json", filetypes=(("JSON", "*.json"),),
        )
        if not destination:
            return
        if evidence is not evidence_before_dialog or current_revision != revision_before_dialog:
            status.set("页面已变化；请在重新读数后再导出。")
            return
        try:
            with Path(destination).open("x", encoding="utf-8", newline="\n") as handle:
                handle.write(evidence_before_dialog.to_json())
        except FileExistsError:
            status.set("文件已存在，未覆盖。请选择新的文件名。")
        except OSError:
            status.set("未能保存脱敏 JSON。")
        else:
            status.set("已保存脱敏读数，不包含配对信息或地址。")

    connect_button = ttk.Button(target_input, text="连接（只读）", command=open_pairing)
    connect_button.grid(column=2, row=1, padx=5)
    disconnect_button = ttk.Button(target_input, text="断开", command=disconnect, state="disabled")
    disconnect_button.grid(column=2, row=2, padx=5)
    selector = ttk.Combobox(controls, state="disabled", textvariable=page, values=tuple(PAGES.values()))
    selector.pack(side="left")
    selector.bind("<<ComboboxSelected>>", lambda _event: request())
    refresh = ttk.Button(controls, text="刷新当前页面", command=request, state="disabled")
    refresh.pack(side="left", padx=8)
    export = ttk.Button(controls, text="导出脱敏读数", state="disabled", command=save_evidence)
    export.pack(side="left", padx=5)

    def poll() -> None:
        nonlocal smoke_stage, smoke_error, smoke_index, evidence
        if closing:
            if bridge.stopped:
                root.destroy()
                return
        else:
            for reply in bridge.poll():
                description, ready, values, unavailable = reply_view(reply)
                set_connected(ready)
                status.set(description)
                wipe_table()
                for name, value in values.items():
                    label, formatted = display_observation(name, value)
                    table.insert("", "end", text=label, values=(formatted,))
                for name in unavailable:
                    table.insert("", "end", text=name, values=("此次未取得读数",))
                if (ready and reply.action == "page" and current_revision == (reply.generation, reply.revision)
                        and reply.state is not None and reply.state.error is None):
                    candidate = from_reply(
                        reply, Scope(reply.state.selected), observed_at=datetime.now(timezone.utc),
                        current_revision=current_revision,
                    )
                    if any(field.observed is not None for field in candidate.fields):
                        evidence = candidate
                        export.state(["!disabled"])
                connect_button.state(["disabled"] if ready else ["!disabled"])
                can_close = ready or reply.error == "disconnect_failed" or (
                    reply.state is not None and reply.state.error == "disconnect_failed")
                disconnect_button.state(["!disabled"] if can_close else ["disabled"])
                if ready and reply.action == "connect":
                    page.set(PAGES["overview"])
                    request()
                if fixture_smoke:
                    if reply.error or (reply.state and reply.state.error):
                        smoke_error = "synthetic workflow returned an error"
                        shutdown()
                    elif reply.action == "page" and smoke_stage == "connect":
                        checks = (
                            values.get("is_desktop_source") is True, values.get("brightness") == 46,
                            values.get("volume") == 42 and values.get("muted") is False,
                            values.get("is_desktop_source") is True and values.get("signal_is_hdr") is False,
                            values.get("light_mode") == 2,
                        )
                        shown = {} if reply.state is None else reply.state.page.values
                        if (not checks[smoke_index] or not shown or evidence is None
                                or reply.state.selected != smoke_pages[smoke_index]):
                            smoke_error = "synthetic scoped page did not reach the form"
                            shutdown()
                        else:
                            smoke_index += 1
                            if smoke_index < len(smoke_pages):
                                page.set(PAGES[smoke_pages[smoke_index]])
                                request()
                            else:
                                smoke_stage = "disconnect"
                                disconnect()
                    elif reply.action == "disconnect" and smoke_stage == "disconnect":
                        smoke_stage = "done"
                        shutdown()
        root.after(30, poll)

    def shutdown() -> None:
        nonlocal closing
        if closing:
            return
        closing = True
        token.set("")
        address.set("")
        identity.set("")
        connect_button.state(["disabled"])
        disconnect_button.state(["disabled"])
        set_connected(False)
        wipe_table()
        status.set("正在关闭只读会话……")
        bridge.close()

    root.protocol("WM_DELETE_WINDOW", shutdown)
    root.after(0, poll)
    if fixture_smoke:
        address.set(_FIXTURE_ADDRESS)
        port.set(str(_FIXTURE_PORT))
        identity.set(_FIXTURE_CREDENTIALS.device_id)
        token.set(_FIXTURE_CREDENTIALS.token)
        root.after(0, open_pairing)

        def fixture_deadline() -> None:
            nonlocal smoke_error
            if smoke_stage != "done":
                smoke_error = "synthetic workflow timed out"
                shutdown()

        root.after(5000, fixture_deadline)
    elif smoke:
        root.after(0, shutdown)
    root.mainloop()
    if fixture_smoke:
        if smoke_error or smoke_stage != "done" or not bridge.stopped:
            raise RuntimeError(smoke_error or "synthetic workflow did not finish")
        print("Tk live-read form fixture passed: pair, all five scoped pages, disconnect (no network)")
    if smoke:
        if not bridge.stopped:
            raise RuntimeError("offline live-read form did not close the idle worker")
        print("Tk live-read form smoke passed (idle; no connection attempted)")


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--smoke", action="store_true", help="open hidden and close with no connection")
    mode.add_argument("--smoke-fixture", action="store_true", help="run hidden with a strictly in-memory Agent")
    args = parser.parse_args(argv)
    run_tk(smoke=args.smoke, fixture_smoke=args.smoke_fixture)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
