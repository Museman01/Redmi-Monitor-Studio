import argparse
import asyncio
import contextlib
import io
import json
import unittest
from unittest.mock import patch
from redmi_monitor.gpro_codec import MonitorSnapshot
from redmi_monitor.gpro_inspect import main, paired_lan_address
from redmi_monitor.gpro_refresh import RefreshResult
from redmi_monitor.gprocopilot import AgentAuthenticationError, AgentError, AgentProtocolError

DID,TOKEN="ab"*16,"de"*32

class FakeRefresher:
    def __init__(self, fail=False):
        self.fail=fail
        self.calls=[]
    async def connect(self):
        self.calls.append("connect")
        if self.fail:
            raise OSError(TOKEN)
    async def refresh(self,scope):
        self.calls.append(scope.value)
        return RefreshResult(MonitorSnapshot(backlight=35,volume=12),("video_signal",))
    async def close(self):
        self.calls.append("close")

class InspectTests(unittest.TestCase):
    def run_cli(self, reader, selection=("--scope", "picture")):
        out,err=io.StringIO(),io.StringIO()
        known=[]
        def make(host,port,credentials):
            known.append((host,port,credentials.device_id))
            return reader
        with contextlib.redirect_stdout(out),contextlib.redirect_stderr(err),patch(
            "asyncio.open_connection",side_effect=AssertionError("actual connection forbidden")
        ):
            code=main(["--host","192.168.2.15","--device-id",DID,*selection],
                      prompt_token=lambda _:TOKEN,make_refresher=make)
        return code,out.getvalue(),err.getvalue(),known

    def test_secure_interactive_read_and_close(self):
        r=FakeRefresher()
        code,out,err,known=self.run_cli(r)
        self.assertEqual((code,err),(0,""))
        self.assertEqual(known,[("192.168.2.15",39876,DID)])
        self.assertEqual(r.calls,["connect","picture","close"])
        self.assertNotIn(TOKEN,out)
        self.assertNotIn(DID,out)
        data=json.loads(out)
        self.assertTrue(data["read_only"])
        self.assertEqual(data["snapshot"]["backlight"],35)
        self.assertEqual(data["unavailable"],["video_signal"])

    def test_failure_does_not_leak_pairing_input_or_leave_session_open(self):
        r=FakeRefresher(fail=True)
        code,out,err,known=self.run_cli(r)
        self.assertEqual(code,2)
        self.assertEqual(r.calls,["connect","close"])
        self.assertEqual(out,"")
        self.assertNotIn(TOKEN,err)

    def test_distinct_failures_use_fixed_messages_and_close(self):
        cases = (
            (asyncio.TimeoutError, "timed out"),
            (AgentAuthenticationError, "could not verify the selected Agent or pairing"),
            (AgentProtocolError, "invalid or unsupported Agent reply"),
            (OSError, "could not use the selected connection"),
            (AgentError, "did not complete for the selected scope"),
        )
        for error, expected in cases:
            for stage in ("connect", "refresh"):
                with self.subTest(error=error.__name__, stage=stage):
                    r = FakeRefresher()

                    async def fail(*_):
                        raise error("untrusted text " + TOKEN + " " + DID)

                    setattr(r, stage, fail)
                    code, out, err, _ = self.run_cli(r, ("--evidence", "audio"))
                    self.assertEqual((code, out), (2, ""))
                    self.assertIn(expected, err)
                    self.assertNotIn(TOKEN, err)
                    self.assertNotIn(DID, err)
                    self.assertNotIn("untrusted text", err)
                    self.assertEqual(r.calls[-1], "close")

    def test_rejects_no_literal_private_target(self):
        for h in ("example.com","8.8.8.8","127.0.0.1","198.51.100.20","https://192.168.2.10"):
            with self.subTest(h=h),self.assertRaises(argparse.ArgumentTypeError):
                paired_lan_address(h)


    def test_page_mode_reads_once_and_does_not_expose_enabled_writes(self):
        r=FakeRefresher()
        code,out,err,_=self.run_cli(r, ("--page", "audio"))
        self.assertEqual((code,err),(0,""))
        self.assertEqual(r.calls,["connect","audio","close"])
        report=json.loads(out)
        self.assertTrue(report["read_only"])
        self.assertEqual(report["page"]["view"]["page"], "audio")
        self.assertEqual(report["page"]["values"], {"volume":12})
        self.assertFalse(any(c["enabled"] for c in report["page"]["view"]["controls"]))

    def test_launcher_evidence_uses_one_authenticated_fixture_read_and_compares(self):
        from functools import partial
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from redmi_monitor import gpro_inspect
        from redmi_monitor.gpro_demo import _OfflineAgent
        from redmi_monitor.gpro_refresh import MonitorRefresher
        from redmi_monitor.gpro_start import main as launch
        from redmi_monitor.gprocopilot import AgentClient

        requests = []
        readers = []

        class RecordingFixture(_OfflineAgent):
            def write(self, frame):
                document = json.loads(frame)
                if document["t"] == "req":
                    requests.append(document["cmd"])
                super().write(frame)

        def make(host, port, credentials):
            self.assertEqual((host, port), ("192.168.2.15", 39876))

            async def connect(host, port, *, limit):
                fixture = RecordingFixture(credentials)
                readers.append(fixture)
                return await fixture.open_connection("offline.invalid", 1, limit=limit)

            return MonitorRefresher(AgentClient(host, port, credentials, connector=connect))

        out, err = io.StringIO(), io.StringIO()
        with patch.object(gpro_inspect, "main", partial(main, prompt_token=lambda _: TOKEN,
                                                      make_refresher=make)), patch(
            "asyncio.open_connection", side_effect=AssertionError("actual connection forbidden")
        ), contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = launch(["inspect", "--host", "192.168.2.15", "--device-id", DID,
                           "--evidence", "audio"])
        self.assertEqual((code, err.getvalue()), (0, ""))
        self.assertEqual(requests, ["state", "soundEffectGet"])
        self.assertEqual(len(readers), 1)
        self.assertTrue(readers[0].is_closing())
        rendered = out.getvalue()
        self.assertNotIn(DID, rendered)
        self.assertNotIn(TOKEN, rendered)
        self.assertNotIn("192.168.2.15", rendered)
        report = json.loads(rendered)
        self.assertEqual(set(report), {"format_version", "scope", "observed_at_utc",
                                       "comparison", "fields"})
        self.assertEqual(report["scope"], "audio")
        observed = {item["field"]: item["observed"] for item in report["fields"]}
        self.assertEqual((observed["volume"], observed["muted"]), (42, False))
        self.assertNotIn("sound_mode", observed)
        with TemporaryDirectory() as tmp:
            spec = Path(tmp) / "expected.json"
            saved = Path(tmp) / "report.json"
            spec.write_text('{"volume":42}', encoding="utf-8")
            saved.write_bytes(rendered.encode("utf-8"))
            with contextlib.redirect_stdout(out := io.StringIO()):
                self.assertEqual(launch(["compare-read", "--report", str(saved), "--expected", str(spec)]), 0)
            comparison = json.loads(out.getvalue())
            self.assertEqual(comparison["comparison"], "pass")
            self.assertFalse(comparison["physical_acceptance_verified"])

    def test_evidence_error_and_unsupported_selection_do_not_print_a_report(self):
        r = FakeRefresher(fail=True)
        code, out, err, _ = self.run_cli(r, ("--evidence", "light"))
        self.assertEqual((code, out), (2, ""))
        self.assertNotIn(TOKEN, err)
        self.assertEqual(r.calls, ["connect", "close"])

        r = FakeRefresher()
        for selection in (("--evidence", "source"), ("--page", "picture", "--evidence", "light")):
            with self.assertRaises(SystemExit) as raised:
                self.run_cli(r, selection)
            self.assertEqual(raised.exception.code, 2)
        self.assertEqual(r.calls, [])

    def test_evidence_with_only_out_of_scope_observations_is_not_exported(self):
        r = FakeRefresher()  # Picture/Overview/Audio fields only; no Light observation.
        code, out, err, _ = self.run_cli(r, ("--evidence", "light"))
        self.assertEqual((code, out), (2, ""))
        self.assertNotIn(TOKEN, err)
        self.assertEqual(r.calls, ["connect", "light", "close"])

    def test_launcher_prompts_locally_for_device_id_before_token(self):
        from functools import partial
        from redmi_monitor import gpro_inspect
        from redmi_monitor.gpro_start import main as launch

        reader = FakeRefresher()
        out, err = io.StringIO(), io.StringIO()
        seen = []

        def make(host, port, credentials):
            seen.append((credentials.device_id, credentials.token))
            return reader

        with patch.object(gpro_inspect, "main", partial(main, make_refresher=make)), patch.object(
            gpro_inspect.getpass, "getpass", side_effect=[DID, TOKEN],
        ) as hidden, patch("asyncio.open_connection", side_effect=AssertionError("no live network")), (
            contextlib.redirect_stdout(out)
        ), contextlib.redirect_stderr(err):
            code = launch(["inspect", "--host", "192.168.2.15", "--evidence", "audio"])
        self.assertEqual((code, err.getvalue()), (0, ""))
        self.assertEqual([call.args for call in hidden.call_args_list],
                         [("Paired Agent device ID: ",), ("Paired Agent token: ",)])
        self.assertEqual(seen, [(DID, TOKEN)])
        self.assertEqual(reader.calls, ["connect", "audio", "close"])
        self.assertNotIn(DID, out.getvalue())
        self.assertNotIn(TOKEN, out.getvalue())

    def test_invalid_or_echoed_id_does_not_prompt_for_token_or_begin_read(self):
        import getpass
        import warnings
        from redmi_monitor import gpro_inspect

        def insecure(prompt):
            warnings.warn("input would be echoed", getpass.GetPassWarning)
            self.fail("must reject echoing before reading input")

        for result in ("invalid-id", insecure):
            with self.subTest(result=result):
                prompt = {"side_effect": result} if callable(result) else {"return_value": result}
                with patch.object(gpro_inspect.getpass, "getpass", **prompt) as hidden, patch(
                    "asyncio.open_connection", side_effect=AssertionError("no live network")
                ), contextlib.redirect_stdout(out := io.StringIO()), (
                    contextlib.redirect_stderr(err := io.StringIO())
                ):
                    rc = main(["--host", "192.168.2.15", "--evidence", "audio"],
                              make_refresher=lambda *_: self.fail("must not begin read"))
                self.assertEqual(rc, 2)
                self.assertEqual(out.getvalue(), "")
                self.assertNotIn("invalid-id", err.getvalue())
                self.assertEqual([call.args for call in hidden.call_args_list],
                                 [("Paired Agent device ID: ",)])
