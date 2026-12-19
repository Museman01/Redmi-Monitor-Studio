"""Pinned backlight contract and offline 42→48→42 acceptance fixtures."""
from dataclasses import replace
import unittest

from redmi_monitor.gpro_backlight_roundtrip import (
    BacklightPhase, BacklightRoundtrip, FakeBacklightDevice, SetBacklight,
)
from redmi_monitor.gpro_codec import InputSource
from redmi_monitor.gpro_write_context import WriteLease, WriteTarget, authorize


TARGET = WriteTarget("backlight-fixture", "XMI3009", "1.0.1.33", 1, InputSource.HDMI1,
                     True, True, True, True)


def lease(offer):
    auth = authorize(offer.selection, explicit_confirmation=True, now=0, deadline=100,
                     require_signal=True)
    return WriteLease(auth, require_signal=True)


class BacklightRoundtripTests(unittest.TestCase):
    def setUp(self):
        self.fake = FakeBacklightDevice(TARGET)
        self.flow = BacklightRoundtrip(self.fake, 48, read_only=False)

    def apply(self):
        self.fake.observe(42, read_ms=1)
        offer = self.flow.prepare_apply(now_ms=1)
        authorization = lease(offer)
        ack = self.flow.accept(offer, authorization, now_ms=2)
        self.assertIs(ack.phase, BacklightPhase.APPLY_READBACK)
        self.assertEqual(ack.last_confirmed_percent, 42)
        self.fake.observe(48, read_ms=3)
        result = self.flow.confirm_readback(now_ms=3)
        self.assertIs(result.phase, BacklightPhase.APPLIED)
        self.assertEqual(result.last_confirmed_percent, 48)
        return authorization

    def test_exact_immediate_backlight_reference_and_bounds(self):
        self.assertEqual(SetBacklight(1).wire_name, "backlight.set")
        self.assertEqual(SetBacklight(100).parameter_map(), {"value": 100})
        self.assertEqual(SetBacklight(50).timeout_seconds, 10.0)
        for invalid in (False, 0, 101, 42.0, "48"):
            with self.assertRaises(ValueError):
                SetBacklight(invalid)

    def test_exact_two_leases_and_independent_readback_each_way(self):
        first_lease = self.apply()
        self.assertIsNone(self.flow.prepare_restore(now_ms=3))
        self.fake.observe(48, read_ms=4)
        restore = self.flow.prepare_restore(now_ms=4)
        denied = self.flow.accept(restore, first_lease, now_ms=5)
        self.assertIs(denied.phase, BacklightPhase.RESTORE_CONSENT)
        self.assertEqual(denied.reason, "consent_rejected")
        accepted = self.flow.accept(restore, lease(restore), now_ms=6)
        self.assertEqual(accepted.last_confirmed_percent, 48)
        self.assertIs(self.flow.confirm_readback(now_ms=6).phase, BacklightPhase.RESTORE_READBACK)
        self.fake.observe(42, read_ms=7)
        final = self.flow.confirm_readback(now_ms=7)
        self.assertIs(final.phase, BacklightPhase.COMPLETE)
        self.assertEqual(final.last_confirmed_percent, 42)
        self.assertTrue(final.simulation_only)
        self.assertEqual([r.offer.request.parameter_map() for r in self.fake.receipts],
                         [{"value": 48}, {"value": 42}])

    def test_ack_and_equal_or_aged_readback_never_confirm(self):
        self.fake.observe(42, read_ms=1)
        apply = self.flow.prepare_apply(now_ms=1)
        self.flow.accept(apply, lease(apply), now_ms=2)
        self.assertIs(self.flow.confirm_readback(now_ms=2).phase, BacklightPhase.APPLY_READBACK)
        self.fake.observe(48, read_ms=2)
        self.assertIs(self.flow.confirm_readback(now_ms=2).phase, BacklightPhase.APPLY_READBACK)
        self.fake.observe(48, read_ms=3)
        self.assertIs(self.flow.confirm_readback(now_ms=5004).phase, BacklightPhase.APPLY_READBACK)
        self.fake.observe(48, read_ms=5005)
        self.assertIs(self.flow.confirm_readback(now_ms=5005).phase, BacklightPhase.APPLIED)

    def test_observed_override_then_return_and_same_value_manual_block_restore(self):
        for changed in (False, True):
            with self.subTest(changed=changed):
                self.setUp()
                self.apply()
                if changed:
                    self.fake.observe(61, read_ms=4)
                    self.fake.observe(48, read_ms=5)
                else:
                    self.fake.observe(48, read_ms=5, manual=True)
                self.assertIsNone(self.flow.prepare_restore(now_ms=5))
                self.assertEqual(self.flow.view.reason, "manual_or_intervening_change")
                self.assertEqual(len(self.fake.receipts), 1)

    def test_manual_input_after_restore_preview_blocks_exact_lease(self):
        self.apply()
        self.fake.observe(48, read_ms=4)
        restore = self.flow.prepare_restore(now_ms=4)
        self.fake.observe(70, read_ms=5, manual=True)
        self.assertIs(self.flow.accept(restore, lease(restore), now_ms=5).phase,
                      BacklightPhase.BLOCKED)
        self.assertEqual(self.flow.view.reason, "preflight_changed")
        self.assertEqual(len(self.fake.receipts), 1)

    def test_wrong_source_or_reselected_same_identity_invalidates_restore(self):
        for target in (replace(TARGET, source=InputSource.DP),
                       replace(TARGET, signal_hdr=False), TARGET):
            with self.subTest(target=target):
                self.setUp()
                self.apply()
                self.fake.observe(48, read_ms=4)
                restore = self.flow.prepare_restore(now_ms=4)
                self.fake.reselect(target)
                self.fake.observe(48, read_ms=5)
                blocked = self.flow.accept(restore, lease(restore), now_ms=5)
                self.assertEqual(blocked.reason, "target_changed")
                self.assertIsNone(blocked.last_confirmed_percent)
                self.assertEqual(len(self.fake.receipts), 1)

    def test_no_verified_target_or_no_scope_cannot_generate_an_offer(self):
        readonly = BacklightRoundtrip(self.fake, 48)
        self.fake.observe(42, read_ms=1)
        self.assertIsNone(readonly.prepare_apply(now_ms=1))
        self.assertEqual(readonly.view.reason, "read_only_scope")
        for target in (replace(TARGET, signal_hdr=None),
                       replace(TARGET, edid="XMI27B3"),
                       replace(TARGET, identity_verified=False)):
            fake = FakeBacklightDevice(target)
            flow = BacklightRoundtrip(fake, 48, read_only=False)
            fake.observe(42, read_ms=1)
            self.assertIsNone(flow.prepare_apply(now_ms=1))
            self.assertEqual(fake.receipts, ())

    def test_concurrent_fixture_roundtrip_requires_abandoning_the_other_operation(self):
        self.fake.observe(42, read_ms=1)
        first = self.flow.prepare_apply(now_ms=1)
        other = BacklightRoundtrip(self.fake, 76, read_only=False)
        second = other.prepare_apply(now_ms=1)
        self.flow.accept(first, lease(first), now_ms=2)
        rejected = other.accept(second, lease(second), now_ms=2)
        self.assertEqual(rejected.reason, "another_fixture_operation_active")
        self.assertEqual(len(self.fake.receipts), 1)
        self.flow.abandon()
        self.assertIs(other.accept(second, lease(second), now_ms=2).phase,
                      BacklightPhase.APPLY_READBACK)

    def test_nonmatching_or_manual_forward_evidence_never_grants_restore(self):
        for value, manual in ((47, False), (48, True)):
            with self.subTest(value=value, manual=manual):
                self.setUp()
                self.fake.observe(42, read_ms=1)
                offer = self.flow.prepare_apply(now_ms=1)
                self.flow.accept(offer, lease(offer), now_ms=2)
                self.fake.observe(value, read_ms=3, manual=manual)
                self.assertIs(self.flow.confirm_readback(now_ms=3).phase, BacklightPhase.BLOCKED)
                self.assertIsNone(self.flow.prepare_restore(now_ms=4))
