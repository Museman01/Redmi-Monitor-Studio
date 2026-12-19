from contextlib import redirect_stderr, redirect_stdout
from dataclasses import replace
from hashlib import sha256
from io import StringIO
import json
import os
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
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

    def test_windows_path_and_descriptor_timestamps_are_compatible(self):
        actual = self.path.stat()
        fields = {name: getattr(actual, name) for name in
                  ("st_mode", "st_dev", "st_ino", "st_size", "st_mtime_ns")}
        by_path = SimpleNamespace(**fields, st_birthtime_ns=100, st_ctime_ns=100)
        by_fd = SimpleNamespace(**fields, st_birthtime_ns=100, st_ctime_ns=200)

        def changed(snapshot, **updates):
            return SimpleNamespace(**(vars(snapshot) | updates))

        cases = (
            ("stable", by_path, by_fd, by_fd, self.synthetic_pin, None),
            ("replaced before read", by_path, changed(by_fd, st_ino=by_fd.st_ino + 1),
             by_fd, self.synthetic_pin, "changed before hashing"),
            ("same-size replacement", changed(by_path, st_ino=by_path.st_ino + 1),
             by_fd, by_fd, self.synthetic_pin, "changed while hashing"),
            ("descriptor metadata change", by_path, by_fd, changed(by_fd, st_ctime_ns=300),
             self.synthetic_pin, "changed while hashing"),
            ("descriptor growth", by_path, by_fd, changed(by_fd, st_size=by_fd.st_size + 1),
             self.synthetic_pin, "changed while hashing"),
            ("wrong digest", by_path, by_fd, by_fd, replace(self.synthetic_pin, sha256="0" * 64),
             "SHA-256 does not match"),
        )
        for label, path_after, fd_before, fd_after, pin, error in cases:
            with (self.subTest(label=label),
                  patch("redmi_monitor.gpro_provision._WINDOWS", True),
                  patch.object(Path, "lstat", side_effect=[by_path, path_after]),
                  patch("redmi_monitor.gpro_provision.os.fstat", side_effect=[fd_before, fd_after])):
                if error is None:
                    verify_local_apk(self.path, pin)
                else:
                    with self.assertRaisesRegex(ValueError, error):
                        verify_local_apk(self.path, pin)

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
