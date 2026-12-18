import unittest
from redmi_monitor.gpro_audio_plan import AudioCapabilities
from redmi_monitor.gpro_audio_policy import AudioPolicy
from redmi_monitor.gpro_audio_sim import AudioCapture, AudioSimulation
from redmi_monitor.gpro_codec import MonitorSnapshot
from redmi_monitor.gprocopilot import DeviceState

class AudioSimulationTests(unittest.TestCase):
    def setUp(self):
        self.policy=AudioPolicy()
        self.caps=AudioCapabilities(connected=True,sound_effect=True)
        self.policy.start_generation(self.caps,MonitorSnapshot(volume=8,muted=True))
        self.sent=[]
        self.sim=AudioSimulation(self.policy,self.accept)
    def accept(self,d):
        self.sent.append(d)
        return True
    def capture(self,d,**fields):
        return AudioCapture(d.generation,d.revision,DeviceState(**fields))
    def test_latest_volume_and_independent_capture(self):
        self.policy.queue_volume(10,0,debounce_ms=100)
        self.policy.queue_volume(22,30,debounce_ms=100)
        self.assertEqual(self.sim.send_due(129),())
        (d,)=self.sim.send_due(130)
        self.assertEqual(len(self.sent),1)
        self.assertEqual(d.command.parameter_map(),{"value":22,"unmute":True})
        self.assertEqual(self.sim.deliver(d,None).status,"no_readback")
        self.assertEqual(self.policy.confirmed.volume,8)
        r=self.sim.deliver(d,self.capture(d,volume=22,muted=False))
        self.assertTrue(r.consumed)
        self.assertEqual(r.status,"matched")
    def test_partial_and_duplicate(self):
        self.policy.queue_volume(22,0)
        (d,)=self.sim.send_due(0)
        self.assertEqual(self.sim.deliver(d,self.capture(d,volume=22)).status,"partial")
        self.assertEqual((self.policy.confirmed.volume,self.policy.confirmed.muted),(22,True))
        self.assertEqual(self.sim.deliver(d,self.capture(d,volume=99,muted=False)).status,"duplicate_or_unknown")
    def test_stale_capture_and_generation(self):
        self.policy.queue_volume(22,0)
        (d,)=self.sim.send_due(0)
        stale=AudioCapture(d.generation,d.revision-1,DeviceState(volume=22))
        self.assertEqual(self.sim.deliver(d,stale).status,"stale_readback")
        self.policy.start_generation(self.caps,MonitorSnapshot(volume=5))
        self.assertEqual(self.sim.deliver(d,self.capture(d,volume=22)).status,"stale_generation")
        self.assertEqual(self.policy.confirmed.volume,5)
    def test_mismatch_preserves_observed_not_requested(self):
        self.policy.queue_volume(22,0)
        (d,)=self.sim.send_due(0)
        self.assertEqual(self.sim.deliver(d,self.capture(d,volume=21,muted=False)).status,"mismatch")
        self.assertEqual(self.policy.confirmed.volume,21)

