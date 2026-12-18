"""GProCopilot v1.0.6 shell policies; no UI, persistence, or OS calls.

Source commit 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d:
AppLaunchMode.swift cb21d0485f4aae7b7da7917499d2e12c3e61b556;
AppLifecycleDelegate.swift a746497f15ce7b24ea7b1f596593de3fa1ef9815;
MainWindowController.swift 1c0a2006cd16ff4c94c4fe270ce413be2455300e;
MainWindowFrame.swift c301b23fc13bd3b8c8ca9b51c49839e8f2ffa2f2;
AppMenuBarPanel.swift 21dd0cedeeb0ca630e14532b79348453240056f6.
MIT, copyright (c) 2026 silenceLee. See docs/GPROCOPILOT_IDENTITY_LICENSE.txt.
"""
from dataclasses import dataclass
from enum import Enum
from math import floor, isfinite
from typing import Iterable

LOGIN_ARGUMENT = "--gpro-launched-as-login-item"
UPDATE_DELAY_SECONDS = 3
FRAME_SAVE_DEBOUNCE_SECONDS = 0.4
MAX_VISIBLE_RATIO = 0.85
PREFERRED_CONTENT = (1200, 780)
MAXIMUM_CONTENT = (1500, 1000)
MINIMUM_FRAME = (900, 620)
TOOLBAR_CHROME_HEIGHT = 52
MIN_RESTORE_INTERSECTION = 120 * 80


class LaunchMode(str, Enum):
    LOGIN = "loginItem"
    MANUAL = "manual"


def launch_mode(arguments: Iterable[str] = (), *, native_open_application: bool = False,
                native_login_item_flag: bool = False) -> LaunchMode:
    """Native adapter supplies a validated open-application event predicate."""
    if LOGIN_ARGUMENT in arguments or native_open_application and native_login_item_flag:
        return LaunchMode.LOGIN
    return LaunchMode.MANUAL


@dataclass(frozen=True)
class LaunchPlan:
    install_status_bar: bool
    show_main_window: bool
    hide_dock_icon: bool
    reconcile_autostart: bool
    update_delay_seconds: int | None


def plan_launch(mode: LaunchMode, *, test_host_blocked: bool = False,
                launch_tasks_scheduled: bool = False) -> LaunchPlan:
    if test_host_blocked:
        return LaunchPlan(False, False, False, False, None)
    run_tasks = not launch_tasks_scheduled
    return LaunchPlan(True, mode is LaunchMode.MANUAL, mode is LaunchMode.LOGIN,
                      run_tasks, UPDATE_DELAY_SECONDS if run_tasks else None)


class CloseAction(str, Enum):
    ALLOW_CLOSE = "allowClose"
    HIDE_WINDOW = "hideWindow"
    QUIT = "quitApp"


def close_action(preference: str | None = None, *, terminating: bool = False) -> CloseAction:
    if terminating:
        return CloseAction.ALLOW_CLOSE
    return CloseAction.QUIT if preference == "quitApp" else CloseAction.HIDE_WINDOW


TERMINATE_AFTER_LAST_WINDOW_CLOSED = False


@dataclass(frozen=True)
class ReopenPlan:
    show_main_window: bool
    allow_os_default: bool


def plan_reopen(*, has_visible_window: bool) -> ReopenPlan:
    return ReopenPlan(not has_visible_window, has_visible_window)


@dataclass(frozen=True)
class WindowVisibility:
    visible: bool
    titled: bool = True
    panel: bool = False


def dock_visible(windows: Iterable[WindowVisibility]) -> bool:
    return any(w.visible and w.titled and not w.panel for w in windows)


@dataclass(frozen=True)
class MenuContext:
    connected: bool = False
    saved_monitor: bool = False
    connecting: bool = False
    checking_updates: bool = False
    brightness_sync_available: bool = False
    monitor_control_allowed: bool = False
    switching_source: bool = False
    source_switch_capability: bool = False


@dataclass(frozen=True)
class MenuAvailability:
    open_main_window: bool
    open_settings: bool
    quit: bool
    reconnect: bool
    pair_or_restore: bool
    check_updates: bool
    brightness_sync: bool
    switch_source: bool


def menu_availability(state: MenuContext) -> MenuAvailability:
    return MenuAvailability(True, True, True,
                            not state.connected and state.saved_monitor and not state.connecting,
                            not state.connected and not state.connecting,
                            not state.checking_updates,
                            state.connected and state.brightness_sync_available and state.monitor_control_allowed,
                            state.connected and not state.switching_source and state.source_switch_capability)


@dataclass(frozen=True)
class Rect:
    x: float
    y: float
    width: float
    height: float

    @property
    def valid(self) -> bool:
        return (all(isfinite(v) for v in (self.x, self.y, self.width, self.height,
                                            self.x + self.width, self.y + self.height))
                and self.width > 0 and self.height > 0)


FALLBACK_VISIBLE = Rect(0, 0, 1600, 1000)


def initial_content_size(visible: Rect | None = None) -> tuple[float, float]:
    visible = visible if visible and visible.valid else FALLBACK_VISIBLE
    # Clamp negative results on synthetic tiny work areas (upstream does not).
    mins = min(MINIMUM_FRAME[0], floor(visible.width)), max(0, min(
        MINIMUM_FRAME[1] - TOOLBAR_CHROME_HEIGHT, floor(visible.height - TOOLBAR_CHROME_HEIGHT)))
    caps = min(MAXIMUM_CONTENT[0], floor(visible.width * MAX_VISIBLE_RATIO)), min(
        MAXIMUM_CONTENT[1], floor(visible.height * MAX_VISIBLE_RATIO))
    return tuple(max(lo, min(pref, hi)) for lo, pref, hi in zip(mins, PREFERRED_CONTENT, caps))


def minimum_content_size(visible: Rect | None = None) -> tuple[float, float]:
    visible = visible if visible and visible.valid else FALLBACK_VISIBLE
    return (min(MINIMUM_FRAME[0], floor(visible.width)),
            max(320, min(MINIMUM_FRAME[1] - TOOLBAR_CHROME_HEIGHT,
                         floor(visible.height - TOOLBAR_CHROME_HEIGHT))))


def fit_frame(frame: Rect, visible: Rect) -> Rect:
    if not frame.valid or not visible.valid:
        raise ValueError("invalid frame or visible bounds")
    width, height = min(frame.width, visible.width), min(frame.height, visible.height)
    return Rect(min(max(frame.x, visible.x), visible.x + visible.width - width),
                min(max(frame.y, visible.y), visible.y + visible.height - height),
                width, height)


def _center(width: float, height: float, visible: Rect) -> Rect:
    width, height = min(width, visible.width), min(height, visible.height)
    return Rect(visible.x + (visible.width - width) / 2,
                visible.y + (visible.height - height) / 2, width, height)


def _intersection(a: Rect, b: Rect) -> float:
    return (max(0, min(a.x + a.width, b.x + b.width) - max(a.x, b.x)) *
            max(0, min(a.y + a.height, b.y + b.height) - max(a.y, b.y)))


def restore_frame(saved: Rect | None, screens: Iterable[Rect], *,
                  launch_screen: Rect | None = None,
                  frame_chrome_height: float = TOOLBAR_CHROME_HEIGHT) -> Rect | None:
    """Adapter supplies same coordinate system/work areas and native frame chrome.

    Uses simple vertical frame insets (no AppKit call) and rejects invalid saved
    or screen coordinates. With no valid screen, the caller keeps native position.
    """
    valid = tuple(s for s in screens if s.valid)
    launch = launch_screen if launch_screen and launch_screen.valid else (valid[0] if valid else None)
    if launch is None:
        return None
    if saved and saved.valid:
        candidates = valid or (launch,)
        best = max(candidates, key=lambda s: _intersection(saved, s))
        if _intersection(saved, best) >= MIN_RESTORE_INTERSECTION:
            return fit_frame(saved, best)
        return _center(saved.width, saved.height, launch)
    if not isfinite(frame_chrome_height) or frame_chrome_height < 0:
        raise ValueError("invalid window chrome")
    width, height = initial_content_size(launch)
    return _center(max(1, width), max(1, height + frame_chrome_height), launch)
