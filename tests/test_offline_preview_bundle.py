from hashlib import sha1, sha256
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
from unittest import TestCase
from zipfile import ZipFile

from tooling import bundle_offline_preview as bundler
from tooling.verify_offline_wheel import verify_source_files
from tooling import install_offline_preview


class OfflineBundleTests(TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.readme = self.root / "README.md"
        self.readme.write_text("说明\n", encoding="utf-8")
        self.wheel = self.root / "redmi_monitor_studio-0.1.0a0-py3-none-any.whl"
        self.wheel.write_bytes(b"test bytes for a previously verified wheel")
        self.evidence = self.root / "build-evidence.json"
        self.doc = {"wheel": self.wheel.name, "sha256": sha256(self.wheel.read_bytes()).hexdigest(),
                    "record_verified": True, "byte_identical": True,
                    "source_commit": "1" * 40, "source_tree": "2" * 40, "source_snapshot_verified": True,
                    "installer_sha256": sha256(Path(install_offline_preview.__file__).read_bytes()).hexdigest(),
                    "installed_offline_check": {"ok": True, "simulation_only": True}}
        self.evidence.write_text(json.dumps(self.doc), encoding="ascii")
        self.dest = self.root / ("gprocopilot-python-preview-" + "1" * 7 + ".zip")

    def command(self, output=None):
        return [sys.executable, str(Path(bundler.__file__)), "--verified-dir", str(self.root),
                "--readme", str(self.readme), "--source-commit", "1" * 40,
                "--source-tree", "2" * 40, "--output", str(output or self.dest)]

    def test_actual_command_produces_identical_zip_and_refuses_overwrite(self):
        first = subprocess.run(self.command(), capture_output=True, check=True)
        info = json.loads(first.stdout)
        self.assertEqual(sha256(self.dest.read_bytes()).hexdigest(), info["sha256"])
        other_dir = self.root / "other"
        other_dir.mkdir()
        other = other_dir / self.dest.name
        subprocess.run(self.command(other), capture_output=True, check=True)
        self.assertEqual(other.read_bytes(), self.dest.read_bytes())
        with ZipFile(self.dest) as z:
            self.assertEqual(z.namelist(), ["README-zh.md", "SHA256SUMS", "install_offline_preview.py",
                                          "build-evidence.json", self.wheel.name])
            self.assertIsNone(z.testzip())
            self.assertEqual(z.read(self.wheel.name), self.wheel.read_bytes())
            self.assertEqual(z.read("README-zh.md"), self.readme.read_bytes())
            doc = json.loads(z.read("build-evidence.json"))
            self.assertEqual(doc["source_commit"], "1" * 40)
            self.assertFalse(doc["native_windows_verified"])
        self.assertEqual(subprocess.run(self.command(), capture_output=True).returncode, 2)
        self.assertEqual(other.read_bytes(), self.dest.read_bytes())

    def test_conflicting_evidence_and_tampered_wheel_never_create_zip(self):
        for bad in ({"source_commit": "3" * 40}, {"sha256": "0" * 64},
                    {"record_verified": False}, {"native_windows_verified": True},
                    {"source_snapshot_verified": False}, {"source_tree": None}, {"installer_sha256": "0" * 64},
                    {"wheel": "../" + self.wheel.name}):
            self.evidence.write_text(json.dumps({**self.doc, **bad}), encoding="ascii")
            self.assertEqual(subprocess.run(self.command(), capture_output=True).returncode, 2)
            self.assertFalse(self.dest.exists())

    def test_verifier_binds_metadata_to_all_snapshot_input_bytes(self):
        manifest = self.root / "source-manifest.json"
        local = {"redmi_monitor/__init__.py": b"print('hello')"}
        data = next(iter(local.values()))
        oid = sha1(b"blob " + str(len(data)).encode() + bytes([0]) + data, usedforsecurity=False).hexdigest()
        doc = {"commit": "1" * 40, "tree": "2" * 40, "blobs": {"redmi_monitor/__init__.py": oid}}
        manifest.write_text(json.dumps(doc), encoding="ascii")
        self.assertEqual(verify_source_files(local, manifest), {
            "source_commit": "1" * 40, "source_tree": "2" * 40, "source_snapshot_verified": True})
        with self.assertRaisesRegex(ValueError, "does not match"):
            verify_source_files({"redmi_monitor/__init__.py": b"print('bye')"}, manifest)
        with self.assertRaisesRegex(ValueError, "cover exactly"):
            verify_source_files({**local, "pyproject.toml": b"extra"}, manifest)
