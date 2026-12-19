from dataclasses import replace
from datetime import datetime, timezone
import unittest

from redmi_monitor.gpro_profiles import ScheduleRule, ScheduleWindow
from redmi_monitor.gpro_schedule import ScheduleAction
from redmi_monitor import gpro_schedule_runner as r

TZ = timezone.utc
PROFILES = {"prior": {"brightness": 35, "lightSensor": False},
            "night": {"brightness": 10, "lightSensor": True},
            "late": {"brightness": 5}, "manual": {"brightness": 85}}
RULES = (ScheduleRule("night", "night", ScheduleWindow(22 * 60, 6 * 60)),
         ScheduleRule("late", "late", ScheduleWindow(23 * 60, 2 * 60)))


class ScheduleRunnerTests(unittest.TestCase):
    def setup_runner(self, callback=None, *, connect=True, profiles=PROFILES):
        self.time = datetime(2026, 12, 18, 22, tzinfo=TZ)
        self.requests = []
        def fixture(request):
            self.requests.append(request)
            return r.FixtureResult(request, True, True, dict(request.expected))
        run = r.FixtureScheduleRunner(clock=lambda: self.time, zone=TZ, rules=RULES,
                                      profiles=profiles, result_callback=callback or fixture)
        if connect:
            run.connect("device-session-a", verified_active_id="prior")
        return run

    def test_overlap_end_and_restore(self):
        run = self.setup_runner()
        self.assertIs(run.tick(write_gate_open=True), r.TickResult.APPLIED)
        self.assertEqual(run.session.previous_profile_id, "prior")
        self.time = self.time.replace(hour=23)
        self.assertIs(run.tick(write_gate_open=True), r.TickResult.APPLIED)
        self.assertEqual(run.session.previous_profile_id, "prior")
        self.assertEqual(run.active_profile_id, "late")
        self.time = self.time.replace(day=19, hour=2)
        self.assertIs(run.tick(write_gate_open=True), r.TickResult.APPLIED)
        self.time = self.time.replace(hour=6)
        self.assertIs(run.tick(write_gate_open=True), r.TickResult.RESTORED)
        self.assertEqual(run.active_profile_id, "prior")
        self.assertIsNone(run.session)
        self.assertEqual(self.requests[-1].action, ScheduleAction.RESTORE)

    def test_manual_override_suppresses_overlapping_windows_until_new_occurrence(self):
        run = self.setup_runner()
        run.tick(write_gate_open=True)
        self.time = self.time.replace(hour=23)
        run.manual_override(verified_active_id="manual")
        self.assertIs(run.tick(write_gate_open=True), r.TickResult.SUPPRESSED)
        self.time = self.time.replace(day=19, hour=2)
        self.assertIs(run.tick(write_gate_open=True), r.TickResult.SUPPRESSED)
        self.time = self.time.replace(hour=6)
        self.assertIs(run.tick(write_gate_open=True), r.TickResult.UNCHANGED)
        self.assertEqual(run.active_profile_id, "manual")
        self.time = self.time.replace(hour=22)
        self.assertIs(run.tick(write_gate_open=True), r.TickResult.APPLIED)
        self.assertEqual(run.session.previous_profile_id, "manual")

    def test_waits_for_gate_disconnected_and_never_restores_stale_prior(self):
        run = self.setup_runner(connect=False)
        self.assertIs(run.tick(write_gate_open=True), r.TickResult.UNCHANGED)
        run.connect("device-session-a", verified_active_id="prior")
        self.assertIs(run.tick(), r.TickResult.UNCHANGED)
        run.tick(write_gate_open=True)
        run.disconnect()
        run.connect("different-session", verified_active_id="manual")
        self.assertIs(run.tick(write_gate_open=True), r.TickResult.SUPPRESSED)
        self.time = self.time.replace(day=19, hour=6)
        self.assertIs(run.tick(write_gate_open=True), r.TickResult.UNCHANGED)
        self.assertEqual(run.active_profile_id, "manual")
        self.assertEqual(len(self.requests), 1)

    def test_ack_mirror_type_and_partial_do_not_promote(self):
        for changes in ({"independent_fixture": False}, {"acknowledged": False},
                        {"observed": {"brightness": 10, "lightSensor": 1}},
                        {"observed": {"brightness": 10}}, {"observed": {"brightness": 0}}):
            def result(request):
                return replace(r.FixtureResult(request, True, True, dict(request.expected)), **changes)
            run = self.setup_runner(result)
            self.assertIs(run.tick(write_gate_open=True), r.TickResult.UNVERIFIED)
            self.assertIsNone(run.session)
            self.assertIsNone(run.active_profile_id)
            self.time = self.time.replace(day=19, hour=6)
            self.assertIs(run.tick(write_gate_open=True), r.TickResult.UNCHANGED)

    def test_override_during_callback_invalidates_ack(self):
        def result(request):
            run.manual_override(verified_active_id="manual")
            return r.FixtureResult(request, True, True, dict(request.expected))
        run = self.setup_runner(result)
        self.assertIs(run.tick(write_gate_open=True), r.TickResult.STALE)
        self.assertEqual(run.active_profile_id, "manual")
        self.assertIsNone(run.session)

    def test_callback_error_and_empty_profile_cannot_verify(self):
        def fail(_):
            raise RuntimeError("synthetic callback failure")
        run = self.setup_runner(fail)
        self.assertIs(run.tick(write_gate_open=True), r.TickResult.UNVERIFIED)
        empty = self.setup_runner(profiles={**PROFILES, "night": {}})
        self.assertIs(empty.tick(write_gate_open=True), r.TickResult.UNVERIFIED)
        self.assertEqual(self.requests, [])

    def test_failed_restore_does_not_promote_preceding(self):
        def result(request):
            return r.FixtureResult(request, True, request.action is not ScheduleAction.RESTORE,
                                   dict(request.expected))
        run = self.setup_runner(result)
        self.assertIs(run.tick(write_gate_open=True), r.TickResult.APPLIED)
        self.time = self.time.replace(day=19, hour=6)
        self.assertIs(run.tick(write_gate_open=True), r.TickResult.UNVERIFIED)
        self.assertIsNone(run.active_profile_id)
        self.assertIsNone(run.session)




class ScheduleWakeExerciseCliTests(unittest.TestCase):
    def test_launcher_wake_exercise_does_not_replay_missed_intervals(self):
        import json
        import subprocess
        import sys

        result = subprocess.run([sys.executable, "-m", "redmi_monitor.gpro_start", "exercise",
                                 "schedule-wake"], capture_output=True, check=True)
        document = json.loads(result.stdout)
        self.assertIs(document["simulation_only"], True)
        [exercise] = document["cases"]
        self.assertEqual(exercise["case"], "schedule-wake")
        self.assertIs(exercise["simulation_only"], True)
        rows = dict(exercise["rows"])
        self.assertEqual(rows["wake-after-overlap/wake"], "tick=unchanged; active=night; dispatch=none")
        self.assertEqual(rows["wake-after-overlap/end-gate-closed"],
                         "tick=unchanged; active=night; dispatch=none")
        self.assertEqual(rows["wake-after-overlap/end-gate-open"],
                         "tick=restored_verified_offline; active=prior; dispatch=restore:prior")
        self.assertEqual(rows["wake-during-overlap/wake"],
                         "tick=applied_verified_offline; active=overlap; dispatch=apply:overlap")
        self.assertEqual(rows["wake-during-overlap/overlap-end"],
                         "tick=applied_verified_offline; active=night; dispatch=apply:night")
        self.assertEqual(rows["wake-during-overlap/end"],
                         "tick=restored_verified_offline; active=prior; dispatch=restore:prior")
        self.assertEqual(rows["wake-after-all/wake"], "tick=unchanged; active=prior; dispatch=none")


if __name__ == "__main__":
    unittest.main()
