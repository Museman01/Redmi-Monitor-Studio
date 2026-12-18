from unittest import TestCase

from redmi_monitor.gpro_preferences import Appearance, CloseBehavior, LoginObservation, LoginState
from redmi_monitor.gpro_preferences_preview import FixturePreferences, SIMULATION_LABEL


class PreferencesPreviewTests(TestCase):
    def test_original_options_persist_only_in_temporary_fixture(self):
        with FixturePreferences() as prefs, FixturePreferences() as other:
            self.assertIn("仅模拟", SIMULATION_LABEL)
            self.assertEqual(prefs.snapshot().appearance_label, "跟随系统")
            self.assertEqual(prefs.snapshot().close_label, "仅关闭窗口")
            self.assertTrue(prefs.snapshot().preferences.restore_on_connect)
            self.assertTrue(prefs.set_appearance(Appearance.DARK).ok)
            self.assertEqual(prefs.set_close_behavior(CloseBehavior.QUIT).close_label, "退出应用")
            self.assertFalse(prefs.set_restore(False).preferences.restore_on_connect)
            after = prefs.reload()
            self.assertEqual(after.appearance_label, "深色")
            self.assertFalse(after.preferences.restore_on_connect)
            self.assertEqual(after.close_label, "退出应用")
            self.assertEqual(other.snapshot().appearance_label, "跟随系统")

    def test_login_desired_and_observed_distinct_failed_result_persists_intent(self):
        with FixturePreferences() as prefs:
            wait = prefs.set_login(True, fixture_result="待用户批准")
            self.assertEqual(wait.desired_login_label, "希望开启")
            self.assertFalse(wait.observed_login.toggle_on)
            self.assertTrue(wait.shows_manual_approval)
            self.assertEqual(wait.login_intent, "register")
            failed = prefs.set_login(True, fixture_result="注册失败")
            self.assertFalse(failed.ok)
            self.assertEqual(failed.observed_login.state, LoginState.FAILED)
            self.assertEqual(prefs.reload().desired_login_label, "希望开启")
            off = prefs.set_login(False)
            self.assertEqual((off.desired_login_label, off.login_intent), ("希望关闭", "unregister"))

    def test_simulated_startup_reconciliation_never_prompts(self):
        with FixturePreferences() as prefs:
            backfill = prefs.simulate_launch(observed=LoginObservation(LoginState.ENABLED))
            self.assertEqual((backfill.desired_login_label, backfill.login_intent), ("希望开启", "none"))
            launch = prefs.simulate_launch(fixture_result="待用户批准",
                                           observed=LoginObservation(LoginState.NOT_FOUND))
            self.assertEqual(launch.observed_login.state, LoginState.NEEDS_APPROVAL)
            self.assertEqual(launch.login_intent, "register")
            self.assertFalse(launch.shows_manual_approval)

    def test_invalid_options_and_disposal(self):
        with FixturePreferences() as prefs:
            self.assertFalse(prefs.set_login(True, fixture_result="bad").ok)
            self.assertFalse(prefs.set_appearance("bad").ok)
            self.assertEqual(prefs.reload().desired_login_label, "未设置")
            path = prefs._path
        self.assertFalse(path.parent.exists())
        with self.assertRaisesRegex(RuntimeError, "closed"):
            prefs.snapshot()
