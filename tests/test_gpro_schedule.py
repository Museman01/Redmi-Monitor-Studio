from datetime import datetime, timezone
import unittest

from redmi_monitor.gpro_profiles import ScheduleRule, ScheduleWindow
from redmi_monitor.gpro_schedule import ActiveSchedule, ScheduleAction, decide_schedule

NOW = datetime(2026, 12, 18, 12, tzinfo=timezone.utc)
DAY = ScheduleRule("day", "work", ScheduleWindow(540, 1080))
FOCUS = ScheduleRule("focus", "focus", ScheduleWindow(660, 780))


class ScheduleDecisionTests(unittest.TestCase):
    def check(self, minute, *, rules=(DAY,FOCUS), **overrides):
        facts = dict(known_profile_ids={"home","work","focus"}, active_profile_id="home",
                     write_gate_open=True)
        return decide_schedule(rules, minute, NOW, **(facts | overrides))

    def test_first_schedule_stages_apply_and_remembers_prior_profile(self):
        result = self.check(540)
        self.assertIs(result.action, ScheduleAction.APPLY)
        self.assertEqual(result.profile_id, "work")
        self.assertEqual(result.new_session,ActiveSchedule("day","home","work",NOW))

    def test_overlap_then_exit_preserves_original(self):
        first = self.check(540)
        second = self.check(660,session=first.new_session,active_profile_id="work")
        self.assertEqual(second.profile_id,"focus")
        self.assertEqual(second.new_session.previous_profile_id,"home")
        leaving_bonus = self.check(780,session=second.new_session,active_profile_id="focus")
        self.assertEqual(leaving_bonus.profile_id,"work")
        end = self.check(1080,session=leaving_bonus.new_session,active_profile_id="work")
        self.assertIs(end.action,ScheduleAction.RESTORE)
        self.assertEqual(end.profile_id,"home")

    def test_missing_prior_profile_ends_without_restore(self):
        for old in (None,"removed"):
            end = self.check(1080,session=ActiveSchedule("day",old,"work",NOW))
            self.assertIs(end.action,ScheduleAction.END)
            self.assertIsNone(end.profile_id)

    def test_dedup_and_no_change_under_gate(self):
        first = self.check(540)
        for result in (self.check(560,session=first.new_session),
                       self.check(700,session=first.new_session,busy=True),
                       self.check(1080,session=first.new_session,write_gate_open=False)):
            self.assertIs(result.action,ScheduleAction.NO_CHANGE)
            self.assertEqual(result.new_session,first.new_session)

    def test_already_active_tracks_without_apply_and_incomplete_reapplies(self):
        result = self.check(540,active_profile_id="work")
        self.assertIs(result.action,ScheduleAction.TRACK_MATCH)
        self.assertEqual(result.new_session.applied_profile_id,"work")
        self.assertIs(self.check(540,active_profile_id="work",
                                 application_incomplete=True).action,ScheduleAction.APPLY)

    def test_removed_rule_and_missing_wanted_target(self):
        session = self.check(540).new_session
        restored = self.check(600,rules=(),session=session)
        self.assertIs(restored.action,ScheduleAction.RESTORE)
        self.assertIs(self.check(670,known_profile_ids={"work"}).action,ScheduleAction.NO_CHANGE)

if __name__ == "__main__":
    unittest.main()

