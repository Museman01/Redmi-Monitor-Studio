"""Pure interface-state inventory and routing for GProCopilot v1.0.6.

Pinned source: silence1422/GProCopilot, 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d.
Navigation/{NativePage,AppRootView,AppSidebar,AppMenuBarPanel}.swift;
Features/{Overview,Display,Audio,Gaming,AmbientLight,Automation,Settings} views;
App/AppState.swift (monitorControlAllowed).
Copyright (c) 2026 silenceLee (MIT). No GUI, I/O, OS hooks, device or write dispatch.

Branch mapping: shell/lifecycle is separately represented by gpro_shell_policy;
picture, audio, game, lighting, input, USB-C, brightness, and preset behavior
have separate pure plans/values. This module specifies view composition and
visibility only. It does not bind those plans, render a window, or claim OS/UI parity.
"""
from dataclasses import dataclass
from typing import Literal

Page = Literal["overview", "picture", "audio", "game", "light", "automation", "settings"]
Section = Literal["control", "automation", "settings"]


@dataclass(frozen=True)
class PageSpec:
    id: Page
    title: str
    icon: str
    section: Section
    needs_connection: bool = False


PAGES = (
    PageSpec("overview", "概览", "rectangle.grid.2x2.fill", "control"),
    PageSpec("picture", "显示", "display", "control", True),
    PageSpec("audio", "声音", "speaker.wave.2.fill", "control", True),
    PageSpec("game", "游戏", "gamecontroller.fill", "control", True),
    PageSpec("light", "氛围灯", "lightbulb.fill", "control", True),
    PageSpec("automation", "自动化", "slider.horizontal.3", "automation"),
    PageSpec("settings", "设置", "gearshape", "settings"),
)
_PAGE = {page.id: page for page in PAGES}
SECTION_TITLES = (("control", "控制"), ("automation", "自动化"), ("settings", "设置"))
NO_SELECTION_TEXT = "请选择一个页面"
SIDEBAR_FOOTER_PAGE: Page = "settings"


@dataclass(frozen=True)
class SidebarSection:
    id: Section
    heading: str | None
    entries: tuple[tuple[PageSpec, bool], ...]


def sidebar_sections(*, connected: bool) -> tuple[SidebarSection, ...]:
    return tuple(SidebarSection(id, None if id == "control" else title,
                                tuple((page, connected or not page.needs_connection)
                                      for page in PAGES if page.section == id))
                 for id, title in SECTION_TITLES)


def resolve_selection(selection: Page | None, *, connected: bool) -> Page | None:
    """Root view falls back to overview if a connection-only page is selected offline."""
    if selection is None:
        return None
    return "overview" if _PAGE[selection].needs_connection and not connected else selection


@dataclass(frozen=True)
class ViewInputs:
    connected: bool = False
    attached: bool = False
    connecting: bool = False
    preset_busy: bool = False
    application_incomplete: bool = False
    has_presets: bool = False
    sound_effect: bool = False
    colorful_led: bool = False
    usb_c_control: bool = False
    brightness_controller: bool = False
    builtin_brightness_available: bool = False
    curve_is_default: bool = True
    can_switch_source: bool = False
    switching_source: bool = False
    hdr_dimming_binding_enabled: bool = False
    show_hdr_tone_mapping: bool = False
    custom_color_temperature: bool = False
    allow_system_hdr: bool = False
    changing_system_hdr: bool = False
    media_permission_banner: bool = False
    picture_mode_error: bool = False
    release_info_available: bool = False
    release_notes_requested: bool = False
    light_mode: int | None = None


@dataclass(frozen=True)
class SidebarStatus:
    text: str
    level: Literal["neutral", "warning", "success"]


def sidebar_status(state: ViewInputs) -> SidebarStatus:
    if state.connected:
        return SidebarStatus("显示器已连接", "success") if state.attached else SidebarStatus("显示器未挂到本机", "warning")
    return SidebarStatus("连接中", "warning") if state.connecting else SidebarStatus("未连接", "neutral")


@dataclass(frozen=True)
class VisibleControl:
    id: str
    enabled: bool


@dataclass(frozen=True)
class PageView:
    page: Page
    sections: tuple[str, ...]
    controls: tuple[VisibleControl, ...] = ()
    banners: tuple[str, ...] = ()


def _controls(**controls: bool) -> tuple[VisibleControl, ...]:
    return tuple(VisibleControl(id, enabled) for id, enabled in controls.items())


def view_for(page: Page, state: ViewInputs) -> PageView:
    """Describe that page's raw visible state; resolve root selection separately.

    A busy root overlay does not change every child widget's native enabled
    value; the busy overlay is separately reported by window_state().
    """
    if page == "overview":
        sections = ("brightnessVolume", "displayMode", "colorSettings", "imageEnhancement",
                    "inputSource", "automation", "version")
        if not state.connected:
            sections = ("connection", *sections)
        controls = _controls(monitor_backlight=state.connected, monitor_volume=state.connected,
                             mute=state.connected, picture_mode=state.connected,
                             source=state.can_switch_source and not state.switching_source)
        if state.allow_system_hdr:
            controls += _controls(system_hdr=not state.changing_system_hdr)
        return PageView(page, sections, controls, ("picture_mode_unconfirmed",) if state.picture_mode_error else ())

    if page == "picture":
        # DisplayView renders the left column first, then the right column.
        sections = ("currentPreset", "mode", "brightnessDimming", "brightnessFollow", "color", "clarityPro")
        controls = _controls(manage_presets=True, picture_controls=state.connected,
                             follow=state.connected and state.brightness_controller,
                             reset_curve=state.brightness_controller and not state.curve_is_default)
        if state.hdr_dimming_binding_enabled:
            controls += _controls(hdr_dimming_levels=True)
        if state.show_hdr_tone_mapping:
            controls += _controls(hdr_tone_mapping=state.connected)
        if state.custom_color_temperature:
            controls += _controls(rgb_gain=state.connected)
        if state.usb_c_control:
            sections += ("usbC",)
            controls += _controls(usb_c_transfer=state.connected, usb_c_power=state.connected)
        banners = () if state.connected else ("control_paused",)
        if state.picture_mode_error:
            banners += ("picture_mode_unconfirmed",)
        return PageView(page, sections, controls, banners)

    if page == "audio":
        return PageView(page, ("basicAudio", "enhancement", "equalizer"),
                        _controls(volume=state.connected, mute=state.connected,
                                  sound_effects=state.connected and state.sound_effect),
                        ("control_paused",) if not state.connected else
                        () if state.sound_effect else ("agent_sound_upgrade",))

    if page == "game":
        return PageView(page, ("gamePresets", "crosshair", "competitiveDisplay", "screenAssist"),
                        _controls(game_controls=state.connected, sync_vrr_switches=True))

    if page == "light":
        light_enabled = state.connected and not state.preset_busy and state.colorful_led
        return PageView(page, ("colorfulLed", "preview"),
                        _controls(mode=light_enabled, illumination=light_enabled and state.light_mode in (0, 2),
                                  color_temp=light_enabled and state.light_mode == 0,
                                  solid_color=light_enabled and state.light_mode == 2))

    if page == "automation":
        return PageView(page, ("picturePresets", "scheduledTasks"),
                        _controls(new_preset=state.connected and not state.preset_busy
                                  and not state.application_incomplete,
                                  new_task=state.has_presets and not state.preset_busy))

    if page == "settings":
        return PageView(page, ("connectionDeviceInformation", "update", "appearanceStartup", "keyboardShortcuts"),
                        banners=("media_key_permission",) if state.media_permission_banner else ())
    raise ValueError("unknown page")


@dataclass(frozen=True)
class WindowState:
    selection: Page | None
    preset_busy_overlay: bool
    release_notes_overlay: bool


def window_state(state: ViewInputs, selection: Page | None = "overview") -> WindowState:
    return WindowState(resolve_selection(selection, connected=state.connected), state.preset_busy,
                       state.release_notes_requested and state.release_info_available)


@dataclass(frozen=True)
class TrayView:
    sections: tuple[str, ...]
    controls: tuple[VisibleControl, ...] = ()


def tray_view(state: ViewInputs) -> TrayView:
    if not state.connected:
        return TrayView(("header", "disconnectedPrompt", "footer"))
    sections = ("header", "brightness", "volume", "source", "footer")
    controls = _controls(monitor_backlight=True, follow=state.brightness_controller,
                         monitor_volume=True, mute=True,
                         source=state.can_switch_source and not state.switching_source)
    if state.builtin_brightness_available:
        controls += _controls(builtin_brightness=True)
    return TrayView(sections, controls)
