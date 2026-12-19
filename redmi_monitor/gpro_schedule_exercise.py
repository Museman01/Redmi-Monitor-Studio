"""Exercise pinned wake reconciliation against a deterministic in-memory monitor fixture."""
from datetime import datetime, timezone
from typing import Iterable

from .gpro_preview_exercises import Exercise
from .gpro_profiles import ScheduleRule, ScheduleWindow
from .gpro_schedule_runner import FixtureResult, FixtureScheduleRunner, PresetRequest

# ProfileCoordinator at v1.0.6 (a10e4c0b98aa3f6bad5b72ac2e07559203d6edf9):
# didWakeNotification and Timer share checkScheduleRules, which reconciles
# only the winning rule at the current local minute (no replay queue).
_RULES = (
    ScheduleRule("night", "night", ScheduleWindow(22 * 60, 6 * 60)),
    ScheduleRule("overlap", "overlap", ScheduleWindow(23 * 60, 2 * 60)),
)
_PROFILES = {"prior": {"brightness": 35}, "night": {"brightness": 10},
             "overlap": {"brightness": 5}}


def schedule_wake_exercise() -> Exercise:
    rows = []

    def scenario(label: str, timeline: Iterable[tuple[str, str, bool]]) -> None:
        now = datetime(2001, 1, 1, tzinfo=timezone.utc)
        # Fixture-side observations are selected independently by preset ID;
        # never turn the runner's requested expected values into readback.
        observed_by_profile = {"prior": {"brightness": 35}, "night": {"brightness": 10},
                               "overlap": {"brightness": 5}}
        events: list[PresetRequest] = []

        def apply(request: PresetRequest) -> FixtureResult:
            events.append(request)
            return FixtureResult(request, True, True, observed_by_profile[request.profile_id])

        runner = FixtureScheduleRunner(clock=lambda: now, zone=timezone.utc, rules=_RULES,
                                       profiles=_PROFILES, result_callback=apply)
        runner.connect("offline-fixture", verified_active_id="prior")
        for point, at, open_gate in timeline:
            now = datetime.fromisoformat(at)
            count_before = len(events)
            result = runner.tick(write_gate_open=open_gate)
            dispatched = ",".join(f"{event.action.value}:{event.profile_id}"
                                  for event in events[count_before:]) or "none"
            rows.append((f"{label}/{point}",
                         f"tick={result.value}; active={runner.active_profile_id}; dispatch={dispatched}"))

    scenario("wake-after-overlap", (
        ("activate", "2026-12-18T22:00:00+00:00", True),
        ("wake", "2026-12-19T05:59:00+00:00", True),
        ("end-gate-closed", "2026-12-19T06:00:00+00:00", False),
        ("end-gate-open", "2026-12-19T06:00:00+00:00", True),
    ))
    scenario("wake-during-overlap", (
        ("before-windows", "2026-12-18T21:59:00+00:00", True),
        ("wake", "2026-12-19T01:59:00+00:00", True),
        ("overlap-end", "2026-12-19T02:00:00+00:00", True),
        ("end", "2026-12-19T06:00:00+00:00", True),
    ))
    scenario("wake-after-all", (
        ("before-windows", "2026-12-18T21:59:00+00:00", True),
        ("wake", "2026-12-19T06:00:00+00:00", True),
    ))
    return Exercise("模拟唤醒时的定时预设核对（不补跑已错过时段）", tuple(rows))
