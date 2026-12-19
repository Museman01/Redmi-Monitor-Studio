import unittest

from redmi_monitor import gpro_shell_policy as s


class ShellPolicyTests(unittest.TestCase):
    def test_login_precedence_and_default(self):
        self.assertIs(s.launch_mode(), s.LaunchMode.MANUAL)
        self.assertIs(s.launch_mode(["--GPRO-launched-as-login-item"]), s.LaunchMode.MANUAL)
        self.assertIs(s.launch_mode(native_login_item_flag=True), s.LaunchMode.MANUAL)
        self.assertIs(s.launch_mode(native_open_application=True), s.LaunchMode.MANUAL)
        self.assertIs(s.launch_mode(native_open_application=True, native_login_item_flag=True), s.LaunchMode.LOGIN)
        self.assertIs(s.launch_mode(["program.exe", s.LOGIN_ARGUMENT]), s.LaunchMode.LOGIN)

    def test_lifecycle_plans(self):
        self.assertEqual(s.plan_launch(s.LaunchMode.LOGIN),
                         s.LaunchPlan(True, False, True, True, 3))
        self.assertEqual(s.plan_launch(s.LaunchMode.MANUAL), s.LaunchPlan(True, True, False, True, 3))
        self.assertEqual(s.plan_launch(s.LaunchMode.MANUAL, test_host_blocked=True),
                         s.LaunchPlan(False, False, False, False, None))
        self.assertIsNone(s.plan_launch(s.LaunchMode.LOGIN, launch_tasks_scheduled=True).update_delay_seconds)

    def test_close_preferences_terminate_and_reopen(self):
        for missing_or_hide in (None, "unknown", "closeWindow"):
            self.assertIs(s.close_action(missing_or_hide), s.CloseAction.HIDE_WINDOW)
        self.assertIs(s.close_action("quitApp"), s.CloseAction.QUIT)
        self.assertIs(s.close_action("quitApp", terminating=True), s.CloseAction.ALLOW_CLOSE)
        self.assertFalse(s.TERMINATE_AFTER_LAST_WINDOW_CLOSED)
        self.assertEqual(s.plan_reopen(has_visible_window=False), s.ReopenPlan(True, False))
        self.assertEqual(s.plan_reopen(has_visible_window=True), s.ReopenPlan(False, True))

    def test_dock_ignores_hidden_panels_and_untitled(self):
        windows = [s.WindowVisibility(False), s.WindowVisibility(True, panel=True),
                   s.WindowVisibility(True, titled=False)]
        self.assertFalse(s.dock_visible(windows))
        self.assertTrue(s.dock_visible([*windows, s.WindowVisibility(True)]))

    def test_menu_gate(self):
        self.assertEqual(s.menu_availability(s.MenuContext(saved_monitor=True)),
                         s.MenuAvailability(True, True, True, True, True, True, False, False))
        self.assertEqual(s.menu_availability(s.MenuContext(connected=True, saved_monitor=True,
                                                          checking_updates=True, brightness_sync_available=True,
                                                          monitor_control_allowed=True, source_switch_capability=True)),
                         s.MenuAvailability(True, True, True, False, False, False, True, True))
        gated = s.menu_availability(s.MenuContext(connected=True, brightness_sync_available=True,
                                                switching_source=True, source_switch_capability=True))
        self.assertFalse(gated.brightness_sync)
        self.assertFalse(gated.switch_source)
        self.assertFalse(s.menu_availability(s.MenuContext(saved_monitor=True, connecting=True)).reconnect)

    def test_default_and_small_dimensions(self):
        self.assertEqual(s.initial_content_size(), (1200, 780))
        self.assertEqual(s.minimum_content_size(), (900, 568))
        self.assertEqual(s.initial_content_size(s.Rect(0, 0, 800, 600)), (800, 548))
        self.assertEqual(s.minimum_content_size(s.Rect(0, 0, 500, 300)), (500, 320))
        self.assertEqual(s.FRAME_SAVE_DEBOUNCE_SECONDS, 0.4)

    def test_fit_negative_origin_and_best_screen(self):
        left, right = s.Rect(-1000, 0, 1000, 800), s.Rect(0, 0, 1200, 800)
        self.assertEqual(s.fit_frame(s.Rect(-1800, 400, 1050, 450), left), s.Rect(-1000, 350, 1000, 450))
        self.assertEqual(s.restore_frame(s.Rect(-700, 100, 800, 600), [right, left]),
                         s.Rect(-800, 100, 800, 600))
        self.assertEqual(s.restore_frame(s.Rect(-120, 0, 120, 80), [right, left]),
                         s.Rect(-120, 0, 120, 80))

    def test_unplugged_or_corrupt_saved_frame(self):
        screen = s.Rect(100, 50, 1000, 700)
        self.assertEqual(s.restore_frame(s.Rect(4000, 2000, 600, 300), [screen]),
                         s.Rect(300, 250, 600, 300))
        self.assertEqual(s.restore_frame(s.Rect(1099, 749, 1100, 900), [screen]), screen)
        self.assertEqual(s.restore_frame(s.Rect(float("nan"), 10, 600, 500), [screen], frame_chrome_height=40),
                         s.Rect(150, 82.5, 900, 635))
        self.assertIsNone(s.restore_frame(None, []))


if __name__ == "__main__":
    unittest.main()
