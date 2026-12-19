from contextlib import redirect_stderr, redirect_stdout
from dataclasses import replace
from hashlib import sha256
from io import StringIO
import json
import os
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase
from unittest.mock import patch

from redmi_monitor import gpro_agent_apk_cli
from redmi_monitor.gpro_provision import PINNED_AGENT, verify_local_apk
from redmi_monitor.gpro_start import main


class VerifyAgentApkTests(TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name)
        self.path = self.folder / "synthetic.apk"
        self.data = b"not an APK; deliberately synthetic bytes"
        self.path.write_bytes(self.data)
        self.synthetic_pin = replace(PINNED_AGENT, size_bytes=len(self.data),
                                     sha256=sha256(self.data).hexdigest())

    def test_pinned_metadata_and_no_user_override(self):
        self.assertEqual(PINNED_AGENT.size_bytes, 65_963)
        self.assertEqual(PINNED_AGENT.sha256, "2cbb9583207e5d4beb1592322fa42d1a5ae097c711769a847cf4ed05f58d3dcc")
        with redirect_stderr(StringIO()), self.assertRaises(SystemExit) as raised:
            main(["verify-agent-apk", "--file", str(self.path), "--sha256", self.synthetic_pin.sha256])
        self.assertEqual(raised.exception.code, 2)
        with redirect_stderr(err := StringIO()), redirect_stdout(out := StringIO()):
            self.assertEqual(main(["verify-agent-apk", "--file", str(self.path)]), 2)
        self.assertEqual(out.getvalue(), "")
        self.assertNotIn(str(self.path), err.getvalue())

    def test_actual_launcher_matches_only_injected_pin(self):
        with patch.object(gpro_agent_apk_cli, "PINNED_AGENT", self.synthetic_pin), (
            redirect_stdout(out := StringIO())
        ):
            self.assertEqual(main(["verify-agent-apk", "--file", str(self.path)]), 0)
        doc = json.loads(out.getvalue())
        self.assertTrue(doc["matched_embedded_release_pin"])
        self.assertFalse(doc["signature_verified"])
        self.assertEqual((doc["pinned_tag"], doc["pinned_version_code"], doc["size_bytes"]),
                         ("v2.0", 12, len(self.data)))
        self.assertEqual(self.path.read_bytes(), self.data)
        self.path.write_bytes(b"X" + self.data[1:])
        with patch.object(gpro_agent_apk_cli, "PINNED_AGENT", self.synthetic_pin), redirect_stderr(StringIO()):
            self.assertEqual(main(["verify-agent-apk", "--file", str(self.path)]), 2)

    def test_refuses_large_or_non_regular_file_before_open(self):
        large = self.folder / "large.apk"
        with large.open("wb") as handle:
            handle.truncate(16 * 1024 * 1024 + 1)
        with patch("redmi_monitor.gpro_provision.os.open", side_effect=AssertionError("must not open")):
            with self.assertRaises(ValueError):
                verify_local_apk(large, replace(self.synthetic_pin, size_bytes=None))
            with self.assertRaises(ValueError):
                verify_local_apk(self.folder, self.synthetic_pin)

    def test_posix_fifo_rejected_without_opening(self):
        if not hasattr(os, "mkfifo"):
            self.skipTest("FIFO creation unavailable")
        fifo = self.folder / "pipe.apk"
        os.mkfifo(fifo)
        with patch("redmi_monitor.gpro_provision.os.open", side_effect=AssertionError("must not open")):
            with self.assertRaises(ValueError):
                verify_local_apk(fifo, self.synthetic_pin)

    def test_original_leaf_link_rejected_before_opening(self):
        link = self.folder / "link.apk"
        try:
            link.symlink_to(self.path)
        except (OSError, NotImplementedError) as exc:
            self.skipTest(f"symlink creation unavailable: {type(exc).__name__}")
        with patch("redmi_monitor.gpro_provision.os.open", side_effect=AssertionError("must not open")):
            with self.assertRaises(ValueError):
                verify_local_apk(link, self.synthetic_pin)

    def test_appended_during_hash_rejected_without_reading_past_original_size(self):
        read = os.read

        def mutate_after_read(fd, count):
            data = read(fd, count)
            with self.path.open("ab") as handle:
                handle.write(b"new bytes")
            return data

        with patch("redmi_monitor.gpro_provision.os.read", side_effect=mutate_after_read) as reads:
            with self.assertRaisesRegex(ValueError, "changed while hashing"):
                verify_local_apk(self.path, self.synthetic_pin)
        reads.assert_called_once()
        self.assertEqual(reads.call_args.args[1], len(self.data))
