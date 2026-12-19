from datetime import datetime, timedelta, timezone
import unittest

from redmi_monitor import gpro_log_policy as log


AT = datetime(2026, 12, 18, 20, 37, 12, 987654, timezone(timedelta(hours=8)))


class LogPolicyTests(unittest.TestCase):
    def test_exact_timestamp_and_level(self):
        self.assertEqual(log.format_line(log.LogLevel.ERROR, "Control", "write failed", at=AT),
                         "[2026-12-18 20:37:12.987] [ERROR] [Control] write failed")

    def test_event_line_breaks_and_module_brackets(self):
        line = log.format_line(log.LogLevel.WARN, "Test]\n[INFO", "left\r\nnext\u2028after\x1b", at=AT)
        self.assertTrue(line.endswith("[Test) (INFO] left  next after "))
        self.assertEqual(len(line.splitlines()), 1)

    def test_explicit_masking_handles_overlap_and_literal_regex(self):
        line = log.format_line(log.LogLevel.WARN, "FAKE.example[1]", "FAKE.example[1] FAKE.example[1] short.",
                               at=AT, redact_literals=["", "FAKE.example", "FAKE.example[1]", "short."])
        self.assertNotIn("FAKE.example", line)
        self.assertNotIn("short.", line)
        self.assertTrue(line.endswith("[(REDACTED)] [REDACTED] [REDACTED] [REDACTED]"))

    def test_rotate_only_above_limit(self):
        self.assertEqual(log.plan_append(6, "ok", limit=9), log.AppendPlan(False, b"ok\n", 9))
        self.assertEqual(log.plan_append(7, "ok", limit=9), log.AppendPlan(True, b"ok\n", 3))
        self.assertEqual(log.MAX_FILE_BYTES, 2 * 1024 * 1024)
        self.assertEqual((log.CURRENT_LOG, log.ARCHIVE_LOG), ("runtime.log", "runtime.1.log"))

    def test_oversized_records_keep_complete_utf8_and_newline(self):
        self.assertEqual(log.plan_append(0, "桃桃", limit=6).payload, "桃\n".encode())
        self.assertEqual(log.plan_append(0, "x", limit=1).payload, b"\n")
        for bad in (-1, True):
            with self.assertRaises(ValueError):
                log.plan_append(bad, "word")

    def test_legacy_trim_tail_discards_partial_lines(self):
        tail = b"edge\nrecent\npart"
        self.assertEqual(log.take_legacy_tail(tail, original_size=50, limit=len(tail)), b"recent\n")
        self.assertEqual(log.take_legacy_tail(b"abcdef", original_size=10, limit=6), b"")
        self.assertEqual(log.take_legacy_tail(tail, original_size=len(tail), limit=30), tail)
        with self.assertRaises(ValueError):
            log.take_legacy_tail(b"improper", original_size=200, limit=20)

    def test_legacy_time_only_detected_at_start(self):
        self.assertTrue(log.is_time_only_legacy(b"[17:52:34] legacy"))
        self.assertFalse(log.is_time_only_legacy(b"[2026-12-18 17:52:34.000] modern"))
        self.assertFalse(log.is_time_only_legacy(b"prefix [17:52:34] legacy"))

    def test_export_last_400_and_final_newline(self):
        lines = ()
        for i in range(405):
            lines = log.remember_line(lines, f"entry {i}")
        export = log.export_log(lines)
        self.assertEqual(len(export.splitlines()), 400)
        self.assertTrue(export.startswith(b"entry 5\n"))
        self.assertTrue(export.endswith(b"entry 404\n"))
        self.assertEqual(log.export_log(()), b"\n")


if __name__ == "__main__":
    unittest.main()
