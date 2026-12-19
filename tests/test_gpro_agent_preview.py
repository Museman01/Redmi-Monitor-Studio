"""Fixture-only Agent preview flow and restoration tests."""
import unittest

from redmi_monitor.gpro_agent_preview import (
    AgentWorkflowPreview, FixtureProvision, FixtureTarget, Phase,
)
from redmi_monitor.gpro_provision import ProvisionAction


STARTING = FixtureProvision(True, False, False, False, True)
OLD_READY = FixtureProvision(True, True, True, True, True, 11)


class AgentPreviewTests(unittest.TestCase):
    def setUp(self):
        self.preview = AgentWorkflowPreview()
        self.preview.select(FixtureTarget.FIRST)

    def pair(self, version=11):
        ticket = self.preview.begin_pairing(OLD_READY)
        self.assertTrue(self.preview.observe_paired_session(ticket, authenticated=True, version=version))
        return ticket

    def advance(self, adb="0"):
        self.pair()
        ticket = self.preview.begin_upgrade(artifact_verified=True)
        self.assertTrue(self.preview.observe_adb_baseline(ticket, reported_adb=adb))
        self.assertTrue(self.preview.observe_readiness(ticket, adb_ready=True))
        return ticket

    def test_pairing_requires_session_not_process_or_reported_version(self):
        p = self.preview
        ticket = p.begin_pairing(STARTING)
        self.assertEqual(p.view.provision.action, ProvisionAction.INSTALL)
        self.assertIs(p.view.phase, Phase.AWAIT_PROVISION)
        self.assertIsNone(p.view.confirmed_version)
        p.observe_provision(ticket, OLD_READY)
        self.assertIs(p.view.phase, Phase.AWAIT_SESSION)
        self.assertEqual(p.view.reported_version, 11)
        self.assertIsNone(p.view.confirmed_version)
        self.assertTrue(p.observe_paired_session(ticket, authenticated=False, version=11))
        self.assertIsNone(p.view.confirmed_version)
        p.observe_paired_session(ticket, authenticated=True, version=10)
        self.assertIs(p.view.phase, Phase.CONNECTED)
        self.assertEqual((p.view.reported_version, p.view.confirmed_version), (10, 10))

    def test_pinned_upgrade_requires_confirmation_and_restoration(self):
        p = self.preview
        ticket = self.advance()
        self.assertTrue(p.view.restore_pending)
        self.assertTrue(p.observe_artifact_result(ticket, success=True))
        self.assertEqual(p.view.reported_version, 12)
        self.assertIsNone(p.view.confirmed_version)
        p.observe_reconnect(ticket, authenticated=True, version=12)
        self.assertEqual(p.view.confirmed_version, 12)
        self.assertIs(p.view.phase, Phase.AWAIT_RESTORE)
        p.observe_restore(ticket, authenticated=False, reported_adb="0")
        self.assertTrue(p.view.restore_pending)
        self.assertIs(p.view.phase, Phase.AWAIT_RESTORE)
        p.observe_restore(ticket, authenticated=True, reported_adb="1")
        self.assertTrue(p.view.restore_pending)
        p.observe_restore(ticket, authenticated=True, reported_adb="0")
        self.assertFalse(p.view.restore_pending)
        self.assertIs(p.view.phase, Phase.UPGRADED)

    def test_original_adb_on_finishes_without_turning_it_off(self):
        p = self.preview
        ticket = self.advance("1")
        self.assertFalse(p.view.restore_pending)
        p.observe_artifact_result(ticket, success=True)
        p.observe_reconnect(ticket, authenticated=True, version=12)
        self.assertIs(p.view.phase, Phase.UPGRADED)
        self.assertFalse(p.observe_restore(ticket, authenticated=True, reported_adb="0"))

    def test_failure_keeps_restore_obligation_and_then_waits_for_manual_retry(self):
        p = self.preview
        ticket = self.advance()
        p.observe_artifact_result(ticket, success=False)
        self.assertIs(p.view.phase, Phase.AWAIT_RESTORE)
        self.assertTrue(p.view.restore_pending)
        p.observe_restore(ticket, authenticated=True, reported_adb="0")
        self.assertIs(p.view.phase, Phase.FAILED)
        self.assertFalse(p.view.restore_pending)
        self.assertIsNone(p.begin_upgrade(artifact_verified=True))
        self.assertIs(p.view.phase, Phase.COOLDOWN)
        self.assertIsNotNone(p.begin_upgrade(artifact_verified=True, manual_retry=True))
        self.assertIs(p.view.phase, Phase.AWAIT_BASELINE)

    def test_selection_race_discards_old_results_preserves_target_restore_marker(self):
        p = self.preview
        stale = self.advance()
        p.select(FixtureTarget.SECOND)
        self.assertFalse(p.view.restore_pending)
        self.assertFalse(p.observe_artifact_result(stale, success=True))
        self.assertFalse(p.observe_restore(stale, authenticated=True, reported_adb="0"))
        p.select(FixtureTarget.FIRST)
        self.assertTrue(p.view.restore_pending)
        self.pair(version=12)
        restored = p.begin_upgrade(artifact_verified=False)
        self.assertIs(p.view.phase, Phase.AWAIT_RESTORE)
        self.assertFalse(p.observe_restore(stale, authenticated=True, reported_adb="0"))
        self.assertTrue(p.observe_restore(restored, authenticated=True, reported_adb="0"))
        self.assertFalse(p.view.restore_pending)
        self.assertIs(p.view.phase, Phase.CONNECTED)

    def test_restores_even_when_authenticated_session_reports_unknown_version(self):
        p = self.preview
        self.advance()
        p.select(FixtureTarget.FIRST)
        self.pair(version=None)
        self.assertIsNone(p.view.confirmed_version)
        restored = p.begin_upgrade(artifact_verified=False)
        self.assertIs(p.view.phase, Phase.AWAIT_RESTORE)
        self.assertTrue(p.observe_restore(restored, authenticated=True, reported_adb="0"))
        self.assertFalse(p.view.restore_pending)

    def test_success_report_then_wrong_reconnected_version_fails_after_restore(self):
        p = self.preview
        ticket = self.advance()
        p.observe_artifact_result(ticket, success=True)
        p.observe_reconnect(ticket, authenticated=True, version=11)
        p.observe_restore(ticket, authenticated=True, reported_adb="0")
        self.assertIs(p.view.phase, Phase.FAILED)
        self.assertEqual(p.view.warning, "version_not_updated")
        self.assertEqual(p.view.confirmed_version, 11)
        self.assertFalse(p.view.restore_pending)

    def test_restoration_does_not_retroactively_confirm_failed_upgrade_reconnect(self):
        p = self.preview
        ticket = self.advance()
        p.observe_artifact_result(ticket, success=True)
        p.observe_reconnect(ticket, authenticated=False, version=12)
        self.assertEqual(p.view.reported_version, 12)
        self.assertIsNone(p.view.confirmed_version)
        p.observe_restore(ticket, authenticated=True, reported_adb="0")
        self.assertIs(p.view.phase, Phase.FAILED)
        self.assertEqual(p.view.warning, "session_missing")
        self.assertIsNone(p.view.confirmed_version)
        self.assertFalse(p.view.restore_pending)

    def test_missing_artifact_or_malformed_adb_baseline_never_advances(self):
        p = self.preview
        self.pair()
        self.assertIsNone(p.begin_upgrade(artifact_verified=False, manual_retry=True))
        self.assertIs(p.view.phase, Phase.CONNECTED)
        ticket = p.begin_upgrade(artifact_verified=True)
        p.observe_adb_baseline(ticket, reported_adb="unexpected")
        self.assertIs(p.view.phase, Phase.FAILED)
        self.assertFalse(p.view.restore_pending)
        self.assertTrue(p.view.simulated)
        self.assertFalse(p.observe_readiness(ticket, adb_ready=True))
