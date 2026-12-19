#!/usr/bin/env python3
"""Build the trusted local project twice, validate & import its wheel, no index.

Run: python tooling/verify_offline_wheel.py [--source /path/to/checkout]
      [--expect-sha256 HEX] [--retain-dir EXISTING_LOCAL_DIRECTORY]
Work directories are temporary. The verified wheel is retained only on request.
Pin the complete builder toolchain externally for a cross-run digest comparison.
"""
from __future__ import annotations

import argparse
import base64
import csv
from hashlib import sha1, sha256
from io import StringIO
import json
from pathlib import Path, PurePosixPath
import os
import re
import subprocess
import sys
from tempfile import NamedTemporaryFile, TemporaryDirectory
from zipfile import ZipFile
import zlib

EPOCH = "1797619200"
LICENSE = "third_party/gprocopilot/LICENSE"
INSTALLER = "tooling/install_offline_preview.py"
PROJECT_FILES = frozenset({"pyproject.toml", LICENSE, INSTALLER})
SCRIPT_CHECK = """
from contextlib import redirect_stdout
from importlib import import_module, metadata
from io import StringIO
from pathlib import Path
import json
import sys

target = Path(sys.argv[1]).resolve()
sys.path.insert(0, str(target))
distributions = [
    d for d in metadata.distributions(path=[str(target)])
    if d.metadata["Name"] == "redmi-monitor-studio"
]
if len(distributions) != 1:
    raise SystemExit("not exactly one installed project distribution")
entry_points = {
    e.name: e for e in distributions[0].entry_points if e.group == "console_scripts"
}
if set(entry_points) != {"gpro-copilot", "redmi-monitor"}:
    raise SystemExit("unexpected installed console entry points")
for expected_module in ("redmi_monitor", "redmi_monitor.gpro_start", "redmi_monitor.__main__"):
    module = import_module(expected_module)
    if not Path(module.__file__).resolve().is_relative_to(target):
        raise SystemExit("import escaped isolated install")
for entry in entry_points.values():
    if not callable(entry.load()):
        raise SystemExit("installed console entry point is not callable")
capture = StringIO()
with redirect_stdout(capture):
    status = entry_points["gpro-copilot"].load()(["--offline-check"])
evidence = json.loads(capture.getvalue())
if (status != 0 or evidence.get("ok") is not True or evidence.get("simulation_only") is not True
        or evidence.get("disconnect") != "cleared"
        or evidence.get("read_scopes") != ["overview", "picture", "audio", "game", "light"]):
    raise SystemExit("installed offline application did not complete its read fixture")
launcher = entry_points["gpro-copilot"].load()
def local_command(args):
    buffer = StringIO()
    with redirect_stdout(buffer):
        status = launcher(args)
    if status != 0:
        raise SystemExit("installed local command failed")
    return json.loads(buffer.getvalue())

preview = local_command(["demo", "--headless", "--scenario", "paired", "--page", "game"])
if preview.get("simulation_only") is not True or preview.get("page") != "game":
    raise SystemExit("installed headless preview was not explicitly labeled")
shell_result = local_command(["demo", "--shell-preview", "--shell-launch", "login",
                              "--shell-close", "hide", "--scenario", "paired", "--page", "light"])
shell_events = shell_result["events"]
if (shell_result.get("simulation_only") is not True or shell_result.get("launch_mode") != "loginItem"
        or [event["window_visible"] for event in shell_events] != [False, True, False, True]
        or [event["decision"] for event in shell_events] != ["start_hidden", "show_window", "hideWindow", "show_window"]
        or any(event["desktop_preview"] is not None for event in shell_events if not event["window_visible"])
        or any(event["desktop_preview"]["values"].get("light_mode") != 2
               for event in shell_events if event["window_visible"])):
    raise SystemExit("installed shell preview failed to gate desktop views by modeled lifecycle")
exercise = local_command(["exercise", "all"])
if (exercise.get("simulation_only") is not True or len(exercise["cases"]) != 8
        or not all(case.get("simulation_only") is True and case.get("rows") for case in exercise["cases"])):
    raise SystemExit("installed exercise did not produce labeled fixture results")
saved_edid = Path.cwd() / "fixture-edid.bin"
edid = bytearray(128)
edid[:8] = bytes.fromhex("00 ff ff ff ff ff ff 00")
edid[8:10] = ((24 << 10) | (13 << 5) | 9).to_bytes(2, "big")
edid[10:12] = bytes.fromhex("b3 27")
edid[12:16] = b"KEEP"
edid[127] = -sum(edid) % 256
saved_edid.write_bytes(edid)
edid_report = local_command(["identify-edid", "--file", str(saved_edid)])
if (edid_report != {"input": "saved_binary_edid", "edid_identifier": "XMI27B3",
                    "registry_model": "G Pro 27U", "qualification": "older_model_read_only",
                    "live_identity_verified": False, "firmware_verified": False,
                    "write_compatibility_verified": False}
        or saved_edid.read_bytes() != bytes(edid)):
    raise SystemExit("installed saved EDID classification misstated identity or changed the input")
wake = dict(next(case for case in exercise["cases"] if case["case"] == "schedule-wake")["rows"])
if (wake.get("wake-after-overlap/wake") != "tick=unchanged; active=night; dispatch=none"
        or wake.get("wake-after-overlap/end-gate-closed") != "tick=unchanged; active=night; dispatch=none"
        or wake.get("wake-after-overlap/end-gate-open")
           != "tick=restored_verified_offline; active=prior; dispatch=restore:prior"
        or wake.get("wake-during-overlap/wake")
           != "tick=applied_verified_offline; active=overlap; dispatch=apply:overlap"
        or wake.get("wake-after-all/wake") != "tick=unchanged; active=prior; dispatch=none"):
    raise SystemExit("installed simulated schedule wake did not reconcile the current interval only")
log_file = Path.cwd() / "runtime.log"
log_bytes = b"[2026-12-19 07:00:00.000] [WARN] [fixture] a private value" + bytes([10])
log_file.write_bytes(log_bytes)
log_summary = local_command(["log-summary", "--file", str(log_file)])
if (log_summary != {"levels": {"INFO": 0, "WARN": 1, "ERROR": 0}, "legacy_lines": 0,
                    "unclassified_lines": 0, "partial_tail_omitted": False, "tail_only": False}
        or log_file.read_bytes() != log_bytes):
    raise SystemExit("installed local log aggregation did not preserve source or omit message data")
fixture_capture = Path.cwd() / "captured-fixture-settings.json"
fixture_library = Path.cwd() / "captured-fixture-library.json"
capture_result = local_command(["capture-profile-fixture", str(fixture_capture), "--include-backlight"])
fixture_settings = json.loads(fixture_capture.read_bytes())
local_command(["profiles", "--file", str(fixture_library), "import", "fixture-cap", "Simulated fixture",
               str(fixture_capture)])
fixture_profile = json.loads(fixture_library.read_bytes())["profiles"][0]
if (capture_result != {"simulation_only": True, "settings_file_written": True,
                       "scenario": "hdr-custom", "backlight_included": True}
        or fixture_profile["settings"] != fixture_settings or fixture_settings["pictureMode"] != 15
        or fixture_settings["hdrToneMapping"] != 0 or fixture_settings["backlight"] != 75
        or fixture_settings["rgbGains"] != {"red": 600, "green": 700, "blue": 800}):
    raise SystemExit("installed fixture capture did not produce complete importable profile settings")
profile_file = Path.cwd() / "verified-profile.json"
preferences_file = Path.cwd() / "verified-preferences.json"
source = Path.cwd() / "fixture-settings.json"
profile_header = ["profiles", "--file", str(profile_file)]
pref_header = ["preferences", "--path", str(preferences_file)]
if local_command(profile_header + ["list"])["profiles"] or profile_file.exists():
    raise SystemExit("listing profiles unexpectedly created a file")
if local_command(pref_header + ["show"])["theme"] != "system" or preferences_file.exists():
    raise SystemExit("reading defaults unexpectedly created a file")
source.write_text(json.dumps(dict(
    pictureMode=0,lightSensor=False,backlight=30,brightness=40,contrast=50,
    saturation=60,hue=50,sharpness=50,colorTemp=1,localDimming=1,
    dynamicDefinition=1,responseTime=2,colorSpace=0,
)), encoding="utf-8")
if not local_command(profile_header + ["import", "p1", "night", str(source)])["saved"]:
    raise SystemExit("failed to create an installed local profile")
if not local_command(profile_header + ["save-rule", "r1", "p1", "22:30", "06:00"])["saved"]:
    raise SystemExit("failed to save an installed local rule")
if local_command(profile_header + ["rule-at", "03:00"]) != {
    "matched": True, "rule_id": "r1", "profile_id": "p1"
}:
    raise SystemExit("installed local schedule preview disagreed after reloading")
before = profile_file.read_bytes()
day = local_command(["rule-day", "--file", str(profile_file), "--day", "2026-12-19"])
if (day["dry_run"] is not True or day["matched_minutes"] != 450
        or [(row["start"], row["end"], row["winner"]) for row in day["segments"]] != [
            ("00:00", "06:00", "r1"), ("06:00", "22:30", None), ("22:30", "24:00", "r1")]
        or before != profile_file.read_bytes()):
    raise SystemExit("installed whole-day preview disagreed or modified the file")
archive = Path.cwd() / "backup-profile.json"
restored = Path.cwd() / "restored-profile.json"
if local_command(["profile-backup", "backup", str(profile_file), str(archive)])["device_state_transferred"]:
    raise SystemExit("profile backup included device state")
if local_command(["profile-backup", "inspect", str(archive)])["rules"] != 1:
    raise SystemExit("backup did not preserve the local rule")
if local_command(["profile-backup", "restore", str(archive), str(restored)])["profiles"] != 1:
    raise SystemExit("restored file did not contain the original profile")
if local_command(["profiles", "--file", str(restored), "rule-at", "03:00"])["rule_id"] != "r1":
    raise SystemExit("restored priority/rule did not match")
restored_header = ["profiles", "--file", str(restored)]
if not local_command(restored_header + ["clone", "p1", "p2", "Nights copy"])["saved"]:
    raise SystemExit("installed clone did not save")
cloned = local_command(restored_header + ["list"])
if sorted(row["id"] for row in cloned["profiles"]) != ["p1", "p2"]:
    raise SystemExit("installed clone did not retain source or add destination")
if local_command(restored_header + ["rule-at", "03:00"])["profile_id"] != "p1":
    raise SystemExit("installed clone changed the schedule target")
before_compare = restored.read_bytes()
if (local_command(restored_header + ["compare", "p1", "p2"]) != {"differences": {}}
        or restored.read_bytes() != before_compare):
    raise SystemExit("installed compare did not confirm identical saved settings without writing")
exported = Path.cwd() / "one-profile-settings.json"
local_command(restored_header + ["export", "p2", str(exported)])
settings = json.loads(exported.read_text(encoding="utf-8"))
if settings.get("brightness") != 40 or set(settings) & {"id", "rules", "baseline", "activeProfileID"}:
    raise SystemExit("installed one-profile export was not settings-only")
if not local_command(restored_header + ["import", "p3", "Imported", str(exported)])["saved"]:
    raise SystemExit("installed exported profile did not reimport")
local_view = local_command(["local-view", "--file", str(restored), "--headless"])
if (local_view.get("local_only") is not True or len(local_view["profiles"]) != 3
        or local_view["rules"][0]["profile_id"] != "p1"):
    raise SystemExit("installed local library view did not reflect the restored file")
if not local_command(restored_header + ["save-rule", "r2", "p2", "01:00", "04:00"])["saved"]:
    raise SystemExit("installed overlapping rule could not be saved")
if local_command(restored_header + ["rule-at", "03:00"])["rule_id"] != "r2":
    raise SystemExit("installed overlap did not choose the later rule")
before_transitions = restored.read_bytes()
transitions = local_command(["rule-day", "--file", str(restored), "--day", "2026-12-19",
                             "--assume-starting-profile", "p3"])
actions = [(row["start"], row["hypothetical_transition"]["action"],
            row["hypothetical_transition"]["assumed_active_profile_id"])
           for row in transitions["segments"] if "hypothetical_transition" in row]
if (actions != [("00:00", "apply", "p1"), ("01:00", "apply", "p2"), ("04:00", "apply", "p1"),
                ("06:00", "restore", "p3"), ("22:30", "apply", "p1")]
        or restored.read_bytes() != before_transitions):
    raise SystemExit("installed schedule transition preview disagreed or modified the library")
edit_rule_file = Path.cwd() / "edit-rule.json"
edit_rule_file.write_bytes(restored.read_bytes())
edit_rule_header = ["profiles", "--file", str(edit_rule_file)]
if local_command(edit_rule_header + ["edit-rule", "r1", "--end", "06:30"]) != {
    "saved": True, "changed": True, "priority": 1, "enabled": True,
    "rule_id": "r1", "profile_id": "p1", "start": "22:30", "end": "06:30",
}:
    raise SystemExit("installed partial rule edit did not preserve precedence or enablement")
if (local_command(edit_rule_header + ["rule-at", "06:15"])["rule_id"] != "r1"
        or local_command(edit_rule_header + ["rule-at", "03:00"])["rule_id"] != "r2"
        or restored.read_bytes() != before_transitions):
    raise SystemExit("installed partial rule edit did not persist locally as expected")
local_command(restored_header + ["move-rule", "r1", "higher"])
if local_command(restored_header + ["rule-at", "03:00"])["rule_id"] != "r1":
    raise SystemExit("installed rule priority did not persist")
local_command(restored_header + ["set-setting", "p2", "brightness", "0"])
changed = local_command(restored_header + ["compare", "p1", "p2"])["differences"]
if changed != {"brightness": {"left": {"present": True, "value": 40},
                               "right": {"present": True, "value": 0}}}:
    raise SystemExit("installed saved setting edit did not persist exactly one difference")
if local_command(restored_header + ["rule-at", "03:00"])["rule_id"] != "r1":
    raise SystemExit("installed saved setting edit changed schedule priority")
batch = local_command(restored_header + ["set-settings", "p2", "--set", "brightness=31",
                                        "--set", "lightSensor=true"])
if batch.get("settings") != {"brightness": 31, "lightSensor": True}:
    raise SystemExit("installed batch did not validate and save inputs")
result = local_command(restored_header + ["compare", "p1", "p2"])["differences"]
if set(result) != {"brightness", "lightSensor"}:
    raise SystemExit("installed batch changed unexpected settings")
draft = Path.cwd() / "local-shortcut-draft.json"
shortcuts = local_command(["shortcuts", "add", "8bbce4b7-67ec-4b50-8dfd-a9a536ef859b",
                           "ambientLightToggle", "F2", "--out", str(draft)])
if (shortcuts.get("os_registered") is not False or len(shortcuts["bindings"]) != 1
        or local_command(["shortcuts", "--file", str(draft), "list"]) != shortcuts):
    raise SystemExit("installed local shortcut draft did not round-trip")
plan = local_command(["profile-plan", "--file", str(restored), "--profile", "p1", "--source",
                      "dp", "--signal", "sdr"])
if (plan.get("hardware_verified") is not False or plan.get("simulation_only") is not True
        or "pictureMode" not in plan["ordered_fields"] or "backlight" not in plan["skipped_fields"]):
    raise SystemExit("installed saved-profile plan did not preserve fixture scope")
before_plan_diff = restored.read_bytes()
plan_diff = local_command(["profile-plan", "--file", str(restored), "--from-profile", "p1",
                           "--profile", "p2", "--source", "dp", "--signal", "sdr"])
plan_changes = [row for row in plan_diff["field_comparisons"] if row["status"] == "changed"]
if (plan_diff.get("comparison_basis") != "saved_values_only_not_a_write_filter"
        or [row["field"] for row in plan_diff["field_comparisons"]] != plan_diff["ordered_fields"]
        or plan_changes != [
            {"field": "lightSensor", "status": "changed", "saved_baseline": False, "saved_target": True},
            {"field": "brightness", "status": "changed", "saved_baseline": 40, "saved_target": 31},
        ] or restored.read_bytes() != before_plan_diff):
    raise SystemExit("installed profile plan comparison lost order, values, or local file integrity")
before_remove_preview = restored.read_bytes()
removal = local_command(restored_header + ["preview-remove", "p1"])
if (removal.get("dry_run") is not True or removal["remove_rule_ids"] != ["r1"]
        or restored.read_bytes() != before_remove_preview):
    raise SystemExit("installed removal preview did not preserve the selected local file")
before_rule_explanation = restored.read_bytes()
explanation = local_command(restored_header + ["rule-at", "03:00", "--profile", "p2"])
if (explanation.get("dry_run") is not True or explanation.get("winning_rule_id") != "r1"
        or explanation.get("selected_profile_wins") is not False
        or explanation.get("selected_profile_rules") != [
            {"rule_id": "r2", "priority": 1, "status": "shadowed_by_later_rule"}]
        or restored.read_bytes() != before_rule_explanation):
    raise SystemExit("installed rule explanation did not report override without mutating data")

release_path = Path.cwd() / "fixture-latest.json"
release_bytes = json.dumps({
    "schema_version": 1, "version": "2.0.0", "tag_name": "v2.0.0", "title": "Fixture release",
    "body": "Local synthetic manifest",
    "html_url": "https://github.com/silence1422/GProCopilot/releases/tag/v2.0.0",
    "download_url": "https://github.com/silence1422/GProCopilot/releases/download/v2.0.0/fixture.dmg",
}).encode("ascii")
release_path.write_bytes(release_bytes)
manual_release = local_command(["update-check", "--manifest", str(release_path),
                                "--current-version", "1.0.6", "--now", "100000"])
absent_manifest = Path.cwd() / "nonexistent-fixture-manifest.json"
skipped_release = local_command(["update-check", "--manifest", str(absent_manifest),
                                 "--current-version", "1.0.6", "--automatic",
                                 "--rate-limit-until", "100001", "--now", "100000"])
if (manual_release.get("channel") != "upstream_macos_metadata"
        or manual_release.get("status") != "available" or manual_release.get("offline") is not True
        or manual_release.get("asset_has_eligible_metadata") is not False
        or skipped_release.get("reason") != "rate_limit" or skipped_release.get("checked") is not False
        or absent_manifest.exists() or release_path.read_bytes() != release_bytes):
    raise SystemExit("installed update preview did not honor offline policy and read-only inputs")
curve_file = Path.cwd() / "fixture-curves.json"
reset_file = Path.cwd() / "reset-curves.json"
sample = [{"internalBrightness": 0.5, "backlight": 60}]
curve_fixture = {"displays": {"fixture": {"sdr": sample, "hdr": sample}, "other": {"sdr": sample}}}
curve_bytes = json.dumps(curve_fixture).encode("ascii")
curve_file.write_bytes(curve_bytes)
curve_header = ["brightness-curve", "--file", str(curve_file),
                "--display", "fixture", "--bucket", "sdr"]
comparison = local_command(curve_header + ["show"])
reset = local_command(curve_header + ["reset", str(reset_file)])
curve_fixture["displays"]["fixture"]["sdr"] = []
if (comparison["comparison"][2]["saved"] != 60
        or comparison["comparison"][2]["default"] == 60
        or not reset.get("reset_copy_saved") or reset.get("new_sample_count") != 0
        or curve_file.read_bytes() != curve_bytes
        or json.loads(reset_file.read_bytes()) != curve_fixture):
    raise SystemExit("installed curve reset did not preserve nonselected saved data")
added_file = Path.cwd() / "added-curve-sample.json"
sample_report = local_command(curve_header + ["add-sample", str(added_file),
                                              "--internal-percent", "51", "--backlight", "72"])
curve_fixture["displays"]["fixture"]["sdr"] = [{"internalBrightness": 0.51, "backlight": 72}]
if (not sample_report.get("sample_copy_saved") or sample_report["sample"]["after"] != 72
        or curve_file.read_bytes() != curve_bytes
        or json.loads(added_file.read_bytes()) != curve_fixture):
    raise SystemExit("installed sample copy did not preserve other curves and source")
merge_source = Path.cwd() / "source-of-one-merged-profile.json"
merge_archive = Path.cwd() / "one-selected-profile-archive.json"
merged_copy = Path.cwd() / "merged-local-library.json"
merge_cli = ["profiles", "--file", str(merge_source)]
local_command(merge_cli + ["import", "incoming5", "Imported Calibration", str(source)])
local_command(merge_cli + ["save-rule", "merged-rule", "incoming5", "01:00", "04:00"])
local_command(["profile-backup", "backup", str(merge_source), str(merge_archive)])
before_merge, archive_before = restored.read_bytes(), merge_archive.read_bytes()
merged_result = local_command(["profile-backup", "merge-profile", str(restored), str(merge_archive),
                              "incoming5", str(merged_copy), "--priority", "lower"])
merged_header = ["profiles", "--file", str(merged_copy)]
if (merged_result.get("added_profiles") != 1 or merged_result.get("added_rules") != 1
        or merged_result.get("device_state_transferred") is not False
        or local_command(merged_header + ["rule-at", "03:00"])["rule_id"] != "r1"
        or restored.read_bytes() != before_merge or merge_archive.read_bytes() != archive_before):
    raise SystemExit("installed profile merge did not preserve priority or source")
merge_rule_copy = Path.cwd() / "merged-one-rule.json"
merge_rule_result = local_command(["profile-backup", "merge-rule", str(restored), str(merge_archive),
                                   "merged-rule", str(merge_rule_copy), "--target-profile", "p2",
                                   "--priority", "higher"])
if (merge_rule_result.get("added_profiles") != 0 or merge_rule_result.get("added_rules") != 1
        or local_command(["profiles", "--file", str(merge_rule_copy), "rule-at", "03:00"])
           != {"matched": True, "rule_id": "merged-rule", "profile_id": "p2"}
        or restored.read_bytes() != before_merge or merge_archive.read_bytes() != archive_before):
    raise SystemExit("installed rule transfer did not rebind profile or preserve inputs")
after_rule_transfer = merge_rule_copy.read_bytes()
rule_diff = local_command(["rule-day", "--file", str(restored), "--compare", str(merge_rule_copy),
                           "--day", "2026-12-19"])
if (rule_diff.get("changed_minutes") != 180 or rule_diff.get("segments") != [
        {"start": "01:00", "end": "04:00", "before": {"rule_id": "r1", "profile_id": "p1"},
         "after": {"rule_id": "merged-rule", "profile_id": "p2"}}
        ] or restored.read_bytes() != before_merge or merge_rule_copy.read_bytes() != after_rule_transfer):
    raise SystemExit("installed rule-day comparison did not identify exact transferred-rule impact")
from datetime import datetime, timezone
from redmi_monitor.gpro_read_evidence import Scope, capture
recorded = Path.cwd() / "fixture-read-evidence.json"
manual = Path.cwd() / "fixture-manual-observations.json"
recorded_raw = capture(Scope.OVERVIEW, {"volume": 40, "muted": False},
                       observed_at=datetime(2001, 1, 1, tzinfo=timezone.utc)).to_json().encode()
manual_raw = b'{"volume":41,"muted":false,"backlight":20}'
recorded.write_bytes(recorded_raw)
manual.write_bytes(manual_raw)
audit = local_command(["compare-read", "--report", str(recorded), "--expected", str(manual)])
if (audit["comparison"] != "mismatch" or audit["physical_acceptance_verified"] is not False
        or {row["field"]: row["comparison"] for row in audit["fields"]} !=
        {"volume": "mismatch", "muted": "pass", "backlight": "unknown"}
        or recorded.read_bytes() != recorded_raw or manual.read_bytes() != manual_raw):
    raise SystemExit("installed evidence comparison misreported values or changed its inputs")
from functools import partial
from unittest.mock import patch
from redmi_monitor import gpro_inspect
from redmi_monitor.gpro_demo import _OfflineAgent
from redmi_monitor.gpro_refresh import MonitorRefresher
from redmi_monitor.gprocopilot import AgentClient

requests, peers = [], []
fixture_id, fixture_token, fixture_host = "ab" * 16, "de" * 32, "192.168.2.15"

class PackagePeer(_OfflineAgent):
    def write(self, frame):
        doc = json.loads(frame)
        if doc["t"] == "req":
            requests.append(doc["cmd"])
        super().write(frame)

def make_paired_reader(host, port, credentials):
    if (host, port, credentials.device_id) != (fixture_host, 39876, fixture_id):
        raise AssertionError("fixture inspector changed the explicitly selected target")
    async def connect(host, port, *, limit):
        fixture = PackagePeer(credentials)
        peers.append(fixture)
        return await fixture.open_connection("offline.invalid", 1, limit=limit)
    return MonitorRefresher(AgentClient(host, port, credentials, connector=connect))

with patch.object(gpro_inspect, "main", partial(gpro_inspect.main,
                  prompt_token=lambda _: fixture_token, make_refresher=make_paired_reader)), patch(
        "asyncio.open_connection", side_effect=AssertionError("installed inspector must stay in memory")):
    report = local_command(["inspect", "--host", fixture_host, "--device-id", fixture_id,
                            "--evidence", "audio"])
serial = json.dumps(report)
if (set(report) != {"format_version", "scope", "observed_at_utc", "comparison", "fields"}
        or report["scope"] != "audio" or report["format_version"] != 1
        or any(secret in serial for secret in (fixture_host, fixture_id, fixture_token))
        or requests != ["state", "soundEffectGet"] or len(peers) != 1 or not peers[0].is_closing()):
    raise SystemExit("installed fixture inspector misreported scope, output or session closure")
observation = {row["field"]: row["observed"] for row in report["fields"]}
if observation.get("volume") != 42 or observation.get("muted") is not False or "sound_mode" in observation:
    raise SystemExit("installed fixture inspector did not preserve allowed readback")
paired_file = Path.cwd() / "fixture-inspector-report.json"
paired_expected = Path.cwd() / "fixture-inspector-expected.json"
paired_file.write_text(serial, encoding="utf-8")
paired_expected.write_text(json.dumps({"volume": 42, "muted": False}), encoding="utf-8")
paired_comparison = local_command(["compare-read", "--report", str(paired_file), "--expected", str(paired_expected)])
if (paired_comparison["comparison"] != "pass" or paired_comparison["physical_acceptance_verified"] is not False
        or paired_file.read_text(encoding="utf-8") != serial):
    raise SystemExit("packaged inspector report could not be compared without changing its source")
if local_command(pref_header + ["set", "--theme", "dark"])["theme"] != "dark":
    raise SystemExit("failed saving an installed preference")
if local_command(pref_header + ["show"])["theme"] != "dark":
    raise SystemExit("saved preference was not read back")
from contextlib import redirect_stderr
apk_fixture = Path.cwd() / "not-agent.apk"
wrong_apk_bytes = bytes(65963)
apk_fixture.write_bytes(wrong_apk_bytes)
apk_error, apk_stdout = StringIO(), StringIO()
with redirect_stdout(apk_stdout), redirect_stderr(apk_error):
    apk_status = launcher(["verify-agent-apk", "--file", str(apk_fixture)])
if (apk_status != 2 or apk_stdout.getvalue() or str(apk_fixture) in apk_error.getvalue()
        or "SHA-256" not in apk_error.getvalue() or apk_fixture.read_bytes() != wrong_apk_bytes):
    raise SystemExit("installed Agent pin verifier did not reject changed bytes without exposing the file path")
picture_mismatch = local_command(["picture-wire-fixture", "mismatch"])
if (picture_mismatch.get("simulation_only") is not True
        or picture_mismatch.get("physical_effect_verified") is not False
        or picture_mismatch.get("status") != "readback_mismatch"
        or picture_mismatch.get("requested") != 46
        or picture_mismatch.get("observed_fixture_setting") != 32
        or [row["cmd"] for row in picture_mismatch["fixture_requests"]] != ["setting.set", "setting.get"]):
    raise SystemExit("installed picture fixture treated the acknowledgement as readback")
ambiguous = Path.cwd() / "ambiguous-profile-library.json"
stable_library = profile_file.read_bytes().rstrip()
if not stable_library.endswith(b"}"):
    raise SystemExit("installed profile fixture did not contain an object")
for ambiguous_payload in (b'{"rules":[],' + stable_library[1:], stable_library[:-1] + b',"extra":1e9999}'):
    ambiguous.write_bytes(ambiguous_payload)
    for args in (["rule-day", "--file", str(ambiguous), "--day", "2026-12-19"],
                 ["profiles", "--file", str(ambiguous), "edit-rule", "r1", "--start", "12:00"]):
        bad_stdout, bad_stderr = StringIO(), StringIO()
        with redirect_stdout(bad_stdout), redirect_stderr(bad_stderr):
            bad_code = launcher(args)
        if bad_code != 2 or bad_stdout.getvalue() or ambiguous.read_bytes() != ambiguous_payload:
            raise SystemExit("installed profile commands failed to preserve a rejected ambiguous library")
print(json.dumps({"entry_points": sorted(entry_points), "imports_from_install": True,
                  "installed_offline_check": evidence, "installed_local_profiles": True,
                  "installed_local_preferences": True, "installed_profile_backup_restore": True,
                  "installed_whole_day_preview": True, "installed_rule_day_comparison": True,
        "installed_schedule_transition_preview": True, "installed_profile_clone": True,
                  "installed_headless_demo": True, "installed_shell_lifecycle_preview": True, "installed_profile_compare": True,
                  "installed_fixture_exercises": True, "installed_schedule_wake_exercise": True, "installed_picture_wire_fixture": True, "installed_agent_pin_rejection": True, "installed_profile_export_import": True, "installed_fixture_profile_capture": True,
                  "installed_local_view": True, "installed_rule_priority": True,
                  "installed_profile_setting_edit": True,
                  "installed_profile_batch_edit": True, "installed_shortcut_draft": True,
                  "installed_saved_profile_plan": True, "installed_saved_profile_plan_diff": True,
                  "installed_remove_preview": True,
                  "installed_rule_explanation": True, "installed_local_update_check": True,
                  "installed_local_curve_reset": True, "installed_local_curve_sample": True,
                  "installed_local_profile_merge": True, "installed_local_rule_merge": True, "installed_evidence_comparison": True,
                  "installed_log_summary": True, "installed_edit_rule": True, "installed_ambiguous_profile_rejection": True,
                  "installed_saved_edid": True, "installed_inspector_fixture_report": True}))
"""


def snapshot(source: Path) -> dict[str, bytes]:
    """Copy only explicitly required metadata and project Python sources."""
    source = source.resolve()
    package = source / "redmi_monitor"
    candidates = [source / path for path in sorted(PROJECT_FILES)]
    candidates.extend(path for path in sorted(package.rglob("*.py"))
                      if "__pycache__" not in path.relative_to(package).parts)
    if not package.is_dir() or len(candidates) <= len(PROJECT_FILES):
        raise ValueError("source checkout is missing the Python package")
    data: dict[str, bytes] = {}
    for path in candidates:
        relative = path.relative_to(source)
        if (not path.is_file() or any((source / Path(*relative.parts[:i])).is_symlink()
                                      for i in range(1, len(relative.parts) + 1))
                or not path.resolve().is_relative_to(source)):
            raise ValueError(f"not a regular in-tree source file: {relative}")
        data[relative.as_posix()] = path.read_bytes()
    if "redmi_monitor/__init__.py" not in data:
        raise ValueError("package root module is missing")
    return data


def materialize(source_files: dict[str, bytes], destination: Path) -> None:
    for name, data in source_files.items():
        path = destination / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
        path.chmod(0o644)


def clean_env(seed: str) -> dict[str, str]:
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith(("PIP_", "PYTHON"))}
    env.update({
        "SOURCE_DATE_EPOCH": EPOCH, "LC_ALL": "C", "TZ": "UTC",
        "PYTHONHASHSEED": seed, "PYTHONDONTWRITEBYTECODE": "1", "PYTHONNOUSERSITE": "1",
        "PIP_NO_INDEX": "1", "PIP_CONFIG_FILE": os.devnull, "PIP_DISABLE_PIP_VERSION_CHECK": "1",
    })
    return env


def _run(args: list[str], cwd: Path, seed: str = "43") -> str:
    mode_options = {"umask": 0o022} if os.name == "posix" else {}
    complete = subprocess.run([sys.executable, *args], cwd=cwd, env=clean_env(seed),
                              check=False, capture_output=True, text=True, encoding="utf-8",
                              errors="replace", **mode_options)
    if complete.returncode:
        raise RuntimeError(f"offline subprocess failed ({complete.returncode}):\n{complete.stdout}{complete.stderr}")
    return complete.stdout


def build(source_files: dict[str, bytes], root: Path, name: str, seed: str) -> Path:
    source = root / f"source-{name}"
    out = root / f"output-{name}"
    out.mkdir()
    materialize(source_files, source)
    _run(["-m", "pip", "wheel", ".", "--no-index", "--no-deps", "--no-build-isolation",
          "--no-cache-dir", "--wheel-dir", str(out)], source, seed)
    wheels = tuple(out.glob("*.whl"))
    if len(wheels) != 1:
        raise ValueError("each build must produce exactly one wheel")
    return wheels[0]


def validate_wheel(wheel: Path, expected_modules: frozenset[str]) -> dict[str, object]:
    with ZipFile(wheel) as archive:
        members = archive.infolist()
        names = [entry.filename for entry in members]
        if len(names) != len(set(names)) or archive.testzip() is not None:
            raise ValueError("wheel has corrupt or duplicate members")
        if any((path := PurePosixPath(name)).is_absolute() or ".." in path.parts or
               str(path) != name or "\\" in name for name in names):
            raise ValueError("wheel contains unsafe paths")
        record_names = [name for name in names if name.endswith(".dist-info/RECORD")]
        if len(record_names) != 1:
            raise ValueError("wheel must provide exactly one dist-info RECORD")
        record = record_names[0]
        dist = record.removesuffix("RECORD")
        allowed_dist_files = frozenset(dist + name for name in (
            "METADATA", "WHEEL", "entry_points.txt", "top_level.txt", "RECORD", f"licenses/{LICENSE}",
        ))
        if set(names) != expected_modules | allowed_dist_files:
            raise ValueError("wheel contents differ from explicit module and metadata allowlist")
        rows = list(csv.reader(StringIO(archive.read(record).decode("utf-8"))))
        if (any(len(row) != 3 for row in rows) or len(rows) != len(names)
                or {row[0] for row in rows} != set(names)):
            raise ValueError("wheel RECORD does not cover each archive member exactly once")
        manifest = []
        for name, digest, size in rows:
            data = archive.read(name)
            digest_bytes = sha256(data).digest()
            expected = base64.urlsafe_b64encode(digest_bytes).rstrip(b"=").decode("ascii")
            if name == record:
                if digest or size:
                    raise ValueError("wheel RECORD must leave its own hash and size blank")
            elif digest != "sha256=" + expected or size != str(len(data)):
                raise ValueError(f"invalid wheel RECORD entry: {name}")
            manifest.append((name, digest_bytes.hex()))
        return {
            "member_count": len(members),
            "member_manifest_sha256": sha256(json.dumps(manifest, separators=(",", ":")).encode()).hexdigest(),
        }


def retain_verified_wheel(directory: Path, filename: str, binary: bytes) -> None:
    """Publish only complete bytes to a new path in an existing directory."""
    if (str(directory).startswith(("//", chr(92) * 2))
            or directory.is_symlink() or not directory.is_dir()):
        raise ValueError("retention requires an existing local directory, not a symlink")
    temp = None
    try:
        with NamedTemporaryFile(prefix=".verified-wheel-", dir=directory, delete=False) as out:
            temp = Path(out.name)
            out.write(binary)
            out.flush()
            os.fsync(out.fileno())
        os.link(temp, directory / filename)
    finally:
        if temp is not None:
            temp.unlink(missing_ok=True)


def verify_source_files(source_files: dict[str, bytes], manifest: Path) -> dict[str, object]:
    """Verify the builder's actual input bytes against an independently obtained Git manifest."""
    if manifest.is_symlink() or not manifest.is_file():
        raise ValueError("source manifest must be a regular local file")
    with manifest.open("rb") as handle:
        blob = handle.read(256 * 1024 + 1)
    if len(blob) > 256 * 1024:
        raise ValueError("source manifest exceeds 256 KiB")
    doc = json.loads(blob)
    if not isinstance(doc, dict) or set(doc) != {"commit", "tree", "blobs"}:
        raise ValueError("source manifest does not match the expected shape")
    def oid(value: object) -> bool:
        return type(value) is str and re.fullmatch(r"[0-9a-f]{40}", value) is not None
    if not oid(doc["commit"]) or not oid(doc["tree"]):
        raise ValueError("source manifest is missing exact Git IDs")
    hashes = doc["blobs"]
    if not isinstance(hashes, dict) or set(hashes) != set(source_files):
        raise ValueError("source manifest must cover exactly the snapshot inputs")
    for name, data in source_files.items():
        digest = sha1(b"blob " + str(len(data)).encode("ascii") + bytes([0]) + data,
                      usedforsecurity=False).hexdigest()
        if not oid(hashes[name]) or hashes[name] != digest:
            raise ValueError(f"source file does not match the manifest: {name}")
    return {"source_commit": doc["commit"], "source_tree": doc["tree"], "source_snapshot_verified": True}


def run(source: Path, expected: str | None = None, retain_dir: Path | None = None,
        source_manifest: Path | None = None) -> dict[str, object]:
    source_files = snapshot(source)
    provenance = verify_source_files(source_files, source_manifest) if source_manifest is not None else {}
    expected_modules = frozenset(name for name in source_files if name.startswith("redmi_monitor/"))
    with TemporaryDirectory(prefix="gpro-private-wheel-") as temp:
        root = Path(temp).resolve()
        first = build(source_files, root, "a", "43")
        second = build(source_files, root, "second-different-path", "87")
        info = validate_wheel(first, expected_modules)
        validate_wheel(second, expected_modules)
        a, b = first.read_bytes(), second.read_bytes()
        digest = sha256(a).hexdigest()
        if first.name != second.name or a != b:
            raise ValueError(f"offline wheel mismatch: {digest} != {sha256(b).hexdigest()}")
        if expected is not None and digest != expected:
            raise ValueError(f"unexpected wheel SHA-256: {digest} != {expected}")
        install = root / "installed"
        outside = root / "outside"
        outside.mkdir()
        _run(["-m", "pip", "install", "--no-index", "--no-deps", "--no-cache-dir", "--no-compile",
              "--target", str(install), str(first)], outside)
        import_evidence = json.loads(_run(["-I", "-B", "-c", SCRIPT_CHECK, str(install)], outside))
        toolchain = json.loads(_run(
            ["-I", "-B", "-c",
             "from importlib.metadata import version; import json;"
             " print(json.dumps({n:version(n) for n in ('pip','setuptools','wheel')}))"], outside,
        ))
        if retain_dir is not None:
            retain_verified_wheel(retain_dir, first.name, a)
        return {
            "retained": retain_dir is not None, "epoch": int(EPOCH), "wheel": first.name, "sha256": digest,
            "byte_identical": True, "record_verified": True,
            **info, **import_evidence, **provenance,
            "installer_sha256": sha256(source_files[INSTALLER]).hexdigest(),
            "toolchain": {**toolchain, "python": sys.version.split()[0], "zlib": zlib.ZLIB_RUNTIME_VERSION},
        }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, default=Path(__file__).resolve().parents[1])
    parser.add_argument("--expect-sha256", type=str)
    parser.add_argument("--retain-dir", type=Path,
                        help="retain the verified wheel in an existing local directory; never overwrite")
    parser.add_argument("--source-manifest", type=Path, help="independently obtained Git inputs manifest")
    args = parser.parse_args(argv)
    if args.expect_sha256 is not None and not re.fullmatch("[0-9a-f]{64}", args.expect_sha256):
        parser.error("--expect-sha256 must be 64 lowercase hexadecimal characters")
    try:
        print(json.dumps(run(args.source, args.expect_sha256, args.retain_dir, args.source_manifest), indent=2, sort_keys=True))
    except (OSError, RuntimeError, ValueError) as exc:
        print(f"offline verification failed: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
