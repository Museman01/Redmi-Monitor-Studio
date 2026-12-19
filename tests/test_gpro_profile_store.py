import os
from unittest.mock import patch
from pathlib import Path
import tempfile
import unittest
from redmi_monitor.gpro_profile_store import ProfileStore,ProfileStoreError

SETTINGS=dict(pictureMode=0,lightSensor=False,backlight=30,brightness=40,contrast=50,
  saturation=60,hue=50,sharpness=50,colorTemp=1,localDimming=1,dynamicDefinition=1,responseTime=2,colorSpace=0)
PROFILE=dict(id="p",name="办公",updatedAt=812345678.25,settings=SETTINGS)
RULE=dict(id="r",profileID="p",enabled=True,window=dict(startMinute=1320,endMinute=420))

class ProfileStoreTests(unittest.TestCase):
    def setUp(self):
        directory=tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.path=Path(directory.name)/"profiles.json"

    def test_profile_rule_and_session_roundtrip(self):
        store=ProfileStore(self.path)
        profile=store.config|{"profiles":[PROFILE],"rules":[RULE],"session":{
            "ruleID":"r","appliedTargetID":"p","startedAt":800000000
        }}
        store.save(profile)
        self.assertEqual(ProfileStore(self.path).config,profile)
        detached=store.config
        detached["profiles"].clear()
        self.assertEqual(len(store.config["profiles"]),1)

    def test_corrupt_file_is_preserved(self):
        self.path.write_bytes(b"{malformed")
        store=ProfileStore(self.path)
        self.assertIsNotNone(store.load_error)
        with self.assertRaises(ProfileStoreError):
            store.save(store.config)
        self.assertEqual(self.path.read_bytes(),b"{malformed")

    def test_concurrent_store_detects_stale_baseline(self):
        a,b=ProfileStore(self.path),ProfileStore(self.path)
        a.save(a.config)
        with self.assertRaisesRegex(ProfileStoreError,"changed"):
            b.save(b.config)

    def test_invalid_candidate_does_not_replace_existing(self):
        a=ProfileStore(self.path)
        a.save(a.config)
        original=self.path.read_bytes()
        invalid=dict(RULE,window={"startMinute":600,"endMinute":600})
        with self.assertRaises(ProfileStoreError):
            a.save(a.config|{"rules":[invalid]})
        self.assertEqual(self.path.read_bytes(),original)


    def test_external_writer_during_sync_is_not_clobbered(self):
        original_sync = os.fsync
        for first_save in (True, False):
            with self.subTest(first_save=first_save):
                self.path.unlink(missing_ok=True)
                writer = ProfileStore(self.path)
                if not first_save:
                    writer.save(writer.config)
                before = writer.config
                competing = b'{"profiles":[],"rules":[],"applicationIncomplete":false,"foreign":true}'

                def external_write(fd):
                    original_sync(fd)
                    self.path.write_bytes(competing)

                with patch("redmi_monitor.gpro_profile_store.os.fsync", side_effect=external_write):
                    with self.assertRaisesRegex(ProfileStoreError, "changed"):
                        writer.save(before | {"profiles": [PROFILE]})
                self.assertEqual(self.path.read_bytes(), competing)
                self.assertEqual(writer.config, before)
                self.assertEqual(list(self.path.parent.glob(".gpro-profile-*")), [])

    def test_actual_launcher_rejects_ambiguous_rule_keys_and_nonfinite_extensions(self):
        import json
        import subprocess
        import sys

        clean = json.dumps({"profiles": [PROFILE], "rules": [RULE], "applicationIncomplete": False})
        payloads = (
            clean.replace('"enabled": true', '"enabled": false, "enabled": true'),
            clean[:-1] + ', "extension": {"user": 1e999}}',
            clean[:-1] + ', "extension": [NaN]}',
        )
        for payload in payloads:
            raw = payload.encode("utf-8")
            self.path.write_bytes(raw)
            for command in (["rule-day", "--file", str(self.path), "--day", "2026-12-18"],
                            ["profiles", "--file", str(self.path), "edit-rule", "r", "--end", "08:00"]):
                with self.subTest(payload=payload, command=command):
                    result = subprocess.run([sys.executable, "-m", "redmi_monitor.gpro_start", *command],
                                            capture_output=True)
                    self.assertEqual((result.returncode, result.stdout), (2, b""))
                    self.assertEqual(self.path.read_bytes(), raw)
