import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
from unittest import TestCase


class LocalUpdateCheckTests(TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.path = Path(directory.name, "latest.json")
        self.payload = dict(schema_version=1, version="2.0.0", tag_name="v2.0.0",
                            title="新版", body="private text fixture",
                            html_url="https://github.com/silence1422/GProCopilot/releases/tag/v2.0.0",
                            download_url="https://github.com/silence1422/GProCopilot/releases/download/v2.0.0/app.dmg",
                            sha256="a" * 64)
        self.path.write_text(json.dumps(self.payload), encoding="utf-8")

    def check(self, *extra):
        return subprocess.run([sys.executable, "-m", "redmi_monitor.gpro_start", "update-check",
                               "--manifest", str(self.path), "--current-version", "1.0.6",
                               "--now", "100000", *extra], capture_output=True)

    def test_manual_available_and_automatic_ignore_with_no_manifest_echo(self):
        before = self.path.read_bytes()
        result = self.check("--ignored-version", "2.0")
        self.assertEqual(result.returncode, 0)
        self.assertEqual(json.loads(result.stdout)["status"], "available")
        self.assertTrue(json.loads(result.stdout)["asset_has_eligible_metadata"])
        self.assertNotIn(b"https:", result.stdout)
        self.assertNotIn(b"private text", result.stdout)
        result = self.check("--automatic", "--ignored-version", "2.0")
        self.assertEqual(json.loads(result.stdout)["reason"], "ignored_version")
        self.assertEqual(json.loads(result.stdout)["status"], "idle")
        self.assertEqual(self.path.read_bytes(), before)

    def test_policy_skips_without_loading_and_manual_rejects_bad_file(self):
        self.path.unlink()
        self.assertEqual(json.loads(self.check("--automatic", "--rate-limit-until",
                                               "100001").stdout)["reason"], "rate_limit")
        self.assertEqual(json.loads(self.check("--automatic", "--last-checked-at",
                                               "99999").stdout)["reason"], "check_interval")
        self.assertEqual(json.loads(self.check("--automatic", "--auto-disabled").stdout)["reason"],
                         "automatic_disabled")
        self.assertEqual(self.check().returncode, 2)
        self.assertFalse(self.path.exists())

    def test_metadata_without_digest_and_equal_or_old_version(self):
        del self.payload["sha256"]
        self.path.write_text(json.dumps(self.payload), encoding="utf-8")
        available = json.loads(self.check().stdout)
        self.assertEqual(available["status"], "available")
        self.assertFalse(available["asset_has_eligible_metadata"])
        for installed in ("2.0.0", "3.0.0"):
            with self.subTest(installed=installed):
                result = self.check("--current-version", installed)
                self.assertEqual(result.returncode, 0)
                self.assertEqual(json.loads(result.stdout)["status"], "up_to_date")

    def test_nonfinite_clock_is_rejected_even_when_disabled_or_manual(self):
        for extra in (("--now", "nan"), ("--last-checked-at", "inf"),
                      ("--rate-limit-until", "nan", "--automatic", "--auto-disabled")):
            with self.subTest(extra=extra):
                result = self.check(*extra)
                self.assertEqual((result.returncode, result.stdout), (2, b""))

    def test_prerelease_corrupt_and_unsafe_inputs(self):
        self.payload.update(version="2.0-beta1", tag_name="v2.0-beta1")
        self.path.write_text(json.dumps(self.payload), encoding="utf-8")
        result = self.check()
        self.assertEqual(json.loads(result.stdout)["reason"], "no_stable_release")
        self.payload["download_url"] = "https://example.invalid/download"
        bad = json.dumps(self.payload).encode()
        self.path.write_bytes(bad)
        result = self.check()
        self.assertEqual((result.returncode, result.stdout), (2, b""))
        self.assertEqual(self.path.read_bytes(), bad)
