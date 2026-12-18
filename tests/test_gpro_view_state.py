from dataclasses import replace
from unittest import TestCase

from redmi_monitor.gpro_view_state import (
    SIDEBAR_FOOTER_PAGE, ViewInputs, resolve_selection, sidebar_sections,
    sidebar_status, tray_view, view_for, window_state,
)


def enabled(view):
    return {control.id: control.enabled for control in view.controls}


class ViewStateTests(TestCase):
    def test_sidebar_order_and_connection_gates(self):
        sections = sidebar_sections(connected=False)
        self.assertEqual([(s.id, s.heading) for s in sections],
                         [("control", None), ("automation", "自动化"), ("settings", "设置")])
        self.assertEqual([(p.id, ok) for s in sections for p, ok in s.entries],
                         [("overview", True), ("picture", False), ("audio", False), ("game", False),
                          ("light", False), ("automation", True), ("settings", True)])
        self.assertTrue(all(ok for s in sidebar_sections(connected=True) for p, ok in s.entries))
        self.assertEqual(SIDEBAR_FOOTER_PAGE, "settings")

    def test_window_initial_and_disconnect_selection(self):
        self.assertEqual(window_state(ViewInputs()).selection, "overview")
        self.assertIsNone(resolve_selection(None, connected=False))
        self.assertEqual(resolve_selection("audio", connected=False), "overview")
        self.assertEqual(resolve_selection("automation", connected=False), "automation")
        self.assertEqual(resolve_selection("audio", connected=True), "audio")
        state = ViewInputs(preset_busy=True, release_notes_requested=True)
        self.assertTrue(window_state(state).preset_busy_overlay)
        self.assertFalse(window_state(state).release_notes_overlay)
        self.assertTrue(window_state(replace(state, release_info_available=True)).release_notes_overlay)

    def test_device_attachment_is_warning_not_control_gate(self):
        state = ViewInputs(connected=True, attached=False)
        self.assertEqual(sidebar_status(state).text, "显示器未挂到本机")
        self.assertTrue(enabled(view_for("audio", state))["volume"])
        self.assertEqual(sidebar_status(replace(state, attached=True)).level, "success")
        self.assertEqual(sidebar_status(ViewInputs(connecting=True)).text, "连接中")
        self.assertEqual(sidebar_status(ViewInputs()).level, "neutral")

    def test_conditional_picture_audio_lighting_controls(self):
        off = ViewInputs(connected=True)
        on = replace(off, usb_c_control=True, sound_effect=True, colorful_led=True,
                     brightness_controller=True, curve_is_default=False, light_mode=0,
                     show_hdr_tone_mapping=True, custom_color_temperature=True,
                     hdr_dimming_binding_enabled=True)
        self.assertNotIn("usbC", view_for("picture", off).sections)
        self.assertFalse(enabled(view_for("picture", off))["follow"])
        self.assertIn("usbC", view_for("picture", on).sections)
        self.assertTrue(all(enabled(view_for("picture", on)).values()))
        self.assertEqual(view_for("audio", off).banners, ("agent_sound_upgrade",))
        self.assertFalse(enabled(view_for("audio", off))["sound_effects"])
        self.assertTrue(enabled(view_for("audio", on))["sound_effects"])
        self.assertEqual(enabled(view_for("light", on)),
                         dict(mode=True, illumination=True, color_temp=True, solid_color=False))
        self.assertTrue(enabled(view_for("light", replace(on, light_mode=2)))["solid_color"])
        self.assertFalse(any(enabled(view_for("light", replace(on, preset_busy=True))).values()))

    def test_automation_add_task_offline_and_settings_page_cards(self):
        state = ViewInputs(has_presets=True, media_permission_banner=True)
        self.assertEqual(enabled(view_for("automation", state)), dict(new_preset=False, new_task=True))
        self.assertFalse(enabled(view_for("automation", replace(state, connected=True,
                                                               application_incomplete=True)))["new_preset"])
        self.assertEqual(view_for("settings", state).sections,
                         ("connectionDeviceInformation", "update", "appearanceStartup", "keyboardShortcuts"))
        self.assertEqual(view_for("settings", state).banners, ("media_key_permission",))

    def test_overview_and_tray_sections_are_not_conflated(self):
        self.assertEqual(view_for("overview", ViewInputs()).sections[0], "connection")
        self.assertEqual(tray_view(ViewInputs()).sections, ("header", "disconnectedPrompt", "footer"))
        state = ViewInputs(connected=True, can_switch_source=True, switching_source=True)
        tray = tray_view(state)
        self.assertEqual(tray.sections, ("header", "brightness", "volume", "source", "footer"))
        self.assertFalse(enabled(tray)["source"])
        self.assertNotIn("builtin_brightness", enabled(tray))
        self.assertNotIn("dimming", enabled(tray))
        self.assertNotIn("lighting", enabled(tray))
        availability = enabled(tray_view(replace(state, switching_source=False,
                                                  builtin_brightness_available=True, brightness_controller=True)))
        self.assertTrue(all(availability.values()))
