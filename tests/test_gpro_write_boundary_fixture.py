from dataclasses import replace
import unittest

from redmi_monitor.gpro_codec import InputSource
from redmi_monitor.gpro_picture_sim import SimulationContext, simulate_profile
from redmi_monitor.gpro_write_context import WriteLease, WriteSelection, WriteTarget, authorize

PROFILE = dict(pictureMode=0, lightSensor=False, brightness=13, contrast=51, saturation=52,
               hue=53, sharpness=54, colorTemp=1, localDimming=1, dynamicDefinition=2,
               responseTime=3, colorSpace=2)
TARGET = WriteTarget("fixture", "XMI3009", "1.0.1.33", 1, InputSource.DP, False, True, True, True)
INITIAL = SimulationContext("fixture", 1, InputSource.DP, False)


class WriteBoundaryFixtureTests(unittest.TestCase):
    def test_same_port_reconnect_revokes_pending_profile(self):
        selection = WriteSelection(TARGET, "profile.apply", "a" * 64)
        approval = authorize(selection, explicit_confirmation=True, now=0, deadline=5,
                             require_signal=True)
        lease = WriteLease(approval, require_signal=True)
        lease.begin(selection, 1)
        current = INITIAL
        commands = []

        def accept(command):
            nonlocal current
            lease.recheck(selection, 2)
            commands.append(command)
            current = replace(current, generation=2)
            return True

        def unexpected_capture():
            self.fail("A reconnected monitor cannot confirm the prior transaction")

        report = simulate_profile(PROFILE, initial=INITIAL, include_backlight=False,
                                  context=lambda: current, apply=accept, barrier=lambda: 2,
                                  capture=unexpected_capture)
        self.assertEqual(report.abort_reason, "connection_changed")
        self.assertEqual(len(commands), 1)
        self.assertFalse(report.ok)
        with self.assertRaisesRegex(ValueError, "operation_or_target_changed"):
            lease.recheck(replace(selection, target=replace(TARGET, session_generation=2)), 3)
        with self.assertRaisesRegex(ValueError, "authorization_revoked"):
            lease.recheck(selection, 3)
