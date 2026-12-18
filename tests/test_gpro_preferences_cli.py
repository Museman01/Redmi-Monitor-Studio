from contextlib import redirect_stderr, redirect_stdout
from io import StringIO
import json
from pathlib import Path
import tempfile
from unittest import TestCase

from redmi_monitor.gpro_preferences_cli import main


class PreferencesCliTests(TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.file = Path(folder.name, "preferences.json")

    def call(self, *args):
        out, error = StringIO(), StringIO()
        with redirect_stdout(out), redirect_stderr(error):
            result = main(["--path", str(self.file), *args])
        return result, out.getvalue(), error.getvalue()

    def test_show_defaults_reads_no_file_and_does_not_create(self):
        exit_code, output, error = self.call("show")
        self.assertEqual((exit_code, error), (0, ""))
        self.assertEqual(json.loads(output), {"theme": "system", "close_behavior": "closeWindow",
                                             "restore_on_connect": True, "autostart_intent": None})
        self.assertFalse(self.file.exists())

    def test_set_preserves_unknown_keys_and_round_trips_all_options(self):
        self.file.write_text('{"unrelated":{"keep":true}}', encoding="utf-8")
        exit_code, output, _ = self.call("set", "--theme", "dark", "--close-behavior", "quitApp",
                                         "--restore-on-connect", "off", "--autostart-intent", "on")
        self.assertEqual(exit_code, 0)
        self.assertEqual(json.loads(output), {"theme": "dark", "close_behavior": "quitApp",
                                             "restore_on_connect": False, "autostart_intent": True})
        file_before_show = self.file.read_bytes()
        self.assertEqual(self.call("show")[1], output)
        self.assertEqual(self.file.read_bytes(), file_before_show)
        self.assertEqual(json.loads(file_before_show)["unrelated"], {"keep": True})
        self.assertIsNone(json.loads(self.call("set", "--autostart-intent", "unset")[1])["autostart_intent"])
        self.assertEqual(json.loads(self.call("show")[1])["theme"], "dark")

    def test_corrupt_input_fails_for_show_and_set_without_echoing_content(self):
        original = b'{"endpoint":"secret-fixture", broken}'
        self.file.write_bytes(original)
        for operation in (("show",), ("set", "--theme", "light")):
            with self.subTest(op=operation):
                exit_code, output, error = self.call(*operation)
                self.assertEqual((exit_code, output), (2, ""))
                self.assertIn("original retained", error)
                self.assertNotIn("secret-fixture", error)
                self.assertEqual(self.file.read_bytes(), original)

    def test_empty_or_invalid_set_cannot_create_file(self):
        for args in (["--path", str(self.file), "set"],
                     ["--path", str(self.file), "set", "--theme", "blue"],
                     ["show"], ["--path", "//remote/share/a.json", "show"],
                     ["--path", "\\\\remote\\share\\a.json", "show"]):
            with redirect_stderr(StringIO()), self.assertRaises(SystemExit) as error:
                main(args)
            self.assertEqual(error.exception.code, 2)
        self.assertFalse(self.file.exists())

    def test_directory_and_nonexisting_parent_are_rejected(self):
        self.file.mkdir()
        self.assertIn("regular local file", self.call("show")[2])
        self.file = self.file / "missing-parent" / "preferences.json"
        self.assertEqual(self.call("set", "--theme", "light")[0], 2)
        self.assertFalse(self.file.parent.exists())
