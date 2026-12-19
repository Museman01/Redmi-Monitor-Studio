import json
import os
from contextlib import redirect_stderr, redirect_stdout
from io import StringIO
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase

from redmi_monitor.gpro_profile_backup import backup, import_config, inspect, main, merge_profile, restore
from redmi_monitor.gpro_profile_store import ProfileStore, ProfileStoreError
from redmi_monitor.gpro_automation_view import AutomationPreferencesModel

_SETTINGS = dict(pictureMode=0, lightSensor=False, brightness=13, contrast=51,
                 saturation=52, hue=53, sharpness=54, colorTemp=1, localDimming=1,
                 dynamicDefinition=2, responseTime=3, colorSpace=2)


class ProfileBackupTests(TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.original = self.root / "source.json"
        self.archive = self.root / "library.json"
        self.destination = self.root / "restore.json"
        data = {
            "profiles": [
                {"id": "screen", "name": "电影", "updatedAt": 123, "settings": _SETTINGS},
                {"id": "late", "name": "夜间", "updatedAt": 456, "settings": _SETTINGS},
            ],
            "rules": [
                {"id": "day", "profileID": "screen", "enabled": True,
                 "window": {"startMinute": 1200, "endMinute": 1400}},
                {"id": "night", "profileID": "late", "enabled": True,
                 "window": {"startMinute": 1350, "endMinute": 90}},
            ],
            "applicationIncomplete": True,
            "activeProfileID": "late",
            "activeDeviceIdentity": "sensitive-fixture",
            "baseline": {"deviceIdentity": "sensitive-fixture", "capturedAt": 123, "settings": _SETTINGS},
            "session": {"ruleID": "night", "appliedTargetID": "late", "startedAt": 456},
        }
        self.original.write_text(json.dumps(data), encoding="utf-8")

    def test_backup_restore_roundtrip_preserves_order_not_live_state(self):
        raw = self.original.read_bytes()
        self.assertEqual(backup(self.original, self.archive)["rules"], 2)
        self.assertNotIn("sensitive-fixture", self.archive.read_text(encoding="utf-8"))
        self.assertEqual(inspect(self.archive)["profiles"], 2)
        restore(self.archive, self.destination)
        editor = AutomationPreferencesModel(ProfileStore(self.destination))
        self.assertEqual([row.name for row in editor.view().profiles], ["电影", "夜间"])
        self.assertEqual(editor.winning_rule(1370).id, "night")
        self.assertFalse(editor.store.config["applicationIncomplete"])
        self.assertNotIn("baseline", editor.store.config)
        self.assertNotIn("session", editor.store.config)
        self.assertEqual(self.original.read_bytes(), raw)

    def test_raw_import_scrubs_unknown_fields(self):
        data = json.loads(self.original.read_text(encoding="utf-8"))
        data["profiles"][0]["settings"]["endpoint"] = "secret"
        data["profiles"][0]["device"] = "secret"
        data["rules"][0]["path"] = "secret"
        self.original.write_text(json.dumps(data), encoding="utf-8")
        self.assertEqual(import_config(self.original, self.destination)["profiles"], 2)
        self.assertNotIn("secret", self.destination.read_text(encoding="utf-8"))

    def test_destination_never_clobbered_even_same_file_or_link(self):
        before = self.original.read_bytes()
        self.destination.write_text("leave untouched", encoding="utf-8")
        with self.assertRaisesRegex(ProfileStoreError, "already exists"):
            backup(self.original, self.destination)
        with self.assertRaisesRegex(ProfileStoreError, "already exists"):
            backup(self.original, self.original)
        link = self.root / "existing-hardlink"
        os.link(self.original, link)
        with self.assertRaisesRegex(ProfileStoreError, "already exists"):
            backup(self.original, link)
        self.assertEqual(self.original.read_bytes(), before)
        self.assertEqual(self.destination.read_text(encoding="utf-8"), "leave untouched")

    def test_malformed_duplicate_ids_and_orphan_rule_rejected_without_write(self):
        good = json.loads(self.original.read_text(encoding="utf-8"))
        for scenario in ("duplicate-key", "duplicate-id", "orphan", "oversize"):
            with self.subTest(scenario=scenario):
                if scenario == "duplicate-key":
                    raw = b'{"profiles":[],"profiles":[],"rules":[],"applicationIncomplete":false}'
                elif scenario == "duplicate-id":
                    cloned = {**good, "profiles": good["profiles"] + good["profiles"][:1]}
                    raw = json.dumps(cloned).encode()
                elif scenario == "orphan":
                    cloned = {**good, "rules": [{**good["rules"][0], "profileID": "gone"}]}
                    raw = json.dumps(cloned).encode()
                else:
                    raw = b" " * (1024 * 1024 + 1)
                self.original.write_bytes(raw)
                with self.assertRaises(ProfileStoreError):
                    backup(self.original, self.archive)
                self.assertFalse(self.archive.exists())

    def test_reject_tampered_archive_version_payload_and_symlink(self):
        backup(self.original, self.archive)
        valid = json.loads(self.archive.read_text(encoding="utf-8"))
        tainted = {**valid, "library": {**valid["library"], "activeDeviceIdentity": "fixture"}}
        for raw in ({**valid, "version": True}, {**valid, "version": 2}, tainted):
            self.archive.write_text(json.dumps(raw), encoding="utf-8")
            with self.assertRaises(ProfileStoreError):
                restore(self.archive, self.destination)
            self.assertFalse(self.destination.exists())
        symlink = self.root / "pointer"
        symlink.symlink_to(self.original)
        with self.assertRaises(ValueError):
            import_config(symlink, self.destination)
        self.assertFalse(self.destination.exists())

    def test_cli_backup_and_inspect_dont_emit_source_data(self):
        out, error = StringIO(), StringIO()
        with redirect_stdout(out), redirect_stderr(error):
            self.assertEqual(main(["backup", str(self.original), str(self.archive)]), 0)
        result = json.loads(out.getvalue())
        self.assertEqual(result, {"action": "backup", "profiles": 2, "rules": 2,
                                  "device_state_transferred": False})
        self.assertEqual(error.getvalue(), "")

    def test_merge_one_profile_actual_launcher_preserves_inputs_and_rule_priority(self):
        import subprocess
        import sys
        backup(self.original, self.archive)
        base_path = self.root / "base.json"
        saved = json.loads(self.original.read_bytes())
        saved["profiles"] = saved["profiles"][:1]
        saved["rules"] = saved["rules"][:1]
        base_bytes = json.dumps(saved).encode()
        base_path.write_bytes(base_bytes)
        archive_bytes = self.archive.read_bytes()
        command = [sys.executable, "-m", "redmi_monitor.gpro_start", "profile-backup",
                   "merge-profile", str(base_path), str(self.archive)]
        target = self.root / "higher.json"
        for priority, output, expected in (("higher", target, "night"),
                                           ("lower", self.root / "lower.json", "day")):
            run = subprocess.run([*command, "late", str(output), "--priority", priority],
                                 capture_output=True, check=True)
            self.assertEqual(json.loads(run.stdout)["added_rules"], 1)
            editor = AutomationPreferencesModel(ProfileStore(output))
            self.assertEqual(editor.winning_rule(1370).id, expected)
            library = editor.store.config
            self.assertEqual([row["id"] for row in library["profiles"]], ["screen", "late"])
            self.assertNotIn("session", library)
            self.assertNotIn("activeDeviceIdentity", library)
            self.assertFalse(library["applicationIncomplete"])
        for selection, output in (("late", target), ("screen", self.destination), ("missing", self.destination)):
            run = subprocess.run([*command, selection, str(output), "--priority", "higher"],
                                 capture_output=True)
            self.assertEqual((run.returncode, run.stdout), (2, b""))
        self.assertFalse(self.destination.exists())
        self.assertEqual(base_path.read_bytes(), base_bytes)
        self.assertEqual(self.archive.read_bytes(), archive_bytes)


    def test_merge_rejects_unknown_base_data_instead_of_silently_dropping_it(self):
        import subprocess
        import sys
        backup(self.original, self.archive)
        base = self.root / "base-extension.json"
        config = json.loads(self.original.read_bytes())
        config["profiles"] = config["profiles"][:1]
        config["rules"] = config["rules"][:1]
        config["profiles"][0]["settings"]["future_key"] = 123
        before = json.dumps(config).encode()
        base.write_bytes(before)
        result = subprocess.run([sys.executable, "-m", "redmi_monitor.gpro_start", "profile-backup",
                                 "merge-profile", str(base), str(self.archive), "late",
                                 str(self.destination), "--priority", "higher"], capture_output=True)
        self.assertEqual((result.returncode, result.stdout), (2, b""))
        self.assertIn(b"unsupported saved data", result.stderr)
        self.assertFalse(self.destination.exists())
        self.assertEqual(base.read_bytes(), before)

    def test_merge_rejects_distinct_name_and_rule_collisions(self):
        saved = json.loads(self.original.read_bytes())
        saved["profiles"][1]["name"] = "Cinema"
        self.original.write_text(json.dumps(saved), encoding="utf-8")
        backup(self.original, self.archive)
        base = self.root / "base-conflicts.json"
        for collision in ("name", "rule"):
            with self.subTest(collision=collision):
                config = json.loads(self.original.read_bytes())
                config["profiles"] = config["profiles"][:1]
                config["rules"] = config["rules"][:1]
                if collision == "name":
                    config["profiles"][0]["name"] = "CINEMA"
                else:
                    config["rules"][0]["id"] = "night"
                before = json.dumps(config).encode()
                base.write_bytes(before)
                with self.assertRaisesRegex(ProfileStoreError, "duplicate"):
                    merge_profile(base, self.archive, self.destination, "late", priority="higher")
                self.assertFalse(self.destination.exists())
                self.assertEqual(base.read_bytes(), before)

    def test_merge_one_rule_rebinds_to_existing_preset_and_keeps_inputs(self):
        import subprocess
        import sys
        backup(self.original, self.archive)
        config = json.loads(self.original.read_bytes())
        config["profiles"] = config["profiles"][:1]
        config["rules"] = config["rules"][:1]
        base_path = self.root / "base.json"
        base_data = json.dumps(config).encode()
        base_path.write_bytes(base_data)
        archive_data = self.archive.read_bytes()
        argv = [sys.executable, "-m", "redmi_monitor.gpro_start", "profile-backup",
                "merge-rule", str(base_path), str(self.archive)]
        for priority, expected in (("higher", "night"), ("lower", "day")):
            path = self.root / f"{priority}.json"
            result = subprocess.run([*argv, "night", str(path), "--target-profile", "screen",
                                     "--priority", priority], capture_output=True, check=True)
            self.assertEqual(json.loads(result.stdout), {
                "action": "merge-rule", "device_state_transferred": False, "profiles": 1,
                "rules": 2, "added_profiles": 0, "added_rules": 1, "imported_rule_priority": priority,
            })
            store = ProfileStore(path)
            self.assertEqual(store.config["profiles"], config["profiles"])
            self.assertEqual(set(store.config), {"profiles", "rules", "applicationIncomplete"})
            self.assertFalse(store.config["applicationIncomplete"])
            imported = next(row for row in store.config["rules"] if row["id"] == "night")
            self.assertEqual(imported, {"id": "night", "profileID": "screen", "enabled": True,
                                        "window": {"startMinute": 1350, "endMinute": 90}})
            self.assertEqual(AutomationPreferencesModel(store).winning_rule(1370).id, expected)
        self.assertEqual(base_path.read_bytes(), base_data)
        self.assertEqual(self.archive.read_bytes(), archive_data)

    def test_merge_rule_rejects_collisions_missing_target_and_clobber(self):
        import subprocess
        import sys
        backup(self.original, self.archive)
        argv = [sys.executable, "-m", "redmi_monitor.gpro_start", "profile-backup",
                "merge-rule", str(self.original), str(self.archive)]
        data = self.original.read_bytes()
        for rule, profile, output in (("night", "screen", self.destination),
                                      ("day", "absent", self.destination),
                                      ("absent", "screen", self.destination),
                                      ("night", "screen", self.original)):
            with self.subTest(rule=rule, profile=profile, output=output.name):
                result = subprocess.run([*argv, rule, str(output), "--target-profile", profile,
                                         "--priority", "higher"], capture_output=True)
                self.assertEqual((result.returncode, result.stdout), (2, b""))
                self.assertFalse(self.destination.exists())
                self.assertEqual(self.original.read_bytes(), data)
