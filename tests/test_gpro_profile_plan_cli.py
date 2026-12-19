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

    def test_saved_values_comparison_respects_applicability_order_and_gating(self):
        base = dict(pictureMode=0, lightSensor=False, backlight=1, brightness=78, contrast=20,
                    saturation=30, hue=40, sharpness=50, colorTemp=1, localDimming=1,
                    dynamicDefinition=1, responseTime=2, colorSpace=0, freesync=False,
                    rgbGains={"red": 1024, "green": 1024, "blue": 1024, "note": "local metadata"},
                    privateExtension="not for output")
        target = dict(base, pictureMode=12, lightSensor=True, backlight=2, brightness=0,
                      saturation=30, colorTemp=3, hdrToneMapping=2,
                      rgbGains={"red": 524, "green": 1024, "blue": 1524, "note": "hidden"})
        config = dict(profiles=[dict(id="from", name="Private name", updatedAt=0, settings=base),
                                dict(id="to", name="Edited", updatedAt=0, settings=target)],
                      rules=[], applicationIncomplete=False)
        with TemporaryDirectory() as folder, patch(
                "socket.socket", side_effect=AssertionError("no connection allowed")):
            path = Path(folder, "profiles.json")
            data = json.dumps(config).encode()
            path.write_bytes(data)
            args = ["profile-plan", "--file", str(path), "--profile", "to", "--source", "hdmi1",
                    "--from-profile", "from", "--signal"]
            with contextlib.redirect_stdout(io.StringIO()) as capture:
                self.assertEqual(main([*args, "hdr"]), 0)
            report = json.loads(capture.getvalue())
            self.assertEqual(report["comparison_basis"], "saved_values_only_not_a_write_filter")
            self.assertEqual(report["baseline_saved_mode_signal_family"], "sdr")
            rows = report["field_comparisons"]
            self.assertEqual([row["field"] for row in rows], report["ordered_fields"])
            by_id = {row["field"]: row for row in rows}
            self.assertEqual(by_id["brightness"], {"field": "brightness", "status": "changed",
                                                   "saved_baseline": 78, "saved_target": 0})
            self.assertEqual(by_id["saturation"]["status"], "unchanged")
            self.assertIs(by_id["freesync"]["saved_target"], False)
            self.assertNotIn("backlight", by_id)
            self.assertEqual(by_id["rgbGains"], {"field": "rgbGains",
                "status": "baseline_not_applicable_or_unset",
                "saved_target": {"red": 524, "green": 1024, "blue": 1524}})
            self.assertEqual(by_id["hdrToneMapping"]["status"], "baseline_not_applicable_or_unset")
            for private in ("hidden", "local metadata", "Private name", "privateExtension"):
                self.assertNotIn(private, capture.getvalue())
            with contextlib.redirect_stdout(io.StringIO()) as capture:
                self.assertEqual(main([*args, "hdr", "--include-backlight"]), 0)
                result = {row["field"]: row for row in json.loads(capture.getvalue())["field_comparisons"]}
                self.assertEqual(result["backlight"]["status"], "changed")
            with contextlib.redirect_stdout(io.StringIO()) as capture:
                self.assertEqual(main([*args, "sdr"]), 0)
                self.assertEqual(json.loads(capture.getvalue())["field_comparisons"], [])
            with contextlib.redirect_stderr(io.StringIO()):
                rejected = [*args]
                rejected[rejected.index("from")] = "absent"
                self.assertEqual(main([*rejected, "hdr"]), 2)
                config["profiles"].append(config["profiles"][0])
                duplicate = json.dumps(config).encode()
                self.assertEqual(path.read_bytes(), data)
                path.write_bytes(duplicate)
                self.assertEqual(main([*args, "hdr"]), 2)
                self.assertEqual(path.read_bytes(), duplicate)
