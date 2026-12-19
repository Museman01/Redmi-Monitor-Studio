import unittest

from redmi_monitor.gpro_codec import InputSource
from redmi_monitor.gpro_input_plan import InputPolicy, RawVrr, SignalDomainCheck
from redmi_monitor.gpro_input_sim import LinkCapture, simulate_input_vrr

POLICY = InputPolicy("XMI3009", True, False, True, True, True)
BASELINE = LinkCapture(1, 0, InputSource.DP, False, False, RawVrr(2, 0))


def hdmi(revision, raw, hdr=True, generation=1):
    return LinkCapture(generation, revision, InputSource.HDMI1, False, hdr, raw)


class InputSimulationTests(unittest.TestCase):
    def simulate(self, *captures):
        steps = []
        marker = 0
        queue = iter(captures)

        def apply(intent):
            nonlocal marker
            marker += 1
            steps.append(intent)
            return True

        result = simulate_input_vrr(POLICY, BASELINE, target=InputSource.HDMI1,
                                    mode320=True, freesync=True, apply=apply,
                                    barrier=lambda: marker, capture=lambda: next(queue, None))
        return result, steps

    def test_source_then_hdmi_freesync_side_effect_and_true_signal(self):
        result, steps = self.simulate(hdmi(2, RawVrr(1, 0)), hdmi(3, RawVrr(3, 3)),
                                      hdmi(4, RawVrr(5, 3)))
        self.assertTrue(result.ok)
        self.assertEqual(result.signal, SignalDomainCheck.PRESERVED)
        self.assertEqual(steps[0].parameter_map(), {"input": 23})
        self.assertEqual([s.value for s in steps[1:]], [3, 5])

    def test_register_acknowledgment_cannot_confirm_missing_or_wrong_signal(self):
        for hdr, status in ((None, "signal_unconfirmed"), (False, "signal_changed")):
            with self.subTest(hdr=hdr):
                result, _ = self.simulate(hdmi(2, RawVrr(1, 0)), hdmi(3, RawVrr(3, 3)),
                                          hdmi(4, RawVrr(5, 3), hdr=hdr))
                self.assertFalse(result.ok)
                self.assertTrue(result.registers_confirmed)
                self.assertEqual(result.status, status)

    def test_stale_generation_and_revision_do_not_confirm(self):
        for final in (hdmi(4, RawVrr(5, 3), generation=2), hdmi(3, RawVrr(5, 3)), None):
            result, _ = self.simulate(hdmi(2, RawVrr(1, 0)), hdmi(3, RawVrr(3, 3)), final)
            self.assertEqual(result.status, "final_unconfirmed")
            self.assertFalse(result.ok)

    def test_mismatching_source_and_registers(self):
        result, steps = self.simulate(LinkCapture(1, 2, InputSource.DP, False, True, RawVrr(2, 0)))
        self.assertEqual(result.status, "source_mismatch")
        self.assertEqual(len(steps), 1)
        result, _ = self.simulate(hdmi(2, RawVrr(1, 0)), hdmi(3, RawVrr(3, 3)), hdmi(4, RawVrr(6, 3)))
        self.assertEqual(result.status, "register_mismatch")
        self.assertTrue(result.source_confirmed)
