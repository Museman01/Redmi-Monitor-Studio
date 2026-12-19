from dataclasses import replace
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase

from redmi_monitor.gpro_preferences import (
    APPEARANCE_KEY, CLOSE_KEY, LOGIN_DESIRED_KEY, RESTORE_KEY, AppPreferences, Appearance,
    CloseBehavior, LoginObservation, LoginState, PreferenceError, PreferenceStore,
    reconcile_login, request_login,
)


class PreferencesTests(TestCase):
    def test_upstream_defaults_and_invalid_raw_values(self):
        fallback = AppPreferences(Appearance.SYSTEM, CloseBehavior.HIDE, True, None)
        self.assertEqual(AppPreferences.from_values({}), fallback)
        self.assertEqual(AppPreferences.from_values({
            APPEARANCE_KEY: "invalid", CLOSE_KEY: "future",
            RESTORE_KEY: "no", LOGIN_DESIRED_KEY: 1,
        }), fallback)

    def test_user_intent_distinct_from_effective_observation(self):
        approved = LoginObservation(LoginState.NEEDS_APPROVAL)
        on = request_login(AppPreferences(), enabled=True)
        self.assertTrue(on.preferences.autostart_desired)
        self.assertEqual(on.action, "register")
        self.assertTrue(on.show_approval_prompt(approved))
        self.assertFalse(approved.toggle_on)
        self.assertEqual(approved.label, "待用户批准")
        off = request_login(on.preferences, enabled=False)
        self.assertFalse(off.preferences.autostart_desired)
        self.assertEqual(off.action, "unregister")
        self.assertFalse(off.show_approval_prompt(approved))

    def test_boot_reconciliation_is_silent_and_only_repairs_enabled_intent(self):
        seen_enabled = LoginObservation(LoginState.ENABLED)
        inferred = reconcile_login(AppPreferences(), seen_enabled)
        self.assertTrue(inferred.preferences.autostart_desired)
        self.assertEqual(inferred.action, "none")
        approved = LoginObservation(LoginState.NEEDS_APPROVAL)
        for missing in (LoginState.NOT_REGISTERED, LoginState.NOT_FOUND):
            repair = reconcile_login(inferred.preferences, LoginObservation(missing))
            self.assertEqual(repair.action, "register")
            self.assertFalse(repair.show_approval_prompt(approved))
        self.assertEqual(reconcile_login(inferred.preferences, approved).action, "none")
        off = request_login(inferred.preferences, enabled=False)
        self.assertEqual(reconcile_login(off.preferences, seen_enabled).action, "none")

    def test_roundtrip_retains_unknown_preferences_and_no_default_file(self):
        with TemporaryDirectory() as directory:
            path = Path(directory, "fixture.json")
            store = PreferenceStore(path)
            self.assertFalse(path.exists())
            path.write_text('{"future":{"key":1},"gpro.input.shortcuts":[]}', encoding="utf-8")
            store = PreferenceStore(path)
            changed = AppPreferences(Appearance.DARK, CloseBehavior.QUIT, False, True)
            store.save(changed)
            self.assertEqual(PreferenceStore(path).preferences, changed)
            raw = json.loads(path.read_text(encoding="utf-8"))
            self.assertEqual(raw[APPEARANCE_KEY], "dark")
            self.assertEqual(raw[CLOSE_KEY], "quitApp")
            self.assertEqual(raw["future"], {"key": 1})
            self.assertEqual(raw["gpro.input.shortcuts"], [])
            store.save(replace(changed, autostart_desired=None))
            self.assertNotIn(LOGIN_DESIRED_KEY, json.loads(path.read_text(encoding="utf-8")))

    def test_corrupt_and_outdated_store_stop_without_data_loss(self):
        with TemporaryDirectory() as directory:
            path = Path(directory, "fixture.json")
            path.write_bytes(b"{broken")
            bad = PreferenceStore(path)
            self.assertIsNotNone(bad.load_error)
            self.assertEqual(bad.preferences, AppPreferences())
            with self.assertRaisesRegex(PreferenceError, "original retained"):
                bad.save(AppPreferences())
            self.assertEqual(path.read_bytes(), b"{broken")
            path.write_bytes(b"{}")
            outdated = PreferenceStore(path)
            fresh = PreferenceStore(path)
            fresh.save(AppPreferences(appearance=Appearance.LIGHT))
            with self.assertRaisesRegex(PreferenceError, "changed since"):
                outdated.save(AppPreferences())
            self.assertEqual(PreferenceStore(path).preferences.appearance, Appearance.LIGHT)
