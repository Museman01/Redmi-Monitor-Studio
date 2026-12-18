from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase

from redmi_monitor.gpro_automation_view import AutomationPreferencesModel, ProfileError
from redmi_monitor.gpro_profile_store import ProfileStore

_FIXTURE = dict(pictureMode=0, lightSensor=False, brightness=13, contrast=51,
                saturation=52, hue=53, sharpness=54, colorTemp=1, localDimming=1,
                dynamicDefinition=2, responseTime=3, colorSpace=2)


class AutomationPreferencesTests(TestCase):
    def setUp(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.path = Path(folder.name, "profiles.json")
        self.model = AutomationPreferencesModel(ProfileStore(self.path))
        self.model.add_profile("first", " 晚间 ", _FIXTURE, updated_at=0)
        self.model.add_profile("second", "Movie", _FIXTURE, updated_at=1)

    def test_trim_validate_duplicate_and_atomic_failure(self):
        self.assertEqual(self.model.view().profiles[0].name, "晚间")
        original = self.path.read_bytes()
        with self.assertRaisesRegex(ProfileError, "不能为空"):
            self.model.rename_profile("first", "   ", updated_at=2)
        with self.assertRaisesRegex(ProfileError, "同名"):
            self.model.rename_profile("first", " MOVIE ", updated_at=2)
        with self.assertRaisesRegex(ProfileError, "duplicate profile"):
            self.model.add_profile("first", "Other", _FIXTURE, updated_at=3)
        self.assertEqual(self.path.read_bytes(), original)
        self.assertTrue(self.model.rename_profile("second", "movie", updated_at=4))
        next_model = AutomationPreferencesModel(ProfileStore(self.path))
        self.assertEqual(next_model.view().profiles[1].name, "movie")
        self.assertEqual(next_model.view().profiles[1].updated_at, 4)

    def test_overlap_sorted_display_and_stored_last_rule_priority(self):
        self.model.save_rule("early", "first", "00:05", "01:00")
        self.model.save_rule("night", "second", "23:00", "00:30")
        self.model.save_rule("later", "second", "01:00", "03:00")
        self.model.save_rule("day", "second", "11:00", "12:00")
        view = self.model.view(chronological=True)
        self.assertEqual(tuple(r.id for r in view.rules), ("early", "later", "day", "night"))
        first, later, _, night = view.rules
        self.assertEqual(first.overlaps, ("night",))
        self.assertEqual(later.overlaps, ())
        self.assertTrue(night.overnight)
        self.assertEqual(night.overlaps, ("early",))
        self.assertEqual(night.priority, 2)
        self.assertEqual(self.model.winning_rule(12).id, "night")
        self.assertTrue(self.model.move_rule("night", -1))
        self.assertEqual(self.model.winning_rule(12).id, "early")
        self.assertEqual(self.model.winning_rule(30).id, "early")

    def test_edit_disable_reenable_persist_and_remove(self):
        self.model.save_rule("night", "first", "23:00", "00:30")
        with self.assertRaisesRegex(ProfileError, "开始、结束时间"):
            self.model.save_rule("night", "first", "20:00", "20:00")
        with self.assertRaisesRegex(ProfileError, "预设已删除"):
            self.model.save_rule("night", "missing", "20:00", "23:00")
        self.model.save_rule("night", "second", "22:30", "00:45")
        self.assertTrue(self.model.enable_rule("night", False))
        restored = AutomationPreferencesModel(ProfileStore(self.path))
        self.assertIsNone(restored.winning_rule(10))
        self.assertFalse(restored.view().rules[0].enabled)
        self.assertEqual(restored.view().rules[0].profile_name, "Movie")
        self.assertEqual(restored.view().rules[0].start, "22:30")
        self.assertTrue(restored.enable_rule("night", True))
        self.assertEqual(restored.winning_rule(10).profile_id, "second")
        self.assertTrue(restored.remove_rule("night"))
        self.assertFalse(restored.remove_rule("night"))

    def test_delete_profile_removes_related_rules_and_saved_session_state(self):
        self.model.save_rule("old", "second", "20:00", "21:30")
        self.model.save_rule("keep", "first", "22:00", "23:00")
        cfg = self.model.store.config
        cfg.update(activeProfileID="second", activeDeviceIdentity="fixture",
                   applicationIncomplete=True,
                   session=dict(ruleID="old", appliedTargetID="second", previousProfileID="first", startedAt=3))
        self.model.store.save(cfg)
        self.assertTrue(self.model.remove_profile("second"))
        restored = AutomationPreferencesModel(ProfileStore(self.path))
        self.assertEqual([row.id for row in restored.view().rules], ["keep"])
        cfg = restored.store.config
        self.assertFalse(cfg["applicationIncomplete"])
        self.assertNotIn("activeProfileID", cfg)
        self.assertNotIn("activeDeviceIdentity", cfg)
        self.assertNotIn("session", cfg)

    def test_external_update_and_invalid_file_preserved(self):
        stale = AutomationPreferencesModel(ProfileStore(self.path))
        self.model.rename_profile("first", "下午", updated_at=8)
        newer = self.path.read_bytes()
        with self.assertRaisesRegex(ProfileError, "changed since"):
            stale.rename_profile("first", "早晨", updated_at=9)
        self.assertEqual(self.path.read_bytes(), newer)
        self.path.write_bytes(b"bad json")
        invalid = AutomationPreferencesModel(ProfileStore(self.path))
        self.assertIsNotNone(invalid.view().load_error)
        with self.assertRaisesRegex(ProfileError, "original bytes retained"):
            invalid.save_rule("night", "first", "20:00", "21:00")
        self.assertEqual(self.path.read_bytes(), b"bad json")
