import contextlib
import io
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase
from unittest.mock import patch

from redmi_monitor.gpro_start import main


class ShortcutDraftTests(TestCase):
    def cli(self, *args):
        with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(io.StringIO()), patch(
                "socket.socket", side_effect=AssertionError("no transport")):
            rc = main(["shortcuts", *args])
        return rc, json.loads(out.getvalue()) if out.getvalue() else None

    def test_add_conflict_no_overwrite_and_remove_existing(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            draft, second = root / "draft.json", root / "next.json"
            first_id = "8bbce4b7-67ec-4b50-8dfd-a9a536ef859b"
            second_id = "47261f7d-d3ee-4275-b7a5-e0ded659ac65"
            rc, result = self.cli("add", first_id, "ambientLightToggle", "Q", "--mod", "Ctrl",
                                  "--out", str(draft))
            self.assertEqual(rc, 0)
            self.assertIs(result["os_registered"], False)
            raw = draft.read_bytes()
            self.assertEqual(self.cli("--file", str(draft), "list"), (0, result))
            self.assertEqual(self.cli("--file", str(draft), "add", second_id,
                             "ambientLightCycle", "q", "--mod", "Ctrl", "--out", str(second))[0], 2)
            self.assertFalse(second.exists())
            self.assertEqual(self.cli("--file", str(draft), "remove", first_id, "--out", str(draft))[0], 2)
            self.assertEqual(self.cli("--file", str(draft), "remove", first_id, "--out", str(second))[0], 0)
            self.assertEqual(json.loads(second.read_bytes()), {"bindings": []})
            self.assertEqual(draft.read_bytes(), raw)

    def test_bad_and_missing_source_do_not_create_draft(self):
        with TemporaryDirectory() as tmp:
            source, out = Path(tmp, "source.json"), Path(tmp, "other.json")
            args = ("--file", str(source), "add", "8bbce4b7-67ec-4b50-8dfd-a9a536ef859b",
                    "ambientLightToggle", "F2", "--out", str(out))
            self.assertEqual(self.cli(*args)[0], 2)
            source.write_bytes(b"[broken]")
            self.assertEqual(self.cli(*args)[0], 2)
            self.assertFalse(out.exists())
            self.assertEqual(source.read_bytes(), b"[broken]")
