"""Headless audio page feedback tests on fictional fixtures only."""
import io
import json
import unittest
from contextlib import redirect_stdout

from redmi_monitor.gpro_audio_plan import DapParameter
from redmi_monitor.gpro_audio_preview import AudioPagePreview, FeedbackCode, demo, main
from redmi_monitor.gpro_codec import MonitorSnapshot
from redmi_monitor.gprocopilot import DeviceState, SoundEffectState


class AudioPreviewTests(unittest.TestCase):
    def test_confirmation_is_distinct_from_readback(self):
        page = AudioPagePreview()
        offer = page.stage_volume(44, now_ms=0)
        self.assertIs(page.feedback.code, FeedbackCode.PENDING)
        self.assertEqual(page.feedback.snapshot.volume, 20)
        accepted, receipt = page.confirm(offer, now_ms=1, explicit_confirmation=True)
        self.assertIs(accepted.code, FeedbackCode.ACCEPTED)
        self.assertEqual(accepted.snapshot.volume, 20)
        waiting = page.feed(receipt, None, read_ms=2, now_ms=2)
        self.assertIs(waiting.code, FeedbackCode.UNAVAILABLE)
        confirmed = page.feed(receipt, DeviceState(volume=44, muted=False), read_ms=3, now_ms=3)
        self.assertIs(confirmed.code, FeedbackCode.CONFIRMED)
        self.assertEqual((confirmed.snapshot.volume, confirmed.snapshot.muted), (44, False))
        self.assertTrue(confirmed.simulation_only)

    def test_rejected_consent_or_fictional_receiver_keeps_confirmed_values(self):
        for consent, receiver in ((False, True), (True, False)):
            page = AudioPagePreview()
            offer = page.stage_mute(False, now_ms=2)
            feedback, receipt = page.confirm(offer, now_ms=3, explicit_confirmation=consent,
                                             fixture_accepts=receiver)
            self.assertIsNone(receipt)
            self.assertIs(feedback.code, FeedbackCode.REJECTED)
            self.assertTrue(feedback.snapshot.muted)
            stale, _ = page.confirm(offer, now_ms=4, explicit_confirmation=True)
            self.assertIs(stale.code, FeedbackCode.STALE)

    def test_target_change_drops_old_readback_and_allows_fresh_intent(self):
        page = AudioPagePreview()
        old = page.stage_volume(50, now_ms=0)
        _, receipt = page.confirm(old, now_ms=1, explicit_confirmation=True)
        next_fixture = page.replace_fixture(baseline=MonitorSnapshot(volume=7, muted=False))
        self.assertIs(next_fixture.code, FeedbackCode.SELECTED)
        stale = page.feed(receipt, DeviceState(volume=50, muted=False), read_ms=2, now_ms=2)
        self.assertIs(stale.code, FeedbackCode.STALE)
        self.assertEqual(stale.snapshot.volume, 7)
        new = page.stage_volume(31, now_ms=3)
        self.assertNotEqual(old.selection.plan_digest, new.selection.plan_digest)
        self.assertNotEqual(old.selection.target.session_generation, new.selection.target.session_generation)

    def test_stale_stamp_does_not_consume_readback_and_mismatch_uses_observed_values(self):
        page = AudioPagePreview()
        offer = page.stage_volume(99, now_ms=0)
        _, receipt = page.confirm(offer, now_ms=1, explicit_confirmation=True)
        stale = page.feed(receipt, DeviceState(volume=98, muted=False), read_ms=1, now_ms=1)
        self.assertIs(stale.code, FeedbackCode.STALE)
        self.assertEqual(stale.snapshot.volume, 20)
        result = page.feed(receipt, DeviceState(volume=98, muted=False), read_ms=2, now_ms=2)
        self.assertIs(result.code, FeedbackCode.MISMATCH)
        self.assertEqual(result.snapshot.volume, 98)

    def test_partial_and_abandon_do_not_invent_values(self):
        page = AudioPagePreview()
        with self.assertRaises(ValueError):
            page.stage_sound_mode(78, now_ms=0)
        offer = page.stage_volume(66, now_ms=1)
        _, receipt = page.confirm(offer, now_ms=2, explicit_confirmation=True)
        partial = page.feed(receipt, DeviceState(volume=66), read_ms=3, now_ms=3)
        self.assertIs(partial.code, FeedbackCode.PARTIAL)
        self.assertEqual((partial.snapshot.volume, partial.snapshot.muted), (66, True))
        eq = page.stage_eq(2, 6, now_ms=4)
        self.assertEqual(eq.dispatch.command.parameter_map(), {"eqLevels": [0, 0, 6, 0, 0]})
        with self.assertRaises(ValueError):
            page.stage_eq_reset(now_ms=4)
        cleared = page.abandon()
        self.assertEqual(cleared.snapshot.eq_levels, (None,) * 5)

    def test_advanced_sound_action_fixture_confirmation(self):
        page = AudioPagePreview()
        offer = page.stage_dap(DapParameter.SURROUND, 7, now_ms=0)
        _, receipt = page.confirm(offer, now_ms=1, explicit_confirmation=True)
        result = page.feed(receipt, SoundEffectState(100, 7, 0, 0, (0, 0, 0, 0, 0), 8),
                           read_ms=2, now_ms=2)
        self.assertIs(result.code, FeedbackCode.CONFIRMED)
        self.assertEqual(result.snapshot.dap_surround, 7)

    def test_fixed_headless_demo_json_has_only_simulated_events(self):
        stream = io.StringIO()
        with redirect_stdout(stream):
            self.assertEqual(main(), 0)
        events = json.loads(stream.getvalue())
        self.assertEqual(events, list(demo()))
        self.assertEqual([(e["status"], e["volume"], e["muted"]) for e in events], [
            ("confirmed_fixture", 44, False), ("rejected_fixture", 44, False),
            ("fixture_selected", 18, False), ("stale_fixture", 18, False),
        ])
        self.assertTrue(all(e["simulation_only"] for e in events))
