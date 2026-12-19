"""Typed adapter tests use only a concrete recording fake and synthetic readback."""
from dataclasses import replace
import unittest

from redmi_monitor.gpro_audio_adapter import (
    AudioAdapter, AudioScope, FakeAudioDevice, SetMute, SetSoundMode, SetVolume,
)
from redmi_monitor.gpro_codec import InputSource, MonitorSnapshot, SoundMode
from redmi_monitor.gpro_write_context import WriteLease, WriteTarget, authorize
from redmi_monitor.gprocopilot import DeviceState, SoundEffectState


TARGET = WriteTarget("fake-audio-target", "XMI3009", "1.0.1.33", 1, InputSource.DP,
                     False, True, True, True)


def lease_for(offer, explicit=True, *, deadline=10):
    authorization = authorize(offer.selection, explicit_confirmation=explicit,
                              now=0, deadline=deadline, require_signal=False)
    return WriteLease(authorization, require_signal=False)


class AudioAdapterTests(unittest.TestCase):
    def setUp(self):
        self.device = FakeAudioDevice(TARGET, sound_effect=True)
        self.adapter = AudioAdapter(self.device, scope=AudioScope.FIXTURE_WRITES)
        self.adapter.select(baseline=MonitorSnapshot(volume=17, muted=True, sound_mode=0))

    def test_default_read_only_and_non_fake_adapters_are_rejected(self):
        reader = AudioAdapter(self.device)
        reader.select()
        with self.assertRaisesRegex(ValueError, "read_only"):
            reader.prepare(SetVolume(30), now_ms=0)
        offer = self.adapter.prepare(SetVolume(30), now_ms=0)
        with self.assertRaisesRegex(ValueError, "read_only"):
            reader.accept(offer, lease_for(offer), now_ms=1)
        class NotAFake(FakeAudioDevice):
            pass
        with self.assertRaises(TypeError):
            AudioAdapter(NotAFake(TARGET))
        self.assertEqual(self.device.recorded_receipts, ())

    def test_allowlist_and_strict_request_types(self):
        for request in ("jni.set", SetVolume(True), SetMute(1), SetSoundMode(4)):
            with self.assertRaises(TypeError):
                self.adapter.prepare(request, now_ms=0)
        mode = self.adapter.prepare(SetSoundMode(SoundMode.OPERA), now_ms=0)
        self.assertEqual(mode.dispatch.command.parameter_map(), {"modeId": 4})
        self.device.change_target(replace(TARGET, session_generation=2), sound_effect=False)
        self.adapter.select()
        with self.assertRaisesRegex(ValueError, "soundEffect"):
            self.adapter.prepare(SetSoundMode(SoundMode.OPERA), now_ms=0)

    def test_target_eligibility_before_leasing_or_accepting(self):
        for bad in (replace(TARGET, identity_verified=False),
                    replace(TARGET, edid="XMI27B3"),
                    replace(TARGET, reported_profile_verified=False)):
            self.device.change_target(bad)
            self.adapter.select()
            with self.assertRaises(ValueError):
                self.adapter.prepare(SetVolume(33), now_ms=0)
        self.assertEqual(self.device.recorded_receipts, ())

    def test_exact_explicit_unexpired_lease_required_on_fake_receipt(self):
        volume = self.adapter.prepare(SetVolume(44), now_ms=0)
        mode = self.adapter.prepare(SetSoundMode(SoundMode.OPERA), now_ms=0)
        with self.assertRaisesRegex(ValueError, "confirmation"):
            lease_for(volume, explicit=False)
        with self.assertRaisesRegex(ValueError, "operation_or_target_changed"):
            self.adapter.accept(mode, lease_for(volume), now_ms=1)
        with self.assertRaisesRegex(ValueError, "expired"):
            self.adapter.accept(volume, lease_for(volume, deadline=.002), now_ms=2)
        self.assertEqual(self.device.recorded_receipts, ())
        self.assertEqual(self.adapter.confirmed.volume, 17)

    def test_write_acceptance_never_manufactures_readback(self):
        self.device.observe(DeviceState(volume=44, muted=False), read_ms=0)
        offer = self.adapter.prepare(SetVolume(44), now_ms=0)
        receipt = self.adapter.accept(offer, lease_for(offer), now_ms=1)
        self.assertEqual(self.device.recorded_receipts, (receipt,))
        self.assertEqual(self.adapter.confirmed.volume, 17)
        self.assertEqual(self.adapter.read_back(receipt, now_ms=1).status, "stale_readback")
        self.device.observe(DeviceState(volume=43, muted=False), read_ms=2)
        self.assertEqual(self.adapter.read_back(receipt, now_ms=2).status, "mismatch")
        self.assertEqual((self.adapter.confirmed.volume, self.adapter.confirmed.muted), (43, False))
        self.assertEqual(self.adapter.read_back(receipt, now_ms=2).status, "duplicate_or_unknown")

    def test_mode_uses_sound_read_channel_and_boolean_mute_uses_basic_channel(self):
        mode = self.adapter.prepare(SetSoundMode(SoundMode.OPERA), now_ms=0)
        receipt = self.adapter.accept(mode, lease_for(mode), now_ms=1)
        self.device.observe(DeviceState(muted=False), read_ms=2)
        self.assertEqual(self.adapter.read_back(receipt, now_ms=2).status, "no_readback")
        self.device.observe(SoundEffectState(4, 0, 0, 0, (1, 2, 3, 4, 5), 8), read_ms=3)
        self.assertEqual(self.adapter.read_back(receipt, now_ms=3).status, "matched")
        muted = self.adapter.prepare(SetMute(False), now_ms=4)
        receipt = self.adapter.accept(muted, lease_for(muted), now_ms=5)
        self.device.observe(DeviceState(muted=False), read_ms=6)
        self.assertEqual(self.adapter.read_back(receipt, now_ms=6).status, "matched")
        self.assertEqual(self.adapter.confirmed.sound_mode, 4)
        self.assertFalse(self.adapter.confirmed.muted)

    def test_fake_rejection_creates_no_receipt_and_requires_new_offer(self):
        self.device.reject_fixture_requests(True)
        offer = self.adapter.prepare(SetVolume(44), now_ms=0)
        lease = lease_for(offer)
        self.assertIsNone(self.adapter.accept(offer, lease, now_ms=1))
        self.assertEqual(self.device.recorded_receipts, ())
        self.device.reject_fixture_requests(False)
        with self.assertRaisesRegex(ValueError, "obsolete"):
            self.adapter.accept(offer, lease, now_ms=2)

    def test_target_generation_changes_and_returns_during_offer_or_readback(self):
        offer = self.adapter.prepare(SetVolume(44), now_ms=0)
        self.device.change_target(replace(TARGET, session_generation=2))
        self.device.change_target(TARGET)
        with self.assertRaisesRegex(ValueError, "identity_changed"):
            self.adapter.accept(offer, lease_for(offer), now_ms=1)
        self.adapter.select()
        new = self.adapter.prepare(SetVolume(44), now_ms=2)
        receipt = self.adapter.accept(new, lease_for(new), now_ms=3)
        self.device.change_target(replace(TARGET, session_generation=3))
        self.device.observe(DeviceState(volume=44), read_ms=4)
        self.assertEqual(self.adapter.read_back(receipt, now_ms=4).status, "stale_generation_or_target")
        self.assertEqual(self.adapter.confirmed, MonitorSnapshot())
        self.assertEqual(self.device.recorded_receipts, (receipt,))
