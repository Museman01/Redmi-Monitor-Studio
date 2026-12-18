"""Capture, persist, schedule, apply to fixture, and restore a picture preset."""
from dataclasses import replace
from datetime import datetime
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from redmi_monitor.gpro_codec import InputSource, MonitorSnapshot
from redmi_monitor.gpro_picture_sim import SimulationContext, simulate_profile
from redmi_monitor.gpro_picture_verify import Readback
from redmi_monitor.gpro_profile_capture import capture_profile
from redmi_monitor.gpro_profile_store import ProfileStore
from redmi_monitor.gpro_profiles import ScheduleRule, ScheduleWindow
from redmi_monitor.gpro_schedule import ScheduleAction, decide_schedule

BASE = MonitorSnapshot(
    input_source=29, picture_mode=0, light_sensor=False, backlight=70,
    brightness=40, contrast=50, saturation=55, hue=40, sharpness=20,
    color_temp=1, local_dimming=3, dynamic_definition=1, response_time=2,
    color_space=0, freesync=False,
)
NIGHT = replace(BASE, brightness=20, backlight=30)
CONTEXT = SimulationContext("fixture-only", 1, InputSource.DP, False)
RULE = ScheduleRule("night-rule", "night", ScheduleWindow(22 * 60, 6 * 60))
NOW = datetime(2026, 12, 18, 23)


class PictureProfileJourney(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.path = Path(tmp.name, "profiles.json")
        store = ProfileStore(self.path)
        config = store.config
        config["profiles"] = [
            {"id": identifier, "name": identifier, "updatedAt": 0,
             "settings": capture_profile(snapshot, expected_source=InputSource.DP,
                                         include_backlight=True)}
            for identifier, snapshot in (("day", BASE), ("night", NIGHT))
        ]
        config["rules"] = [{"id": RULE.id, "profileID": RULE.profile_id,
                            "window": {"startMinute": 1320, "endMinute": 360},
                            "enabled": True}]
        config["activeProfileID"] = "day"
        store.save(config)
        self.store = ProfileStore(self.path)
        self.profiles = {p["id"]: p["settings"] for p in self.store.config["profiles"]}

    def decision(self, minute, session=None):
        return decide_schedule([RULE], minute, NOW, known_profile_ids=self.profiles.keys(),
                               active_profile_id=self.store.config["activeProfileID"],
                               write_gate_open=True, session=session)

    def replay(self, identifier, observed):
        commands = []

        def accept(command):
            commands.append(command)
            return True

        return simulate_profile(
            self.profiles[identifier], initial=CONTEXT, include_backlight=True,
            context=lambda: CONTEXT, apply=accept, barrier=lambda: len(commands),
            capture=lambda: Readback(observed, len(commands) + 1),
        )

    def test_verified_night_applies_then_day_restores(self):
        on = self.decision(23 * 60)
        self.assertEqual(on.action, ScheduleAction.APPLY)
        self.assertTrue(self.replay(on.profile_id, NIGHT).ok)
        next_config = self.store.config
        next_config["activeProfileID"] = on.profile_id
        self.store.save(next_config)
        off = self.decision(7 * 60, on.new_session)
        self.assertEqual((off.action, off.profile_id), (ScheduleAction.RESTORE, "day"))
        self.assertTrue(self.replay(off.profile_id, BASE).ok)

    def test_acknowledged_but_wrong_readback_does_not_promote_preset(self):
        on = self.decision(23 * 60)
        result = self.replay(on.profile_id, replace(NIGHT, backlight=70))
        self.assertFalse(result.ok)
        self.assertIn("backlight", {issue.field for issue in result.verification.issues})
        self.assertEqual(ProfileStore(self.path).config["activeProfileID"], "day")
