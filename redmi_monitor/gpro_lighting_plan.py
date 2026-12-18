"""Offline ambient-light planning for GProCopilot v1.0.6.

Source: silence1422/GProCopilot, 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d.
Core/ControlPipeline.swift (Atmosphere Light), Core/Coordinators/InputCoordinator.swift,
Infrastructure/Session/MonitorSession.swift (setColorfulLed),
Features/Shared/ControlOptionCatalog.swift (AmbientLight), App/AppState.swift.
Copyright (c) 2026 silenceLee. MIT; see third_party/gprocopilot/LICENSE.
Plans and acknowledgments are values only; nothing here dispatches commands.
"""
from dataclasses import dataclass, replace
from typing import Literal

Field = Literal["mode", "illumination", "color_temp", "color_value"]
Shortcut = Literal["toggle", "cycle"]
PROTOCOL_MODES = ("lighting", "ambient", "solid", "cycle", "off")
MODE_LABELS = ("照明", "屏幕同色", "纯色", "七彩梦境", "关闭")
MODE_DISPLAY_ORDER = (4, 0, 2, 1, 3)
TEMPERATURE_K = (2700, 4000, 6500)
COLOR_LABELS = ("冰蓝", "流金", "天青", "草地", "日落")
_SETTINGS_KEYS = {
    "mode": "atmosphere_light_switcher_pm2",
    "illumination": "atmosphere_light_illumination",
    "color_temp": "atmosphere_light_color_temp",
    "color_value": "atmosphere_light_color_value",
}


@dataclass(frozen=True)
class LightingGate:
    monitor_control_allowed: bool = False
    preset_busy: bool = False
    colorful_led: bool = False

    @property
    def allowed(self) -> bool:
        return self.monitor_control_allowed and not self.preset_busy and self.colorful_led


@dataclass(frozen=True)
class ConfirmedLighting:
    mode: int | None = None
    illumination: int | None = None
    color_temp: int | None = None
    color_value: int | None = None


@dataclass(frozen=True)
class LightPlan:
    field: Field
    value: int
    mode: str
    illumination: int
    color_temp: int | None
    color_value: int | None
    debounce_ms: int = 0

    def payload(self) -> dict[str, str | int]:
        result: dict[str, str | int] = {"mode": self.mode, "illumination": self.illumination}
        if self.color_temp is not None:
            result["colorTemp"] = self.color_temp
        if self.color_value is not None:
            result["colorValue"] = self.color_value
        return result


@dataclass(frozen=True)
class LightingOutcome:
    confirmed: ConfirmedLighting
    mirror_after_hardware: tuple[str, str] | None


def enabled_fields(gate: LightingGate, current_mode: int | None) -> frozenset[Field]:
    if not gate.allowed:
        return frozenset()
    if current_mode == 0:
        return frozenset(("mode", "illumination", "color_temp"))
    if current_mode == 2:
        return frozenset(("mode", "illumination", "color_value"))
    return frozenset(("mode",))


def _clamp(value: int, low: int, high: int) -> int:
    return min(max(value, low), high)


def illumination_for_ui(raw: int | None) -> int | None:
    """As displayed by AmbientLightView; unknown remains unknown."""
    return None if raw is None else raw + 1


def plan_light(gate: LightingGate, confirmed: ConfirmedLighting,
               current_mode: int | None, field: Field, value: int) -> LightPlan | None:
    """Read dependencies from confirmed values, not optimistic UI changes.

    Illumination accepts the app slider's 1..15, translating to protocol 0..14.
    The dependent controls use current snapshot mode (commit must recheck it).
    """
    if field not in enabled_fields(gate, current_mode):
        return None
    if type(value) is not int:
        raise ValueError("light control requires an integer")
    illumination = confirmed.illumination if confirmed.illumination is not None else 9
    temp = confirmed.color_temp if confirmed.color_temp is not None else 1
    color = confirmed.color_value if confirmed.color_value is not None else 0
    if field == "mode":
        if not 0 <= value < len(PROTOCOL_MODES):
            raise ValueError("unknown light mode")
        return LightPlan(field, value, PROTOCOL_MODES[value], illumination, temp, color)
    if field == "illumination":
        assert current_mode in (0, 2)
        raw = _clamp(value, 1, 15) - 1
        return LightPlan(field, raw, PROTOCOL_MODES[current_mode], raw, temp, color, 60)
    if field == "color_temp":
        return LightPlan(field, _clamp(value, 0, 2), "lighting", illumination,
                         _clamp(value, 0, 2), None)
    return LightPlan(field, _clamp(value, 0, 4), "solid", illumination,
                     None, _clamp(value, 0, 4))


def resolve_light(confirmed: ConfirmedLighting, plan: LightPlan, *,
                  hardware_success: bool, same_session: bool,
                  current_revision: bool = True) -> LightingOutcome:
    """Only a successful current hardware request can propose a best-effort OSD mirror."""
    if not hardware_success or not same_session or not current_revision:
        return LightingOutcome(confirmed, None)
    return LightingOutcome(replace(confirmed, **{plan.field: plan.value}),
                           (_SETTINGS_KEYS[plan.field], str(plan.value)))


def observe_confirmed_light_mode(last_non_off: int, mode: int | None) -> int:
    return mode if type(mode) is int and 0 <= mode <= 3 else last_non_off


def shortcut_mode(action: Shortcut, current_mode: int | None, *,
                  last_non_off: int = 0, confirmed_mode: int | None = None) -> int:
    """InputCoordinator's numeric cycling, not the visual picker order.

    Save the resulting non-off mode only after a successful hardware outcome.
    """
    current = 4 if current_mode is None else current_mode
    remember = observe_confirmed_light_mode(last_non_off, confirmed_mode)
    if action == "toggle":
        return remember if current == 4 else 4
    if action == "cycle":
        # Swift remainder truncates toward zero; Python % does not for negatives.
        value = current + 1
        return value % 5 if value >= 0 else -((-value) % 5)
    raise ValueError("unknown light shortcut")
