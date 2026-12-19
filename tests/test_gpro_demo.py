import contextlib
import io
import json
import unittest
from unittest.mock import patch

from redmi_monitor.gpro_demo import demo_status, main


class DemoStatusTests(unittest.IsolatedAsyncioTestCase):
    async def test_read_surface_without_network(self):
        with patch("asyncio.open_connection", side_effect=AssertionError("real transport forbidden")):
            self.assertEqual(await demo_status(), await demo_status())
            result = await demo_status()
        self.assertTrue(result["simulated"])
        self.assertTrue(result["ping_ok"])
        self.assertTrue(result["state"]["desktop_active"])
        self.assertEqual(result["state"]["volume"], 42)
        self.assertEqual(result["state_event"]["state"]["volume"], 43)
        self.assertFalse(result["video"]["is_hdr"])
        self.assertEqual(result["sound"]["eq_levels"], (0, 1, 0, -1, 0))
        self.assertEqual(result["settings"]["demo_low_latency"], "1")
        self.assertEqual(result["settings"], result["jni_settings"])
        self.assertEqual(result["setting"], "standard")
        self.assertNotIn("proof", result)


class DemoCliTests(unittest.TestCase):
    def test_json_and_human_status(self):
        with patch("asyncio.open_connection", side_effect=AssertionError("real transport forbidden")):
            output = io.StringIO()
            with contextlib.redirect_stdout(output):
                self.assertEqual(main(["status", "--json"]), 0)
            result = json.loads(output.getvalue())
            self.assertEqual(result["mode"], "offline-demo")
            self.assertTrue(result["simulated"])
            self.assertEqual(len(result["sound"]["eq_levels"]), 5)
            output = io.StringIO()
            with contextlib.redirect_stdout(output):
                self.assertEqual(main([]), 0)
            self.assertIn("simulated; no monitor connected", output.getvalue())


    def test_navigation_preview_distinguishes_disconnected_and_paired_fixtures(self):
        with patch("asyncio.open_connection", side_effect=AssertionError("real transport forbidden")):
            for flags, expected in (([], True), (["--disconnected"], False)):
                output = io.StringIO()
                with contextlib.redirect_stdout(output):
                    self.assertEqual(main(["pages", "--json", *flags]), 0)
                result = json.loads(output.getvalue())
                entries = {page["id"]: enabled for section in result["navigation"]
                           for page, enabled in section["entries"]}
                self.assertEqual(len(result["pages"]), 7)
                self.assertTrue(result["simulated"])
                self.assertEqual(entries["picture"], expected)
                self.assertTrue(entries["automation"])
                self.assertEqual("disconnectedPrompt" in result["tray"]["sections"], not expected)

    def test_authenticated_fixture_navigation_through_the_standard_controller(self):
        output = io.StringIO()
        with patch("asyncio.open_connection", side_effect=AssertionError("real transport forbidden")):
            with contextlib.redirect_stdout(output):
                self.assertEqual(main(["dashboard", "--json"]), 0)
        doc = json.loads(output.getvalue())
        self.assertTrue(doc["simulated"])
        self.assertEqual(doc["pages"]["audio"]["values"]["volume"], 42)
        self.assertEqual(doc["pages"]["audio"]["values"]["eq_band500"], 1)
        self.assertIs(doc["pages"]["overview"]["values"]["is_desktop_source"], True)
        self.assertNotIn("input_source", doc["pages"]["overview"]["values"])
        self.assertEqual(doc["pages"]["picture"]["values"]["brightness"], 46)
        self.assertEqual(doc["pages"]["settings"]["values"], {})
        self.assertEqual(doc["after_disconnect"], {"status": "disconnected", "values": {}})
