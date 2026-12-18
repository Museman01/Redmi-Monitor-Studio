import argparse
import contextlib
import io
import json
import unittest
from unittest.mock import patch
from redmi_monitor.gpro_codec import MonitorSnapshot
from redmi_monitor.gpro_inspect import main, paired_lan_address
from redmi_monitor.gpro_refresh import RefreshResult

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
