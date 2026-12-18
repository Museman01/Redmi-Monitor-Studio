from dataclasses import replace
from datetime import datetime, timedelta, timezone
import json
from unittest import TestCase

from redmi_monitor.gpro_dashboard import ReadOnlyPage
from redmi_monitor.gpro_live_read_bridge import Reply
from redmi_monitor.gpro_read_controller import Connection, ReadControllerState
from redmi_monitor.gpro_read_evidence import FieldEvidence, Scope, capture, from_reply
from redmi_monitor.gpro_view_state import PageView

_TIME = datetime(2026, 12, 19, 8, 1, 52, 875000, tzinfo=timezone(timedelta(hours=8)))


class ReadEvidenceTests(TestCase):
    def test_compares_type_strict_and_sanitizes_all_extras(self):
        raw = {"volume": 0, "muted": False, "signal_is_hdr": 1, "backlight": True,
               "endpoint": "192.168.1.37", "device_id": 3912345678, "token": "SECRET",
               "error": "Failed to connect to SECRET", "input_source": 23, "picture_mode": 25}
        record = capture(Scope.OVERVIEW, raw, observed_at=_TIME,
                         expected={"volume": 0, "muted": True, "signal_is_hdr": True, "backlight": 50})
        data = json.loads(record.to_json())
        self.assertEqual(data["observed_at_utc"], "2026-12-19T00:01:52Z")
        self.assertEqual(data["comparison"], "mismatch")
        rows = {row["field"]: row for row in data["fields"]}
        self.assertEqual(rows["volume"]["comparison"], "pass")
        self.assertIs(rows["muted"]["observed"], False)
        self.assertEqual(rows["muted"]["comparison"], "mismatch")
        self.assertIsNone(rows["signal_is_hdr"]["observed"])
        self.assertIsNone(rows["backlight"]["observed"])
        for banned in ("192.168", "3912345678", "SECRET", "input_source", "picture_mode", "endpoint"):
            self.assertNotIn(banned, record.to_json())
        self.assertEqual(set(data), {"format_version", "scope", "observed_at_utc", "comparison", "fields"})

    def test_missing_no_expectation_and_bounded_fields(self):
        only_observed = capture(Scope.LIGHT, {"light_illumination": 14, "light_mode": 4}, observed_at=_TIME)
        self.assertEqual(only_observed.to_dict()["comparison"], "unknown")
        self.assertEqual(only_observed.to_dict()["fields"][0]["observed"], 14)
        expected = {"light_illumination": 14}
        passed = capture(Scope.LIGHT, {"light_illumination": 14}, observed_at=_TIME, expected=expected)
        self.assertEqual(passed.to_dict()["comparison"], "pass")
        out = capture(Scope.LIGHT, {"light_illumination": 15}, observed_at=_TIME, expected=expected)
        self.assertEqual(out.to_dict()["comparison"], "unknown")
        with self.assertRaisesRegex(ValueError, "not allowed"):
            capture(Scope.LIGHT, {}, observed_at=_TIME, expected={"device_id": 12})
        with self.assertRaisesRegex(ValueError, "invalid"):
            capture(Scope.LIGHT, {}, observed_at=_TIME, expected={"light_illumination": False})
        with self.assertRaisesRegex(ValueError, "UTC offset"):
            capture(Scope.LIGHT, {}, observed_at=_TIME.replace(tzinfo=None))

    def test_export_does_not_trust_constructed_rows(self):
        record = capture(Scope.LIGHT, {}, observed_at=_TIME)
        forged = replace(record, fields=(FieldEvidence("device_id", 125, 125),
                                         FieldEvidence("light_illumination", "secret", 50)))
        data = forged.to_dict()
        self.assertEqual(data["fields"], [
            {"field": "light_illumination", "observed": None, "expected": None, "comparison": "unknown"},
        ])

    def test_reply_current_selected_only_stale_or_error_is_unknown(self):
        projected = ReadOnlyPage(PageView("audio", ()), {"volume": 0, "muted": False},
                                 ("SECRET capability string",))
        state = ReadControllerState(Connection.CONNECTED, "audio", projected)
        reply = Reply(876549, 57620, "page", state)
        stamp = (reply.generation, reply.revision)
        def convert(result=reply, selected=Scope.AUDIO, revision=stamp):
            return from_reply(result, selected, observed_at=_TIME, current_revision=revision)
        success = convert()
        self.assertEqual(success.to_dict()["fields"][0]["observed"], 0)
        self.assertNotIn("SECRET", success.to_json())
        self.assertNotIn(str(reply.generation), success.to_json())
        self.assertNotIn(str(reply.revision), success.to_json())
        for unsafe in (convert(selected=Scope.OVERVIEW), convert(revision=(reply.generation, 0)),
                       convert(replace(reply, error="SECRET endpoint")),
                       convert(replace(reply, state=replace(state, refreshing=True))),
                       convert(replace(reply, state=replace(state, connection=Connection.DISCONNECTED)))):
            self.assertEqual(unsafe.to_dict()["comparison"], "unknown")
            self.assertTrue(all(row["observed"] is None for row in unsafe.to_dict()["fields"]))

    def test_connect_ack_with_matching_values_is_never_acceptance_evidence(self):
        page = ReadOnlyPage(PageView("audio", ()), {"volume": 0, "muted": False})
        state = ReadControllerState(Connection.CONNECTED, "audio", page)
        for action, expected in (("connect", "unknown"), ("page", "pass")):
            evidence = from_reply(Reply(7, 2, action, state), Scope.AUDIO, observed_at=_TIME,
                                  expected={"volume": 0, "muted": False}, current_revision=(7, 2))
            self.assertEqual(evidence.to_dict()["comparison"], expected)
            if action == "connect":
                self.assertTrue(all(row["observed"] is None for row in evidence.to_dict()["fields"]))

