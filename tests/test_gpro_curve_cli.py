import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
from unittest import TestCase

from redmi_monitor.gpro_brightness_policy import CurvePoint, encode_store


class CurveCliTests(TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.source = Path(directory.name, "curves.json")
        self.target = Path(directory.name, "reset.json")
        point = (CurvePoint(.5, 60),)
        self.raw = encode_store({"fixture": {"sdr": point, "hdr": point}, "other": {"sdr": point}})
        self.source.write_text(self.raw, encoding="utf-8")

    def cli(self, *commands, bucket="sdr"):
        return subprocess.run([sys.executable, "-m", "redmi_monitor.gpro_start",
                               "brightness-curve", "--file", str(self.source), "--display", "fixture",
                               "--bucket", bucket, *commands], capture_output=True)

    def test_show_and_reset_new_file_only(self):
        show = self.cli("show")
        self.assertEqual(show.returncode, 0)
        data = json.loads(show.stdout)
        self.assertEqual(data["comparison"][2]["saved"], 60)
        self.assertNotEqual(data["comparison"][2]["default"], 60)
        self.assertNotIn(b"fixture", show.stdout)
        self.assertEqual(self.cli("reset", str(self.target)).returncode, 0)
        baseline = json.loads(self.raw)
        baseline["displays"]["fixture"]["sdr"] = []
        self.assertEqual(json.loads(self.target.read_bytes()), baseline)
        self.assertEqual(self.source.read_text(), self.raw)
        self.assertEqual(self.cli("reset", str(self.target)).returncode, 2)
        self.assertEqual(self.cli("reset", str(self.source)).returncode, 2)

    def test_reset_copy_can_clear_curve_with_unstable_interpolation(self):
        fixture = json.loads(self.raw)
        fixture["displays"]["fixture"]["sdr"] = [
            {"internalBrightness": 0.0, "backlight": 30},
            {"internalBrightness": 5e-324, "backlight": 60},
        ]
        original = json.dumps(fixture).encode()
        self.source.write_bytes(original)
        self.assertEqual(self.cli("show").returncode, 2)
        result = self.cli("reset", str(self.target))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(len(json.loads(result.stdout)["default_curve"]), 5)
        fixture["displays"]["fixture"]["sdr"] = []
        self.assertEqual(json.loads(self.target.read_bytes()), fixture)
        self.assertEqual(self.source.read_bytes(), original)

    def test_corrupt_or_unknown_curve_not_rewritten(self):
        self.source.write_text('{"displays":{"fixture":{"sdr":[{"internalBrightness":0.1,"backlight":0}]}}}')
        before = self.source.read_bytes()
        self.assertEqual(self.cli("reset", str(self.target)).returncode, 2)
        self.assertFalse(self.target.exists())
        self.assertEqual(self.source.read_bytes(), before)
        self.source.write_text('{"displays":{"fixture":{"future":[]}}}')
        self.assertEqual(self.cli("show").returncode, 2)
        self.source.write_text('{"displays":{},"displays":{}}')
        self.assertEqual(self.cli("show").returncode, 2)

    def test_add_sample_actual_cli_merges_only_selected_curve_and_never_overwrites(self):
        original = self.source.read_bytes()
        result = self.cli("add-sample", str(self.target), "--internal-percent", "51", "--backlight", "72")
        self.assertEqual(result.returncode, 0, result.stderr)
        report = json.loads(result.stdout)
        self.assertEqual(report["sample"]["after"], 72)
        self.assertNotEqual(report["sample"]["before"], 72)
        self.assertEqual(report["new_sample_count"], 1)
        updated = json.loads(self.target.read_bytes())
        baseline = json.loads(original)
        baseline["displays"]["fixture"]["sdr"] = [{"internalBrightness": 0.51, "backlight": 72}]
        self.assertEqual(updated, baseline)
        self.assertEqual(self.source.read_bytes(), original)
        first = self.target.read_bytes()
        self.assertEqual(self.cli("add-sample", str(self.target), "--internal-percent", "50", "--backlight", "80").returncode, 2)
        self.assertEqual(self.target.read_bytes(), first)

    def test_add_sample_can_repair_an_unstable_selected_curve(self):
        fixture = json.loads(self.raw)
        fixture["displays"]["fixture"]["sdr"] = [
            {"internalBrightness": 0.0, "backlight": 5},
            {"internalBrightness": 5e-324, "backlight": 6},
        ]
        original = json.dumps(fixture).encode()
        self.source.write_bytes(original)
        result = self.cli("add-sample", str(self.target), "--internal-percent", "0", "--backlight", "10")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)["sample"],
                         {"internal_percent": 0.0, "before": None, "after": 10})
        fixture["displays"]["fixture"]["sdr"] = [{"internalBrightness": 0.0, "backlight": 10}]
        self.assertEqual(json.loads(self.target.read_bytes()), fixture)
        self.assertEqual(self.source.read_bytes(), original)

    def test_add_sample_enforces_monotonic_calibration_in_selected_hdr_bucket(self):
        fixture = json.loads(self.raw)
        fixture["displays"]["fixture"]["hdr"] = [
            {"internalBrightness": 0.2, "backlight": 80},
            {"internalBrightness": 0.5, "backlight": 90},
            {"internalBrightness": 0.8, "backlight": 95},
        ]
        original = json.dumps(fixture).encode()
        self.source.write_bytes(original)
        result = self.cli("add-sample", str(self.target), "--internal-percent", "51",
                          "--backlight", "50", bucket="hdr")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)["sample"]["after"], 50)
        fixture["displays"]["fixture"]["hdr"] = [
            {"internalBrightness": 0.2, "backlight": 50},
            {"internalBrightness": 0.51, "backlight": 50},
            {"internalBrightness": 0.8, "backlight": 95},
        ]
        self.assertEqual(json.loads(self.target.read_bytes()), fixture)
        self.assertEqual(self.source.read_bytes(), original)

    def test_add_sample_rejects_out_of_range_or_nonfinite_values_without_output(self):
        for pct, level in (("nan", "50"), ("inf", "50"), ("101", "50"), ("50", "0"), ("50", "101")):
            result = self.cli("add-sample", str(self.target), "--internal-percent", pct, "--backlight", level)
            self.assertEqual(result.returncode, 2)
            self.assertEqual(result.stdout, b"")
            self.assertFalse(self.target.exists())
