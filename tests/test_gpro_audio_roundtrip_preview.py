import unittest

from redmi_monitor.gpro_audio_reversible import VolumePhase
from redmi_monitor.gpro_audio_roundtrip_preview import FixtureVolumePanel
from redmi_monitor.gpro_audio_roundtrip_view import RoundtripAction


class VolumePanelTests(unittest.TestCase):
    def test_two_separate_approvals_with_independent_fresh_fixture_samples(self):
        panel = FixtureVolumePanel()
        views = [panel.advance() for _ in range(6)]
        self.assertEqual([v.action for v in views],
                         [RoundtripAction.APPROVE_APPLY, RoundtripAction.CONFIRM_APPLY,
                          RoundtripAction.CHECK_RESTORE, RoundtripAction.APPROVE_RESTORE,
                          RoundtripAction.CONFIRM_RESTORE, None])
        self.assertIs(views[-1].phase, VolumePhase.COMPLETE)
        self.assertEqual([v.last_confirmed_volume for v in views], [23, 23, 27, 27, 27, 23])

    def test_manual_change_will_not_offer_restore(self):
        panel = FixtureVolumePanel()
        for _ in range(3):
            panel.advance()
        result = panel.advance(simulate_manual_change=True)
        self.assertIs(result.phase, VolumePhase.BLOCKED)
        self.assertIsNone(result.consent)
        self.assertIn("手动改动", result.title)
