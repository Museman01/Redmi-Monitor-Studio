from datetime import datetime, timezone
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest

from redmi_monitor.gpro_read_evidence import Scope, capture


class CompareSavedReadTests(unittest.TestCase):
    def setUp(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.saved = Path(folder.name, "saved.json")
        self.expected = Path(folder.name, "manual.json")
        captured = capture(Scope.OVERVIEW, {"volume": 40, "muted": False},
                           observed_at=datetime(2001, 1, 1, tzinfo=timezone.utc))
        self.saved.write_text(captured.to_json(), encoding="utf-8")

    def verify(self):
        return subprocess.run([sys.executable, "-m", "redmi_monitor.gpro_start", "compare-read",
                               "--report", str(self.saved), "--expected", str(self.expected)],
                              capture_output=True)

    def test_each_comparison_stays_typed_and_never_implies_physical_acceptance(self):
        self.expected.write_text('{"volume":41,"muted":false,"backlight":20}', encoding="utf-8")
        original = (self.saved.read_bytes(), self.expected.read_bytes())
        result = self.verify()
        self.assertEqual(result.returncode, 0, result.stderr)
        data = json.loads(result.stdout)
        self.assertEqual(data["comparison"], "mismatch")
        self.assertFalse(data["physical_acceptance_verified"])
        self.assertEqual({row["field"]: row["comparison"] for row in data["fields"]},
                         {"volume": "mismatch", "muted": "pass", "backlight": "unknown"})
        self.assertEqual((self.saved.read_bytes(), self.expected.read_bytes()), original)

    def test_no_mismatch_still_requires_all_requested_readings_for_pass(self):
        self.expected.write_text('{"volume":40,"muted":false}', encoding="utf-8")
        result = self.verify()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)["comparison"], "pass")
        self.expected.write_text('{"volume":40,"backlight":20}', encoding="utf-8")
        result = self.verify()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)["comparison"], "unknown")

    def test_corrupt_out_of_scope_and_duplicate_values_do_not_emit_evidence(self):
        for values in ('{"muted":0}', '{"gamma":1}', '{}', '{"volume":40,"volume":41}'):
            self.expected.write_text(values, encoding="utf-8")
            result = self.verify()
            self.assertEqual((result.returncode, result.stdout), (2, b""))
        self.expected.write_text('{"volume":40}', encoding="utf-8")
        report = json.loads(self.saved.read_bytes())
        report["endpoint"] = "never echo this"
        self.saved.write_text(json.dumps(report), encoding="utf-8")
        result = self.verify()
        self.assertEqual((result.returncode, result.stdout), (2, b""))
        self.assertNotIn(b"never echo this", result.stderr)
