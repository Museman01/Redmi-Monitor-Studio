"""Pinned upstream agent upgrade policy translated to offline decisions."""
import unittest

from redmi_monitor.gpro_agent_upgrade import (
    Decision, FailureKey, Outcome, Ownership, RestoreDecision, RestoreObligation,
    UpgradeTarget, assess, clear_retry_cooldown, confirm_restored, finish,
    next_restore, plan_baseline, should_upgrade,
)
from redmi_monitor.gpro_provision import PINNED_AGENT


TARGET = UpgradeTarget("paired-monitor", "fixture-host", 39876)
OTHER = UpgradeTarget("other-monitor", "another-fixture", 39876)
OWNER = Ownership(TARGET, 4)
RESTORE = RestoreObligation.for_target(TARGET)
KEY = FailureKey(TARGET, 11)


class UpgradeTests(unittest.TestCase):
    def test_pinned_artifact_and_explicit_positive_version_gate(self):
        self.assertEqual((PINNED_AGENT.tag, PINNED_AGENT.version_code), ("v2.0", 12))
        self.assertEqual(PINNED_AGENT.sha256,
                         "2cbb9583207e5d4beb1592322fa42d1a5ae097c711769a847cf4ed05f58d3dcc")
        for remote in (None, -1, 0, True, "11", 12, 13):
            self.assertFalse(should_upgrade(remote))
        self.assertTrue(should_upgrade(1))
        self.assertTrue(should_upgrade(11))

    def test_readiness_requires_owner_auth_and_verified_pinned_artifact(self):
        self.assertIs(assess(owner=None, authenticated=True, remote_version=11,
                             artifact_verified=True).decision, Decision.NOT_READY)
        self.assertIs(assess(owner=OWNER, authenticated=False, remote_version=11,
                             artifact_verified=True).decision, Decision.NOT_READY)
        self.assertIs(assess(owner=OWNER, authenticated=True, remote_version=11).decision,
                      Decision.NOT_READY)
        self.assertIs(assess(owner=OWNER, authenticated=True, remote_version=11,
                             busy=True, artifact_verified=True).decision, Decision.BUSY)
        assessment = assess(owner=OWNER, authenticated=True, remote_version=11,
                            artifact_verified=True)
        self.assertIs(assessment.decision, Decision.SNAPSHOT_REQUIRED)
        self.assertEqual(assessment.key, KEY)

    def test_original_on_retained_original_off_creates_obligation(self):
        on = plan_baseline(OWNER, observed_owner=OWNER, reported_adb=" 1 ")
        self.assertTrue(on.originally_enabled)
        self.assertFalse(on.needs_temporary_access)
        self.assertIsNone(on.obligation)
        off = plan_baseline(OWNER, observed_owner=OWNER, reported_adb=" 0 ")
        self.assertFalse(off.originally_enabled)
        self.assertTrue(off.needs_temporary_access)
        self.assertEqual(off.obligation, RESTORE)
        for bad in (None, "", "false", "N/A", "2"):
            with self.assertRaises(ValueError):
                plan_baseline(OWNER, observed_owner=OWNER, reported_adb=bad)

    def test_matching_marker_changes_baseline_without_redundant_access(self):
        matching = plan_baseline(OWNER, observed_owner=OWNER, reported_adb="1",
                                 pending_restore=RESTORE)
        self.assertTrue(matching.current_enabled)
        self.assertFalse(matching.originally_enabled)
        self.assertFalse(matching.needs_temporary_access)
        self.assertEqual(matching.obligation, RESTORE)
        other_marker = RestoreObligation(TARGET.device_id, OTHER.host)
        unrelated = plan_baseline(OWNER, observed_owner=OWNER, reported_adb="1",
                                  pending_restore=other_marker)
        self.assertTrue(unrelated.originally_enabled)
        self.assertIsNone(unrelated.obligation)

    def test_manual_retry_only_bypasses_cooldown_for_matching_failed_target(self):
        failures = frozenset({KEY})
        flags = dict(owner=OWNER, authenticated=True, artifact_verified=True, failed=failures)
        self.assertIs(assess(remote_version=11, **flags).decision, Decision.COOLDOWN)
        self.assertIs(assess(remote_version=10, **flags).decision, Decision.SNAPSHOT_REQUIRED)
        self.assertIs(assess(remote_version=11, manual_retry=True, **flags).decision,
                      Decision.SNAPSHOT_REQUIRED)
        self.assertIs(assess(remote_version=12, manual_retry=True, **flags).decision,
                      Decision.NOT_NEEDED)
        self.assertEqual(clear_retry_cooldown(failures, saved=True, busy=False), frozenset())
        self.assertEqual(clear_retry_cooldown(failures, saved=True, busy=True), failures)

    def test_pending_cleanup_precedes_version_even_on_manual_retry(self):
        state = assess(owner=OWNER, authenticated=True, remote_version=12,
                       pending_restore=RESTORE, manual_retry=True)
        self.assertIs(state.decision, Decision.RESTORE_PENDING)
        self.assertIs(assess(owner=Ownership(OTHER, 4), authenticated=True, remote_version=12,
                             pending_restore=RESTORE).decision, Decision.NOT_NEEDED)

    def test_lost_generation_never_reuses_stale_owner_or_clears_marker(self):
        changed = Ownership(TARGET, 5)
        with self.assertRaises(ValueError):
            plan_baseline(OWNER, observed_owner=changed, reported_adb="0")
        self.assertIs(next_restore(RESTORE, expected_owner=OWNER, current_owner=changed,
                                   authenticated=True), RestoreDecision.REVERIFY_OWNER)
        self.assertEqual(confirm_restored(RESTORE, expected_owner=OWNER, current_owner=changed,
                                          authenticated=True, reported_adb="0"), RESTORE)
        baseline = plan_baseline(OWNER, observed_owner=OWNER, reported_adb="0")
        aborted = finish(baseline, KEY, current_owner=changed, authenticated=True,
                         remote_version=12, primary_success=True, reported_adb="0")
        self.assertIs(aborted.outcome, Outcome.ABORTED)
        self.assertEqual(aborted.obligation, RESTORE)
        self.assertEqual(aborted.failed, frozenset())

    def test_failure_retains_or_clears_marker_based_on_verified_restore(self):
        baseline = plan_baseline(OWNER, observed_owner=OWNER, reported_adb="0")
        kwargs = dict(current_owner=OWNER, authenticated=True, remote_version=12)
        failed = finish(baseline, KEY, primary_success=False, **kwargs)
        self.assertIs(failed.outcome, Outcome.FAILED)
        self.assertEqual(failed.failed, frozenset({KEY}))
        self.assertEqual(failed.obligation, RESTORE)
        restored = finish(baseline, KEY, primary_success=False, reported_adb="0", **kwargs)
        self.assertIs(restored.outcome, Outcome.FAILED)
        self.assertIsNone(restored.obligation)
        unconfirmed = finish(baseline, KEY, primary_success=True, reported_adb="1", **kwargs)
        self.assertEqual(unconfirmed.reason, "restore_unconfirmed")

    def test_completed_upgrade_requires_authenticated_correct_version_and_cleanup(self):
        baseline = plan_baseline(OWNER, observed_owner=OWNER, reported_adb="0")
        for authenticated, remote, reason in (
            (False, 12, "session_missing"), (True, None, "version_not_updated"),
            (True, 11, "version_not_updated"),
        ):
            out = finish(baseline, KEY, current_owner=OWNER, authenticated=authenticated,
                         remote_version=remote, primary_success=True, reported_adb="0")
            self.assertIs(out.outcome, Outcome.FAILED)
            self.assertEqual(out.reason, reason)
        success = finish(baseline, KEY, current_owner=OWNER, authenticated=True,
                         remote_version=13, primary_success=True, reported_adb="0")
        self.assertIs(success.outcome, Outcome.UPGRADED)
        self.assertIsNone(success.obligation)
        with self.assertRaises(ValueError):
            finish(baseline, FailureKey(TARGET, 11, bundled_version=99),
                   current_owner=OWNER, authenticated=True, remote_version=99,
                   primary_success=True, reported_adb="0")
