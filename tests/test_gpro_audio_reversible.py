"""Fake-only acceptance for explicit 23→27→23 consent and readback."""
from dataclasses import replace
import unittest

from redmi_monitor.gpro_audio_adapter import FakeAudioDevice
from redmi_monitor.gpro_audio_reversible import ReversibleVolumeFixture, VolumePhase
from redmi_monitor.gpro_codec import InputSource
from redmi_monitor.gpro_write_context import WriteLease, WriteTarget, authorize
from redmi_monitor.gprocopilot import DeviceState


TARGET = WriteTarget("reversible-audio-fixture", "XMI3009", "1.0.1.33", 1,
                     InputSource.DP, False, True, True, True)


def lease(offer):
    authorization = authorize(offer.selection, explicit_confirmation=True, now=0,
                              deadline=100, require_signal=False)
    return WriteLease(authorization, require_signal=False)


class ReversibleVolumeTests(unittest.TestCase):
    def setUp(self):
        self.fake = FakeAudioDevice(TARGET)
        self.workflow = ReversibleVolumeFixture(self.fake)

    def _observe(self, volume, read_ms, *, muted=False):
        self.fake.observe(DeviceState(volume=volume, muted=muted), read_ms=read_ms)

    def _apply_forward(self):
        self._observe(23, 1)
        forward = self.workflow.prepare_forward(now_ms=1)
        consent = lease(forward)
        result = self.workflow.accept(forward, consent, now_ms=2)
        self.assertIs(result.phase, VolumePhase.FORWARD_READ)
        self.assertEqual(result.confirmed_volume, 23)
        self._observe(27, 3)
        result = self.workflow.read_back(now_ms=3)
        self.assertIs(result.phase, VolumePhase.APPLIED)
        self.assertEqual(result.confirmed_volume, 27)
        return consent

    def test_full_roundtrip_requires_distinct_consent_and_observations(self):
        first_lease = self._apply_forward()
        self.assertIsNone(self.workflow.prepare_restore(now_ms=3))
        self.assertEqual(self.workflow.view.reason, "fresh_restore_preflight_required")
        self._observe(27, 4)
        restore = self.workflow.prepare_restore(now_ms=4)
        denied = self.workflow.accept(restore, first_lease, now_ms=5)
        self.assertIs(denied.phase, VolumePhase.RESTORE_CONSENT)
        self.assertEqual(denied.reason, "fixture_consent_rejected")
        second = lease(restore)
        ack = self.workflow.accept(restore, second, now_ms=6)
        self.assertIs(ack.phase, VolumePhase.RESTORE_READ)
        self.assertEqual(ack.confirmed_volume, 27)
        self.assertIs(self.workflow.read_back(now_ms=6).phase, VolumePhase.RESTORE_READ)
        self._observe(23, 7)
        final = self.workflow.read_back(now_ms=7)
        self.assertIs(final.phase, VolumePhase.COMPLETE)
        self.assertEqual(final.confirmed_volume, 23)
        self.assertTrue(final.simulation_only)
        commands = [receipt.offer.dispatch.command.parameter_map()
                    for receipt in self.fake.recorded_receipts]
        self.assertEqual(commands, [{"value": 27, "unmute": False}, {"value": 23, "unmute": False}])

    def test_ack_only_and_equal_timestamp_readback_cannot_apply_forward(self):
        self._observe(23, 1)
        offer = self.workflow.prepare_forward(now_ms=1)
        self.workflow.accept(offer, lease(offer), now_ms=2)
        result = self.workflow.read_back(now_ms=2)
        self.assertIs(result.phase, VolumePhase.FORWARD_READ)
        self.assertEqual(result.confirmed_volume, 23)
        self._observe(27, 2)
        stale = self.workflow.read_back(now_ms=2)
        self.assertIs(stale.phase, VolumePhase.FORWARD_READ)
        self.assertEqual(stale.confirmed_volume, 23)
        self.assertIsNone(self.workflow.prepare_restore(now_ms=2))
        self._observe(27, 3)
        self.assertIs(self.workflow.read_back(now_ms=3).phase, VolumePhase.APPLIED)

    def test_ack_only_and_stale_restore_readback_never_complete(self):
        self._apply_forward()
        self._observe(27, 4)
        restore = self.workflow.prepare_restore(now_ms=4)
        self.workflow.accept(restore, lease(restore), now_ms=5)
        self._observe(23, 5)
        self.assertIs(self.workflow.read_back(now_ms=5).phase, VolumePhase.RESTORE_READ)
        self.assertEqual(self.workflow.view.confirmed_volume, 27)
        self._observe(23, 6)
        self.assertIs(self.workflow.read_back(now_ms=6).phase, VolumePhase.COMPLETE)

    def test_refuses_to_restore_after_new_current_volume_or_mute(self):
        for volume, muted in ((35, False), (27, True)):
            with self.subTest(volume=volume, muted=muted):
                self.setUp()
                self._apply_forward()
                self._observe(volume, 4, muted=muted)
                self.assertIsNone(self.workflow.prepare_restore(now_ms=4))
                self.assertIs(self.workflow.view.phase, VolumePhase.BLOCKED)
                self.assertEqual(self.workflow.view.reason, "intervening_manual_change")
                self.assertEqual(len(self.fake.recorded_receipts), 1)

    def test_manual_override_after_offer_rechecked_before_acceptance(self):
        self._apply_forward()
        self._observe(27, 4)
        restore = self.workflow.prepare_restore(now_ms=4)
        self._observe(33, 5)
        blocked = self.workflow.accept(restore, lease(restore), now_ms=5)
        self.assertIs(blocked.phase, VolumePhase.BLOCKED)
        self.assertEqual(blocked.reason, "intervening_manual_change")
        self.assertEqual(len(self.fake.recorded_receipts), 1)

    def test_wrong_identity_or_reselect_prevents_old_restore_even_with_equal_volume(self):
        for changed in (replace(TARGET, device_id="different-fixture"),
                        replace(TARGET, session_generation=2), TARGET):
            with self.subTest(target=changed):
                self.setUp()
                self._apply_forward()
                self._observe(27, 4)
                restore = self.workflow.prepare_restore(now_ms=4)
                self.fake.change_target(changed)
                self._observe(27, 5)
                blocked = self.workflow.accept(restore, lease(restore), now_ms=5)
                self.assertIs(blocked.phase, VolumePhase.BLOCKED)
                self.assertEqual(blocked.reason, "fixture_target_changed")
                self.assertEqual(len(self.fake.recorded_receipts), 1)

    def test_missing_or_muted_baseline_never_queues_a_reversible_write(self):
        self.assertIsNone(self.workflow.prepare_forward(now_ms=0))
        self._observe(23, 1, muted=True)
        self.assertIsNone(self.workflow.prepare_forward(now_ms=1))
        self.assertEqual(self.workflow.view.reason, "baseline_is_not_23_unmuted")
        self.assertEqual(self.fake.recorded_receipts, ())

    def test_unexpected_forward_readback_never_offers_restore(self):
        self._observe(23, 1)
        offer = self.workflow.prepare_forward(now_ms=1)
        self.workflow.accept(offer, lease(offer), now_ms=2)
        self._observe(26, 3)
        result = self.workflow.read_back(now_ms=3)
        self.assertIs(result.phase, VolumePhase.BLOCKED)
        self.assertEqual(result.confirmed_volume, 26)
        self.assertIsNone(self.workflow.prepare_restore(now_ms=4))
        self.assertEqual(len(self.fake.recorded_receipts), 1)

    def test_aged_confirmation_and_aged_restore_preflight_are_rejected(self):
        self._observe(23, 1)
        forward = self.workflow.prepare_forward(now_ms=1)
        self.workflow.accept(forward, lease(forward), now_ms=2)
        self._observe(27, 3)
        self.assertIs(self.workflow.read_back(now_ms=5004).phase, VolumePhase.FORWARD_READ)
        self._observe(27, 5005)
        self.assertIs(self.workflow.read_back(now_ms=5005).phase, VolumePhase.APPLIED)
        self._observe(27, 5006)
        self.assertIsNone(self.workflow.prepare_restore(now_ms=10007))
        self.assertEqual(self.workflow.view.reason, "fresh_restore_preflight_required")
        self.assertEqual(len(self.fake.recorded_receipts), 1)
