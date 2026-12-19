from contextlib import redirect_stderr, redirect_stdout
from io import StringIO
import json
from unittest import TestCase
from unittest.mock import patch

from redmi_monitor.gpro_start import main


class PictureWireFixtureTests(TestCase):
    def test_fixed_command_and_independent_fixture_readback_via_launcher(self):
        exact_set = {"t": "req", "id": 1, "cmd": "setting.set",
                     "p": {"key": "picture_brightness", "ns": "global", "value": "46"}}
        exact_get = {"t": "req", "id": 2, "cmd": "setting.get",
                     "p": {"key": "picture_brightness", "ns": "global"}}
        for name, status, value, requests in (
            ("match", "readback_match", 46, [exact_set, exact_get]),
            ("mismatch", "readback_mismatch", 32, [exact_set, exact_get]),
            ("rejected", "rejected", None, [exact_set]),
            ("missing-readback", "accepted_unverified", None, [exact_set, exact_get]),
            ("stale-readback", "accepted_unverified", None, [exact_set, exact_get]),
        ):
            with self.subTest(name=name), redirect_stdout(out := StringIO()), patch(
                "asyncio.open_connection", side_effect=AssertionError("no device connection")
            ) as connection:
                self.assertEqual(main(["picture-wire-fixture", name]), 0)
                connection.assert_not_called()
                doc = json.loads(out.getvalue())
                self.assertEqual(doc["status"], status)
                self.assertEqual(doc["fixture_requests"], requests)
                self.assertEqual(doc["observed_fixture_setting"], value)
                self.assertTrue(doc["simulation_only"])
                self.assertFalse(doc["physical_effect_verified"])

    def test_fixture_has_no_network_or_arbitrary_value_arguments(self):
        for args in (["--host", "127.0.0.1"], ["--brightness", "1"]):
            with self.subTest(args=args), redirect_stderr(StringIO()), self.assertRaises(SystemExit) as raised:
                main(["picture-wire-fixture", *args])
            self.assertEqual(raised.exception.code, 2)
