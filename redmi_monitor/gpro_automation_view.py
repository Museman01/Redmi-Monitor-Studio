"""Local profile and schedule preference editor; never runs device automation.

Upstream reference: GProCopilot v1.0.6, 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d,
Core/Coordinators/ProfileCoordinator.swift, Domain/Profiles/ProfileScheduleWindow.swift,
Features/Automation/{AutomationView,PresetList,ScheduledTaskList}.swift.
Copyright (c) 2026 silenceLee, MIT. Chronological ordering and overlap summaries
are informational preview helpers, not a change to upstream stored priority.
"""
from __future__ import annotations

from dataclasses import dataclass
from typing import Mapping

from .gpro_profile_store import ProfileStore, ProfileStoreError
from .gpro_profiles import ScheduleRule, ScheduleWindow, active_rule, format_minute

ProfileError = ProfileStoreError


@dataclass(frozen=True)
class ProfileRow:
    id: str
    name: str
    updated_at: int | float


@dataclass(frozen=True)
class RuleRow:
    id: str
    profile_id: str
    profile_name: str | None
    start: str
    end: str
    overnight: bool
    enabled: bool
    priority: int
    overlaps: tuple[str, ...]


@dataclass(frozen=True)
class AutomationPreferences:
    profiles: tuple[ProfileRow, ...]
    rules: tuple[RuleRow, ...]
    load_error: str | None


def _parts(window: ScheduleWindow) -> tuple[tuple[int, int], ...]:
    if window.is_overnight:
        return ((window.start_minute, 1440), (0, window.end_minute))
    return ((window.start_minute, window.end_minute),)


def overlaps(a: ScheduleWindow, b: ScheduleWindow) -> bool:
    return a.is_valid and b.is_valid and any(
        max(a_start, b_start) < min(a_end, b_end)
        for a_start, a_end in _parts(a) for b_start, b_end in _parts(b)
    )


def _rule(data: dict) -> ScheduleRule:
    win = data["window"]
    return ScheduleRule(data["id"], data["profileID"],
                        ScheduleWindow(win["startMinute"], win["endMinute"]), data["enabled"])


def _rules(config: dict) -> tuple[ScheduleRule, ...]:
    return tuple(_rule(raw) for raw in config["rules"])


def _check_name(name: str, config: dict, *, id: str | None = None) -> str:
    if not isinstance(name, str) or not name.strip():
        raise ProfileError("方案名称不能为空")
    trimmed = name.strip()
    if any(row["id"] != id and row["name"].casefold() == trimmed.casefold()
           for row in config["profiles"]):
        raise ProfileError(f"已存在同名方案「{trimmed}」")
    return trimmed


class AutomationPreferencesModel:
    """Caller supplies a local ProfileStore and all IDs/timestamps.

    Saving a rule or profile only changes that store. There is no scheduler,
    real preset capture, or authorized profile execution in this editor.
    """
    def __init__(self, store: ProfileStore) -> None:
        self.store = store

    def _edit(self) -> dict:
        if self.store.load_error is not None:
            raise ProfileError("profile file could not be loaded; original bytes retained")
        return self.store.config

    def view(self, *, chronological: bool = False) -> AutomationPreferences:
        config = self.store.config
        profiles = tuple(ProfileRow(item["id"], item["name"], item["updatedAt"])
                         for item in config["profiles"])
        names = {item.id: item.name for item in profiles}
        rules = _rules(config)
        indexed = list(enumerate(rules, 1))
        if chronological:
            indexed.sort(key=lambda entry: (entry[1].window.start_minute,
                                             entry[1].window.end_minute, entry[0]))
        rows = tuple(RuleRow(
            rule.id, rule.profile_id, names.get(rule.profile_id),
            format_minute(rule.window.start_minute), format_minute(rule.window.end_minute),
            rule.window.is_overnight, rule.enabled, priority,
            tuple(other.id for other in rules if rule.enabled and other.enabled and other.id != rule.id
                  and overlaps(rule.window, other.window)),
        ) for priority, rule in indexed)
        return AutomationPreferences(profiles, rows, self.store.load_error)

    def winning_rule(self, minute: int) -> ScheduleRule | None:
        # Uses saved precedence, never the display order.
        return active_rule(_rules(self.store.config), minute)

    def add_profile(self, id: str, name: str, settings: Mapping[str, object],
                    *, updated_at: int | float) -> None:
        """Import a supplied fixture or previously captured settings; no live capture."""
        config = self._edit()
        cleaned = _check_name(name, config)
        if any(row["id"] == id for row in config["profiles"]):
            raise ProfileError("duplicate profile id")
        config["profiles"].append({"id": id, "name": cleaned, "settings": dict(settings),
                                   "updatedAt": updated_at})
        self.store.save(config)

    def rename_profile(self, id: str, name: str, *, updated_at: int | float) -> bool:
        config = self._edit()
        trimmed = _check_name(name, config, id=id)
        for row in config["profiles"]:
            if row["id"] == id:
                row.update(name=trimmed, updatedAt=updated_at)
                self.store.save(config)
                return True
        return False

    def remove_profile(self, id: str) -> bool:
        config = self._edit()
        count = sum(row["id"] == id for row in config["profiles"])
        if not count:
            return False
        if count != 1:
            raise ProfileError("profile ID must match exactly one saved profile")
        config["profiles"] = [row for row in config["profiles"] if row["id"] != id]
        config["rules"] = [rule for rule in config["rules"] if rule["profileID"] != id]
        if config.get("activeProfileID") == id:
            config.pop("activeProfileID", None)
            config.pop("activeDeviceIdentity", None)
            config["applicationIncomplete"] = False
        if session := config.get("session"):
            if session.get("appliedTargetID") == id:
                config.pop("session", None)
            elif session.get("previousProfileID") == id:
                session.pop("previousProfileID", None)
        self.store.save(config)
        return True

    def save_rule(self, id: str, profile_id: str, start: str, end: str, *, enabled: bool = True) -> None:
        config = self._edit()
        if not isinstance(start, str) or not isinstance(end, str):
            raise ProfileError("请填写有效且不同的开始、结束时间")
        window = ScheduleWindow.from_text(start, end)
        if window is None or not window.is_valid:
            raise ProfileError("请填写有效且不同的开始、结束时间")
        if not any(row["id"] == profile_id for row in config["profiles"]):
            raise ProfileError("预设已删除")
        replacement = {"id": id, "profileID": profile_id, "enabled": enabled,
                       "window": {"startMinute": window.start_minute, "endMinute": window.end_minute}}
        for at, existing in enumerate(config["rules"]):
            if existing["id"] == id:
                config["rules"][at] = replacement
                break
        else:
            config["rules"].append(replacement)
        self.store.save(config)

    def edit_rule(self, id: str, *, profile_id: str | None = None,
                  start: str | None = None, end: str | None = None) -> dict[str, object]:
        """Edit fields of one existing rule while preserving its saved order/state."""
        if profile_id is None and start is None and end is None:
            raise ProfileError("at least one edit is required")
        config = self._edit()
        matches = [(idx, row) for idx, row in enumerate(config["rules"], 1) if row["id"] == id]
        if len(matches) != 1:
            raise ProfileError("rule id must match exactly one saved rule")
        priority, row = matches[0]
        target = row["profileID"] if profile_id is None else profile_id
        if sum(item["id"] == target for item in config["profiles"]) != 1:
            raise ProfileError("target id must match exactly one saved profile")

        current = _rule(row).window
        window = ScheduleWindow.from_text(
            format_minute(current.start_minute) if start is None else start,
            format_minute(current.end_minute) if end is None else end,
        )
        if window is None or not window.is_valid:
            raise ProfileError("start and end must be valid and different times")

        changed = target != row["profileID"] or current != window
        if changed:
            row["profileID"] = target
            row["window"].update(startMinute=window.start_minute, endMinute=window.end_minute)
            self.store.save(config)
        return {"saved": True, "changed": changed, "priority": priority,
                "enabled": row["enabled"], "rule_id": id, "profile_id": target,
                "start": format_minute(window.start_minute), "end": format_minute(window.end_minute)}

    def enable_rule(self, id: str, enabled: bool) -> bool:
        config = self._edit()
        for row in config["rules"]:
            if row["id"] == id:
                row["enabled"] = enabled
                self.store.save(config)
                return True
        return False

    def move_rule(self, id: str, offset: int) -> bool:
        config = self._edit()
        if type(offset) is not int:
            raise ProfileError("rule offset must be integer")
        for at, row in enumerate(config["rules"]):
            if row["id"] == id and 0 <= at + offset < len(config["rules"]) and offset:
                config["rules"].insert(at + offset, config["rules"].pop(at))
                self.store.save(config)
                return True
        return False

    def remove_rule(self, id: str) -> bool:
        config = self._edit()
        if not any(row["id"] == id for row in config["rules"]):
            return False
        config["rules"] = [row for row in config["rules"] if row["id"] != id]
        self.store.save(config)
        return True
