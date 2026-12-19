import contextlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from redmi_monitor.gpro_start import main

_SETTINGS = dict(pictureMode=0,lightSensor=False,backlight=30,brightness=40,contrast=50,
  saturation=60,hue=50,sharpness=50,colorTemp=1,localDimming=1,dynamicDefinition=1,responseTime=2,colorSpace=0)


class LocalProfilesTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.path = Path(temp.name, "selection.json")
        self.source = Path(temp.name, "incoming.json")
        self.source.write_text(json.dumps(_SETTINGS), encoding="utf-8")

    def cli(self, *args):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err), patch(
                "asyncio.open_connection", side_effect=AssertionError("profiles never contact a monitor")):
            result = main(["profiles", "--file", str(self.path), *args])
        return result, json.loads(out.getvalue()) if out.getvalue() else None

    def test_durable_import_rule_readout_disable_and_confirmed_remove_without_device(self):
        self.assertEqual(self.cli("list")[1]["profiles"], [])
        self.assertFalse(self.path.exists())
        self.assertEqual(self.cli("import", "p1", "夜间", str(self.source)), (0, {"saved": True, "profile_id": "p1"}))
        self.assertEqual(self.cli("save-rule", "r1", "p1", "22:30", "06:00")[0], 0)
        self.assertEqual(self.cli("rule-at", "03:00")[1]["rule_id"], "r1")
        self.assertEqual(self.cli("disable-rule", "r1")[0], 0)
        self.assertFalse(self.cli("rule-at", "03:00")[1]["matched"])
        self.assertEqual(self.cli("rename", "p1", "夜间柔和")[0], 0)
        self.assertEqual(self.cli("list")[1]["profiles"][0]["name"], "夜间柔和")
        self.assertEqual(self.cli("remove", "p1", "--yes")[0], 0)
        self.assertEqual(self.cli("list")[1]["rules"], [])

    def test_invalid_edit_and_corrupt_destination_do_not_write(self):
        self.assertEqual(self.cli("import", "p1", "夜间", str(self.source))[0], 0)
        before = self.path.read_bytes()
        self.assertEqual(self.cli("save-rule", "r1", "p1", "22:30", "22:30")[0], 2)
        self.assertEqual(before, self.path.read_bytes())
        self.path.write_bytes(b"{corrupt")
        self.assertEqual(self.cli("rename", "p1", "Other")[0], 2)
        self.assertEqual(self.path.read_bytes(), b"{corrupt")

    def test_duplicate_import_keys_are_rejected_without_creating_destination(self):
        self.source.write_text('{"brightness": 40, "brightness": 50}', encoding="utf-8")
        self.assertEqual(self.cli("import", "p1", "夜间", str(self.source))[0], 2)
        self.assertFalse(self.path.exists())

    def test_clone_preserves_settings_without_copying_schedule_or_activation(self):
        self.assertEqual(self.cli("import", "p1", "夜间", str(self.source))[0], 0)
        self.assertEqual(self.cli("save-rule", "r1", "p1", "22:00", "06:00")[0], 0)
        before = json.loads(self.path.read_bytes())
        self.assertEqual(self.cli("clone", "p1", "p2", " 副本 "), (0, {"saved": True, "profile_id": "p2"}))
        after = json.loads(self.path.read_bytes())
        self.assertEqual(after["profiles"][0], before["profiles"][0])
        self.assertEqual(after["profiles"][1]["settings"], _SETTINGS)
        self.assertEqual(after["profiles"][1]["name"], "副本")
        self.assertEqual(after["rules"], before["rules"])
        self.assertEqual({k: v for k, v in after.items() if k != "profiles"},
                         {k: v for k, v in before.items() if k != "profiles"})

    def test_clone_rejects_missing_source_and_conflicts_without_writing(self):
        self.assertEqual(self.cli("clone", "missing", "p2", "Name")[0], 2)
        self.assertFalse(self.path.exists())
        self.assertEqual(self.cli("import", "p1", "Movie", str(self.source))[0], 0)
        before = self.path.read_bytes()
        for args in (("missing", "p2", "Name"), ("p1", "p1", "Other"),
                     ("p1", "p2", " MOVIE "), ("p1", "p2", "   ")):
            with self.subTest(args=args):
                self.assertEqual(self.cli("clone", *args)[0], 2)
                self.assertEqual(self.path.read_bytes(), before)

    def test_batch_saved_settings_are_atomic_and_preserve_rules(self):
        self.assertEqual(self.cli("import", "p1", "Profile", str(self.source))[0], 0)
        self.assertEqual(self.cli("save-rule", "r1", "p1", "22:00", "05:00")[0], 0)
        before = self.path.read_bytes()
        for assignments in (("--set", "brightness=0", "--set", "contrast=101"),
                            ("--set", "brightness=0", "--set", "brightness=1"),
                            ("--set", "brightness")):
            self.assertEqual(self.cli("set-settings", "p1", *assignments)[0], 2)
            self.assertEqual(self.path.read_bytes(), before)
        args = ("set-settings", "p1", "--set", "brightness=0", "--set", "lightSensor=true")
        status, result = self.cli(*args)
        self.assertEqual(status, 0)
        self.assertIs(result["changed"], True)
        self.assertEqual(result["settings"], {"brightness": 0, "lightSensor": True})
        after = self.path.read_bytes()
        self.assertEqual(json.loads(after)["rules"], json.loads(before)["rules"])
        self.assertIs(self.cli(*args)[1]["changed"], False)
        self.assertEqual(self.path.read_bytes(), after)

    def test_compare_saved_values_only_and_no_write(self):
        self.assertEqual(self.cli("import", "p1", "夜间", str(self.source))[0], 0)
        self.source.write_text(json.dumps({**_SETTINGS, "gammaOffset": 0, "freesync": False,
                                           "future": "电影"}), encoding="utf-8")
        self.assertEqual(self.cli("import", "p2", "电影", str(self.source))[0], 0)
        before = self.path.read_bytes()
        status, result = self.cli("compare", "p1", "p2")
        self.assertEqual(status, 0)
        self.assertEqual(set(result["differences"]), {"gammaOffset", "freesync", "future"})
        self.assertEqual(result["differences"]["gammaOffset"],
                         {"left": {"present": False}, "right": {"present": True, "value": 0}})
        self.assertIs(result["differences"]["freesync"]["right"]["value"], False)
        self.assertEqual(self.cli("compare", "p1", "p1"), (0, {"differences": {}}))
        self.assertEqual(self.cli("compare", "p1", "missing"), (2, None))
        self.assertEqual(self.path.read_bytes(), before)

    def test_compare_actual_cli_ascii_and_bounded_output(self):
        import os
        import subprocess
        import sys
        self.assertEqual(self.cli("import", "p1", "One", str(self.source))[0], 0)
        self.source.write_text(json.dumps({**_SETTINGS, "future": "电影"}), encoding="utf-8")
        self.assertEqual(self.cli("import", "p2", "Two", str(self.source))[0], 0)
        cmd = [sys.executable, "-m", "redmi_monitor.gpro_start", "profiles", "--file",
               str(self.path), "compare", "p1", "p2"]
        env = {**os.environ, "PYTHONIOENCODING": "ascii"}
        result = subprocess.run(cmd, env=env, capture_output=True, check=True)
        self.assertEqual(json.loads(result.stdout.decode("ascii"))["differences"]["future"]["right"]["value"], "电影")
        data = json.loads(self.path.read_text(encoding="utf-8"))
        data["profiles"][1]["settings"]["future"] = "电" * 15000
        raw = json.dumps(data).encode()
        self.path.write_bytes(raw)
        result = subprocess.run(cmd, env=env, capture_output=True)
        self.assertEqual((result.returncode, result.stdout), (2, b""))
        self.assertIn(b"exceeds 64 KiB", result.stderr)
        self.assertEqual(self.path.read_bytes(), raw)

    def test_compare_deeply_nested_file_reports_clean_failure(self):
        import subprocess
        import sys
        raw = b'{"profiles":[],"rules":[],"forward":' + b'[' * 4000 + b'0' + b']' * 4000 + b'}'
        self.path.write_bytes(raw)
        result = subprocess.run(
            [sys.executable, "-m", "redmi_monitor.gpro_start", "profiles", "--file",
             str(self.path), "compare", "p1", "p2"], capture_output=True,
        )
        self.assertEqual((result.returncode, result.stdout), (2, b""))
        self.assertIn(b"left unchanged", result.stderr)
        self.assertNotIn(b"Traceback", result.stderr)
        self.assertEqual(self.path.read_bytes(), raw)

    def test_compare_budget_reserves_two_byte_newline(self):
        from redmi_monitor.gpro_profiles_cli import ProfileError, _compare_json
        config = {"profiles": [{"id": "p", "settings": {"x": False}},
                               {"id": "q", "settings": {"x": True}}]}
        encoded = _compare_json(config, "p", "q")
        with patch("redmi_monitor.gpro_profiles_cli._COMPARE_MAX_BYTES", len(encoded) + 1):
            with self.assertRaises(ProfileError):
                _compare_json(config, "p", "q")
        with patch("redmi_monitor.gpro_profiles_cli._COMPARE_MAX_BYTES", len(encoded) + 2):
            self.assertEqual(_compare_json(config, "p", "q"), encoded)

    def test_export_cli_roundtrip_and_no_overwrite(self):
        import subprocess
        import sys
        self.source.write_text(json.dumps({**_SETTINGS, "future": {"identity": "hidden"}}), encoding="utf-8")
        self.assertEqual(self.cli("import", "p1", "Private", str(self.source))[0], 0)
        self.assertEqual(self.cli("import", "p2", "Other", str(self.source))[0], 0)
        self.assertEqual(self.cli("save-rule", "r1", "p1", "22:00", "06:00")[0], 0)
        original = self.path.read_bytes()
        destination = self.path.with_name("new-settings.json")
        self.assertEqual(self.cli("export", "missing", str(destination))[0], 2)
        self.assertFalse(destination.exists())
        result = subprocess.run([sys.executable, "-m", "redmi_monitor.gpro_start", "profiles",
                                 "--file", str(self.path), "export", "p1", str(destination)],
                                capture_output=True, check=True)
        self.assertEqual(json.loads(result.stdout), {"exported": True})
        self.assertEqual(json.loads(destination.read_bytes()), _SETTINGS)
        self.assertEqual(self.path.read_bytes(), original)
        self.assertEqual(self.cli("export", "p1", str(self.path))[0], 2)
        self.assertEqual(self.cli("export", "p1", str(destination))[0], 2)
        self.assertEqual(json.loads(destination.read_bytes()), _SETTINGS)
        self.assertEqual(self.cli("import", "p3", "Imported", str(destination))[0], 0)

    def test_move_rule_actual_cli_changes_winner_but_keeps_runtime_state(self):
        import subprocess
        import sys
        self.assertEqual(self.cli("import", "p1", "One", str(self.source))[0], 0)
        self.assertEqual(self.cli("import", "p2", "Two", str(self.source))[0], 0)
        self.assertEqual(self.cli("save-rule", "r1", "p1", "22:00", "06:00")[0], 0)
        self.assertEqual(self.cli("save-rule", "r2", "p2", "22:00", "06:00")[0], 0)
        self.assertEqual(self.cli("rule-at", "23:00")[1]["rule_id"], "r2")
        before = json.loads(self.path.read_bytes())
        before.update(activeProfileID="p2", activeDeviceIdentity="fixture",
                      session=dict(ruleID="r2", appliedTargetID="p2", startedAt=0),
                      applicationIncomplete=True)
        self.path.write_text(json.dumps(before), encoding="utf-8")
        command = [sys.executable, "-m", "redmi_monitor.gpro_start", "profiles", "--file", str(self.path)]
        result = subprocess.run([*command, "move-rule", "r1", "higher"], capture_output=True, check=True)
        self.assertEqual(json.loads(result.stdout), {"saved": True})
        readback = subprocess.run([*command, "rule-at", "23:00"], capture_output=True, check=True)
        self.assertEqual(json.loads(readback.stdout)["rule_id"], "r1")
        self.assertEqual(json.loads(self.path.read_bytes()), {**before, "rules": before["rules"][::-1]})
        unchanged = self.path.read_bytes()
        self.assertEqual(self.cli("move-rule", "r1", "higher"), (1, {"saved": False}))
        self.assertEqual(self.cli("move-rule", "missing", "lower")[0], 2)
        self.assertEqual(self.path.read_bytes(), unchanged)
        self.assertEqual(self.cli("move-rule", "r1", "lower"), (0, {"saved": True}))
        self.assertEqual(json.loads(self.path.read_bytes()), before)

    def test_edit_setting_actual_cli_preserves_unknown_state_and_is_noop_same_value(self):
        import subprocess
        import sys
        self.assertEqual(self.cli("import", "p1", "Movie", str(self.source))[0], 0)
        self.assertEqual(self.cli("save-rule", "r1", "p1", "22:00", "06:00")[0], 0)
        before = json.loads(self.path.read_bytes())
        before.update(activeProfileID="p1", activeDeviceIdentity="fixture",
                      session=dict(ruleID="r1", appliedTargetID="p1", startedAt=0))
        before["profiles"][0]["settings"]["future"] = {"keep": [False, 0]}
        self.path.write_text(json.dumps(before), encoding="utf-8")
        command = [sys.executable, "-m", "redmi_monitor.gpro_start", "profiles", "--file",
                   str(self.path), "set-setting", "p1", "brightness", "0"]
        result = subprocess.run(command, capture_output=True, check=True)
        self.assertEqual(json.loads(result.stdout),
                         {"saved": True, "changed": True, "field": "brightness", "value": 0})
        after = json.loads(self.path.read_bytes())
        self.assertEqual({k: v for k, v in after.items() if k != "profiles"},
                         {k: v for k, v in before.items() if k != "profiles"})
        expected_profile = before["profiles"][0]
        expected_profile["settings"]["brightness"] = 0
        expected_profile["updatedAt"] = after["profiles"][0]["updatedAt"]
        self.assertEqual(after["profiles"], [expected_profile])
        unchanged = self.path.read_bytes()
        duplicate = subprocess.run(command, capture_output=True, check=True)
        self.assertFalse(json.loads(duplicate.stdout)["changed"])
        self.assertEqual(self.path.read_bytes(), unchanged)

    def test_edit_setting_rejects_bad_types_bounds_and_missing_profile(self):
        self.assertEqual(self.cli("import", "p1", "Movie", str(self.source))[0], 0)
        original = self.path.read_bytes()
        for id, field, value in (("p1", "brightness", "true"), ("p1", "brightness", "10.0"),
                                 ("p1", "brightness", "101"), ("p1", "backlight", "0"),
                                 ("p1", "lightSensor", "0"), ("p1", "gamma", "null"),
                                 ("missing", "brightness", "12")):
            self.assertEqual(self.cli("set-setting", id, field, value)[0], 2)
            self.assertEqual(self.path.read_bytes(), original)
        self.assertIs(self.cli("set-setting", "p1", "lightSensor", "true")[1]["value"], True)

    def test_preview_and_remove_both_reject_an_ambiguous_profile_id(self):
        self.assertEqual(self.cli("import", "p1", "One", str(self.source))[0], 0)
        self.assertEqual(self.cli("save-rule", "r1", "p1", "22:00", "05:00")[0], 0)
        data = json.loads(self.path.read_bytes())
        data["profiles"].append({**data["profiles"][0], "name": "Duplicate ID"})
        raw = json.dumps(data).encode()
        self.path.write_bytes(raw)
        for args in (("preview-remove", "p1"), ("remove", "p1", "--yes")):
            self.assertEqual(self.cli(*args)[0], 2)
            self.assertEqual(self.path.read_bytes(), raw)

    def test_preview_remove_actual_cli_matches_delete_without_leaking_device_binding(self):
        import subprocess
        import sys
        self.assertEqual(self.cli("import", "p1", "Movie", str(self.source))[0], 0)
        self.assertEqual(self.cli("import", "p2", "Night", str(self.source))[0], 0)
        self.assertEqual(self.cli("save-rule", "r1", "p1", "22:00", "06:00")[0], 0)
        self.assertEqual(self.cli("save-rule", "r2", "p2", "18:00", "20:00")[0], 0)
        config = json.loads(self.path.read_bytes())
        config.update(activeProfileID="p1", activeDeviceIdentity="sensitive-device-identifier",
                      applicationIncomplete=True,
                      session=dict(ruleID="r2", appliedTargetID="p2", previousProfileID="p1", startedAt=1))
        self.path.write_text(json.dumps(config), encoding="utf-8")
        before = self.path.read_bytes()
        actual = subprocess.run([sys.executable, "-m", "redmi_monitor.gpro_start", "profiles",
                                 "--file", str(self.path), "preview-remove", "p1"],
                                capture_output=True, check=True)
        self.assertEqual(json.loads(actual.stdout), {
            "dry_run": True, "remove_rule_ids": ["r1"], "clear_active_profile": True,
            "clear_active_device_binding": True, "reset_application_incomplete": True,
            "session_action": "clear_previous_profile",
        })
        self.assertNotIn(b"sensitive-device-identifier", actual.stdout)
        self.assertEqual(self.cli("preview-remove", "p2")[1]["session_action"], "clear_session")
        self.assertEqual(self.cli("preview-remove", "missing"), (2, None))
        self.assertEqual(self.path.read_bytes(), before)
        self.assertEqual(self.cli("remove", "p1", "--yes")[0], 0)
        after = json.loads(self.path.read_bytes())
        self.assertNotIn("activeDeviceIdentity", after)
        self.assertNotIn("activeProfileID", after)
        self.assertFalse(after["applicationIncomplete"])
        self.assertNotIn("previousProfileID", after["session"])
        self.assertEqual([row["id"] for row in after["rules"]], ["r2"])

    def test_rule_at_selected_profile_explains_overlap_and_never_writes(self):
        import subprocess
        import sys
        self.assertEqual(self.cli("import", "p1", "One", str(self.source))[0], 0)
        self.assertEqual(self.cli("import", "p2", "Two", str(self.source))[0], 0)
        for rule, target, start, end in (("night", "p1", "22:00", "06:00"),
                                         ("morning", "p1", "07:00", "08:00"),
                                         ("off", "p1", "22:00", "06:00"),
                                         ("later", "p2", "23:00", "01:00")):
            self.assertEqual(self.cli("save-rule", rule, target, start, end)[0], 0)
        self.assertEqual(self.cli("disable-rule", "off")[0], 0)
        original = self.path.read_bytes()
        result = subprocess.run([sys.executable, "-m", "redmi_monitor.gpro_start", "profiles",
                                 "--file", str(self.path), "rule-at", "00:30", "--profile", "p1"],
                                capture_output=True, check=True)
        data = json.loads(result.stdout)
        self.assertFalse(data["selected_profile_wins"])
        self.assertEqual(data["winning_rule_id"], "later")
        self.assertEqual(data["selected_profile_rules"], [
            {"rule_id": "night", "priority": 1, "status": "shadowed_by_later_rule"},
            {"rule_id": "morning", "priority": 2, "status": "outside_window"},
            {"rule_id": "off", "priority": 3, "status": "disabled"}])
        self.assertTrue(self.cli("rule-at", "05:00", "--profile", "p1")[1]["selected_profile_wins"])
        unmatched = self.cli("rule-at", "09:00", "--profile", "p1")[1]
        self.assertIsNone(unmatched["winning_rule_id"])
        self.assertIsNone(unmatched["winning_profile_id"])
        self.assertFalse(unmatched["selected_profile_wins"])
        self.assertEqual(self.cli("rule-at", "05:00", "--profile", "missing"), (2, None))
        self.assertEqual(self.path.read_bytes(), original)

    def test_rule_explanation_rejects_duplicate_rules_or_orphan_winner(self):
        self.assertEqual(self.cli("import", "p1", "One", str(self.source))[0], 0)
        self.assertEqual(self.cli("save-rule", "r1", "p1", "22:00", "06:00")[0], 0)
        original = self.path.read_bytes()
        for invalid in ("duplicate_rule", "orphan_winner"):
            with self.subTest(invalid=invalid):
                config = json.loads(original)
                if invalid == "duplicate_rule":
                    config["rules"].append(config["rules"][0].copy())
                else:
                    config["rules"][0]["profileID"] = "unknown"
                self.path.write_text(json.dumps(config), encoding="utf-8")
                before = self.path.read_bytes()
                self.assertEqual(self.cli("rule-at", "00:30", "--profile", "p1"), (2, None))
                self.assertEqual(self.path.read_bytes(), before)

    def test_rule_explanation_bounds_ascii_json_with_windows_line_ending(self):
        from redmi_monitor.gpro_automation_view import ProfileError
        from redmi_monitor.gpro_profiles_cli import _explain_profile_at

        rule = {"id": "夜", "profileID": "p1", "enabled": False,
                "window": {"startMinute": 1, "endMinute": 2}}
        config = {"profiles": [{"id": "p1"}], "rules": [rule]}
        short = _explain_profile_at(config, None, "p1", 0)
        self.assertIn(r"\u591c", short)
        rule["id"] += "a" * (64 * 1024 - len("\r\n") - len(short))
        exact = _explain_profile_at(config, None, "p1", 0)
        self.assertEqual(len((exact + "\r\n").encode("ascii")), 64 * 1024)
        rule["id"] += "a"
        with self.assertRaisesRegex(ProfileError, "exceeds 64 KiB"):
            _explain_profile_at(config, None, "p1", 0)

    def test_existing_symlink_is_refused_before_opening_target(self):
        self.path.symlink_to(self.source)
        before = self.source.read_bytes()
        self.assertEqual(self.cli("list")[0], 2)
        self.assertEqual(self.source.read_bytes(), before)

    def test_preferences_entry_point_never_creates_a_file_on_show(self):
        out = io.StringIO()
        with contextlib.redirect_stdout(out), patch(
                "asyncio.open_connection", side_effect=AssertionError("preferences never contact a monitor")):
            self.assertEqual(main(["preferences", "--path", str(self.path), "show"]), 0)
        self.assertEqual(json.loads(out.getvalue())["theme"], "system")
        self.assertFalse(self.path.exists())

    def set_up_rules(self):
        self.assertEqual(self.cli("import", "p1", "First", str(self.source))[0], 0)
        self.assertEqual(self.cli("import", "p2", "Second", str(self.source))[0], 0)
        self.assertEqual(self.cli("save-rule", "r1", "p1", "21:00", "06:00", "--disabled")[0], 0)
        self.assertEqual(self.cli("save-rule", "r2", "p2", "22:00", "05:00")[0], 0)
        doc = json.loads(self.path.read_bytes())
        doc["rules"][0]["window"]["extra"] = {"note": "preserve"}
        doc["rules"][0]["extra"] = ["keep"]
        doc["session"] = {"ruleID": "r2", "appliedTargetID": "p2", "startedAt": 0}
        self.path.write_text(json.dumps(doc, indent=2), encoding="utf-8")
        return doc

    def test_partial_rule_edit_preserves_enablement_priority_and_unrelated_data(self):
        original = self.set_up_rules()
        actual = self.cli("edit-rule", "r1", "--start", "23:15", "--profile", "p2")
        self.assertEqual(actual, (0, {"saved": True, "changed": True, "priority": 1,
                                      "enabled": False, "rule_id": "r1", "profile_id": "p2",
                                      "start": "23:15", "end": "06:00"}))
        original["rules"][0]["profileID"] = "p2"
        original["rules"][0]["window"]["startMinute"] = 1395
        self.assertEqual(json.loads(self.path.read_bytes()), original)
        self.assertEqual(self.cli("rule-at", "23:30")[1]["rule_id"], "r2")
        self.assertFalse(self.cli("rule-at", "05:30")[1]["matched"])

    def test_noop_and_rejected_edits_do_not_rewrite(self):
        original = self.set_up_rules()
        before = self.path.read_bytes()
        for args in (("r1",), ("r1", "--end", "21:00"), ("r1", "--start", "25:00"),
                     ("r1", "--profile", "missing"), ("missing", "--end", "07:30")):
            with self.subTest(args=args):
                self.assertEqual(self.cli("edit-rule", *args)[0], 2)
                self.assertEqual(self.path.read_bytes(), before)
        self.assertFalse(self.cli("edit-rule", "r1", "--start", "21:00")[1]["changed"])
        self.assertEqual(self.path.read_bytes(), before)

        original["rules"].append(original["rules"][0].copy())
        self.path.write_text(json.dumps(original), encoding="utf-8")
        before = self.path.read_bytes()
        self.assertEqual(self.cli("edit-rule", "r1", "--end", "07:30")[0], 2)
        self.assertEqual(self.path.read_bytes(), before)
