import contextlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from redmi_monitor.gpro_start import main

_SETTINGS = dict(pictureMode=0,lightSensor=False,backlight=30,brightness=40,contrast=50,
  saturation=60,hue=50,sharpness=50,colorTemp=1,localDimming=1,dynamicDefinition=1,responseTime=2,colorSpace=0)


class LocalProfilesTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.path = Path(temp.name, "selection.json")
        self.source = Path(temp.name, "incoming.json")
        self.source.write_text(json.dumps(_SETTINGS), encoding="utf-8")

    def cli(self, *args):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err), patch(
                "asyncio.open_connection", side_effect=AssertionError("profiles never contact a monitor")):
            result = main(["profiles", "--file", str(self.path), *args])
        return result, json.loads(out.getvalue()) if out.getvalue() else None

    def test_durable_import_rule_readout_disable_and_confirmed_remove_without_device(self):
        self.assertEqual(self.cli("list")[1]["profiles"], [])
        self.assertFalse(self.path.exists())
        self.assertEqual(self.cli("import", "p1", "夜间", str(self.source)), (0, {"saved": True, "profile_id": "p1"}))
        self.assertEqual(self.cli("save-rule", "r1", "p1", "22:30", "06:00")[0], 0)
        self.assertEqual(self.cli("rule-at", "03:00")[1]["rule_id"], "r1")
        self.assertEqual(self.cli("disable-rule", "r1")[0], 0)
        self.assertFalse(self.cli("rule-at", "03:00")[1]["matched"])
        self.assertEqual(self.cli("rename", "p1", "夜间柔和")[0], 0)
        self.assertEqual(self.cli("list")[1]["profiles"][0]["name"], "夜间柔和")
        self.assertEqual(self.cli("remove", "p1", "--yes")[0], 0)
        self.assertEqual(self.cli("list")[1]["rules"], [])

    def test_invalid_edit_and_corrupt_destination_do_not_write(self):
        self.assertEqual(self.cli("import", "p1", "夜间", str(self.source))[0], 0)
        before = self.path.read_bytes()
        self.assertEqual(self.cli("save-rule", "r1", "p1", "22:30", "22:30")[0], 2)
        self.assertEqual(before, self.path.read_bytes())
        self.path.write_bytes(b"{corrupt")
        self.assertEqual(self.cli("rename", "p1", "Other")[0], 2)
        self.assertEqual(self.path.read_bytes(), b"{corrupt")

    def test_duplicate_import_keys_are_rejected_without_creating_destination(self):
        self.source.write_text('{"brightness": 40, "brightness": 50}', encoding="utf-8")
        self.assertEqual(self.cli("import", "p1", "夜间", str(self.source))[0], 2)
        self.assertFalse(self.path.exists())

    def test_existing_symlink_is_refused_before_opening_target(self):
        self.path.symlink_to(self.source)
        before = self.source.read_bytes()
        self.assertEqual(self.cli("list")[0], 2)
        self.assertEqual(self.source.read_bytes(), before)

    def test_preferences_entry_point_never_creates_a_file_on_show(self):
        out = io.StringIO()
        with contextlib.redirect_stdout(out), patch(
                "asyncio.open_connection", side_effect=AssertionError("preferences never contact a monitor")):
            self.assertEqual(main(["preferences", "--path", str(self.path), "show"]), 0)
        self.assertEqual(json.loads(out.getvalue())["theme"], "system")
        self.assertFalse(self.path.exists())
