"""GProCopilot v1.0.6 parity fixtures with synthetic timestamps only."""
import unittest

from redmi_monitor.gpro_update_policy import (
    AUTO_CHECK_INTERVAL_SECONDS, AppVersion, Availability, CheckError, UpdatePolicy,
    allows_automatic_check, is_ignored, should_present,
)


class UpdatePolicyTests(unittest.TestCase):
    def test_version_prefix_and_numeric_segments(self):
        parse = AppVersion.parse
        self.assertLess(parse("1.0.3"), parse("v1.0.4"))
        self.assertLess(parse("1.0.9"), parse("1.0.10"))
        self.assertEqual(parse("V1.0.5"), parse("1.0.5"))
        self.assertEqual(parse("v1"), parse("1.0.0"))
        self.assertEqual(hash(parse("v1")), hash(parse("1.0.0")))
        self.assertEqual(parse("v01.002.0").display_string, "1.2.0")

    def test_prerelease_is_ordered_naturally_but_stable_wins(self):
        parse = AppVersion.parse
        self.assertTrue(parse("v1.0.6-rc.1").is_prerelease)
        self.assertFalse(parse("v1.0.6").is_prerelease)
        self.assertLess(parse("v1.0.6-rc.2"), parse("1.0.6-RC.10"))
        self.assertEqual(parse("1.0.6-rc.2"), parse("1.0.6-RC.2"))
        self.assertLess(parse("1.0.6-rc.10"), parse("1.0.6"))
        self.assertLess(parse("1.0.6"), parse("1.0.7-beta.1"))
        self.assertEqual(parse("V1.02.6-rc.2").display_string, "1.2.6-rc.2")

    def test_upstream_invalid_version_cases_and_64_bit_limit(self):
        for bad in ("", "v", "V", "not-a-version", "1.0.x", "1..0", "1.0.5-",
                    "1.0.5 beta", "v1.0.5+meta", "1.２", " 1.2", "+1.0",
                    "1.0-rc_1", "9223372036854775808"):
            with self.subTest(bad=bad):
                self.assertIsNone(AppVersion.parse(bad))
        self.assertIsNotNone(AppVersion.parse("9223372036854775807"))

    def test_exact_cooldown_and_backoff_boundaries(self):
        self.assertEqual(AUTO_CHECK_INTERVAL_SECONDS, 24 * 3600)
        now = 1_000_000
        self.assertTrue(allows_automatic_check(now=now))
        self.assertFalse(allows_automatic_check(now=now, auto_check_enabled=False))
        self.assertFalse(allows_automatic_check(now=now, last_checked_at=now - 23 * 3600))
        self.assertFalse(allows_automatic_check(now=now, last_checked_at=now - 86_399.99))
        self.assertTrue(allows_automatic_check(now=now, last_checked_at=now - 86_400))
        self.assertFalse(allows_automatic_check(now=now, rate_limit_until=now + 0.01))
        self.assertTrue(allows_automatic_check(now=now, rate_limit_until=now))
        self.assertFalse(allows_automatic_check(now=now, last_checked_at=now,
                                                 rate_limit_until=now - 2))

    def test_auto_suppresses_ignored_but_manual_shows_without_badge(self):
        version = AppVersion.parse("1.0.6")
        self.assertTrue(is_ignored(version, "V1.0.6.0"))
        self.assertFalse(is_ignored(version, "garbage"))
        self.assertTrue(should_present(version, None, user_initiated=False))
        self.assertFalse(should_present(version, "v1.0.6", user_initiated=False))
        self.assertTrue(should_present(version, "v1.0.6", user_initiated=True))

        state = UpdatePolicy("1.0.5").ignore("v1.0.6")
        self.assertEqual(state.ignored_version, "1.0.6")
        checking, request = state.begin(20, user_initiated=False)
        suppressed = checking.succeeded(request, "1.0.6")
        self.assertIs(suppressed.status, Availability.IDLE)
        manual, request = suppressed.begin(21, user_initiated=True)
        shown = manual.succeeded(request, "1.0.6")
        self.assertIs(shown.status, Availability.AVAILABLE)
        self.assertFalse(shown.has_unignored_update)
        dismissed = shown.ignore("V1.0.6.0")
        self.assertIs(dismissed.status, Availability.IDLE)

    def test_up_to_date_or_prerelease_manual_vs_silent_auto(self):
        for candidate in (None, "1.0.5", "1.0.4", "1.0.9-rc.1"):
            for user in (True, False):
                state, request = UpdatePolicy("1.0.5").begin(10, user_initiated=user)
                completed = state.succeeded(request, candidate)
                expected = Availability.UP_TO_DATE if user else Availability.IDLE
                self.assertIs(completed.status, expected)
                self.assertEqual(completed.last_checked_at, 10)

    def test_rate_limited_automatic_and_manual_override(self):
        state, request = UpdatePolicy("1.0.5", last_checked_at=0).begin(100, user_initiated=True)
        state = state.failed(request, CheckError.RATE_LIMITED, rate_limit_until=300)
        self.assertIs(state.status, Availability.FAILED)
        self.assertEqual(state.last_checked_at, 0)
        self.assertIsNone(state.begin(200, user_initiated=False)[1])
        checking, request = state.begin(200, user_initiated=True)
        recovered = checking.succeeded(request, "1.0.6")
        self.assertIs(recovered.status, Availability.AVAILABLE)
        self.assertTrue(recovered.has_unignored_update)
        self.assertIsNone(recovered.rate_limit_until)
        self.assertEqual(recovered.last_checked_at, 200)

    def test_disabled_auto_still_manual_and_concurrent_checks_are_deduped(self):
        disabled = UpdatePolicy("1.0.5", auto_check_enabled=False)
        self.assertEqual(disabled.begin(1, user_initiated=False), (disabled, None))
        checking, first = disabled.begin(2, user_initiated=True)
        self.assertEqual(checking.begin(3, user_initiated=True), (checking, None))
        self.assertIs(checking.ignore("1.0.6"), checking)
        done = checking.succeeded(first, "1.0.6")
        newer, second = done.begin(3, user_initiated=True)
        self.assertNotEqual(first, second)
        self.assertIs(newer.succeeded(first, "1.0.99"), newer)
        self.assertIs(newer.failed(first, CheckError.UNAVAILABLE), newer)

    def test_automatic_error_is_silent_without_updating_success_timestamp(self):
        checking, request = UpdatePolicy("1").begin(12, user_initiated=False)
        state = checking.failed(request, CheckError.RATE_LIMITED, rate_limit_until=13)
        self.assertIs(state.status, Availability.IDLE)
        self.assertIsNone(state.error)
        self.assertIsNone(state.last_checked_at)
        self.assertEqual(state.rate_limit_until, 13)
        self.assertIsNone(state.begin(12.9, user_initiated=False)[1])
        self.assertIsNotNone(state.begin(13, user_initiated=False)[1])

    def test_invalid_version_after_success_and_wrong_time_inputs(self):
        state, request = UpdatePolicy("invalid").begin(22, user_initiated=True)
        completed = state.succeeded(request, "1.0.6")
        self.assertEqual(completed.last_checked_at, 22)
        self.assertIs(completed.status, Availability.FAILED)
        self.assertIs(completed.error, CheckError.INVALID_VERSION)
        for sample in (float("nan"), float("inf"), True):
            with self.assertRaises(ValueError):
                allows_automatic_check(now=sample)
