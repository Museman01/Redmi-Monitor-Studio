from contextlib import redirect_stdout
from io import StringIO
import json
import unittest

from redmi_monitor import gpro_input_preview as p


class PreviewTests(unittest.TestCase):
    def test_independent_hdmi_and_dp_success(self):
        for key, name in (("hdmi-safe", "HDMI 1"), ("dp-safe", "DP")):
            model = p.run_case(key)
            self.assertTrue(model.simulation_only)
            self.assertEqual(model.status, "matched")
            self.assertEqual(model.target, name)
            self.assertTrue(model.source_confirmed and model.registers_confirmed)
            self.assertEqual(model.signal, "preserved")
            self.assertEqual(model.events[-1].kind, "independent_fixture")

    def test_ack_stale_register_signal_and_gates_never_show_matched(self):
        for key, outcome, confirmed in (
            ("ack-only", "final_unconfirmed", False), ("stale", "final_unconfirmed", False),
            ("wrong-register", "register_mismatch", False), ("signal-changed", "signal_changed", True),
            ("rejected", "vrr_rejected", False), ("unsupported", "blocked", False),
        ):
            with self.subTest(key=key):
                model = p.run_case(key)
                self.assertEqual(model.status, outcome)
                self.assertEqual(model.registers_confirmed, confirmed)
                self.assertTrue(p.render_text(model).startswith("SIMULATION ONLY"))
        self.assertEqual(p.run_case("unsupported").events, ())
        self.assertFalse(p.run_case("rejected").events[-1].acknowledged)

    def test_headless_menu_and_selected_json(self):
        stdout = StringIO()
        with redirect_stdout(stdout):
            self.assertEqual(p.main(["--list", "--json"]), 0)
        options = json.loads(stdout.getvalue())
        self.assertTrue(options["simulation_only"])
        self.assertEqual({e["id"] for e in options["cases"]}, {option.id for option in p.options()})
        stdout = StringIO()
        with redirect_stdout(stdout):
            self.assertEqual(p.main(["--case", "stale", "--json"]), 0)
        view = json.loads(stdout.getvalue())
        self.assertEqual(view["events"][-1]["generation"], 2)
        self.assertFalse(view["registers_confirmed"])
        with self.assertRaises(ValueError):
            p.run_case("not-a-case")


if __name__ == "__main__":
    unittest.main()
