from contextlib import redirect_stdout
from io import StringIO
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from redmi_monitor.gpro_start import main


class ProfileCaptureCliTests(unittest.TestCase):
    def test_complete_fixture_import_roundtrip(self):
        with TemporaryDirectory() as folder:
            prior = Path(folder, "profile-library.json")
            artifact = Path(folder, "captured-fixture.json")
            command = [sys.executable, "-m", "redmi_monitor.gpro_start"]
            run = subprocess.run([*command, "capture-profile-fixture", str(artifact), "--include-backlight"],
                                 capture_output=True, check=True)
            self.assertEqual(json.loads(run.stdout), {"simulation_only": True, "settings_file_written": True,
                                                      "scenario": "hdr-custom", "backlight_included": True})
            raw = artifact.read_bytes()
            settings = json.loads(raw)
            self.assertEqual(settings["pictureMode"], 15)
            self.assertEqual(settings["hdrToneMapping"], 0)
            self.assertEqual(settings["dynamicDefinition"], 3)
            self.assertEqual(settings["rgbGains"], {"red": 600, "green": 700, "blue": 800})
            self.assertEqual(settings["backlight"], 75)
            self.assertIs(settings["freesync"], True)
            self.assertNotIn("inputSource", settings)
            self.assertNotIn("simulation_only", settings)
            self.assertFalse(prior.exists())
            subprocess.run([*command, "profiles", "--file", str(prior), "import", "sim-demo",
                            "Simulated fixture", str(artifact)], capture_output=True, check=True)
            doc = json.loads(prior.read_bytes())
            self.assertEqual(doc["profiles"][0]["settings"], settings)
            self.assertEqual(doc["rules"], [])
            self.assertEqual(artifact.read_bytes(), raw)

    def test_missing_or_stale_fixture_and_existing_path_are_never_published(self):
        with TemporaryDirectory() as folder, patch(
                "asyncio.open_connection", side_effect=AssertionError("no monitor connection")):
            path = Path(folder, "fixture.json")
            for scenario in ("incomplete", "source-changed"):
                with self.subTest(scenario=scenario):
                    result = subprocess.run(
                        [sys.executable, "-m", "redmi_monitor.gpro_start", "capture-profile-fixture",
                         str(path), "--scenario", scenario], capture_output=True)
                    self.assertEqual((result.returncode, result.stdout), (2, b""))
                    self.assertFalse(path.exists())
            with redirect_stdout(StringIO()) as out:
                self.assertEqual(main(["capture-profile-fixture", str(path)]), 0)
            self.assertFalse(json.loads(out.getvalue())["backlight_included"])
            before = path.read_bytes()
            self.assertNotIn("backlight", json.loads(before))
            result = subprocess.run([sys.executable, "-m", "redmi_monitor.gpro_start",
                                     "capture-profile-fixture", str(path)], capture_output=True)
            self.assertEqual((result.returncode, result.stdout), (2, b""))
            self.assertEqual(path.read_bytes(), before)
