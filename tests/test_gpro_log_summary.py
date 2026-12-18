from datetime import datetime
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
from unittest import TestCase

from redmi_monitor.gpro_log_policy import LogLevel, MAX_FILE_BYTES, format_line


class LogSummaryTests(TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.path = self.root / "runtime.log"

    def cli(self, path=None):
        return subprocess.run([sys.executable, "-m", "redmi_monitor.gpro_start", "log-summary",
                               "--file", str(self.path if path is None else path)], capture_output=True)

    def test_actual_launcher_counts_without_echoing_private_lines_or_timestamps(self):
        records = [format_line(level, "private-module", "credential-token", at=datetime(2026, 12, 20))
                   for level in LogLevel]
        raw = ("\n".join(records) + "\n[12:22:33] legacy token\ngarbage\nincomplete").encode()
        self.path.write_bytes(raw)
        result = self.cli()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout), {
            "levels": {"INFO": 1, "WARN": 1, "ERROR": 1}, "legacy_lines": 1,
            "unclassified_lines": 1, "tail_only": False, "partial_tail_omitted": True})
        self.assertNotIn(b"credential", result.stdout)
        self.assertNotIn(b"private-module", result.stdout)
        self.assertNotIn(b"2026", result.stdout)
        self.assertEqual(self.path.read_bytes(), raw)

    def test_tail_limit_and_refuse_symlink_non_log(self):
        last = format_line(LogLevel.WARN, "a", "secret", at=datetime(2026, 12, 20)).encode()
        self.path.write_bytes(b"x" * (MAX_FILE_BYTES + 100) + b"\n" + last + b"\n")
        result = json.loads(self.cli().stdout)
        self.assertTrue(result["tail_only"])
        self.assertEqual(result["levels"]["WARN"], 1)
        self.assertEqual(result["unclassified_lines"], 0)
        self.assertEqual(self.cli(self.root / "other.log").returncode, 2)

    def test_incomplete_record_and_oversized_record_without_newline(self):
        self.path.write_bytes(b"[2026-12-19 07:00:00.000] [WARN] [incomplete" + bytes([10]))
        result = json.loads(self.cli().stdout)
        self.assertEqual(result["levels"]["WARN"], 0)
        self.assertEqual(result["unclassified_lines"], 1)

        self.path.write_bytes(b"x" * (MAX_FILE_BYTES + 1))
        result = json.loads(self.cli().stdout)
        self.assertTrue(result["tail_only"])
        self.assertTrue(result["partial_tail_omitted"])
        self.assertEqual(result["unclassified_lines"], 0)

    def test_refuses_symbolic_link(self):
        self.path.write_bytes(b"log")
        pointer = self.root / "runtime.1.log"
        try:
            pointer.symlink_to(self.path)
        except (OSError, NotImplementedError) as exc:
            self.skipTest(f"Creating a symlink is unavailable: {type(exc).__name__}")
        self.assertEqual(self.cli(pointer).returncode, 2)
