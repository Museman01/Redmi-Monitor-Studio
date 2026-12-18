"""Portable app preference state; settings file is caller-selected and synthetic.

GProCopilot v1.0.6 @ 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d:
Features/Settings/SettingsView.swift, App/AppAppearance.swift,
App/AppLifecycleDelegate.swift, App/AppState.swift, Platform/LoginItemService.swift,
Infrastructure/Storage/AppPreferenceKey.swift. Copyright (c) 2026 silenceLee (MIT).

D16/17/22 scope: gpro_shell_policy handles window/lifecycle decisions;
gpro_view_state handles sidebar; gpro_log_policy handles logs; shortcut and
automation models own unrelated settings. Upstream uses Chinese interface text
and model-derived device names, not editable language/rename preferences.
This models theme, close preference, restore preference and desired/observed
login state. No OS apply/register/unregister, device restore, or settings launch.
"""
from __future__ import annotations

from dataclasses import dataclass, replace
from enum import Enum
import json
import os
from pathlib import Path
import tempfile
from typing import Mapping

APPEARANCE_KEY = "gpro.ui.appearance"
CLOSE_KEY = "gpro.ui.closeBehavior"
RESTORE_KEY = "gpro.monitor.restoreOnConnect"
LOGIN_DESIRED_KEY = "gpro.autostart.desired"
_MAX_BYTES = 64 * 1024


class Appearance(str, Enum):
    SYSTEM = "system"
    LIGHT = "light"
    DARK = "dark"


class CloseBehavior(str, Enum):
    HIDE = "closeWindow"
    QUIT = "quitApp"


APPEARANCE_OPTIONS = ((Appearance.SYSTEM, "跟随系统"), (Appearance.LIGHT, "浅色"),
                      (Appearance.DARK, "深色"))
CLOSE_OPTIONS = ((CloseBehavior.HIDE, "仅关闭窗口"), (CloseBehavior.QUIT, "退出应用"))


def _enum(enum_type, raw, fallback):
    try:
        return enum_type(raw)
    except ValueError:
        return fallback


@dataclass(frozen=True)
class AppPreferences:
    appearance: Appearance = Appearance.SYSTEM
    close_behavior: CloseBehavior = CloseBehavior.HIDE
    restore_on_connect: bool = True
    autostart_desired: bool | None = None

    @classmethod
    def from_values(cls, values: Mapping[str, object]) -> AppPreferences:
        restore = values.get(RESTORE_KEY)
        desired = values.get(LOGIN_DESIRED_KEY)
        return cls(_enum(Appearance, values.get(APPEARANCE_KEY), Appearance.SYSTEM),
                   _enum(CloseBehavior, values.get(CLOSE_KEY), CloseBehavior.HIDE),
                   restore if type(restore) is bool else True,
                   desired if type(desired) is bool else None)

    def as_values(self) -> dict[str, object]:
        if (not isinstance(self.appearance, Appearance)
                or not isinstance(self.close_behavior, CloseBehavior)
                or type(self.restore_on_connect) is not bool
                or self.autostart_desired is not None and type(self.autostart_desired) is not bool):
            raise PreferenceError("invalid app preference value")
        result: dict[str, object] = {
            APPEARANCE_KEY: self.appearance.value,
            CLOSE_KEY: self.close_behavior.value,
            RESTORE_KEY: self.restore_on_connect,
        }
        if self.autostart_desired is not None:
            result[LOGIN_DESIRED_KEY] = self.autostart_desired
        return result


class LoginState(str, Enum):
    ENABLED = "enabled"
    NOT_REGISTERED = "notRegistered"
    NEEDS_APPROVAL = "requiresApproval"
    NOT_FOUND = "notFound"
    FAILED = "failed"


@dataclass(frozen=True)
class LoginObservation:
    state: LoginState = LoginState.NOT_REGISTERED
    reason: str = ""

    @property
    def label(self) -> str:
        return {
            LoginState.ENABLED: "已开启",
            LoginState.NOT_REGISTERED: "未注册",
            LoginState.NEEDS_APPROVAL: "待用户批准",
            LoginState.NOT_FOUND: "未找到登录项",
            LoginState.FAILED: f"失败：{self.reason}",
        }[self.state]

    @property
    def toggle_on(self) -> bool:
        return self.state is LoginState.ENABLED


@dataclass(frozen=True)
class LoginDecision:
    preferences: AppPreferences
    action: str = "none"
    user_initiated: bool = False

    def show_approval_prompt(self, observed_result: LoginObservation) -> bool:
        return self.user_initiated and self.action == "register" and observed_result.state is LoginState.NEEDS_APPROVAL


def request_login(preferences: AppPreferences, *, enabled: bool) -> LoginDecision:
    """Persist desired state separately before a caller can act on this intent."""
    if type(enabled) is not bool:
        raise PreferenceError("login preference requires a Boolean")
    return LoginDecision(replace(preferences, autostart_desired=enabled),
                         "register" if enabled else "unregister", True)


def reconcile_login(preferences: AppPreferences, observed: LoginObservation) -> LoginDecision:
    """Start-up reconciliation is silent, unlike the explicit user toggle."""
    if preferences.autostart_desired is None and observed.state is LoginState.ENABLED:
        return LoginDecision(replace(preferences, autostart_desired=True))
    if preferences.autostart_desired is True and observed.state in (
            LoginState.NOT_FOUND, LoginState.NOT_REGISTERED):
        return LoginDecision(preferences, "register")
    return LoginDecision(preferences)


class PreferenceError(ValueError):
    pass


def _read(path: Path) -> bytes | None:
    try:
        with path.open("rb") as stream:
            data = stream.read(_MAX_BYTES + 1)
    except FileNotFoundError:
        return None
    if len(data) > _MAX_BYTES:
        raise PreferenceError("preference file too large")
    return data


def _parse(data: bytes | None) -> dict[str, object]:
    if data is None:
        return {}
    values = json.loads(data)
    if not isinstance(values, dict):
        raise PreferenceError("preference file requires an object")
    # Reject nonstandard NaN/Infinity rather than preserving them at the next save.
    json.dumps(values, allow_nan=False)
    return values


class PreferenceStore:
    """Local JSON with bounded reads, atomic replace and stale/corrupt-file protection.

    No default path, automatic reads of OS preferences, credentials or side effects
    beyond the explicitly supplied file and sibling temporary file during save.
    """
    def __init__(self, path: Path) -> None:
        self.path = path
        self.load_error: str | None = None
        self._original: bytes | None = None
        self._values: dict[str, object] = {}
        try:
            self._original = _read(path)
            self._values = _parse(self._original)
        except (OSError, ValueError) as error:
            self.load_error = str(error)

    @property
    def preferences(self) -> AppPreferences:
        return AppPreferences.from_values(self._values)

    def save(self, preferences: AppPreferences) -> None:
        if self.load_error is not None:
            raise PreferenceError("unreadable preferences; original retained")
        updated = {**self._values, **preferences.as_values()}
        if preferences.autostart_desired is None:
            updated.pop(LOGIN_DESIRED_KEY, None)
        encoded = (json.dumps(updated, ensure_ascii=False, allow_nan=False, sort_keys=True) + "\n").encode()
        if len(encoded) > _MAX_BYTES:
            raise PreferenceError("preference file too large")
        if _read(self.path) != self._original:
            raise PreferenceError("preferences changed since load")
        fd, raw = tempfile.mkstemp(prefix=".gpro-prefs-", dir=self.path.parent)
        temp = Path(raw)
        try:
            with os.fdopen(fd, "wb") as stream:
                stream.write(encoded)
                stream.flush()
                os.fsync(stream.fileno())
            os.replace(temp, self.path)
        finally:
            temp.unlink(missing_ok=True)
        self._original, self._values = encoded, updated
