import contextlib
import io
import json
import unittest
from unittest.mock import patch

from redmi_monitor.gpro_start import main


class StartTests(unittest.TestCase):
    def test_installed_path_uses_only_injected_peer_and_all_five_scopes(self):
        output = io.StringIO()
        with contextlib.redirect_stdout(output), patch(
                "asyncio.open_connection", side_effect=AssertionError("real network forbidden")):
            self.assertEqual(main(["--offline-check"]), 0)
        result = json.loads(output.getvalue())
        self.assertEqual(result, {
            "ok": True, "simulation_only": True, "authentication": "fixture",
            "read_scopes": ["overview", "picture", "audio", "game", "light"],
            "disconnect": "cleared",
        })

    def test_default_help_does_not_launch_and_explicit_modes_route_separately(self):
        with patch("redmi_monitor.gpro_preview.main", return_value=0) as demo, patch(
                "redmi_monitor.gpro_live_read.main", return_value=0) as read:
            with contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(main([]), 0)
            demo.assert_not_called()
            read.assert_not_called()
            self.assertEqual(main(["--demo"]), 0)
            demo.assert_called_once_with([])
            read.assert_not_called()
            self.assertEqual(main(["--read-only"]), 0)
            read.assert_called_once_with([])


    def test_headless_demo_uses_public_launcher_without_tk_or_monitor(self):
        output = io.StringIO()
        with contextlib.redirect_stdout(output), patch(
                "redmi_monitor.gpro_preview.run_tk", side_effect=AssertionError("Tk forbidden")), patch(
                "asyncio.open_connection", side_effect=AssertionError("real network forbidden")):
            self.assertEqual(main(["demo", "--headless", "--scenario", "paired", "--page", "game"]), 0)
        output.getvalue().encode("ascii")
        result = json.loads(output.getvalue())
        self.assertIs(result["simulation_only"], True)
        self.assertEqual((result["scenario"], result["page"]), ("paired", "game"))
