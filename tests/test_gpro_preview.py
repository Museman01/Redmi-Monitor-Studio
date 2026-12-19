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

    def test_shell_fixture_launcher_gates_actual_desktop_projection_by_lifecycle(self):
        import subprocess
        import sys

        command = [sys.executable, "-m", "redmi_monitor.gpro_start", "demo",
                   "--shell-preview", "--scenario", "paired", "--page", "light"]
        cases = (
            ("manual", "hide", "manual", [True, True, False, True],
             ["show_window", "defer_to_os", "hideWindow", "show_window"]),
            ("login", "quit", "loginItem", [False, True, False, False],
             ["start_hidden", "show_window", "quitApp", "process_exited"]),
        )
        for launch, close, mode, expected_visible, decisions in cases:
            with self.subTest(launch=launch, close=close):
                out = subprocess.run([*command, "--shell-launch", launch, "--shell-close", close],
                                     capture_output=True, check=True)
                result = json.loads(out.stdout)
                self.assertTrue(result["simulation_only"])
                self.assertEqual(result["launch_mode"], mode)
                self.assertTrue(result["status_menu_planned"])
                events = result["events"]
                self.assertEqual([e["event"] for e in events], ["launch", "reopen", "close", "reopen"])
                self.assertEqual([e["window_visible"] for e in events], expected_visible)
                self.assertEqual([e["dock_visible_in_model"] for e in events], expected_visible)
                self.assertEqual([e["decision"] for e in events], decisions)
                for event in events:
                    if event["window_visible"]:
                        self.assertEqual(event["desktop_preview"]["page"], "light")
                        self.assertEqual(event["desktop_preview"]["values"]["light_mode"], 2)
                        self.assertTrue(all(not enabled for _, enabled in event["desktop_preview"]["controls"]))
                    else:
                        self.assertIsNone(event["desktop_preview"])
                self.assertIs(events[-1]["running_in_model"], close == "hide")

    def test_shell_fixture_uses_normal_disconnected_navigation(self):
        from redmi_monitor.gpro_start import main as launcher

        with redirect_stdout(StringIO()) as destination:
            self.assertEqual(launcher(["demo", "--shell-preview", "--page", "audio"]), 0)
        events = json.loads(destination.getvalue())["events"]
        self.assertEqual(events[0]["desktop_preview"]["requested_page"], "audio")
        self.assertEqual(events[0]["desktop_preview"]["page"], "overview")
        self.assertEqual(events[-1]["desktop_preview"]["values"], {})
