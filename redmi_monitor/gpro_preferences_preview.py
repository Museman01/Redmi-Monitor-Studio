"""Fixture-only app preferences panel for the existing offline Tk preview.

Mount build_preferences_panel(parent, fixture), and keep one FixturePreferences
per window until close(). No actual theme, OS login item, display, or configuration
outside the fixture directory is read or changed.
"""
from __future__ import annotations

from dataclasses import dataclass, replace
from pathlib import Path
from tempfile import TemporaryDirectory

from .gpro_preferences import (
    APPEARANCE_OPTIONS, CLOSE_OPTIONS, AppPreferences, Appearance, CloseBehavior,
    LoginObservation, LoginState, PreferenceStore, reconcile_login, request_login,
)

SIMULATION_LABEL = "仅模拟：不会改动系统主题、登录项或显示器"
LOGIN_FIXTURES = (
    ("注册成功", LoginObservation(LoginState.ENABLED)),
    ("待用户批准", LoginObservation(LoginState.NEEDS_APPROVAL)),
    ("注册失败", LoginObservation(LoginState.FAILED, "模拟注册失败")),
)
_LOGIN = dict(LOGIN_FIXTURES)
_APPEARANCE = {label: option for option, label in APPEARANCE_OPTIONS}
_CLOSE = {label: option for option, label in CLOSE_OPTIONS}


@dataclass(frozen=True)
class PreferencePresentation:
    preferences: AppPreferences
    observed_login: LoginObservation
    message: str
    ok: bool = True
    shows_manual_approval: bool = False
    login_intent: str = "none"

    @property
    def appearance_label(self) -> str:
        return dict(APPEARANCE_OPTIONS)[self.preferences.appearance]

    @property
    def close_label(self) -> str:
        return dict(CLOSE_OPTIONS)[self.preferences.close_behavior]

    @property
    def desired_login_label(self) -> str:
        desired = self.preferences.autostart_desired
        return "未设置" if desired is None else ("希望开启" if desired else "希望关闭")


class FixturePreferences:
    """One disposable preference store per UI lifetime; caller supplies no path."""
    def __init__(self) -> None:
        self._scratch = TemporaryDirectory(prefix="gpro-app-prefs-fixture-")
        self._path = Path(self._scratch.name, "preferences.json")
        self._store = PreferenceStore(self._path)
        self._observed = LoginObservation()
        self._closed = False

    def __enter__(self) -> FixturePreferences:
        self._ensure_open()
        return self

    def __exit__(self, *unused) -> None:
        self.close()

    def close(self) -> None:
        self._scratch.cleanup()
        self._closed = True

    def _ensure_open(self) -> None:
        if self._closed:
            raise RuntimeError("temporary app preferences are closed")

    def snapshot(self, message: str = SIMULATION_LABEL, *, ok: bool = True,
                 shows_manual_approval: bool = False, login_intent: str = "none") -> PreferencePresentation:
        self._ensure_open()
        return PreferencePresentation(self._store.preferences, self._observed, message, ok,
                                      shows_manual_approval, login_intent)

    def _save(self, proposed: AppPreferences, success: str) -> PreferencePresentation:
        try:
            self._store.save(proposed)
        except (OSError, ValueError) as error:
            return self.snapshot(str(error), ok=False)
        return self.snapshot(success)

    def set_appearance(self, appearance: Appearance) -> PreferencePresentation:
        self._ensure_open()
        return self._save(replace(self._store.preferences, appearance=appearance), "已保存模拟主题偏好")

    def set_close_behavior(self, behavior: CloseBehavior) -> PreferencePresentation:
        self._ensure_open()
        return self._save(replace(self._store.preferences, close_behavior=behavior), "已保存模拟关闭行为")

    def set_restore(self, enabled: bool) -> PreferencePresentation:
        self._ensure_open()
        return self._save(replace(self._store.preferences, restore_on_connect=enabled), "已保存模拟连接恢复偏好")

    def set_login(self, enabled: bool, *, fixture_result: str = "注册成功") -> PreferencePresentation:
        self._ensure_open()
        if type(enabled) is not bool or (enabled and fixture_result not in _LOGIN):
            return self.snapshot("无效的模拟登录选项", ok=False)
        decision = request_login(self._store.preferences, enabled=enabled)
        written = self._save(decision.preferences, "")
        if not written.ok:
            return written
        self._observed = _LOGIN[fixture_result] if enabled else LoginObservation()
        approval = decision.show_approval_prompt(self._observed)
        return self.snapshot(
            "需要用户批准（模拟，不打开系统设置）" if approval else f"模拟登录项：{self._observed.label}",
            ok=self._observed.state is not LoginState.FAILED,
            shows_manual_approval=approval,
            login_intent=decision.action,
        )

    def simulate_launch(self, *, fixture_result: str = "注册成功",
                        observed: LoginObservation | None = None) -> PreferencePresentation:
        """Run silent simulated reconciliation; observed state is optional injected evidence."""
        self._ensure_open()
        if fixture_result not in _LOGIN:
            return self.snapshot("无效的模拟登录结果", ok=False)
        current = observed if observed is not None else self._observed
        decision = reconcile_login(self._store.preferences, current)
        if decision.preferences != self._store.preferences:
            written = self._save(decision.preferences, "")
            if not written.ok:
                return written
        self._observed = _LOGIN[fixture_result] if decision.action == "register" else current
        return self.snapshot(f"模拟启动对账：{self._observed.label}",
                             ok=self._observed.state is not LoginState.FAILED,
                             login_intent=decision.action)

    def reload(self) -> PreferencePresentation:
        self._ensure_open()
        self._store = PreferenceStore(self._path)
        if error := self._store.load_error:
            return self.snapshot(error, ok=False)
        return self.snapshot("已从临时文件重新读取偏好")


def build_preferences_panel(parent, fixture: FixturePreferences):
    """Return an unmounted ttk.Frame. The preview owns navigation and teardown."""
    import tkinter as tk
    from tkinter import ttk

    frame = ttk.Frame(parent)
    frame.columnconfigure(1, weight=1)
    title = ttk.Label(frame, text="外观与启动", font=("TkDefaultFont", 12, "bold"))
    title.grid(row=0, column=0, columnspan=2, sticky="w")
    ttk.Label(frame, text=SIMULATION_LABEL, wraplength=490).grid(row=1, column=0, columnspan=2, sticky="w", pady=3)
    model = fixture.snapshot()
    theme = tk.StringVar(master=frame, value=model.appearance_label)
    close = tk.StringVar(master=frame, value=model.close_label)
    restore = tk.BooleanVar(master=frame, value=model.preferences.restore_on_connect)
    enabled = tk.BooleanVar(master=frame, value=model.observed_login.toggle_on)
    desired_label = tk.StringVar(master=frame)
    status_label = tk.StringVar(master=frame)
    output = tk.StringVar(master=frame)
    fake_result = tk.StringVar(master=frame, value=LOGIN_FIXTURES[0][0])

    def update(presentation):
        theme.set(presentation.appearance_label)
        close.set(presentation.close_label)
        restore.set(presentation.preferences.restore_on_connect)
        enabled.set(presentation.observed_login.toggle_on)
        desired_label.set(f"已保存意图：{presentation.desired_login_label}")
        status_label.set(f"模拟系统状态：{presentation.observed_login.label}")
        output.set(presentation.message)

    for row, text, var, choices, call in (
        (2, "应用主题", theme, _APPEARANCE, fixture.set_appearance),
        (3, "关闭主窗口时", close, _CLOSE, fixture.set_close_behavior),
    ):
        ttk.Label(frame, text=text).grid(row=row, column=0, sticky="w", pady=3)
        combo = ttk.Combobox(frame, state="readonly", textvariable=var, values=tuple(choices), width=17)
        combo.grid(row=row, column=1, sticky="w", padx=8)
        combo.bind("<<ComboboxSelected>>",
                   lambda _, var=var, choices=choices, call=call: update(call(choices[var.get()])))
    ttk.Checkbutton(frame, text="连接时恢复上次亮度与音量", variable=restore,
                    command=lambda: update(fixture.set_restore(restore.get()))).grid(
                        row=4, column=0, columnspan=2, sticky="w", pady=3)
    ttk.Checkbutton(frame, text="登录时自动启动", variable=enabled,
                    command=lambda: update(fixture.set_login(enabled.get(), fixture_result=fake_result.get()))).grid(
                        row=5, column=0, columnspan=2, sticky="w", pady=(6, 2))
    ttk.Label(frame, textvariable=desired_label).grid(row=6, column=0, columnspan=2, sticky="w")
    ttk.Label(frame, textvariable=status_label).grid(row=7, column=0, columnspan=2, sticky="w")
    ttk.Label(frame, text="模拟注册结果").grid(row=8, column=0, sticky="w", pady=3)
    ttk.Combobox(frame, textvariable=fake_result, state="readonly", values=tuple(_LOGIN), width=17).grid(
        row=8, column=1, sticky="w", padx=8)
    toolbar = ttk.Frame(frame)
    toolbar.grid(row=9, column=0, columnspan=2, sticky="w", pady=3)
    ttk.Button(toolbar, text="模拟关闭登录项", command=lambda: update(fixture.set_login(False))).pack(side="left")
    ttk.Button(toolbar, text="模拟启动对账",
               command=lambda: update(fixture.simulate_launch(fixture_result=fake_result.get()))).pack(side="left", padx=3)
    ttk.Button(toolbar, text="重新读取临时文件", command=lambda: update(fixture.reload())).pack(side="left")
    ttk.Label(frame, textvariable=output, wraplength=490).grid(row=10, column=0, columnspan=2, sticky="w", pady=4)
    update(model)
    return frame
