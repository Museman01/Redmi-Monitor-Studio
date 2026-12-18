"""Verified wheel retention is explicit and cannot replace a previous file."""
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase

from tooling.verify_offline_wheel import retain_verified_wheel


class WheelRetentionTests(TestCase):
    def test_new_and_existing_wheel_content(self):
        with TemporaryDirectory() as tmp:
            folder = Path(tmp)
            wheel = folder / "checkpoint.whl"
            retain_verified_wheel(folder, wheel.name, b"verified")
            self.assertEqual(wheel.read_bytes(), b"verified")
            with self.assertRaises(FileExistsError):
                retain_verified_wheel(folder, wheel.name, b"different")
            self.assertEqual(wheel.read_bytes(), b"verified")
            self.assertEqual(sorted(folder.iterdir()), [wheel])

    def test_never_creates_missing_output_directory(self):
        with TemporaryDirectory() as tmp:
            destination = Path(tmp) / "missing"
            with self.assertRaises(ValueError):
                retain_verified_wheel(destination, "checkpoint.whl", b"verified")
            self.assertFalse(destination.exists())
