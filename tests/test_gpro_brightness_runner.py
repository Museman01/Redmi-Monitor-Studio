from dataclasses import replace
import unittest

from redmi_monitor.gpro_hdr_policy import DimmingMemory
from redmi_monitor import gpro_brightness_runner as r

CTX = r.Context("session-a", "HDMI 1", "display-fixture", True)


class RunnerTests(unittest.TestCase):
    def make_runner(self, custom=None):
        self.calls = []
        self.now = 1.0
        def callback(request):
            self.calls.append(request)
            if custom:
                return custom(request)
            return r.FixtureOutcome(request, True, True, request.target)
        runner = r.FixtureBrightnessRunner(clock=lambda: self.now, callback=callback,
                                           dimming=DimmingMemory(enabled=True))
        runner.set_context(CTX)
        return runner

    def test_confirmed_brightness_and_coalescing(self):
        runner = self.make_runner()
        self.assertIs(runner.brightness_event(.50), r.EventResult.APPLIED)
        self.assertEqual(runner.observed_backlight, self.calls[-1].target)
        self.assertIs(runner.brightness_event(.50), r.EventResult.NO_CHANGE)
        self.assertEqual(len(self.calls), 1)

    def test_ack_echo_and_wrong_type_are_not_observations(self):
        for kwargs in ({"independent_fixture": False}, {"acknowledged": False}, {"value": True}):
            def outcome(req):
                return replace(r.FixtureOutcome(req, True, True, req.target), **kwargs)
            runner = self.make_runner(outcome)
            self.assertIs(runner.brightness_event(.50), r.EventResult.UNVERIFIED)
            self.assertIsNone(runner.observed_backlight)
            self.assertIsNone(runner.brightness.last_applied)

    def test_tolerance_keeps_observed_actual_and_mismatch_retry_is_not_dispatched(self):
        runner = self.make_runner(lambda req: r.FixtureOutcome(req, True, True, req.target + 1))
        self.assertIs(runner.brightness_event(.50), r.EventResult.APPLIED)
        self.assertEqual(runner.observed_backlight, self.calls[-1].target + 1)
        runner = self.make_runner(lambda req: r.FixtureOutcome(req, True, True, req.target + 2))
        self.assertIs(runner.brightness_event(.50), r.EventResult.RETRYABLE)
        self.assertIsNone(runner.observed_backlight)
        self.assertEqual(len(self.calls), 1)

    def test_hdr_sdr_domain_transition_and_busy(self):
        runner = self.make_runner()
        self.assertIs(runner.dimming_event(False), r.EventResult.NO_CHANGE)
        self.assertIs(runner.dimming_event(True), r.EventResult.APPLIED)
        self.assertEqual(runner.display_dimming.local_dimming, 3)
        runner.set_context(replace(CTX, signal_hdr=False, vrr_transition=True))
        self.assertIs(runner.dimming_event(False), r.EventResult.NO_CHANGE)
        runner.set_context(replace(CTX, signal_hdr=False))
        self.assertIs(runner.dimming_event(False), r.EventResult.APPLIED)
        self.assertEqual(runner.display_dimming.local_dimming, 0)
        runner.set_context(replace(CTX, signal_hdr=None))
        self.assertIs(runner.brightness_event(.50), r.EventResult.NO_CHANGE)
        self.assertIs(runner.dimming_event(None), r.EventResult.NO_CHANGE)

    def test_context_changes_mid_callback_never_commit_old_observation(self):
        for context in (None, replace(CTX, session="b"), replace(CTX, input_source="DP"),
                        replace(CTX, signal_hdr=False), replace(CTX, awake=False)):
            def change(request):
                runner.set_context(context)
                return r.FixtureOutcome(request, True, True, request.target)
            runner = self.make_runner(change)
            self.assertIs(runner.dimming_event(True), r.EventResult.STALE)
            self.assertIsNone(runner.display_dimming.local_dimming)
            runner = self.make_runner(change)
            self.assertIs(runner.brightness_event(.50), r.EventResult.STALE)
            self.assertIsNone(runner.observed_backlight)

    def test_manual_dimming_does_not_change_preferences_and_brightness_calibrates(self):
        runner = self.make_runner()
        self.assertFalse(runner.manual_observation("dimming", 2, independent_fixture=False, expected_context=CTX))
        self.assertTrue(runner.manual_observation("dimming", 2, independent_fixture=True, expected_context=CTX))
        self.assertEqual(runner.display_dimming.local_dimming, 2)
        self.assertEqual(runner.dimming.hdr_level, 3)
        self.assertIs(runner.dimming_event(True), r.EventResult.NO_CHANGE)
        self.assertTrue(runner.manual_observation("brightness", 35, independent_fixture=True,
                                                  expected_context=CTX, internal_brightness=.50))
        self.assertEqual(runner.observed_backlight, 35)
        self.assertEqual(runner.curves[CTX.display_uuid]["hdr"][0].backlight, 35)
        runner.set_context(replace(CTX, signal_hdr=False))
        self.assertIs(runner.dimming_event(False), r.EventResult.APPLIED)
        self.assertFalse(runner.manual_observation("brightness", 70, independent_fixture=True,
                                                   expected_context=CTX, internal_brightness=.50))

if __name__ == "__main__":
    unittest.main()
