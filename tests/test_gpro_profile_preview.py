from contextlib import redirect_stdout
from io import StringIO
import json
from unittest import IsolatedAsyncioTestCase, TestCase

from redmi_monitor.gpro_profile_preview import FIXTURE_LABEL, ProfileActionPreview, main


class PreviewProfileRuntimeTests(IsolatedAsyncioTestCase):
    async def test_fake_verified_path_requires_new_readback(self):
        preview = ProfileActionPreview()
        self.assertEqual(preview.status.status, "idle")
        success = await preview.run("verified")
        self.assertEqual(success.label, FIXTURE_LABEL)
        self.assertTrue(success.verified)
        self.assertEqual(success.status, "verified")
        self.assertEqual(success.fake_readbacks, 1)
        self.assertGreater(success.fake_dispatches, 1)
        self.assertEqual(success.fake_dispatches, success.commands_attempted)
        self.assertFalse(success.recovery_available)
        self.assertEqual((await preview.recover()).status, "no_failed_attempt")

    async def test_reject_and_reconnect_stop_immediately_then_recover_fresh(self):
        preview = ProfileActionPreview()
        for scenario, code in (("reject", "command_rejected"), ("reconnect", "context_changed")):
            first = await preview.run(scenario)
            self.assertEqual(first.status, code)
            self.assertFalse(first.verified)
            self.assertTrue(first.recovery_available)
            self.assertEqual((first.fake_dispatches, first.fake_readbacks), (1, 0))
            second = await preview.recover()
            self.assertTrue(second.verified)
            self.assertGreater(second.synthetic_generation, first.synthetic_generation)

    async def test_ack_only_is_not_verification(self):
        preview = ProfileActionPreview()
        stale = await preview.run("stale")
        wrong = await preview.run("wrong_input")
        self.assertEqual(stale.status, "readback_unconfirmed")
        self.assertEqual(wrong.status, "unconfirmed_readback_context")
        for attempt in (stale, wrong):
            self.assertFalse(attempt.verified)
            self.assertEqual(attempt.fake_readbacks, 1)
            self.assertGreater(attempt.fake_dispatches, 1)


class PreviewProfileCliTests(TestCase):
    def test_headless_failure_and_recovery(self):
        destination = StringIO()
        with redirect_stdout(destination):
            self.assertEqual(main(["--headless", "--scenario", "reject", "--recover"]), 0)
        data = json.loads(destination.getvalue())
        self.assertIn("仅模拟", data["first_attempt"]["label"])
        self.assertFalse(data["first_attempt"]["verified"])
        self.assertTrue(data["recovery"]["verified"])
