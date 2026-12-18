from datetime import date
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
from unittest import TestCase

from redmi_monitor.gpro_rule_day import evaluate_day

SETTINGS = dict(pictureMode=0, lightSensor=False, brightness=13, contrast=51,
                saturation=52, hue=53, sharpness=54, colorTemp=1, localDimming=1,
                dynamicDefinition=2, responseTime=3, colorSpace=2)


def config():
    return {"applicationIncomplete": False,
            "profiles": [dict(id="p", name="电影", updatedAt=0, settings=SETTINGS)],
            "rules": [
                dict(id="overnight", profileID="p", enabled=True, window=dict(startMinute=1380, endMinute=30)),
                dict(id="overlap", profileID="p", enabled=True, window=dict(startMinute=15, endMinute=45)),
                dict(id="disabled", profileID="p", enabled=False, window=dict(startMinute=0, endMinute=60)),
            ]}


class RuleDayTests(TestCase):
    def test_wall_clock_priority_and_gaps(self):
        result = evaluate_day(config(), date(2026, 12, 19))
        self.assertEqual(result["matched_minutes"], 105)
        self.assertEqual(result["unmatched_minutes"], 1335)
        spans = result["segments"]
        self.assertEqual([(s["start"], s["end"], s["winner"]) for s in spans],
                         [("00:00", "00:15", "overnight"), ("00:15", "00:30", "overlap"),
                          ("00:30", "00:45", "overlap"), ("00:45", "23:00", None),
                          ("23:00", "24:00", "overnight")])
        self.assertEqual(spans[1]["enabled_matches_in_saved_order"], ["overnight", "overlap"])

    def test_empty_and_invalid_reference(self):
        empty = config()
        empty["rules"] = []
        self.assertEqual(evaluate_day(empty, date(2026, 12, 19))["segments"][0]["end"], "24:00")
        invalid = config()
        invalid["rules"][0]["profileID"] = "missing"
        with self.assertRaises(ValueError):
            evaluate_day(invalid, date(2026, 12, 19))

    def test_actual_cli_does_not_change_file(self):
        with TemporaryDirectory() as root:
            path = Path(root, "p.json")
            payload = json.dumps(config()).encode()
            path.write_bytes(payload)
            cmd = [sys.executable, "-m", "redmi_monitor.gpro_rule_day", "--file", str(path),
                   "--day", "2026-12-19"]
            result = subprocess.run(cmd, capture_output=True, text=True, check=True)
            self.assertTrue(json.loads(result.stdout)["dry_run"])
            self.assertEqual(path.read_bytes(), payload)
            path.write_text("broken")
            result = subprocess.run(cmd, capture_output=True, text=True)
            self.assertEqual(result.returncode, 2)
            self.assertEqual(path.read_text(), "broken")

    def test_actual_cli_ascii_output_and_repeated_large_name_budget(self):
        import os
        with TemporaryDirectory() as root:
            path = Path(root, "p.json")
            cmd = [sys.executable, "-m", "redmi_monitor.gpro_rule_day", "--file", str(path),
                   "--day", "2026-12-19"]
            env = {**os.environ, "PYTHONIOENCODING": "ascii"}
            path.write_text(json.dumps(config()), encoding="utf-8")
            result = subprocess.run(cmd, capture_output=True, env=env, check=True)
            result.stdout.decode("ascii")
            self.assertEqual(json.loads(result.stdout)["segments"][0]["profile"], "电影")

            big = config()
            big["profiles"][0]["name"] = "大" * 14000
            raw = json.dumps(big).encode("ascii")
            self.assertLess(len(raw), 1024 * 1024)
            path.write_bytes(raw)
            result = subprocess.run(cmd, capture_output=True, env=env)
            self.assertEqual(result.returncode, 2)
            self.assertEqual(result.stdout, b"")
            self.assertIn(b"report exceeds 256 KiB", result.stderr)
            self.assertEqual(path.read_bytes(), raw)

    def test_transition_preview_actual_launcher_retains_original_profile_across_overlap(self):
        with TemporaryDirectory() as root:
            path = Path(root, "transitions.json")
            cfg = config()
            cfg["profiles"].extend([dict(id="baseline", name="Manual", updatedAt=0, settings=SETTINGS),
                                    dict(id="overlay", name="Late", updatedAt=0, settings=SETTINGS)])
            cfg["rules"][1]["profileID"] = "overlay"
            original = json.dumps(cfg).encode()
            path.write_bytes(original)
            cmd = [sys.executable, "-m", "redmi_monitor.gpro_start", "rule-day", "--file", str(path),
                   "--day", "2026-12-19", "--assume-starting-profile"]
            complete = subprocess.run([*cmd, "baseline"], capture_output=True, check=True)
            rows = json.loads(complete.stdout)["segments"]
            outcome = [(row["start"], row["hypothetical_transition"]["action"],
                        row["hypothetical_transition"]["profile_id"])
                       for row in rows if "hypothetical_transition" in row]
            self.assertEqual(outcome, [("00:00", "apply", "p"), ("00:15", "apply", "overlay"),
                                       ("00:45", "restore", "baseline"), ("23:00", "apply", "p")])
            failed = subprocess.run([*cmd, "missing"], capture_output=True)
            self.assertEqual((failed.returncode, failed.stdout), (2, b""))
            self.assertEqual(path.read_bytes(), original)
