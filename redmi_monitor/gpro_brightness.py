"""Pure default brightness math adapted from GProCopilot v1.0.6.

Upstream: silence1422/GProCopilot, 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d.
Copyright (c) 2026 silenceLee. MIT; see third_party/gprocopilot/LICENSE.
No learned samples, runtime brightness state, persistence, or device I/O.
"""
from math import floor, isfinite, sqrt
from typing import Literal

BrightnessBucket = Literal["sdr", "hdr"]
_ANCHORS = {
    "sdr": ((0.0, 5.0), (0.25, 18.0), (0.5, 42.0), (0.75, 72.0), (1.0, 100.0)),
    "hdr": ((0.0, 10.0), (0.25, 28.0), (0.5, 55.0), (0.75, 80.0), (1.0, 100.0)),
}


def _finite(value: float) -> float:
    """Treat invalid external numeric input as an error, not a brightness command."""
    if not isfinite(value):
        raise ValueError("brightness inputs must be finite")
    return value


def normalize_brightness(brightness: float) -> float:
    """Clamp a finite normalized brightness to the supported interval."""
    return min(max(_finite(brightness), 0.0), 1.0)


def sdr_brightness_to_nits(brightness: float, max_nits: float = 500.0) -> float:
    """Upstream analytic SDR conversion, distinct from the perceptual buckets."""
    b = normalize_brightness(brightness)
    maximum = max(_finite(max_nits), 140.0)
    if b <= 0.5:
        return b * 280
    return 140 * pow(maximum / 140, (b - 0.5) / 0.5)


def analytic_sdr_backlight(brightness: float, max_frame_average_nits: float) -> float:
    """Legacy SDR mapping; EDID frame-average nits, not peak HDR nits."""
    denominator = max(_finite(max_frame_average_nits), 1.0)
    value = 1 + 99 * (sdr_brightness_to_nits(brightness) / denominator)
    return min(max(value, 1.0), 100.0)


def _evaluate_spline(x: float, points: tuple[tuple[float, float], ...]) -> float:
    widths = [right[0] - left[0] for left, right in zip(points, points[1:])]
    slopes = [(right[1] - left[1]) / width
              for left, right, width in zip(points, points[1:], widths)]
    tangents = [slopes[0]]
    tangents.extend(0.0 if left * right <= 0 else (left + right) / 2
                    for left, right in zip(slopes, slopes[1:]))
    tangents.append(slopes[-1])

    # Preserve upstream Fritsch–Carlson tangent limiting and traversal order.
    for i, slope in enumerate(slopes):
        if slope == 0:
            tangents[i] = tangents[i + 1] = 0.0
            continue
        a, b = tangents[i] / slope, tangents[i + 1] / slope
        norm_squared = a * a + b * b
        if norm_squared > 9:
            scale = 3 / sqrt(norm_squared)
            tangents[i] = scale * a * slope
            tangents[i + 1] = scale * b * slope

    i = 0
    while i < len(widths) - 1 and x > points[i + 1][0]:
        i += 1
    width = widths[i]
    t = (x - points[i][0]) / width
    t2 = t * t
    t3 = t2 * t
    return ((2 * t3 - 3 * t2 + 1) * points[i][1]
            + (t3 - 2 * t2 + t) * width * tangents[i]
            + (-2 * t3 + 3 * t2) * points[i + 1][1]
            + (t3 - t2) * width * tangents[i + 1])


def default_backlight(brightness: float, bucket: BrightnessBucket = "sdr") -> float:
    """Evaluate the uncalibrated perceptual SDR/HDR curve as a percentage."""
    if bucket not in _ANCHORS:
        raise ValueError("brightness bucket must be 'sdr' or 'hdr'")
    return min(max(_evaluate_spline(normalize_brightness(brightness), _ANCHORS[bucket]),
                   1.0), 100.0)


def default_backlight_percent(brightness: float, bucket: BrightnessBucket = "sdr") -> int:
    """Return the default curve as an integer using Swift's positive half-up rule."""
    value = default_backlight(brightness, bucket)
    whole = floor(value)
    return whole + (value - whole >= 0.5)
