from contextlib import redirect_stdout
from io import StringIO
import json
import unittest

from redmi_monitor import gpro_brightness_preview as p


class PreviewTests(unittest.TestCase):
    def test_fake_transitions_expose_only_confirmed_values(self):
        model = p.preview()
        self.assertTrue(model.simulation_only)
        self.assertEqual(len(model.steps), 8)
        self.assertEqual((model.steps[0].source, model.steps[0].signal, model.steps[0].confirmed_local_dimming),
                         ("HDMI 1", "SDR", 0))
        self.assertIsNotNone(model.steps[1].confirmed_backlight)
        self.assertEqual((model.steps[2].source, model.steps[2].signal, model.steps[2].requested),
                         ("DP", "unknown", None))
        self.assertEqual((model.steps[3].result, model.steps[3].requested, model.steps[3].confirmed_local_dimming),
                         ("unverified", 3, None))
        self.assertEqual(model.steps[4].confirmed_local_dimming, 3)
        self.assertEqual(model.steps[5].confirmed_local_dimming, 1)
        self.assertEqual((model.steps[6].result, model.steps[6].requested, model.steps[6].confirmed_local_dimming),
                         ("no_change", None, 1))
        self.assertEqual((model.steps[7].source, model.steps[7].confirmed_local_dimming), ("HDMI 1", 0))

    def test_text_leads_with_simulation_notice(self):
        text = p.render_text(p.preview())
        self.assertTrue(text.startswith("SIMULATION ONLY"))
        self.assertIn("no monitor connected", text)
        self.assertIn("manual_confirmed_offline", text)

    def test_json_for_ui(self):
        output = StringIO()
        with redirect_stdout(output):
            self.assertEqual(p.main(["--json"]), 0)
        data = json.loads(output.getvalue())
        self.assertIs(data["simulation_only"], True)
        self.assertIsNone(data["steps"][3]["confirmed_local_dimming"])


if __name__ == "__main__":
    unittest.main()
