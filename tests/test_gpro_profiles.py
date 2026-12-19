import unittest
from datetime import datetime, timezone, timedelta

from redmi_monitor.gpro_profiles import (ScheduleRule, ScheduleWindow, active_rule,
    format_minute, local_minute, parse_minute, validate_profile_settings)


class ScheduleTests(unittest.TestCase):
    def test_boundaries(self):
        day = ScheduleWindow(540, 1080)
        self.assertFalse(day.is_overnight)
        self.assertEqual([day.contains(x) for x in (539, 540, 1079, 1080)], [False, True, True, False])
        night = ScheduleWindow(1320, 420)
        self.assertTrue(night.is_overnight)
        self.assertEqual([night.contains(x) for x in (1319, 1320, 0, 419, 420)], [False, True, True, True, False])

    def test_last_enabled_matching_rule_is_winner(self):
        day = ScheduleWindow(540, 1080)
        a, b, c = ScheduleRule("a", "a", day), ScheduleRule("b", "b", day), ScheduleRule("c", "c", day, False)
        self.assertEqual(active_rule([a, b, c], 720), b)
        self.assertEqual(active_rule(iter([a, c]), 720), a)
        self.assertIsNone(active_rule([c], 720))

    def test_invalid_and_text_bridge(self):
        for a, b in ((1, 1), (-1, 1500), (True, 180)):
            self.assertFalse(ScheduleWindow(a, b).contains(1))
        self.assertEqual(parse_minute(" 08:05 "), 485)
        self.assertEqual(format_minute(485), "08:05")
        self.assertEqual(format_minute(-20), "00:00")
        self.assertEqual(format_minute(1440), "23:59")
        for s in ("24:00", "12:60", "invalid", "12: 4"):
            self.assertIsNone(parse_minute(s))
        self.assertEqual(ScheduleWindow.from_text("22:00", "07:00"), ScheduleWindow(1320, 420))

    def test_timezone_bridge(self):
        dt = datetime(2026, 1, 1, 22, 35, tzinfo=timezone.utc)
        for shift, expected in ((0, 1355), (8, 395), (-8, 875)):
            self.assertEqual(local_minute(dt, timezone(timedelta(hours=shift))), expected)


class ProfileTests(unittest.TestCase):
    baseline = dict(pictureMode=0, lightSensor=False, backlight=50, brightness=50,
        contrast=50, saturation=50, hue=50, sharpness=50, colorTemp=1,
        localDimming=0, dynamicDefinition=0, responseTime=1, colorSpace=0)

    def test_legacy_optional_fields_and_backlight_owner(self):
        validate_profile_settings(self.baseline, require_backlight=True)
        without_backlight = dict(self.baseline, backlight=None)
        validate_profile_settings(without_backlight, require_backlight=False)
        with self.assertRaisesRegex(ValueError, "backlight"):
            validate_profile_settings(without_backlight, require_backlight=True)

    def test_hdr_and_custom_color(self):
        valid = dict(self.baseline, pictureMode=7, hdrToneMapping=3, colorTemp=3,
            rgbGains=dict(red=524, green=1024, blue=1524))
        validate_profile_settings(valid, require_backlight=True)
        for invalid in (dict(valid, hdrToneMapping=None), dict(valid, rgbGains={"red": 523, "green": 1000, "blue": 1000})):
            with self.assertRaises(ValueError):
                validate_profile_settings(invalid, require_backlight=True)

    def test_out_of_bounds_and_bad_types(self):
        for overrides in ({"gammaOffset": -5}, {"hdmiRgbRange": 2}, {"gamma": True},
                          {"brightness": 5.5}, {"lightSensor": 1}, {"freesync": 1},
                          {"colorTemp": []}, {"rgbGains": "invalid"}):
            with self.subTest(overrides=overrides), self.assertRaises(ValueError):
                validate_profile_settings(dict(self.baseline, **overrides), require_backlight=True)


if __name__ == "__main__":
    unittest.main()

