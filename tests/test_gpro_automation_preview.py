from unittest import TestCase

from redmi_monitor.gpro_automation_preview import FixtureAutomation, SIMULATION_LABEL


class AutomationPreviewTests(TestCase):
    def test_fixture_starts_with_isolated_store_and_overnight_overlap(self):
        with FixtureAutomation() as first, FixtureAutomation() as other:
            self.assertIn("仅模拟", SIMULATION_LABEL)
            rows = first.snapshot().rules
            self.assertEqual(len(rows), 2)
            self.assertTrue(rows[1].overnight)
            self.assertEqual(rows[0].overlaps, (rows[1].id,))
            self.assertTrue(first.enable_rule(rows[1].id, False).ok)
            self.assertFalse(first.snapshot().rules[0].overlaps)
            self.assertTrue(other.snapshot().rules[0].overlaps)

    def test_profile_rule_crud_priority_and_reload(self):
        with FixtureAutomation() as fixture:
            added = fixture.add_profile(" 深夜 ")
            self.assertTrue(added.ok)
            profile = added.snapshot.profiles[-1]
            self.assertEqual(profile.name, "深夜")
            self.assertTrue(fixture.rename_profile(profile.id, "深夜2").ok)
            rule_res = fixture.save_rule(None, profile.id, "09:00", "11:30")
            rule = rule_res.snapshot.rules[0]
            self.assertTrue(rule_res.ok)
            self.assertEqual(rule.priority, 3)
            self.assertTrue(fixture.move_rule(rule.id, -1).ok)
            alter = fixture.save_rule(rule.id, profile.id, "09:30", "13:30")
            self.assertEqual(alter.snapshot.rules[0].start, "09:30")
            restored = fixture.reload()
            self.assertTrue(restored.ok)
            self.assertEqual(restored.snapshot, alter.snapshot)
            self.assertEqual(restored.snapshot.rules[0].priority, 2)
            self.assertTrue(fixture.remove_rule(rule.id).ok)
            self.assertTrue(fixture.remove_profile(profile.id).ok)

    def test_invalid_inputs_report_status_without_changes(self):
        with FixtureAutomation() as fixture:
            before = fixture.snapshot()
            self.assertFalse(fixture.add_profile("   ").ok)
            self.assertFalse(fixture.add_profile("夜间样例").ok)
            self.assertFalse(fixture.save_rule(None, "p1", "23:00", "23:00").ok)
            self.assertFalse(fixture.enable_rule("unknown", True).ok)
            self.assertEqual(fixture.reload().snapshot, before)

    def test_cleanup_and_close_are_idempotent(self):
        fixture = FixtureAutomation()
        with fixture:
            path = fixture._path
            self.assertTrue(path.exists())
        self.assertFalse(path.parent.exists())
        fixture.close()
        with self.assertRaisesRegex(RuntimeError, "closed"):
            fixture.snapshot()
