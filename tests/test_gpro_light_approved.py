from dataclasses import replace
import unittest

from redmi_monitor.gpro_codec import InputSource
from redmi_monitor.gpro_light_sim import LightReadback, ReadbackSource, RequestKey
from redmi_monitor.gpro_write_context import WriteLease, WriteTarget, authorize
from redmi_monitor import gpro_light_approved as a

TARGET = WriteTarget("fake-agent", "XMI3009", "1.0.1.33", 1, InputSource.HDMI1, True, True, True, True)
BASE = a.FakeLightSample(TARGET, LightReadback(RequestKey("1", 10), ReadbackSource.INDEPENDENT_FIXTURE,
                                              0, 9, 1, None))

def lease(offer, approved=True):
    return WriteLease(authorize(offer.selection, explicit_confirmation=approved, now=0,
                                deadline=100, require_signal=True), require_signal=True)


class ApprovedFixtureTests(unittest.TestCase):
    def setUp(self):
        self.device = a.FakeLightDevice(BASE)
        self.flow = a.ApprovedLightFixture(self.device)

    def outcome(self, revision=11, **changes):
        self.device.sample = replace(BASE, observation=replace(BASE.observation,
                                     key=RequestKey("1", revision), **changes))

    def test_exact_lease_and_fresh_independent_match(self):
        offer = self.flow.prepare(2)
        consent = lease(offer)
        self.assertEqual(self.flow.accept(offer, consent, now=1).status, "acknowledged_only")
        self.assertEqual(self.device.requests, [(("colorTemp", 2), ("illumination", 9), ("mode", "lighting"))])
        self.assertEqual(self.flow.verify(now=2).status, "awaiting_newer_independent_readback")
        self.outcome(color_temp=2)
        self.assertEqual(self.flow.verify(now=3), a.LightView("verified_offline", 2))
        with self.assertRaises(ValueError):
            self.flow.accept(offer, consent, now=4)
        self.assertEqual(len(self.device.requests), 1)

    def test_no_approval_or_stale_offer_writes_nothing(self):
        offer = self.flow.prepare(2)
        with self.assertRaises(ValueError):
            lease(offer, approved=False)
        with self.assertRaises(ValueError):
            self.flow.accept(replace(offer), lease(offer), now=1)
        self.outcome(mode=2)
        self.assertEqual(self.flow.accept(offer, lease(offer), now=2).status, "preflight_changed")
        self.assertEqual(self.device.requests, [])

    def test_matching_but_mirrored_typed_stale_and_wrong_value(self):
        offer = self.flow.prepare(2)
        self.flow.accept(offer, lease(offer), now=1)
        self.outcome(color_temp=2, source=ReadbackSource.SETTINGS_MIRROR)
        self.assertEqual(self.flow.verify(now=2).status, "awaiting_newer_independent_readback")
        self.outcome(revision=10, color_temp=2)
        self.assertEqual(self.flow.verify(now=3).status, "awaiting_newer_independent_readback")
        self.outcome(color_temp=True)
        self.assertEqual(self.flow.verify(now=4).status, "unavailable")
        self.outcome(revision=12, color_temp=1)
        self.assertEqual(self.flow.verify(now=5).status, "mismatch")
        self.assertIsNone(self.flow.view.confirmed_color_temp)

    def test_source_session_mode_and_expiry_invalidate(self):
        for changed in (replace(BASE, target=replace(TARGET, source=InputSource.DP)),
                        replace(BASE, target=replace(TARGET, session_generation=2)),
                        replace(BASE, observation=replace(BASE.observation, key=RequestKey("2", 11))),
                        replace(BASE, observation=replace(BASE.observation, mode=2))):
            self.setUp()
            offer = self.flow.prepare(2)
            self.flow.accept(offer, lease(offer), now=1)
            self.device.sample = changed
            self.assertIn(self.flow.verify(now=2).status, ("target_or_session_changed", "lighting_mode_changed"))
        self.setUp()
        offer = self.flow.prepare(2)
        self.flow.accept(offer, lease(offer), now=1)
        self.outcome(color_temp=2)
        self.assertEqual(self.flow.verify(now=100).status, "authorization_no_longer_current")

    def test_rejected_ack_and_unsupported_target(self):
        self.device.acknowledge = False
        offer = self.flow.prepare(2)
        self.assertEqual(self.flow.accept(offer, lease(offer), now=1).status, "rejected")
        self.outcome(color_temp=2)
        self.assertEqual(self.flow.verify(now=2).status, "rejected")
        self.setUp()
        self.device.sample = replace(BASE, target=replace(TARGET, edid="XMI27B3"))
        with self.assertRaises(ValueError):
            self.flow.prepare(2)
        self.assertEqual(self.device.requests, [])


if __name__ == "__main__":
    unittest.main()
