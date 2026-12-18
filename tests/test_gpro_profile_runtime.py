import asyncio
from dataclasses import replace
import unittest

from redmi_monitor.gpro_codec import InputSource, MonitorSnapshot
from redmi_monitor.gpro_picture_verify import Readback
from redmi_monitor.gpro_profile_runtime import ProfileCapture, ProfileRuntime, prepare_profile
from redmi_monitor.gpro_write_context import WriteTarget, authorize
from redmi_monitor.gprocopilot import AgentError

PROFILE = dict(pictureMode=0, lightSensor=False, brightness=13, contrast=51,
               saturation=52, hue=53, sharpness=54, colorTemp=1, localDimming=1,
               dynamicDefinition=2, responseTime=3, colorSpace=2)
SNAP = MonitorSnapshot(input_source=29, signal_is_hdr=False, picture_mode=0, light_sensor=False,
                       brightness=13, contrast=51, saturation=52, hue=53, sharpness=54,
                       color_temp=1, local_dimming=1, dynamic_definition=2, response_time=3,
                       color_space=2)
TARGET = WriteTarget("fixture", "XMI3009", "1.0.1.33", 2, InputSource.DP, False, True, True, True)


class ProfileRuntimeTests(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        self.target = TARGET
        self.commands = []
        self.capture = Readback(SNAP, 2)
        self.clock = 1
        self.change = False
        self.runtime = ProfileRuntime(
            current_target=lambda: self.target, dispatch=self.dispatch, readback=self.read,
            revision=lambda: 1, now=lambda: self.clock,
        )
        self.plan = prepare_profile(PROFILE, TARGET, include_backlight=False)
        self.approval = authorize(self.plan.selection, explicit_confirmation=True, now=0,
                                  deadline=10, require_signal=True)

    async def dispatch(self, command):
        self.commands.append(command)
        await asyncio.sleep(0)
        if self.change:
            self.target = replace(self.target, session_generation=self.target.session_generation + 1)
        return True

    async def read(self):
        return ProfileCapture(TARGET.device_id, TARGET.session_generation, self.capture)

    async def test_concurrent_double_click_executes_only_one_verified_plan(self):
        one, two = await asyncio.gather(self.runtime.apply(self.plan, self.approval),
                                        self.runtime.apply(self.plan, self.approval))
        self.assertTrue(one.ok)
        self.assertEqual(len(self.commands), one.commands_attempted)
        self.assertEqual(two.status, "authorization_already_used")

    async def test_acknowledged_commands_do_not_confirm_other_input_or_stale_read(self):
        self.capture = Readback(replace(SNAP, input_source=23), 2)
        result = await self.runtime.apply(self.plan, self.approval)
        self.assertEqual(result.status, "unconfirmed_readback_context")
        second = replace(self.approval, expires_at=12)
        self.capture = Readback(SNAP, 1)
        result = await self.runtime.apply(self.plan, second)
        self.assertEqual(result.status, "readback_unconfirmed")
        self.assertFalse(result.ok)

    async def test_same_input_generation_change_aborts_between_commands(self):
        self.change = True
        result = await self.runtime.apply(self.plan, self.approval)
        self.assertEqual(result.status, "context_changed")
        self.assertEqual(result.commands_attempted, 1)
        self.assertEqual(len(self.commands), 1)

    async def test_modified_payload_is_never_dispatched(self):
        modified = replace(self.plan, payload=self.plan.payload.replace(b'"brightness":13', b'"brightness":12'))
        self.assertNotEqual(modified.payload, self.plan.payload)
        result = await self.runtime.apply(modified, self.approval)
        self.assertEqual(result.status, "plan_changed")
        self.assertEqual(self.commands, [])

    def test_profile_must_match_observed_hdr_and_supported_hardware(self):
        with self.assertRaisesRegex(ValueError, "profile_signal_mismatch"):
            prepare_profile(PROFILE, replace(TARGET, signal_hdr=True), include_backlight=False)
        with self.assertRaisesRegex(ValueError, "read_only_target"):
            prepare_profile(PROFILE, replace(TARGET, edid="XMI27B3"), include_backlight=False)

    async def test_other_target_or_generation_cannot_prove_application(self):
        for number, origin in enumerate((("alien", 2), ("fixture", 3)), start=11):
            async def misrouted():
                return ProfileCapture(*origin, Readback(SNAP, 2))
            self.runtime._readback = misrouted
            result = await self.runtime.apply(self.plan, replace(self.approval, expires_at=number))
            self.assertEqual(result.status, "unconfirmed_readback_origin")

    async def test_transport_dispatch_error_is_structured_and_approval_not_replayed(self):
        async def failed_dispatch(_):
            raise AgentError("details must not appear in the outcome")
        self.runtime._dispatch = failed_dispatch
        outcome = await self.runtime.apply(self.plan, self.approval)
        self.assertEqual((outcome.status, outcome.commands_attempted), ("transport_unconfirmed", 1))
        self.assertEqual((await self.runtime.apply(self.plan, self.approval)).status,
                         "authorization_already_used")

    async def test_transport_read_error_is_structured(self):
        async def failed_capture():
            raise AgentError("gone")
        self.runtime._readback = failed_capture
        outcome = await self.runtime.apply(self.plan, self.approval)
        self.assertEqual(outcome.status, "transport_unconfirmed")
        self.assertGreater(outcome.commands_attempted, 1)
