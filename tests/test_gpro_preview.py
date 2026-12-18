import json
from contextlib import redirect_stdout
from io import StringIO
from unittest import TestCase

from redmi_monitor.gpro_preview import format_value, main, preview_model


class PreviewTests(TestCase):
    def test_all_seven_fixture_paths(self):
        expected = {
            "overview": "brightnessVolume", "picture": "usbC", "audio": "equalizer",
            "game": "crosshair", "light": "preview", "automation": "scheduledTasks",
            "settings": "keyboardShortcuts",
        }
        for page, section in expected.items():
            with self.subTest(page=page):
                model = preview_model("paired", page)
                self.assertEqual(model.page, page)
                self.assertIn(section, model.sections)
                self.assertTrue(all(not enabled for _, enabled in model.controls))

    def test_offline_resolution_removes_observations(self):
        model = preview_model("offline", "audio")
        self.assertEqual((model.requested_page, model.page), ("audio", "overview"))
        self.assertEqual(model.values, {})
        selectable = {page: enabled for _, entries in model.sidebar for page, _, enabled in entries}
        self.assertFalse(selectable["audio"])
        self.assertTrue(selectable["automation"])
        self.assertEqual(preview_model("offline", "settings").page, "settings")

    def test_unknown_is_distinct_from_zero_and_false(self):
        model = preview_model("limited", "audio")
        self.assertEqual(model.values["volume"], 0)
        self.assertIs(model.values["muted"], False)
        self.assertNotIn("sound_mode", model.values)
        self.assertIn("soundEffect", model.unavailable)
        self.assertIn("agent_sound_upgrade", model.banners)
        self.assertNotIn("usbC", preview_model("limited", "picture").sections)
        self.assertEqual(format_value("volume", 0), "0%")
        self.assertEqual(format_value("muted", False), "关闭")

    def test_headless_cli_round_trip(self):
        destination = StringIO()
        with redirect_stdout(destination):
            self.assertEqual(main(["--headless", "--scenario", "paired", "--page", "light"]), 0)
        result = json.loads(destination.getvalue())
        self.assertEqual(result["page"], "light")
        self.assertEqual(result["values"]["light_mode"], 2)
