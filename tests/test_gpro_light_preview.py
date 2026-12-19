from contextlib import redirect_stdout
from io import StringIO
import json
import unittest

from redmi_monitor import gpro_light_preview as p


class LightPreviewTests(unittest.TestCase):
    def test_mode_color_temperature_round_trip(self):
        preview = p.run_case()
        confirmed = [step.independently_confirmed for step in preview.steps if step.independently_confirmed]
        self.assertEqual(len(preview.steps), 8)
        self.assertEqual([(c.mode, c.color_value, c.color_temp) for c in confirmed],
                         [(2, 3, 1), (2, 4, 1), (0, 4, 1), (0, 4, 2)])
        self.assertTrue(preview.simulation_only)
        self.assertTrue(p.render_text(preview).startswith("SIMULATION ONLY"))

    def test_ack_settings_echo_and_failures_do_not_confirm(self):
        for identifier, outcome in (("ack-only", "acknowledged_only"), ("wrong-target", "mismatch"),
                                    ("wrong-session", "stale"), ("rejected", "rejected")):
            with self.subTest(case=identifier):
                model = p.run_case(identifier)
                self.assertEqual(model.steps[-1].evidence, outcome)
                self.assertTrue(all(step.independently_confirmed is None for step in model.steps))
        self.assertIn("settings echo", p.run_case("ack-only").steps[-1].event)
        self.assertIsNone(p.run_case("wrong-session").steps[-1].proposed_setting_mirror)

    def test_cli_json_catalog_selection(self):
        for arguments in (["--list", "--json"], ["--case", "wrong-target", "--json"]):
            stream = StringIO()
            with redirect_stdout(stream):
                self.assertEqual(p.main(arguments), 0)
            preview = json.loads(stream.getvalue())
            self.assertTrue(preview["simulation_only"])
            if arguments[0] == "--list":
                self.assertEqual(len(preview["cases"]), len(p.options()))
            else:
                self.assertEqual(preview["steps"][-1]["evidence"], "mismatch")
        with self.assertRaises(ValueError):
            p.run_case("not-an-exercise")


if __name__ == "__main__":
    unittest.main()
