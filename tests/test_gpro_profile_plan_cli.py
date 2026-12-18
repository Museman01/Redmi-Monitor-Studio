import contextlib
import io
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from redmi_monitor.gpro_start import main


class SavedProfilePlanTests(unittest.TestCase):
    def test_saved_profile_analysis_rejects_wrong_signal_without_changes(self):
        config = dict(profiles=[dict(id="p", name="Profile", updatedAt=0, settings=dict(
            pictureMode=0, lightSensor=False, backlight=1, brightness=0, contrast=20, saturation=30,
            hue=40, sharpness=50, colorTemp=1, localDimming=1, dynamicDefinition=1, responseTime=2,
            colorSpace=0, freesync=False))], rules=[], applicationIncomplete=False)
        data = json.dumps(config).encode()
        with TemporaryDirectory() as folder, patch(
                "socket.socket", side_effect=AssertionError("no connection allowed")):
            path = Path(folder, "local.json")
            path.write_bytes(data)
            args = ["profile-plan", "--file", str(path), "--profile", "p", "--source", "dp", "--signal"]
            for signal, matches in (("sdr", True), ("hdr", False)):
                with self.subTest(signal=signal), contextlib.redirect_stdout(io.StringIO()) as capture:
                    self.assertEqual(main([*args, signal]), 0)
                    report = json.loads(capture.getvalue())
                    self.assertIs(report["simulation_only"], True)
                    self.assertIs(report["hardware_verified"], False)
                    self.assertIs(report["profile_matches_assumed_signal"], matches)
                    if matches:
                        self.assertEqual(report["ordered_fields"][:2], ["freesync", "pictureMode"])
                        self.assertNotIn("backlight", report["ordered_fields"])
                        self.assertIn("backlight", report["skipped_fields"])
                    else:
                        self.assertEqual(report["ordered_fields"], [])
            with contextlib.redirect_stdout(io.StringIO()) as capture:
                self.assertEqual(main([*args, "sdr", "--include-backlight"]), 0)
                self.assertIn("backlight", json.loads(capture.getvalue())["ordered_fields"])
            self.assertEqual(path.read_bytes(), data)
