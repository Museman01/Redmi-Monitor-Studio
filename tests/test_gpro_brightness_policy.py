from dataclasses import replace
import unittest

from redmi_monitor.gpro_brightness_policy import (
    CurvePoint, SyncInputs, SyncMemory, accepts_remote_calibration, add_sample,
    calibrated_backlight, clear_display_curves, decode_store, encode_store,
    next_state, record_calibration, reset_active_curve, set_curve,
    should_handle_brightness_key, tick_decision, write_result,
)


class CalibrationTests(unittest.TestCase):
    def test_newest_point_replaces_and_bounds_neighbors(self):
        curve = add_sample((), 0.5, 25)
        curve = add_sample(curve, 0.7, 20)
        self.assertEqual(curve, (CurvePoint(0.5, 20), CurvePoint(0.7, 20)))
        self.assertEqual(add_sample(curve, 0.51, 31),
                         (CurvePoint(0.51, 31), CurvePoint(0.7, 31)))
        self.assertEqual(add_sample((), -1, 500), (CurvePoint(0, 100),))

    def test_curve_monotonic_exact_points_and_default_buckets(self):
        curve = ()
        for x, y in ((0.3, 10), (0.6, 40), (0.9, 70)):
            curve = add_sample(curve, x, y)
        for bucket in ("sdr", "hdr"):
            self.assertEqual(calibrated_backlight(curve, 0.6, bucket), 40)
            targets = [calibrated_backlight(curve, i / 100, bucket) for i in range(101)]
            self.assertEqual(targets, sorted(targets))
            self.assertTrue(all(1 <= i <= 100 for i in targets))
        self.assertEqual(calibrated_backlight((), 0.5, "sdr"), 42)
        self.assertEqual(calibrated_backlight((), 0.5, "hdr"), 55)

    def test_codables_and_isolated_reset(self):
        curve = add_sample((), 0.6, 40)
        original = set_curve(set_curve(set_curve({}, "first", "sdr", curve),
                                       "first", "hdr", curve), "second", "hdr", curve)
        self.assertEqual(decode_store(encode_store(original)), original)
        self.assertIn('"internalBrightness":0.6', encode_store(original))
        self.assertEqual(decode_store('{"displays":{"x":{"hdr":{"not":"an array"}}}}'), {})
        self.assertEqual(decode_store('{"displays":{"x":{"hdr":[{"internalBrightness":NaN,"backlight":3}]}}}'), {})
        self.assertEqual(decode_store('{"displays":{"x":{"hdr":[{"internalBrightness":0,"backlight":true}]}}}'), {})
        memory, after = reset_active_curve(SyncMemory(state="manual", manual_until=8, last_applied=40),
                                          original, "first", "hdr")
        self.assertEqual(memory.state, "active")
        self.assertIsNone(memory.manual_until)
        self.assertIsNone(memory.last_applied)
        self.assertEqual(after["first"], {"sdr": curve, "hdr": ()})
        self.assertEqual(after["second"], original["second"])
        self.assertEqual(clear_display_curves(after, "first"), {"second": {"hdr": curve}})
        self.assertEqual(original["first"]["hdr"], curve)


class SyncPolicyTests(unittest.TestCase):
    def test_precedence_and_exact_manual_expiry(self):
        inputs = SyncInputs(False, False, True, False)
        for expected, field, value in (("disabled", "enabled", True),
                                       ("disconnected", "connected", True),
                                       ("presetBusy", "preset_busy", False),
                                       ("displayOff", "awake", True)):
            self.assertEqual(next_state(inputs, 0, 10), expected)
            inputs = replace(inputs, **{field: value})
        self.assertEqual(next_state(inputs, 9.99, 10), "manual")
        self.assertEqual(next_state(inputs, 10, 10), "active")
        self.assertFalse(should_handle_brightness_key(True, True))
        self.assertFalse(should_handle_brightness_key(False, False))
        self.assertTrue(should_handle_brightness_key(False, True))

    def test_sleep_dips_wait_and_recovery_resets(self):
        memory = SyncMemory(state="active", last_internal=0.9, last_applied=90)
        pending = tick_decision(memory, SyncInputs(), 10, 0.2)
        self.assertIsNone(pending.target)
        self.assertEqual(pending.memory.dim_check, (0.2, 10))
        self.assertFalse(tick_decision(pending.memory, SyncInputs(), 10.5, 0.2).propose_write)
        moved = tick_decision(pending.memory, SyncInputs(), 10.75, 0.25)
        self.assertEqual(moved.memory.dim_check, (0.25, 10.75))
        self.assertFalse(tick_decision(moved.memory, SyncInputs(), 11.5, 0.25).propose_write)
        settled = tick_decision(moved.memory, SyncInputs(), 11.75, 0.25)
        self.assertEqual(settled.target, 18)
        self.assertTrue(settled.propose_write)
        asleep = tick_decision(pending.memory, SyncInputs(awake=False), 12, 0)
        self.assertIsNone(asleep.target)
        for state in ("displayOff", "disconnected"):
            recovered = tick_decision(replace(asleep.memory, state=state), SyncInputs(hdr=True), 13, 0.5)
            self.assertEqual((recovered.bucket, recovered.target), ("hdr", 55))
            self.assertTrue(recovered.propose_write)
            self.assertIsNone(recovered.memory.dim_check)

    def test_missing_input_noise_and_manual_ownership(self):
        memory = SyncMemory(state="manual", manual_until=100, manual_start=0.5,
                            last_internal=0.5, last_applied=42)
        self.assertEqual(tick_decision(memory, SyncInputs(), 1, None).memory.state, "manual")
        self.assertFalse(tick_decision(memory, SyncInputs(), 1, 0.501).propose_write)
        resumed = tick_decision(memory, SyncInputs(), 1, 0.52)
        self.assertEqual(resumed.memory.state, "active")
        self.assertTrue(resumed.propose_write)
        stable = tick_decision(replace(memory, state="active", manual_until=None),
                               SyncInputs(), 101, 0.5001)
        self.assertEqual(stable.memory.last_internal, 0.5)
        self.assertFalse(stable.propose_write)

    def test_calibration_stales_ack_and_preserves_sdr_hdr_bucket(self):
        state = SyncMemory(state="active", last_internal=0.6, last_applied=50, generation=5)
        updated, hdr = record_calibration(state, SyncInputs(hdr=True), 10, None, 22, ())
        self.assertEqual(updated.generation, 6)
        self.assertEqual(hdr, (CurvePoint(0.6, 22),))
        self.assertEqual(record_calibration(state, SyncInputs(enabled=False), 10, 0.5, 22, ()),
                         (state, ()))
        self.assertEqual(write_result(updated, SyncInputs(), 12, generation=5, target=50,
                                      attempt=0, success=True, low_latency=True), (updated, "ignored"))
        self.assertEqual(tick_decision(updated, SyncInputs(hdr=True), 11, 0.6, hdr).target, 22)
        self.assertNotEqual(tick_decision(updated, SyncInputs(), 11, 0.6).target, 22)

    def test_remote_events_require_idle_device_origin(self):
        state = SyncMemory(state="active", last_applied=40, last_write_at=10)
        def accepts(**overrides):
            data = dict(memory=state, inputs=SyncInputs(), now=12, value=42,
                        source="device", in_flight=False, pending=False)
            return accepts_remote_calibration(**{**data, **overrides})
        self.assertTrue(accepts())
        self.assertTrue(accepts(source="poll"))
        self.assertFalse(accepts(source="agent"))
        self.assertFalse(accepts(in_flight=True))
        self.assertFalse(accepts(pending=True))
        self.assertFalse(accepts(now=11.99))
        self.assertFalse(accepts(value=41))
        self.assertFalse(accepts(inputs=SyncInputs(awake=False)))

    def test_verified_and_ramp_ack_retry_and_failure(self):
        memory = SyncMemory(state="active", last_applied=40)
        def check(**overrides):
            data = dict(memory=memory, inputs=SyncInputs(), now=10, generation=0,
                        target=50, attempt=0, success=True)
            return write_result(**{**data, **overrides})
        self.assertEqual(check(), (memory, "verify"))
        for overrides in ({"low_latency": True}, {"verification_complete": True, "verification": 49}):
            updated, status = check(**overrides)
            self.assertEqual((updated.last_applied, updated.last_write_at, status), (50, 10, "applied"))
        self.assertEqual(check(verification_complete=True), (memory, "retry"))
        self.assertEqual(check(success=False), (memory, "retry"))
        self.assertEqual(check(inputs=SyncInputs(preset_busy=True)), (memory, "ignored"))
        failed, status = check(verification_complete=True, verification=52, attempt=1)
        self.assertEqual((failed.last_applied, status), (None, "failed"))


if __name__ == "__main__":
    unittest.main()
