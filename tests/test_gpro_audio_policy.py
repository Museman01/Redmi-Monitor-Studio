"""Manually clocked offline audio policy fixtures."""
import unittest

from redmi_monitor.gpro_audio_plan import AudioCapabilities, AudioPlanUnavailable, DapParameter
from redmi_monitor.gpro_audio_policy import AudioPolicy
from redmi_monitor.gpro_codec import MonitorSnapshot
from redmi_monitor.gprocopilot import DeviceState, SoundEffectState


CAPS = AudioCapabilities(connected=True, sound_effect=True)


def sound(levels=(1, 2, 3, 4, 5), surround=1):
    return SoundEffectState(100, surround, 0, 0, levels, 8)


class PolicyTests(unittest.TestCase):
    def setUp(self):
        self.policy = AudioPolicy()
        self.policy.start_generation(CAPS, MonitorSnapshot(muted=True, volume=10))

    def test_volume_burst_keeps_baseline_until_confirmed(self):
        p = self.policy
        p.queue_volume(50, 0, debounce_ms=100)
        p.queue_volume(60, 90, debounce_ms=100)
        self.assertEqual(p.take_due(100), ())
        self.assertEqual((p.confirmed.volume, p.confirmed.muted), (10, True))
        dispatch, = p.take_due(190)
        self.assertEqual(dispatch.command.parameter_map(), {"value": 60, "unmute": True})
        self.assertTrue(p.confirm(dispatch, DeviceState(volume=59, muted=False)))
        self.assertEqual((p.confirmed.volume, p.confirmed.muted), (59, False))
        self.assertFalse(p.confirm(dispatch, DeviceState(volume=99)))

    def test_explicit_mute_cancels_pending_volume(self):
        p = self.policy
        p.queue_volume(62, 0, debounce_ms=100)
        p.queue_mute(False, 20)
        dispatch, = p.take_due(20)
        self.assertEqual(dispatch.command.command, "volume.mute")
        self.assertEqual(p.take_due(150), ())
        self.assertTrue(p.confirm(dispatch, DeviceState(volume=99, muted=False)))
        self.assertEqual((p.confirmed.volume, p.confirmed.muted), (10, False))

    def test_late_volume_cannot_override_new_mute(self):
        p = self.policy
        p.queue_volume(42, 0)
        older, = p.take_due(0)
        p.queue_mute(True, 2)
        newer, = p.take_due(2)
        p.confirm(newer, DeviceState(muted=True))
        p.confirm(older, DeviceState(volume=42, muted=False))
        self.assertEqual((p.confirmed.volume, p.confirmed.muted), (42, True))

    def test_eq_all_five_bands_are_emitted_in_one_ordered_packet(self):
        p = self.policy
        for index, value in enumerate((1, 2, 3, 4, 5)):
            p.queue_eq_band(index, value, index)
        self.assertEqual(p.take_due(153), ())
        dispatch, = p.take_due(154)
        self.assertEqual(dispatch.command.parameter_map(), {"eqLevels": [1, 2, 3, 4, 5]})
        self.assertEqual(p.confirmed.eq_levels, (None,) * 5)
        p.confirm(dispatch, sound())
        self.assertEqual(p.confirmed.eq_levels, (1, 2, 3, 4, 5))

    def test_eq_pending_reset_cancels_debounced_edit(self):
        p = self.policy
        p.queue_eq_band(2, 5, 0)
        p.queue_eq_reset(50)
        reset, = p.take_due(50)
        self.assertEqual(reset.command.parameter_map(), {"eqLevels": [0] * 5})
        self.assertEqual(p.take_due(150), ())
        p.confirm(reset, sound(levels=(0,) * 5))
        self.assertEqual(p.confirmed.eq_levels, (0,) * 5)

    def test_eq_inflight_batch_preserves_draft_for_next_band(self):
        p = self.policy
        p.queue_eq_band(2, 5, 0, debounce_ms=0)
        first, = p.take_due(0)
        p.queue_eq_band(4, 7, 1, debounce_ms=0)
        second, = p.take_due(1)
        self.assertEqual(second.command.parameter_map(), {"eqLevels": [0, 0, 5, 0, 7]})
        p.confirm(first, sound(levels=(0, 0, 5, 0, 0)))
        self.assertEqual(p.confirmed.eq_levels, (None,) * 5)
        p.confirm(second, sound(levels=(0, 0, 5, 0, 7)))
        self.assertEqual(p.confirmed.eq_levels, (0, 0, 5, 0, 7))

    def test_per_dap_debounce_and_order(self):
        p = self.policy
        p.queue_dap(DapParameter.SURROUND, 1, 0)
        p.queue_dap(DapParameter.BASS_ENHANCE, 2, 10)
        p.queue_dap(DapParameter.SURROUND, 7, 20)
        self.assertEqual(p.take_due(129), ())
        bass, surround = p.take_due(140)
        self.assertEqual(bass.command.parameter_map(), {"dapBassEnhance": 2})
        self.assertEqual(surround.command.parameter_map(), {"dapSurround": 7})
        self.assertTrue(p.fail(bass))
        self.assertFalse(p.fail(bass))
        self.assertIsNone(p.confirmed.dap_bass_enhance)

    def test_failure_does_not_publish_intent_and_generation_rejects_stale_reply(self):
        p = self.policy
        p.queue_sound_mode(4, 0)
        failed, = p.take_due(0)
        self.assertTrue(p.fail(failed))
        self.assertIsNone(p.confirmed.sound_mode)
        p.queue_audio_output(8, 1)
        obsolete, = p.take_due(1)
        p.queue_eq_band(1, 5, 2)
        p.start_generation(AudioCapabilities())
        self.assertFalse(p.confirm(obsolete, sound()))
        self.assertEqual(p.take_due(500), ())
        self.assertEqual(p.confirmed, MonitorSnapshot())
        with self.assertRaises(AudioPlanUnavailable):
            p.queue_mute(False, 500)

    def test_newer_sound_report_protects_cross_field_confirmations(self):
        p = self.policy
        p.queue_dap(DapParameter.DIALOGUE_ENHANCE, 2, 0, debounce_ms=0)
        older, = p.take_due(0)
        p.queue_audio_output(8, 1)
        newer, = p.take_due(1)
        p.confirm(newer, sound(surround=7))
        p.confirm(older, sound(surround=2))
        self.assertEqual(p.confirmed.dap_surround, 7)

    def test_mode_cancels_pending_eq_and_dap_then_rebases_after_readback(self):
        p = self.policy
        p.queue_eq_band(2, 5, 0)
        p.queue_dap(DapParameter.SURROUND, 10, 1)
        p.queue_sound_mode(4, 2)
        mode, = p.take_due(2)
        with self.assertRaisesRegex(ValueError, "wait for the sound preset"):
            p.queue_eq_band(4, 7, 3)
        p.confirm(mode, SoundEffectState(4, 2, 3, 4, (-4, -3, 2, 1, 0), 8))
        self.assertEqual(p.take_due(200), ())
        p.queue_eq_band(4, 7, 201, debounce_ms=0)
        new_eq, = p.take_due(201)
        self.assertEqual(new_eq.command.parameter_map(), {"eqLevels": [-4, -3, 2, 1, 7]})

    def test_direct_policy_confirmation_rejects_unbounded_readback(self):
        p = self.policy
        p.queue_volume(44, 0)
        volume, = p.take_due(0)
        for invalid in (DeviceState(volume=999, muted=True), DeviceState(volume=44, muted=1)):
            self.assertFalse(p.confirm(volume, invalid))
            self.assertEqual((p.confirmed.volume, p.confirmed.muted), (10, True))
        self.assertTrue(p.confirm(volume, DeviceState(volume=44, muted=False)))
        p.queue_audio_output(8, 1)
        output, = p.take_due(1)
        for invalid in (
            SoundEffectState(0, 11, 0, 0, (0, 0, 0, 0, 0), 8),
            SoundEffectState(0, 0, False, 0, (0, 0, 0, 0, 0), 8),
            sound(levels=(0, 0, 0, 0)),
            sound(levels=(0, 0, 0, 0, 11)),
            sound(levels=(0, 0, False, 0, 0)),
        ):
            self.assertFalse(p.confirm(output, invalid))
        self.assertIsNone(p.confirmed.audio_output_device)
        self.assertTrue(p.confirm(output, sound()))
