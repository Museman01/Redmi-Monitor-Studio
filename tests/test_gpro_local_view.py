import contextlib
import io
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from redmi_monitor.gpro_start import main


class LocalViewTests(unittest.TestCase):
    def test_reads_actual_file_with_overlaps_and_no_side_effects(self):
        settings = dict(pictureMode=0, lightSensor=False, backlight=30, brightness=40, contrast=50,
                        saturation=60, hue=50, sharpness=50, colorTemp=1, localDimming=1,
                        dynamicDefinition=1, responseTime=2, colorSpace=0)
        profile = dict(id="p", name="夜间", updatedAt=0, settings=settings)
        rule = dict(id="first", profileID="p", enabled=True, window=dict(startMinute=1380, endMinute=60))
        config = dict(profiles=[profile], rules=[rule, {**rule, "id": "second"}],
                      applicationIncomplete=False)
        raw = json.dumps(config).encode()
        with TemporaryDirectory() as tmp, contextlib.redirect_stdout(io.StringIO()) as out, patch(
                "socket.socket", side_effect=AssertionError("no network")), patch(
                "redmi_monitor.gpro_local_view._display", side_effect=AssertionError("no window")):
            path = Path(tmp, "profiles.json")
            path.write_bytes(raw)
            self.assertEqual(main(["local-view", "--file", str(path), "--headless"]), 0)
            self.assertEqual(path.read_bytes(), raw)
            report = json.loads(out.getvalue().encode("ascii"))
            self.assertIs(report["local_only"], True)
            self.assertEqual(report["profiles"][0]["name"], "夜间")
            self.assertEqual([row["priority"] for row in report["rules"]], [1, 2])
            self.assertEqual(report["rules"][0]["overlaps"], ["second"])
            self.assertTrue(report["rules"][0]["overnight"])

    def test_missing_or_corrupt_selected_file_never_creates_or_overwrites(self):
        with TemporaryDirectory() as tmp, contextlib.redirect_stderr(io.StringIO()):
            path = Path(tmp, "profiles.json")
            args = ["local-view", "--file", str(path), "--headless"]
            self.assertEqual(main(args), 2)
            self.assertFalse(path.exists())
            path.write_bytes(b"broken")
            self.assertEqual(main(args), 2)
            self.assertEqual(path.read_bytes(), b"broken")

    def test_selected_file_removed_or_replaced_during_open_is_rejected(self):
        import os
        from redmi_monitor.gpro_local_view import inspect_local
        original_open = os.open
        with TemporaryDirectory() as tmp:
            path = Path(tmp, "profiles.json")
            other = Path(tmp, "other.json")
            payload = b'{"profiles":[],"rules":[],"applicationIncomplete":false}'
            other.write_bytes(payload)
            for kind in ("removed", "symlink", "replaced"):
                with self.subTest(kind=kind):
                    path.unlink(missing_ok=True)
                    path.write_bytes(payload)
                    replacement = Path(tmp, "replacement.json")
                    replacement.write_bytes(payload)

                    def change(selected, flags):
                        if kind == "removed":
                            path.unlink()
                        elif kind == "symlink":
                            path.unlink()
                            path.symlink_to(other)
                        else:
                            replacement.replace(path)
                        return original_open(selected, flags)

                    with patch("redmi_monitor.gpro_profile_store.os.open", side_effect=change):
                        with self.assertRaises(ValueError):
                            inspect_local(path)
            self.assertEqual(other.read_bytes(), payload)

    def test_mixed_separator_unc_is_rejected_before_open(self):
        import argparse
        from redmi_monitor.gpro_local_path import local_path
        for value in (r"/\server\share\profiles.json", r"\/server/share/profiles.json",
                      r"\\server\share\profiles.json", "//server/share/profiles.json"):
            with self.subTest(value=value), self.assertRaises(argparse.ArgumentTypeError):
                local_path(value)
