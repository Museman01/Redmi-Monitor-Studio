from dataclasses import replace
import unittest

from redmi_monitor.gpro_lighting_plan import ConfirmedLighting, LightingGate
from redmi_monitor import gpro_light_sim as s


GATE = LightingGate(monitor_control_allowed=True, colorful_led=True)
START = ConfirmedLighting(mode=0, illumination=9, color_temp=1, color_value=3)
KEY = s.RequestKey("simulated-agent", 1)


def fixture(key=KEY, *, mode=2, illumination=9, color_temp=None, color_value=3):
    return s.LightReadback(key, s.ReadbackSource.INDEPENDENT_FIXTURE,
                           mode, illumination, color_temp, color_value)


def start(field="mode", value=2, baseline=START, key=KEY):
    return s.begin_trial(key, GATE, baseline, baseline.mode, field, value)


class LightSimTests(unittest.TestCase):
    def test_gates_and_rejected_ack(self):
        self.assertIsNone(s.begin_trial(KEY, LightingGate(), START, 0, "mode", 2))
        self.assertIsNone(start("color_value", 1))
        trial = s.accept_ack(start(), s.LightAck(KEY, False), current=KEY)
        self.assertIs(trial.evidence, s.Evidence.REJECTED)
        self.assertIsNone(trial.mirror_proposal)
        self.assertEqual(s.verify_observation(trial, fixture(), current=KEY), trial)

    def test_single_matching_ack_never_evidence_of_readback(self):
        pending = start()
        self.assertEqual(s.verify_observation(pending, fixture(), current=KEY), pending)
        trial = s.accept_ack(pending, s.LightAck(KEY, True), current=KEY)
        self.assertIs(trial.evidence, s.Evidence.ACKNOWLEDGED_ONLY)
        self.assertEqual(trial.mirror_proposal, ("atmosphere_light_switcher_pm2", "2"))
        self.assertIsNone(trial.independently_confirmed)
        mirror = s.decode_mirror(KEY, {
            "atmosphere_light_switcher_pm2": " 2 ", "atmosphere_light_illumination": "9",
            "atmosphere_light_color_temp": True, "atmosphere_light_color_value": "3",
        })
        self.assertIsNone(mirror.color_temp)
        self.assertEqual(s.verify_observation(trial, mirror, current=KEY), trial)

    def test_color_temp_and_color_value_across_modes(self):
        trial = s.accept_ack(start(), s.LightAck(KEY, True), current=KEY)
        observed = s.verify_observation(trial, fixture(), current=KEY)
        self.assertIs(observed.evidence, s.Evidence.VERIFIED_OFFLINE)
        self.assertEqual(observed.independently_confirmed, replace(START, mode=2))
        next_key = replace(KEY, revision=2)
        change = start("color_value", 4, observed.independently_confirmed, next_key)
        change = s.accept_ack(change, s.LightAck(next_key, True), current=next_key)
        new_color = s.verify_observation(change, fixture(next_key, color_value=4), current=next_key)
        self.assertIs(new_color.evidence, s.Evidence.VERIFIED_OFFLINE)
        back_key = replace(KEY, revision=3)
        back = start("mode", 0, new_color.independently_confirmed, back_key)
        back = s.accept_ack(back, s.LightAck(back_key, True), current=back_key)
        self.assertEqual(s.verify_observation(back, fixture(back_key, mode=0, color_temp=1,
                                                            color_value=None), current=back_key)
                         .independently_confirmed, replace(START, color_value=4))

    def test_stale_mode_dependency_and_mismatched_readback(self):
        trial = s.accept_ack(start("color_temp", 2), s.LightAck(KEY, True), current=KEY)
        for sample in (fixture(mode=2, color_temp=2), fixture(mode=0, color_temp=1),
                       fixture(mode=0, color_temp=2, illumination=1)):
            failed = s.verify_observation(trial, sample, current=KEY)
            self.assertIs(failed.evidence, s.Evidence.MISMATCH)
            self.assertIsNone(failed.independently_confirmed)
        failed = s.verify_observation(trial, fixture(mode=0, color_temp=True), current=KEY)
        self.assertIs(failed.evidence, s.Evidence.UNAVAILABLE)
        missing = s.verify_observation(trial, fixture(mode=0, color_temp=None), current=KEY)
        self.assertIs(missing.evidence, s.Evidence.UNAVAILABLE)

    def test_wrong_revision_or_session_never_verifies(self):
        for changed in (replace(KEY, revision=2), replace(KEY, session="new")):
            stale_ack = s.accept_ack(start(), s.LightAck(KEY, True), current=changed)
            self.assertIs(stale_ack.evidence, s.Evidence.STALE)
            self.assertIsNone(stale_ack.mirror_proposal)
            okay = s.accept_ack(start(), s.LightAck(KEY, True), current=KEY)
            stale_readback = s.verify_observation(okay, fixture(changed), current=KEY)
            self.assertIs(stale_readback.evidence, s.Evidence.STALE)
            self.assertIsNone(stale_readback.independently_confirmed)

    def test_off_does_not_require_inactive_parameters(self):
        trial = s.accept_ack(start("mode", 4), s.LightAck(KEY, True), current=KEY)
        observed = s.verify_observation(trial, fixture(mode=4, illumination=None, color_value=None),
                                        current=KEY)
        self.assertEqual(observed.independently_confirmed, replace(START, mode=4))


if __name__ == "__main__":
    unittest.main()
