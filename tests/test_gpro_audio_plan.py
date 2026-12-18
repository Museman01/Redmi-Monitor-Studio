"""Offline peer-independent v1.0.6 audio wire intent fixtures."""
import unittest

from redmi_monitor.gpro_audio_plan import (
    AudioCapabilities, AudioPlanUnavailable, DapParameter, plan_audio_output,
    plan_dap, plan_equalizer, plan_equalizer_reset, plan_mute, plan_sound_mode, plan_volume,
)
from redmi_monitor.gpro_codec import AudioOutputDevice, SoundMode


BASIC = AudioCapabilities(connected=True)
FULL = AudioCapabilities(connected=True, sound_effect=True)


class AudioPlanTests(unittest.TestCase):
    def test_volume_uses_one_wire_request_with_baseline_unmute_flag(self):
        fixtures = [
            (-2, True, 0, True), (42, True, 42, True),
            (120, False, 100, False), (0, None, 0, False),
        ]
        for value, muted, bounded, unmute in fixtures:
            with self.subTest(value=value, muted=muted):
                plan = plan_volume(BASIC, value, baseline_muted=muted)
                self.assertEqual(plan.request_map(7), {
                    "t": "req", "id": 7, "cmd": "volume.set",
                    "p": {"value": bounded, "unmute": unmute}})
                self.assertEqual(plan.timeout_seconds, 10.0)

    def test_mute_follows_prior_request_without_extra_command(self):
        sequence = (
            plan_volume(BASIC, 66, baseline_muted=True),
            plan_mute(BASIC, True),
            plan_mute(BASIC, False),
        )
        self.assertEqual([cmd.request_map(n) for n, cmd in enumerate(sequence, start=10)], [
            {"t": "req", "id": 10, "cmd": "volume.set", "p": {"value": 66, "unmute": True}},
            {"t": "req", "id": 11, "cmd": "volume.mute", "p": {"muted": True}},
            {"t": "req", "id": 12, "cmd": "volume.mute", "p": {"muted": False}},
        ])
        self.assertEqual([p.timeout_seconds for p in sequence], [10.0] * 3)

    def test_sound_mode_and_output_have_exact_upstream_discriminants(self):
        for mode in (0, 1, 2, 3, 4, 100, SoundMode.OPERA):
            cmd = plan_sound_mode(FULL, mode)
            self.assertEqual(cmd.request_map(1), {
                "t": "req", "id": 1, "cmd": "soundEffectSet", "p": {"modeId": int(mode)}})
            self.assertEqual(cmd.timeout_seconds, 12.0)
        for device in (0, 5, 8, AudioOutputDevice.HDMI_EARC):
            self.assertEqual(plan_audio_output(FULL, device).parameter_map(), {
                "outputDevice": int(device)})
        for bad_mode in (5, 7, 99, 101):
            with self.assertRaises(ValueError):
                plan_sound_mode(FULL, bad_mode)
        for bad_output in (1, 2, 7, 9):
            with self.assertRaises(ValueError):
                plan_audio_output(FULL, bad_output)

    def test_dap_maps_individual_fields_and_clamps(self):
        fixtures = (
            (DapParameter.SURROUND, 90, {"dapSurround": 10}),
            (DapParameter.DIALOGUE_ENHANCE, 5, {"dapDialogueEnhance": 5}),
            (DapParameter.BASS_ENHANCE, -8, {"dapBassEnhance": 0}),
        )
        for parameter, value, data in fixtures:
            cmd = plan_dap(FULL, parameter, value)
            self.assertEqual(cmd.request_map(5), {
                "t": "req", "id": 5, "cmd": "soundEffectSet", "p": data})
        with self.assertRaises(TypeError):
            plan_dap(FULL, "bass", 1)

    def test_batch_equalizer_uses_upstream_band_order_and_reset_packet(self):
        old = [None, -3, 2, 2, -2]
        updated = plan_equalizer(FULL, old, [(4, 5), (1, 2), (2, 3), (0, 9), (0, 1), (3, 4)])
        reset = plan_equalizer_reset(FULL)
        self.assertEqual([cmd.request_map(n) for n, cmd in enumerate((updated, reset), start=4)], [
            {"t": "req", "id": 4, "cmd": "soundEffectSet", "p": {"eqLevels": [1, 2, 3, 4, 5]}},
            {"t": "req", "id": 5, "cmd": "soundEffectSet", "p": {"eqLevels": [0, 0, 0, 0, 0]}},
        ])
        self.assertEqual(old, [None, -3, 2, 2, -2])
        mutable = updated.parameter_map()
        mutable["eqLevels"][0] = 55
        self.assertEqual(updated.parameter_map()["eqLevels"], [1, 2, 3, 4, 5])

    def test_eq_clamps_existing_and_new_bands_and_rejects_bad_indices(self):
        result = plan_equalizer(FULL, [None, -50, 3, None, 55], [(3, -25)])
        self.assertEqual(result.parameter_map(), {"eqLevels": [0, -10, 3, -10, 10]})
        for bad_index in (-1, 5, True):
            with self.assertRaises(ValueError):
                plan_equalizer(FULL, (0,) * 5, [(bad_index, 2)])
        with self.assertRaises(ValueError):
            plan_equalizer(FULL, (0,) * 4, [(1, 2)])
        with self.assertRaises(ValueError):
            plan_equalizer(FULL, (0,) * 5, [])

    def test_no_plan_outside_the_upstream_capabilities(self):
        operations = (
            lambda caps: plan_volume(caps, 1, baseline_muted=None),
            lambda caps: plan_mute(caps, True),
            lambda caps: plan_sound_mode(caps, 1),
            lambda caps: plan_audio_output(caps, 8),
            lambda caps: plan_dap(caps, DapParameter.SURROUND, 1),
            lambda caps: plan_equalizer(caps, (0,) * 5, [(1, 2)]),
            plan_equalizer_reset,
        )
        for caps in (AudioCapabilities(sound_effect=True),
                     AudioCapabilities(connected=True, preset_exclusive=True, sound_effect=True)):
            for operation in operations:
                with self.assertRaises(AudioPlanUnavailable):
                    operation(caps)
        for operation in operations[2:]:
            with self.assertRaises(AudioPlanUnavailable):
                operation(BASIC)

    def test_wrong_types_do_not_silently_coerce(self):
        for operation in (
            lambda: plan_volume(BASIC, True, baseline_muted=None),
            lambda: plan_volume(BASIC, 20, baseline_muted=1),
            lambda: plan_mute(BASIC, 0),
            lambda: plan_sound_mode(FULL, True),
            lambda: plan_equalizer(FULL, (0,) * 5, [(0, False)]),
        ):
            with self.assertRaises(TypeError):
                operation()
        baseline = plan_mute(FULL, True)
        for rid in (False, 0, -1, 1 << 63):
            with self.assertRaises(ValueError):
                baseline.request_map(rid)
