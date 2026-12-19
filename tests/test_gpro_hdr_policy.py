from dataclasses import replace
import unittest

from redmi_monitor.gpro_hdr_policy import (
    ENABLED_KEY, HDR_LEVEL_KEY, SDR_LEVEL_KEY, DimmingEligibility, DimmingMemory,
    DimmingSnapshot, allow_at_commit, decide, edit_level, manual_level,
)


class HDRDimmingTests(unittest.TestCase):
    def setUp(self):
        self.memory = DimmingMemory(True)
        self.connected = DimmingEligibility(connected=True)
        self.real_hdr = DimmingSnapshot(True, 0)

    def test_preference_defaults_and_legacy_does_not_enable(self):
        pref = {"gpro.rules.hdrDimmingEnabled": True, "gpro.rules.freesyncEnabled": True,
                HDR_LEVEL_KEY: 0, SDR_LEVEL_KEY: 8}
        self.assertEqual(DimmingMemory.from_preferences(pref), DimmingMemory(False, 3, 0))
        prefs = {ENABLED_KEY: True, HDR_LEVEL_KEY: 1, SDR_LEVEL_KEY: 2}
        self.assertEqual(DimmingMemory.from_preferences(prefs).preferences(), prefs)

    def test_exact_full_hdr_and_sdr_option_ranges(self):
        for hdr, levels in ((True, range(1, 4)), (False, range(4))):
            for level in levels:
                snap = DimmingSnapshot(hdr, (level + 1) % 4)
                _, intent = edit_level(self.memory, self.connected, snap, hdr=hdr, level=level)
                self.assertEqual((intent.following_signal_hdr, intent.level), (hdr, level))
                self.assertEqual((intent.jni_key, intent.jni_update), ("g_video__vid_local_dimming", 3))
                self.assertEqual(intent.on_jni_success(), (("picture_local_dimming", str(level)),
                                                          ("tv_picture_video_local_dimming", str(level))))
        for hdr, level in ((True, 0), (False, -1), (False, 4), (True, True)):
            self.assertEqual(edit_level(self.memory, self.connected, self.real_hdr, hdr=hdr, level=level),
                             (self.memory, None))

    def test_unknown_stale_duplicate_and_disabled_do_not_plan(self):
        for memory, snapshot, event in ((self.memory, DimmingSnapshot(None, 0), True),
                                         (self.memory, self.real_hdr, False),
                                         (self.memory, self.real_hdr, None),
                                         (self.memory, DimmingSnapshot(True, 3), True),
                                         (DimmingMemory(), self.real_hdr, True)):
            self.assertIsNone(decide(memory, self.connected, snapshot, event_is_hdr=event))
        self.assertIsNone(decide(self.memory, DimmingEligibility(), self.real_hdr, event_is_hdr=True))

    def test_preset_vrr_and_recheck_after_a_signal_transition(self):
        intent = decide(self.memory, self.connected, self.real_hdr, event_is_hdr=True)
        self.assertTrue(allow_at_commit(intent, self.connected, self.real_hdr))
        for field in ("preset_busy", "preset_exclusive", "vrr_transition"):
            gates = replace(self.connected, **{field: True})
            self.assertIsNone(decide(self.memory, gates, self.real_hdr, event_is_hdr=True))
            self.assertFalse(allow_at_commit(intent, gates, self.real_hdr))
        self.assertFalse(allow_at_commit(intent, self.connected, DimmingSnapshot(None, 0)))
        self.assertFalse(allow_at_commit(intent, self.connected, DimmingSnapshot(False, 0)))
        self.assertFalse(allow_at_commit(intent, self.connected, DimmingSnapshot(True, 3)))
        self.assertFalse(allow_at_commit(intent, self.connected, self.real_hdr, same_session=False))

    def test_inactive_edit_waits_manual_change_not_relearned(self):
        updated, intent = edit_level(self.memory, self.connected, self.real_hdr, hdr=False, level=2)
        self.assertIsNone(intent)
        self.assertEqual(updated.sdr_level, 2)
        self.assertEqual(decide(updated, self.connected, DimmingSnapshot(False, 1), event_is_hdr=False).level, 2)
        same, changed = manual_level(updated, self.real_hdr, 1)
        self.assertEqual(same, updated)
        self.assertEqual(changed, DimmingSnapshot(True, 1))
        self.assertEqual(same.hdr_level, 3)
