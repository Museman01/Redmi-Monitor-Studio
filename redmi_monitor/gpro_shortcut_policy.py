"""Portable shortcut values from GProCopilot v1.0.6 (MIT, copyright silenceLee).

Upstream 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d:
Platform/GlobalShortcutRegistrar.swift (binding/key catalog), Core/Coordinators/
InputCoordinator.swift (CRUD, persistence, action routing), Features/Settings/
KeyboardShortcutsCard.swift, Infrastructure/Storage/AppPreferenceKey.swift.
No OS registration, hook, permissions, writes, device access, or UUID generation.
"""
from dataclasses import dataclass, replace
import json
import re
from string import ascii_uppercase, digits
from typing import Iterable, Literal
from uuid import UUID

from .gpro_lighting_plan import MODE_LABELS, observe_confirmed_light_mode, shortcut_mode

Action = Literal["localDimmingToggle", "localDimmingCycle", "ambientLightToggle", "ambientLightCycle"]
PREFERENCE_KEY = "gpro.input.shortcuts"
ACTION_CHOICES = (
    ("localDimmingToggle", "精密控光 开关切换"),
    ("localDimmingCycle", "精密控光 循环切换"),
    ("ambientLightToggle", "氛围灯 开关切换"),
    ("ambientLightCycle", "氛围灯 模式循环"),
)
_NONE = "无"
_DIMMING_LABELS = ("关", "低", "中", "高")
_ACTIONS = frozenset(action for action, _ in ACTION_CHOICES)
_ANSI = frozenset(ascii_uppercase + digits)
_SPECIAL = frozenset(("+", "-", "PageUp", "PageDown", "↑", "↓", "←", "→"))
_FKEY = re.compile(r"F[+]?0*([1-9]|1[012])", re.ASCII)


@dataclass(frozen=True)
class ShortcutBinding:
    id: UUID
    action: Action = "localDimmingToggle"
    modifier: str = _NONE
    key: str = _NONE

    @property
    def enabled(self) -> bool:
        return chord(self) is not None


def modifier_set(name: str) -> frozenset[str]:
    """Map upstream spelling aliases to platform-independent modifier tokens."""
    return frozenset(token for token, aliases in (
        ("command", ("Cmd", "Win")), ("control", ("Ctrl",)),
        ("option", ("Option", "Alt")), ("shift", ("Shift",)),
    ) if any(alias in name for alias in aliases))


def key_identity(key: str) -> str | None:
    if key.upper() in _ANSI:
        return key.upper()
    if key in _SPECIAL:
        return key
    fkey = _FKEY.fullmatch(key)
    return "F" + fkey[1] if fkey else None


def chord(binding: ShortcutBinding) -> tuple[str, frozenset[str]] | None:
    key = key_identity(binding.key)
    if key is None:
        return None
    flags = modifier_set(binding.modifier)
    if flags or (binding.modifier == _NONE and _FKEY.fullmatch(binding.key)):
        return key, flags
    return None


def conflicts(lhs: ShortcutBinding, rhs: ShortcutBinding) -> bool:
    lhs_chord = chord(lhs)
    return lhs_chord is not None and lhs_chord == chord(rhs)


Bindings = tuple[ShortcutBinding, ...]


def _validate(bindings: Bindings, binding: ShortcutBinding) -> None:
    if binding.action not in _ACTIONS:
        raise ValueError("未知快捷键动作")
    if binding.key == _NONE:
        return
    if not binding.enabled:
        raise ValueError("普通按键需要修饰键，或使用单键 F1–F12")
    if any(other.id != binding.id and conflicts(other, binding) for other in bindings):
        raise ValueError("该组合已被另一条快捷键占用")


def add_binding(bindings: Bindings, binding: ShortcutBinding) -> Bindings:
    if any(other.id == binding.id for other in bindings):
        raise ValueError("快捷键已存在")
    _validate(bindings, binding)
    return (*bindings, binding)


def update_binding(bindings: Bindings, binding: ShortcutBinding) -> Bindings:
    for index, other in enumerate(bindings):
        if other.id == binding.id:
            _validate(bindings, binding)
            return (*bindings[:index], binding, *bindings[index + 1:])
    return bindings


def record_binding(bindings: Bindings, id: UUID, modifier: str, key: str) -> Bindings:
    for binding in bindings:
        if binding.id == id:
            return update_binding(bindings, replace(binding, modifier=modifier, key=key))
    return bindings


def remove_binding(bindings: Bindings, id: UUID) -> Bindings:
    return tuple(binding for binding in bindings if binding.id != id)


def registration_candidates(bindings: Iterable[ShortcutBinding]) -> Bindings:
    """List desired registrations in array order; OS conflicts are still pending."""
    return tuple(binding for binding in bindings if binding.enabled)


def encode_bindings(bindings: Bindings) -> str:
    return json.dumps([{"id": str(b.id).upper(), "action": b.action,
                        "modifier": b.modifier, "key": b.key} for b in bindings],
                      ensure_ascii=False, separators=(",", ":"))


def decode_bindings(value: str) -> Bindings:
    """Swift Codable compatibility; unsupported syntactic chord remains disabled."""
    try:
        data = json.loads(value)
        if not isinstance(data, list):
            return ()
        result = []
        for entry in data:
            id, action, modifier, key = (entry[k] for k in ("id", "action", "modifier", "key"))
            if (not all(isinstance(field, str) for field in (id, action, modifier, key))
                    or action not in _ACTIONS or not re.fullmatch(
                        r"[0-9A-Fa-f]{8}(?:-[0-9A-Fa-f]{4}){3}-[0-9A-Fa-f]{12}", id)):
                return ()
            result.append(ShortcutBinding(UUID(id), action, modifier, key))
        return tuple(result)
    except (KeyError, TypeError, ValueError):
        return ()


@dataclass(frozen=True)
class ShortcutIntent:
    control: Literal["localDimming", "ambientLight"]
    value: int
    hud_title: str
    hud_value_after_success: str


@dataclass(frozen=True)
class ShortcutDecision:
    last_non_off_before_dispatch: int
    intent: ShortcutIntent | None = None

    def memory_after_result(self, success: bool) -> int:
        if success and self.intent is not None and self.intent.control == "ambientLight":
            return observe_confirmed_light_mode(self.last_non_off_before_dispatch, self.intent.value)
        return self.last_non_off_before_dispatch


def route_action(action: Action, *, can_control: bool, dimming: int | None = None,
                 light_mode: int | None = None, confirmed_light: int | None = None,
                 last_non_off: int = 0) -> ShortcutDecision:
    """Route by canControl provider (not media-key focus or permission).

    HUD is contingent on success. Downstream session/capability/preset gates remain required.
    """
    if not can_control:
        return ShortcutDecision(last_non_off)
    remembered = observe_confirmed_light_mode(last_non_off, confirmed_light)
    if action in ("localDimmingToggle", "localDimmingCycle"):
        current = min(max(0 if dimming is None else dimming, 0), 3)
        target = (3 if current == 0 else 0) if action == "localDimmingToggle" else (current + 1) % 4
        return ShortcutDecision(remembered, ShortcutIntent("localDimming", target, "精密控光",
                                                            _DIMMING_LABELS[target]))
    if action in ("ambientLightToggle", "ambientLightCycle"):
        target = shortcut_mode("toggle" if action == "ambientLightToggle" else "cycle", light_mode,
                               last_non_off=remembered)
        label = MODE_LABELS[target] if target in range(5) else f"模式 {target}"
        return ShortcutDecision(remembered, ShortcutIntent("ambientLight", target, "氛围灯", label))
    raise ValueError("未知快捷键动作")
