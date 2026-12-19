import unittest

from redmi_monitor.gpro_codec import MonitorSnapshot
from redmi_monitor.gpro_dashboard import page_scope, project_page
from redmi_monitor.gpro_refresh import RefreshResult, RefreshScope
from redmi_monitor.gpro_view_state import ViewInputs


class DashboardTests(unittest.TestCase):
    def test_each_monitor_page_uses_only_its_own_scope_and_live_controls_are_disabled(self):
        state = ViewInputs(connected=True, attached=True, sound_effect=True, colorful_led=True)
        observation = RefreshResult(
            MonitorSnapshot(light_mode=0, volume=0, muted=False, signal_is_hdr=False),
            ("example_partial",),
        )
        cases = {
            "overview": {"volume": 0, "muted": False, "signal_is_hdr": False},
            "picture": {"signal_is_hdr": False},
            "audio": {"volume": 0, "muted": False},
            "game": {"signal_is_hdr": False},
            "light": {"light_mode": 0},
        }
        for page, expected in cases.items():
            with self.subTest(page=page):
                result = project_page(page, state, (page_scope(page), observation))
                self.assertEqual(result.values, expected)
                self.assertEqual(result.unavailable, ("example_partial",))
                self.assertFalse(any(control.enabled for control in result.view.controls))
                other = RefreshScope.SOURCE
                self.assertEqual(project_page(page, state, (other, observation)).values, {})

    def test_disconnected_ui_cannot_show_previously_observed_values(self):
        state = ViewInputs()
        obs = (RefreshScope.OVERVIEW, RefreshResult(MonitorSnapshot(volume=99)))
        result = project_page("picture", state, obs)
        self.assertEqual(result.view.page, "overview")
        self.assertEqual(result.values, {})
        self.assertIsNone(page_scope("automation"))
        self.assertEqual(project_page("settings", ViewInputs(connected=True), obs).values, {})

    def test_game_projects_fresh_scope_values_not_retained_picture_settings(self):
        state = ViewInputs(connected=True)
        snapshot = MonitorSnapshot(
            input_source=23, is_desktop_source=False, mode320hz=False, freesync=True, crosshair=0,
            dynamic_crosshair=1, scope=0, scope_night=0, fps_counter=2,
            stopwatch=1, timer=60, response_time=3, brightness=48,
        )
        result = project_page("game", state, (RefreshScope.GAME, RefreshResult(snapshot)))
        self.assertEqual(result.values, {
            "input_source": 23, "mode320hz": False, "freesync": True, "crosshair": 0,
            "dynamic_crosshair": 1, "scope": 0, "scope_night": 0, "fps_counter": 2,
            "stopwatch": 1, "timer": 60,
        })
        self.assertFalse(any(control.enabled for control in result.view.controls))
        unknown = project_page("game", state, (RefreshScope.GAME, RefreshResult(MonitorSnapshot())))
        self.assertEqual(unknown.values, {})

    def test_picture_signal_read_is_not_inferred_from_preset_mode(self):
        state = ViewInputs(connected=True)
        for mode, hdr in ((15, False), (4, True), (15, None)):
            with self.subTest(mode=mode, hdr=hdr):
                observation = RefreshResult(MonitorSnapshot(picture_mode=mode, signal_is_hdr=hdr))
                page = project_page("picture", state, (RefreshScope.PICTURE, observation))
                self.assertEqual(page.values["picture_mode"], mode)
                if hdr is None:
                    self.assertNotIn("signal_is_hdr", page.values)
                else:
                    self.assertIs(page.values["signal_is_hdr"], hdr)
