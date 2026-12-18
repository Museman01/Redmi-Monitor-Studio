"""GUI-neutral presenter acceptance against the existing in-memory round trip."""
from dataclasses import replace
import unittest

from redmi_monitor.gpro_audio_adapter import FakeAudioDevice
from redmi_monitor.gpro_audio_reversible import VolumePhase, VolumeWorkflowView
from redmi_monitor.gpro_audio_roundtrip_view import (
    RoundtripAction, VolumeRoundtripPresenter, present_volume_roundtrip,
)
from redmi_monitor.gpro_codec import InputSource
from redmi_monitor.gpro_write_context import WriteLease, WriteTarget, authorize
from redmi_monitor.gprocopilot import DeviceState


TARGET = WriteTarget("presenter-fixture", "XMI3009", "1.0.1.33", 1, InputSource.DP,
                     False, True, True, True)


def consent(choice):
    return WriteLease(authorize(
        choice.offer.selection, explicit_confirmation=True, now=0, deadline=60,
        require_signal=False,
    ), require_signal=False)


class RoundtripPresenterTests(unittest.TestCase):
    def setUp(self):
        self.fake = FakeAudioDevice(TARGET)
        self.presenter = VolumeRoundtripPresenter(self.fake)

    def observe(self, value, at, *, muted=False):
        self.presenter.supply_fixture_sample(DeviceState(volume=value, muted=muted), read_ms=at)

    def applied(self):
        self.observe(23, 1)
        choose = self.presenter.request_preflight(now_ms=1).consent
        lease = consent(choose)
        self.presenter.approve(choose, lease, now_ms=2)
        self.observe(27, 3)
        self.assertIs(self.presenter.check_readback(now_ms=3).phase, VolumePhase.APPLIED)
        return choose, lease

    def test_phase_copy_and_controls_show_each_simulated_leg(self):
        self.assertIs(self.presenter.view.action, RoundtripAction.CHECK_BASELINE)
        self.assertIn("仅模拟", self.presenter.view.badge)
        self.assertIn("还没有", self.presenter.request_preflight(now_ms=0).detail)
        self.observe(23, 1)
        preflight = self.presenter.request_preflight(now_ms=1)
        self.assertIs(preflight.action, RoundtripAction.APPROVE_APPLY)
        self.assertEqual(preflight.consent.proposed_volume, 27)
        self.assertEqual(preflight.last_confirmed_volume, 23)
        self.assertEqual(self.fake.recorded_receipts, ())
        approved = self.presenter.approve(preflight.consent, consent(preflight.consent), now_ms=2)
        self.assertIs(approved.action, RoundtripAction.CONFIRM_APPLY)
        self.assertIsNone(approved.consent)
        self.assertEqual(approved.last_confirmed_volume, 23)
        self.assertIn("没有", approved.detail)
        self.observe(27, 3)
        confirmed = self.presenter.check_readback(now_ms=3)
        self.assertIs(confirmed.action, RoundtripAction.CHECK_RESTORE)
        self.assertEqual(confirmed.last_confirmed_volume, 27)
        self.observe(27, 4)
        restore = self.presenter.request_preflight(now_ms=4)
        self.assertIn("单独授权", restore.title)
        self.assertIs(restore.action, RoundtripAction.APPROVE_RESTORE)
        self.assertEqual(restore.consent.proposed_volume, 23)
        restored_ack = self.presenter.approve(restore.consent, consent(restore.consent), now_ms=5)
        self.assertIs(restored_ack.action, RoundtripAction.CONFIRM_RESTORE)
        self.assertEqual(restored_ack.last_confirmed_volume, 27)
        self.observe(23, 6)
        final = self.presenter.check_readback(now_ms=6)
        self.assertIs(final.phase, VolumePhase.COMPLETE)
        self.assertIsNone(final.action)
        self.assertEqual(final.last_confirmed_volume, 23)
        self.assertTrue(final.simulated)
        self.assertEqual(len(self.fake.recorded_receipts), 2)

    def test_restore_requires_fresh_preflight_and_distinct_consent(self):
        old_choice, old_lease = self.applied()
        wait = self.presenter.request_preflight(now_ms=3)
        self.assertIs(wait.action, RoundtripAction.CHECK_RESTORE)
        self.assertIsNone(wait.consent)
        self.assertIn("暂不能授权恢复", wait.detail)
        self.observe(27, 4)
        choice = self.presenter.request_preflight(now_ms=4).consent
        with self.assertRaisesRegex(ValueError, "stale_simulated_approval"):
            self.presenter.approve(old_choice, old_lease, now_ms=5)
        refused = self.presenter.approve(choice, old_lease, now_ms=5)
        self.assertIs(refused.action, RoundtripAction.APPROVE_RESTORE)
        self.assertIn("调高的授权不用于恢复", refused.detail)
        self.assertEqual(len(self.fake.recorded_receipts), 1)

    def test_intervening_manual_change_skips_and_hides_restore_consent(self):
        self.applied()
        self.observe(31, 4)
        skipped = self.presenter.request_preflight(now_ms=4)
        self.assertIs(skipped.phase, VolumePhase.BLOCKED)
        self.assertIn("手动改动", skipped.title)
        self.assertIn("保留手动设置", skipped.detail)
        self.assertIsNone(skipped.action)
        self.assertIsNone(skipped.consent)
        self.assertEqual(len(self.fake.recorded_receipts), 1)

    def test_changed_session_after_restore_offer_hides_stale_action(self):
        self.applied()
        self.observe(27, 4)
        stale = self.presenter.request_preflight(now_ms=4).consent
        self.fake.change_target(replace(TARGET, session_generation=2))
        stopped = self.presenter.approve(stale, consent(stale), now_ms=5)
        self.assertIs(stopped.phase, VolumePhase.BLOCKED)
        self.assertIn("会话已变更", stopped.detail)
        self.assertIsNone(stopped.action)
        self.assertIsNone(stopped.last_confirmed_volume)
        self.assertEqual(len(self.fake.recorded_receipts), 1)

    def test_labels_never_render_an_approval_without_matching_offer(self):
        preliminary = VolumeWorkflowView(VolumePhase.RESTORE_CONSENT, 27, None)
        self.assertIsNone(present_volume_roundtrip(preliminary).action)
        self.assertIsNone(present_volume_roundtrip(preliminary).action_label)
        self.assertIsNone(present_volume_roundtrip(preliminary).consent)
