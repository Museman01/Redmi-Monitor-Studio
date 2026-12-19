from dataclasses import replace
import unittest
from redmi_monitor.gpro_codec import InputSource, MonitorSnapshot
from redmi_monitor.gpro_picture_sim import SimulationContext, simulate_profile
from redmi_monitor.gpro_picture_verify import Readback

PROFILE = dict(pictureMode=0, lightSensor=False, brightness=13, contrast=51,
               saturation=52, hue=53, sharpness=54, colorTemp=1, localDimming=1,
               dynamicDefinition=2, responseTime=3, colorSpace=2)
OBSERVED = MonitorSnapshot(picture_mode=0, light_sensor=False, brightness=13, contrast=51,
                           saturation=52, hue=53, sharpness=54, color_temp=1, local_dimming=1,
                           dynamic_definition=2, response_time=3, color_space=2)
INITIAL = SimulationContext("fixture-only", 1, InputSource.DP, False)

class PictureSimulationTests(unittest.TestCase):
    def run_fixture(self, *, change=None, capture_change=None, readback=Readback(OBSERVED,2), accept=True):
        current, applied, captures = INITIAL, [], []
        def apply(command):
            nonlocal current
            applied.append(command)
            if change is not None:
                current = replace(current, **change)
            return accept
        def capture():
            nonlocal current
            captures.append(True)
            if capture_change is not None:
                current = replace(current, **capture_change)
            return readback
        result = simulate_profile(PROFILE, initial=INITIAL, include_backlight=False,
                                  context=lambda: current, apply=apply, barrier=lambda: 1, capture=capture)
        return result, applied, captures

    def test_separates_ack_from_readback(self):
        result, commands, captures = self.run_fixture()
        self.assertTrue(result.ok)
        self.assertEqual(captures,[True])
        self.assertEqual(commands[0].key,"g_video__picture_mode")
        for readback in (None,Readback(MonitorSnapshot(),2),Readback(OBSERVED,1)):
            with self.subTest(readback=readback):
                result, commands, captures = self.run_fixture(readback=readback)
                self.assertFalse(result.ok)
                self.assertEqual(result.attempted,len(commands))
                self.assertIsNone(result.abort_reason)

    def test_change_prevents_subsequent_commands(self):
        cases = [({"connected":False},"disconnected"),({"generation":2},"connection_changed"),
                 ({"target":"other"},"target_changed"),({"source":InputSource.HDMI1},"source_changed"),
                 ({"signal_hdr":True},"signal_changed"),({"signal_hdr":None},"signal_unknown")]
        for change,reason in cases:
            with self.subTest(change=change):
                result, commands, captures = self.run_fixture(change=change)
                self.assertFalse(result.ok)
                self.assertEqual(result.abort_reason,reason)
                self.assertEqual(len(commands),1)
                self.assertEqual(captures,[])

    def test_capture_invalidated_on_context_change(self):
        result, _, captures = self.run_fixture(capture_change={"target":"other"})
        self.assertFalse(result.ok)
        self.assertEqual(captures,[True])
        self.assertEqual(result.abort_reason,"target_changed")
        self.assertIsNone(result.verification)

    def test_rejected_command_never_reads_back(self):
        result, commands, captures = self.run_fixture(accept=False)
        self.assertFalse(result.ok)
        self.assertEqual(result.abort_reason,"command_rejected")
        self.assertEqual(len(commands),1)
        self.assertEqual(captures,[])

