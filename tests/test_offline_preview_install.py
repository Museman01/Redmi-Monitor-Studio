from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from tooling.install_offline_preview import verify_bundle


class InstallBundleTests(unittest.TestCase):
    def test_manifest_restricts_filename_and_checks_exact_bytes(self):
        with TemporaryDirectory() as tmp:
            folder = Path(tmp)
            wheel = folder / "redmi_monitor_studio-0.1.0a0-py3-none-any.whl"
            manifest = folder / "SHA256SUMS"
            data = b"example wheel bytes"
            wheel.write_bytes(data)
            digest = sha256(data).hexdigest()
            manifest.write_text(f"{digest}  {wheel.name}\n", encoding="ascii")
            self.assertEqual(verify_bundle(folder), (wheel.name, data))
            wheel.write_bytes(data + b" ")
            with self.assertRaisesRegex(ValueError, "checksum"):
                verify_bundle(folder)
            manifest.write_text(f"{digest}  ../{wheel.name}\n", encoding="ascii")
            with self.assertRaisesRegex(ValueError, "one preview wheel"):
                verify_bundle(folder)
