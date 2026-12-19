"""Project one scoped, typed monitor observation into a read-only page preview."""
from __future__ import annotations

from dataclasses import dataclass, replace
from typing import Mapping

from .gpro_lighting_plan import COLOR_LABELS, TEMPERATURE_K
from .gpro_refresh import RefreshResult, RefreshScope
from .gpro_view_state import Page, PageView, ViewInputs, resolve_selection, view_for

_PAGE_SCOPES = {
    "overview": RefreshScope.OVERVIEW,
    "picture": RefreshScope.PICTURE,
    "audio": RefreshScope.AUDIO,
    "game": RefreshScope.GAME,
    "light": RefreshScope.LIGHT,
}
_FIELDS = {
    "overview": ("input_source", "signal_is_hdr", "backlight", "volume", "volume_max", "muted", "picture_mode"),
    "picture": ("picture_mode", "signal_is_hdr", "backlight", "brightness", "contrast", "saturation",
                "color_temp", "hdr_tone_mapping", "local_dimming", "usb_c_type", "usb_power_supply"),
    "audio": ("volume", "volume_max", "muted", "sound_mode", "audio_output_device", "dap_surround",
              "dap_dialogue_enhance", "dap_bass_enhance",
              "eq_band120", "eq_band500", "eq_band1500", "eq_band4500", "eq_band10000"),
    # GAME refresh does not re-read response_time; only present observed game
    # controls, not retained values belonging to the separate picture scope.
    "game": ("input_source", "game_preset_raw", "mode320hz", "freesync", "signal_is_hdr",
             "crosshair", "dynamic_crosshair", "scope", "scope_night", "fps_counter",
             "stopwatch", "timer"),
    "light": ("light_mode", "light_illumination", "light_color_temp", "light_color_value"),
}


# DisplayView and ControlOptionCatalog.Picture at upstream v1.0.6.
# These are the supported readings of the existing scoped refresh, not defaults.
_PICTURE_DETAIL_RANGES = {
    "hue": (0, 100),
    "sharpness": (0, 100),
    "dynamic_definition": (0, 3),
    "response_time": (1, 3),
}


@dataclass(frozen=True)
class ReadOnlyPage:
    view: PageView
    values: Mapping[str, object]
    unavailable: tuple[str, ...] = ()


def page_scope(page: Page) -> RefreshScope | None:
    return _PAGE_SCOPES.get(page)


def project_page(
    requested: Page, state: ViewInputs, observation: tuple[RefreshScope, RefreshResult] | None,
) -> ReadOnlyPage:
    resolved = resolve_selection(requested, connected=state.connected)
    if resolved is None:
        raise ValueError("a page is required")
    view = view_for(resolved, state)
    view = replace(view, controls=tuple(replace(c, enabled=False) for c in view.controls))
    scope = page_scope(resolved)
    if not state.connected or scope is None or observation is None or observation[0] is not scope:
        return ReadOnlyPage(view=view, values={})
    result = observation[1]
    fields = _FIELDS[resolved]
    desktop = result.snapshot.is_desktop_source
    source_scope = resolved in ("overview", "game")
    if source_scope and desktop is not False:
        fields = tuple(field for field in fields if field not in {"input_source", "mode320hz", "freesync"})
    if resolved == "picture":
        details = tuple(field for field, (low, high) in _PICTURE_DETAIL_RANGES.items()
                        if type(value := getattr(result.snapshot, field)) is int and low <= value <= high)
        fields = (*fields, *details)
        # DisplayView uses snapshot.isHDR (independent signal before preset),
        # and shows gain readbacks only for the custom color temperature.
        if not result.snapshot.is_hdr:
            fields = tuple(field for field in fields if field != "hdr_tone_mapping")
        if result.snapshot.color_temp == 3:
            # The pinned gain sliders accept raw display values 524 through 1524.
            gains = ("red_gain", "green_gain", "blue_gain")
            fields = (*fields, *(field for field in gains if
                                 type(gain := getattr(result.snapshot, field)) is int and 524 <= gain <= 1524))
    if resolved == "light":
        # AmbientLightView uses mode-specific controls. Global settings mirror
        # inactive options too, so they do not describe the current output.
        mode = result.snapshot.light_mode
        fields = ("light_mode",)
        if mode in (0, 2):
            preferred_color, max_color = (("light_color_temp", len(TEMPERATURE_K) - 1) if mode == 0
                                          else ("light_color_value", len(COLOR_LABELS) - 1))
            fields += tuple(field for field, upper in (("light_illumination", 14), (preferred_color, max_color))
                            if type(observed := getattr(result.snapshot, field)) is int and 0 <= observed <= upper)
    values = {field: value for field in fields
              if (value := getattr(result.snapshot, field)) is not None}
    if resolved == "overview":
        primary = result.snapshot.state_backlight
        mirror = result.snapshot.xiaomi_backlight
        if mirror is not None:
            values["xiaomi_backlight"] = mirror
        if primary is not None or mirror is not None:
            # Compare the pair from one Agent.state reply, never a picture
            # value from another request or a retained/canonical fallback.
            values["backlight_mirror_status"] = ("unknown" if None in (primary, mirror)
                                                 else "match" if primary == mirror else "mismatch")
    if source_scope and desktop is True:
        values = {"is_desktop_source": True, **values}
    elif source_scope and desktop is None and result.snapshot.input_source is not None:
        # This is a separate projection label, not proof of the active source.
        values = {"last_external_source": result.snapshot.input_source, **values}
    return ReadOnlyPage(view, values, result.unavailable)
