import math
import unittest

from redmi_monitor.gpro_brightness import (
    analytic_sdr_backlight,
    default_backlight,
    default_backlight_percent,
    normalize_brightness,
    sdr_brightness_to_nits,
)


class BrightnessTests(unittest.TestCase):
    def test_default_anchors(self):
        for bucket, expected in (
            ("sdr", [5, 18, 42, 72, 100]),
            ("hdr", [10, 28, 55, 80, 100]),
        ):
            with self.subTest(bucket=bucket):
                self.assertEqual(
                    [default_backlight_percent(i / 4, bucket) for i in range(5)],
                    expected,
                )

    def test_cubic_not_linear_and_output_rounding(self):
        self.assertAlmostEqual(default_backlight(0.125, "sdr"), 10.8125)
        self.assertAlmostEqual(default_backlight(0.125, "hdr"), 18.4375)
        self.assertEqual(default_backlight_percent(0.125, "sdr"), 11)
        self.assertEqual(default_backlight_percent(0.125, "hdr"), 18)

    def test_dense_default_sampling_is_monotonic(self):
        for bucket in ("sdr", "hdr"):
            with self.subTest(bucket=bucket):
                points = [default_backlight_percent(i / 1000, bucket) for i in range(1001)]
                self.assertEqual(points, sorted(points))
                self.assertTrue(all(1 <= point <= 100 for point in points))

    def test_finite_normalization_and_invalid_bucket(self):
        self.assertEqual(normalize_brightness(-0.25), 0.0)
        self.assertEqual(normalize_brightness(1.25), 1.0)
        self.assertEqual(default_backlight_percent(-10, "hdr"), 10)
        self.assertEqual(default_backlight_percent(10, "hdr"), 100)
        for bad in (math.inf, -math.inf, math.nan):
            with self.subTest(bad=bad):
                with self.assertRaises(ValueError):
                    default_backlight(bad)
                with self.assertRaises(ValueError):
                    analytic_sdr_backlight(0.5, bad)
        with self.assertRaises(ValueError):
            default_backlight(0.5, "unknown")

    def test_analytic_curve_uses_frame_average(self):
        self.assertEqual(sdr_brightness_to_nits(0), 0)
        self.assertEqual(sdr_brightness_to_nits(0.5), 140)
        self.assertAlmostEqual(sdr_brightness_to_nits(0.75), math.sqrt(140 * 500))
        self.assertAlmostEqual(sdr_brightness_to_nits(1), 500)
        self.assertEqual(sdr_brightness_to_nits(1, 100), 140)
        self.assertEqual(analytic_sdr_backlight(0, 603.66), 1)
        self.assertAlmostEqual(analytic_sdr_backlight(1, 603.66), 82.9998, places=3)
        self.assertEqual(analytic_sdr_backlight(1, 100), 100)


if __name__ == "__main__":
    unittest.main()
