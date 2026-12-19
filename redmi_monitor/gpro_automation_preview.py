"""Automation page component for the offline Tk preview.

FixtureAutomation owns exactly one temporary ProfileStore. The optional Tk
component only calls this adapter; it never touches a real store or device.
Keep one adapter per preview window across navigation and close it in teardown.
"""
from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path
from tempfile import TemporaryDirectory

from .gpro_automation_view import AutomationPreferences, AutomationPreferencesModel, ProfileError
from .gpro_profile_store import ProfileStore

SIMULATION_LABEL = "仅模拟：预设与定时任务保存在临时文件，不会运行或修改显示器"
_FIXTURE = dict(pictureMode=0, lightSensor=False, brightness=13, contrast=51,
                saturation=52, hue=53, sharpness=54, colorTemp=1, localDimming=1,
                dynamicDefinition=2, responseTime=3, colorSpace=2)


@dataclass(frozen=True)
class AutomationAction:
    ok: bool
    message: str
    snapshot: AutomationPreferences


class FixtureAutomation:
    """Small stable CRUD/presentation adapter; accepts no filesystem path."""
    def __init__(self) -> None:
        self._scratch = TemporaryDirectory(prefix="gpro-automation-fixture-")
        self._path = Path(self._scratch.name, "profiles.json")
        self._model = AutomationPreferencesModel(ProfileStore(self._path))
        self._serial = 0
        self._closed = False
        try:
            day = self.add_profile("电影样例")
            night = self.add_profile("夜间样例")
            if not (day.ok and night.ok):
                raise RuntimeError("fixture profile seed failed")
            first = self.save_rule(None, "p1", "20:00", "23:00")
            second = self.save_rule(None, "p2", "22:30", "00:30")
            if not (first.ok and second.ok):
                raise RuntimeError("fixture rule seed failed")
        except BaseException:
            self.close()
            raise

    def __enter__(self) -> FixtureAutomation:
        self._ensure_open()
        return self

    def __exit__(self, *unused: object) -> None:
        self.close()

    def close(self) -> None:
        self._scratch.cleanup()
        self._closed = True

    def _ensure_open(self) -> None:
        if self._closed:
            raise RuntimeError("temporary automation fixture is closed")

    def _next(self) -> int:
        self._serial += 1
        return self._serial

    def snapshot(self, *, chronological: bool = True) -> AutomationPreferences:
        self._ensure_open()
        return self._model.view(chronological=chronological)

    def _run(self, success_message, operation) -> AutomationAction:
        self._ensure_open()
        try:
            altered = operation()
        except (OSError, ValueError) as error:
            return AutomationAction(False, str(error), self.snapshot())
        if altered is False:
            return AutomationAction(False, "没有可更新的项目", self.snapshot())
        return AutomationAction(True, success_message, self.snapshot())

    def add_profile(self, name: str) -> AutomationAction:
        def operation() -> None:
            serial = self._next()
            self._model.add_profile(f"p{serial}", name, _FIXTURE, updated_at=serial)
        return self._run("已新增模拟预设", operation)

    def rename_profile(self, id: str, name: str) -> AutomationAction:
        return self._run("已重命名模拟预设",
                         lambda: self._model.rename_profile(id, name, updated_at=self._next()))

    def remove_profile(self, id: str) -> AutomationAction:
        return self._run("已删除模拟预设和相关任务", lambda: self._model.remove_profile(id))

    def save_rule(self, id: str | None, profile_id: str, start: str, end: str,
                  *, enabled: bool = True) -> AutomationAction:
        return self._run("已保存模拟任务", lambda: self._model.save_rule(
            f"r{self._next()}" if id is None else id, profile_id, start, end, enabled=enabled))

    def enable_rule(self, id: str, enabled: bool) -> AutomationAction:
        return self._run("已启用模拟任务" if enabled else "已停用模拟任务",
                         lambda: self._model.enable_rule(id, enabled))

    def move_rule(self, id: str, offset: int) -> AutomationAction:
        return self._run("已调整模拟任务优先级", lambda: self._model.move_rule(id, offset))

    def remove_rule(self, id: str) -> AutomationAction:
        return self._run("已删除模拟任务", lambda: self._model.remove_rule(id))

    def reload(self) -> AutomationAction:
        self._ensure_open()
        self._model = AutomationPreferencesModel(ProfileStore(self._path))
        return self._run("已从同一临时文件重新读取", lambda: self._model.view().load_error is None)


def build_automation_panel(parent, fixture: FixtureAutomation):
    """Return a ttk.Frame for the Tk owner to grid/pack. No root or mainloop here."""
    import tkinter as tk
    from tkinter import ttk

    frame = ttk.Frame(parent)
    frame.columnconfigure(0, weight=1)
    frame.rowconfigure(3, weight=1)
    frame.rowconfigure(6, weight=1)
    message = tk.StringVar(master=frame, value=SIMULATION_LABEL)
    ttk.Label(frame, text=SIMULATION_LABEL, wraplength=450).grid(row=0, column=0, sticky="w")
    ttk.Label(frame, textvariable=message, wraplength=450).grid(row=1, column=0, sticky="w")
    profiles = ttk.Treeview(frame, columns=("name",), show="headings", height=4, selectmode="browse")
    profiles.heading("name", text="预设")
    profiles.grid(row=3, column=0, sticky="nsew")
    profile_toolbar = ttk.Frame(frame)
    profile_toolbar.grid(row=2, column=0, sticky="ew")
    profile_name = ttk.Entry(profile_toolbar, width=16)
    profile_name.pack(side="left", padx=(0, 3))
    rules = ttk.Treeview(frame, columns=("time", "profile", "status", "priority", "overlap"),
                         show="headings", height=5, selectmode="browse")
    for id, heading, width in (("time", "时段", 130), ("profile", "预设", 90), ("status", "状态", 50),
                               ("priority", "优先级", 55), ("overlap", "重叠任务", 90)):
        rules.heading(id, text=heading)
        rules.column(id, width=width, minwidth=45)
    rules.grid(row=6, column=0, sticky="nsew")
    time_toolbar = ttk.Frame(frame)
    time_toolbar.grid(row=4, column=0, sticky="ew", pady=(5, 0))
    selection_box = ttk.Combobox(time_toolbar, state="readonly", width=12)
    selection_box.pack(side="left", padx=(0, 3))
    start = ttk.Entry(time_toolbar, width=6)
    end = ttk.Entry(time_toolbar, width=6)
    for item, placeholder in ((start, "18:00"), (end, "20:00")):
        item.insert(0, placeholder)
        item.pack(side="left", padx=2)
    buttons = ttk.Frame(frame)
    buttons.grid(row=5, column=0, sticky="ew", pady=(0, 4))

    current = fixture.snapshot()

    def selected(tree):
        return next(iter(tree.selection()), None)

    def select_profile(id):
        for index, profile in enumerate(current.profiles):
            if profile.id == id:
                selection_box.current(index)
                break

    def update(snapshot):
        nonlocal current
        old_profile, old_rule = selected(profiles), selected(rules)
        previous_target_idx = selection_box.current()
        previous_target_id = (
            current.profiles[previous_target_idx].id
            if 0 <= previous_target_idx < len(current.profiles) else None
        )
        current = snapshot
        for tree in (profiles, rules):
            items = tree.get_children()
            if items:
                tree.delete(*items)
        for profile in current.profiles:
            profiles.insert("", "end", iid=profile.id, values=(profile.name,))
        selection_box.configure(values=tuple(profile.name for profile in current.profiles))
        selection_box.set("")
        if current.profiles:
            selection_box.current(0)
            select_profile(previous_target_id)
        by_id = {r.id: r for r in current.rules}
        for row in current.rules:
            overlap = ", ".join(by_id[other].profile_name or other for other in row.overlaps)
            window = f"{row.start}–{row.end}" + (" 次日" if row.overnight else "")
            rules.insert("", "end", iid=row.id,
                         values=(window, row.profile_name or "预设已删除", "启用" if row.enabled else "停用",
                                 row.priority, overlap))
        if old_profile is not None and profiles.exists(old_profile):
            profiles.selection_set(old_profile)
        if old_rule is not None and rules.exists(old_rule):
            rules.selection_set(old_rule)

    def invoke(action):
        result = action()
        update(result.snapshot)
        message.set(result.message)

    def need(tree, action):
        id = selected(tree)
        if id is None:
            message.set("请先选择一行")
        else:
            invoke(lambda: action(id))

    def edit_rule(new):
        index = selection_box.current()
        id = None if new else selected(rules)
        if not new and id is None:
            message.set("请先选择一个任务")
            return
        if not 0 <= index < len(current.profiles):
            message.set("请先选择一个预设")
            return
        enabled = next((row.enabled for row in current.rules if row.id == id), True)
        invoke(lambda: fixture.save_rule(id, current.profiles[index].id, start.get(), end.get(), enabled=enabled))

    def on_rule_selection(_):
        id = selected(rules)
        for row in current.rules:
            if row.id == id:
                select_profile(row.profile_id)
                for entry, text in ((start, row.start), (end, row.end)):
                    entry.delete(0, "end")
                    entry.insert(0, text)
                break

    def on_profile_selection(_):
        id = selected(profiles)
        for profile in current.profiles:
            if profile.id == id:
                profile_name.delete(0, "end")
                profile_name.insert(0, profile.name)
                break

    profiles.bind("<<TreeviewSelect>>", on_profile_selection)
    rules.bind("<<TreeviewSelect>>", on_rule_selection)
    for caption, action in (
        ("新增预设", lambda: invoke(lambda: fixture.add_profile(profile_name.get()))),
        ("重命名", lambda: need(profiles, lambda id: fixture.rename_profile(id, profile_name.get()))),
        ("删除预设", lambda: need(profiles, fixture.remove_profile)),
    ):
        ttk.Button(profile_toolbar, text=caption, command=action).pack(side="left", padx=2)
    for caption, action in (
        ("新增任务", lambda: edit_rule(True)), ("保存任务", lambda: edit_rule(False)),
        ("启用", lambda: need(rules, lambda id: fixture.enable_rule(id, True))),
        ("停用", lambda: need(rules, lambda id: fixture.enable_rule(id, False))),
        ("降优先级", lambda: need(rules, lambda id: fixture.move_rule(id, -1))),
        ("升优先级", lambda: need(rules, lambda id: fixture.move_rule(id, 1))),
        ("删除任务", lambda: need(rules, fixture.remove_rule)),
        ("重新读取", lambda: invoke(fixture.reload)),
    ):
        ttk.Button(buttons, text=caption, command=action).pack(side="left", padx=1)
    update(current)
    return frame
