from dataclasses import replace
from unittest import TestCase

from redmi_monitor.gpro_media_policy import (
    MediaOptions, MediaRoute, key_down_kind, level_fraction, matching_keywords,
    name_matches, parse_system_defined, plan_media_key, pointer_matches,
    should_handle, step_level, volume_symbol,
)


class MediaPolicyTests(TestCase):
    def setUp(self):
        self.enabled = MediaOptions(brightness_enabled=True, volume_enabled=True)
        self.route = MediaRoute(True, True, True, True)

    def test_opt_in_permission_and_independent_routing_gates(self):
        self.assertFalse(MediaOptions().candidates)
        self.assertFalse(MediaOptions().permission_banner(False))
        self.assertTrue(self.enabled.permission_banner(False))
        self.assertFalse(self.enabled.permission_banner(True))
        self.assertTrue(should_handle("brightnessUp", self.enabled, self.route))
        self.assertTrue(should_handle("mute", self.enabled, self.route))
        for field in ("can_control", "target_attached"):
            closed = replace(self.route, **{field: False})
            self.assertFalse(should_handle("brightnessDown", self.enabled, closed))
            self.assertFalse(should_handle("volumeUp", self.enabled, closed))
        follow = replace(self.enabled, brightness_follow_active=True)
        self.assertFalse(should_handle("brightnessUp", follow, self.route))
        self.assertTrue(should_handle("mute", follow, self.route))
        self.assertFalse(should_handle("mute", self.enabled, replace(self.route, audio_output_matches=False)))
        self.assertTrue(should_handle("mute", self.enabled, replace(self.route, pointer_on_target=False)))
        self.assertFalse(should_handle("brightnessUp", self.enabled, replace(self.route, pointer_on_target=False)))
        self.assertFalse(should_handle("volumeUp", self.enabled, self.route, effective_tap=False))
        self.assertFalse(should_handle("volumeUp", self.enabled, self.route, key_down=False))
        self.assertFalse(should_handle("play", self.enabled, self.route))

    def test_pointer_and_audio_matching(self):
        keyword = matching_keywords(" Mi Monitor ", "MI MONITOR", "Redmi G Pro")
        self.assertEqual(keyword, ("Mi Monitor", "Redmi G Pro"))
        self.assertTrue(name_matches("MI MONITOR (eqMac)", keyword))
        self.assertFalse(name_matches("MacBook Air Speakers", keyword))
        self.assertFalse(name_matches(None, keyword))
        self.assertTrue(name_matches(None, ()))
        args = dict(screen_present=True, screen_id=2, is_builtin=False,
                    screen_name="Mi Monitor", target_id=2, keywords=keyword)
        self.assertTrue(pointer_matches(**args))
        self.assertFalse(pointer_matches(**{**args, "target_id": 3}))
        self.assertTrue(pointer_matches(**{**args, "screen_id": 0}))
        self.assertFalse(pointer_matches(**{**args, "screen_present": False, "keywords": ()}))
        self.assertFalse(pointer_matches(**{**args, "is_builtin": True, "keywords": ()}))

    def test_notches_boundaries_and_swift_half_up(self):
        for low in (0, 1):
            value = low
            for _ in range(16):
                value = step_level(value, 1, backlight=bool(low))
            self.assertEqual(value, 100)
            for _ in range(16):
                value = step_level(value, -1, backlight=bool(low))
            self.assertEqual(value, low)
        for value, direction, target in ((100, -1, 94), (0, 1, 6), (43, 1, 50),
                                         (43, -1, 38), (6, 1, 13), (-10, -1, 0), (999, 1, 100)):
            self.assertEqual(step_level(value, direction), target)
        self.assertEqual((level_fraction(-1), level_fraction(50), level_fraction(101)), (0, 0.5, 1))

    def test_mute_and_volume_hud(self):
        for value, symbol in ((0, "speaker.slash.fill"), (33, "speaker.wave.1.fill"),
                              (34, "speaker.wave.2.fill"), (66, "speaker.wave.2.fill"),
                              (67, "speaker.wave.3.fill")):
            self.assertEqual(volume_symbol(value, False), symbol)
            self.assertEqual(volume_symbol(value, True), "speaker.slash.fill")
        plan = plan_media_key("mute", self.enabled, self.route, volume=75)
        self.assertEqual((plan.value, plan.hud_fraction, plan.hud_value), (True, 0, "静音"))
        unmute = plan_media_key("mute", self.enabled, self.route, volume=75, muted=True)
        self.assertEqual((unmute.value, unmute.hud_fraction, unmute.hud_value), (False, 0.75, "75%"))
        up = plan_media_key("volumeUp", self.enabled, self.route, muted=True)
        self.assertEqual((up.value, up.debounce_ms, up.symbol), (56, 40, "speaker.wave.2.fill"))
        darken = plan_media_key("brightnessDown", self.enabled, self.route, backlight=1)
        self.assertEqual((darken.value, darken.ramp_ms, darken.debounce_ms, darken.user_backlight_adjusted),
                         (1, 220, 40, True))

    def test_raw_keycode_value_mapping_no_hooks(self):
        self.assertEqual(parse_system_defined((2 << 16) | 0x0A00), ("brightnessUp", True))
        self.assertEqual(parse_system_defined((2 << 16) | 0x0B00), ("brightnessUp", False))
        self.assertEqual(parse_system_defined((16 << 16) | 0x0A00), (None, True))
        self.assertEqual([key_down_kind(k) for k in (72, 73, 74, 144, 145, 122)],
                         ["volumeUp", "volumeDown", "mute", "brightnessUp", "brightnessDown", None])
