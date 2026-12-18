"""Inspect an explicitly selected local profile library without device access."""
from __future__ import annotations

import argparse
from dataclasses import asdict
import json
import sys
from typing import Sequence

from .gpro_automation_view import AutomationPreferences, AutomationPreferencesModel
from .gpro_local_path import local_path
from .gpro_profile_store import ProfileStore


def inspect_local(path) -> AutomationPreferences:
    store = ProfileStore(path, readonly_existing=True)
    if store.load_error is not None:
        raise ValueError("local profile file is invalid")
    config = store.config
    for key in ("profiles", "rules"):
        if len(config[key]) > 250 or len({row["id"] for row in config[key]}) != len(config[key]):
            raise ValueError("local view requires at most 250 distinct profiles and rules")
    # The view renders names and identifiers repeatedly in the overlap list.
    identities = [row["id"] for key in ("profiles", "rules") for row in config[key]]
    labels = [row["name"] for row in config["profiles"]]
    if any(len(value) > 128 for value in (*identities, *labels)):
        raise ValueError("local view labels are too long")
    return AutomationPreferencesModel(store).view(chronological=True)


def _display(path, snapshot: AutomationPreferences) -> None:
    import tkinter as tk
    from tkinter import ttk

    root = tk.Tk()
    root.title("Redmi Monitor Studio · 本地预设与任务")
    root.minsize(670, 425)
    frame = ttk.Frame(root, padding=12)
    frame.pack(fill="both", expand=True)
    ttk.Label(frame, text="只查看选定的文件：不会运行任务或连接显示器").pack(anchor="w")
    status = tk.StringVar(master=root, value="")
    ttk.Label(frame, textvariable=status).pack(anchor="w")
    tabs = ttk.Notebook(frame)
    tabs.pack(fill="both", expand=True, pady=(8, 0))

    def make_tree(label, headings):
        container = ttk.Frame(tabs)
        tabs.add(container, text=label)
        cols = tuple(str(i) for i in range(len(headings)))
        tree = ttk.Treeview(container, columns=cols, show="headings")
        for col, heading in zip(cols, headings):
            tree.heading(col, text=heading)
            tree.column(col, width=100, minwidth=65)
        scroll = ttk.Scrollbar(container, orient="vertical", command=tree.yview)
        tree.configure(yscrollcommand=scroll.set)
        scroll.pack(side="right", fill="y")
        horizontal = ttk.Scrollbar(container, orient="horizontal", command=tree.xview)
        tree.configure(xscrollcommand=horizontal.set)
        horizontal.pack(side="bottom", fill="x")
        tree.pack(side="left", fill="both", expand=True)
        return tree

    profiles = make_tree("预设", ("名称", "ID"))
    rules = make_tree("任务", ("ID", "时段", "预设", "预设 ID", "状态", "优先级", "重叠任务 ID"))

    def clear():
        for tree in (profiles, rules):
            items = tree.get_children()
            if items:
                tree.delete(*items)

    def render(data):
        clear()
        for row in data.profiles:
            profiles.insert("", "end", values=(row.name, row.id))
        for row in data.rules:
            time = f"{row.start} – {row.end}" + (" 次日" if row.overnight else "")
            rules.insert("", "end", values=(row.id, time, row.profile_name or "未知预设", row.profile_id,
                        "启用" if row.enabled else "停用", row.priority, ", ".join(row.overlaps)))
        status.set(f"已读取 {len(data.profiles)} 个预设、{len(data.rules)} 条任务。数值越大，任务优先级越高。")

    def reload():
        try:
            data = inspect_local(path)
        except (OSError, ValueError, RecursionError):
            clear()
            status.set("文件已不可读或不支持，旧内容已清除。")
            return
        render(data)

    ttk.Button(frame, text="重新读取", command=reload).pack(anchor="e", pady=(8, 0))
    render(snapshot)
    root.mainloop()


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--file", type=local_path, required=True)
    parser.add_argument("--headless", action="store_true", help="print the same local view as JSON, without Tk")
    args = parser.parse_args(argv)
    try:
        snapshot = inspect_local(args.file)
    except (OSError, ValueError, RecursionError):
        print("Could not read the selected local profile library. No changes made.", file=sys.stderr)
        return 2
    if args.headless:
        print(json.dumps({"local_only": True, **asdict(snapshot)}, ensure_ascii=True))
        return 0
    try:
        _display(args.file, snapshot)
    except ImportError:
        print("Tk is not available; use --headless.", file=sys.stderr)
        return 2
    except Exception as exc:
        if exc.__class__.__name__ != "TclError":
            raise
        print("Tk could not open; use --headless.", file=sys.stderr)
        return 2
    return 0
