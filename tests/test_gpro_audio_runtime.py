"""Offline lease/evidence acceptance fixtures for the portable audio runtime."""
from dataclasses import replace
import unittest

from redmi_monitor.gpro_audio_plan import AudioCapabilities, DapParameter
from redmi_monitor.gpro_audio_runtime import AudioRuntime, FixtureReadback
from redmi_monitor.gpro_audio_sim import AudioCapture
from redmi_monitor.gpro_codec import InputSource, MonitorSnapshot
from redmi_monitor.gpro_write_context import WriteLease, WriteTarget, authorize
from redmi_monitor.gprocopilot import DeviceState, SoundEffectState


FULL = AudioCapabilities(connected=True, sound_effect=True)
TARGET = WriteTarget("fixture-monitor", "XMI3009", "1.0.1.33", 1, InputSource.DP,
                     True, True, True, True)


def lease_for(offer, *, deadline=30):
    return WriteLease(authorize(offer.selection, explicit_confirmation=True, now=0,
                                deadline=deadline, require_signal=False), require_signal=False)


def observed(receipt, state, *, target=TARGET, when=3, revision=None):
    d = receipt.offer.dispatch
    return FixtureReadback(receipt, target, when,
                           AudioCapture(d.generation, d.revision if revision is None else revision,
                                        state))


class AudioRuntimeTests(unittest.TestCase):
    def setUp(self):
        self.runtime = AudioRuntime(read_only=False)
        self.runtime.select(TARGET, FULL, confirmed=MonitorSnapshot(volume=20, muted=True))

    def volume_offer(self):
        self.runtime.queue_volume(44, 0)
        offer, = self.runtime.offer_due(0)
        return offer

    def test_default_read_only_and_unqualified_signals_never_accept(self):
        runtime = AudioRuntime()
        runtime.select(TARGET, FULL)
        runtime.queue_volume(1, 0)
        offer, = runtime.offer_due(0)
        with self.assertRaisesRegex(ValueError, "read_only_scope"):
            runtime.accept_fixture(offer, lease_for(offer), now_ms=1)
        self.assertEqual(runtime.fixture_record, ())
        for target in (replace(TARGET, edid="XMI27B3"),
                       replace(TARGET, identity_verified=False),
                       replace(TARGET, session_generation=0)):
            self.runtime.select(target, FULL)
            offer = self.volume_offer()
            with self.assertRaises(ValueError):
                lease_for(offer)
            self.assertEqual(self.runtime.fixture_record, ())

    def test_exact_per_intent_lease_rejects_substitution_and_expiry(self):
        r = self.runtime
        volume = self.volume_offer()
        r.queue_audio_output(8, 0)
        output, = r.offer_due(0)
        with self.assertRaisesRegex(ValueError, "operation_or_target_changed"):
            r.accept_fixture(output, lease_for(volume), now_ms=1)
        with self.assertRaisesRegex(ValueError, "authorization_expired"):
            r.accept_fixture(volume, lease_for(volume, deadline=.002), now_ms=2)
        self.assertEqual(r.fixture_record, ())
        self.assertEqual(r.confirmed.volume, 20)

    def test_acceptance_does_not_publish_until_separate_fresh_read(self):
        r = self.runtime
        offer = self.volume_offer()
        lease = lease_for(offer)
        receipt = r.accept_fixture(offer, lease, now_ms=2)
        self.assertEqual((r.confirmed.volume, r.confirmed.muted), (20, True))
        self.assertEqual(r.deliver_fixture(None, now_ms=2).status, "no_readback")
        matching = DeviceState(volume=44, muted=False)
        self.assertEqual(r.deliver_fixture(observed(receipt, matching, when=2), now_ms=2).status,
                         "stale_readback")
        self.assertEqual(r.deliver_fixture(observed(receipt, matching, revision=99), now_ms=3).status,
                         "stale_readback")
        self.assertEqual(r.deliver_fixture(observed(receipt, matching), now_ms=3).status, "matched")
        self.assertEqual((r.confirmed.volume, r.confirmed.muted), (44, False))
        self.assertEqual(r.deliver_fixture(observed(receipt, matching), now_ms=3).status,
                         "duplicate_or_unknown")
        with self.assertRaisesRegex(ValueError, "obsolete_or_unknown_offer"):
            r.accept_fixture(offer, lease, now_ms=3)

    def test_mismatch_is_observed_state_not_optimistic_intent(self):
        r = self.runtime
        offer = self.volume_offer()
        receipt = r.accept_fixture(offer, lease_for(offer), now_ms=1)
        result = r.deliver_fixture(observed(receipt, DeviceState(volume=43, muted=True)), now_ms=3)
        self.assertTrue(result.consumed)
        self.assertEqual(result.status, "mismatch")
        self.assertEqual((r.confirmed.volume, r.confirmed.muted), (43, True))

    def test_raced_selection_cannot_publish_or_reuse_old_lease_even_same_target(self):
        r = self.runtime
        offer = self.volume_offer()
        lease = lease_for(offer)
        receipt = r.accept_fixture(offer, lease, now_ms=1)
        r.select(TARGET, FULL, confirmed=MonitorSnapshot(volume=90))
        late = r.deliver_fixture(observed(receipt, DeviceState(volume=44, muted=False)), now_ms=3)
        self.assertEqual(late.status, "stale_generation_or_target")
        self.assertEqual(r.confirmed.volume, 90)
        with self.assertRaisesRegex(ValueError, "obsolete_or_unknown_offer"):
            r.accept_fixture(offer, lease, now_ms=4)
        r.queue_volume(44, 4)
        fresh, = r.offer_due(4)
        self.assertNotEqual(offer.selection.plan_digest, fresh.selection.plan_digest)

    def test_stale_unaccepted_volume_offer_replaced_by_explicit_mute(self):
        r = self.runtime
        stale = self.volume_offer()
        r.queue_mute(False, 1)
        mute, = r.offer_due(1)
        self.assertEqual(mute.selection.operation, "audio:volume.mute")
        with self.assertRaisesRegex(ValueError, "obsolete_or_unknown_offer"):
            r.accept_fixture(stale, lease_for(stale), now_ms=1)
        result = r.accept_fixture(mute, lease_for(mute), now_ms=1, accept=False)
        self.assertIsNone(result)
        self.assertEqual(r.fixture_record, ())
        self.assertTrue(r.confirmed.muted)

    def test_eq_batches_and_readback_type_serialization(self):
        r = self.runtime
        for index, value in enumerate((1, 2, 3, 4, 5)):
            r.queue_eq_band(index, value, index)
        self.assertEqual(r.offer_due(153), ())
        eq, = r.offer_due(154)
        self.assertEqual(eq.dispatch.command.parameter_map(), {"eqLevels": [1, 2, 3, 4, 5]})
        receipt = r.accept_fixture(eq, lease_for(eq), now_ms=155)
        r.queue_audio_output(8, 156)
        output, = r.offer_due(156)
        with self.assertRaisesRegex(ValueError, "prior_fixture_readback_pending"):
            r.accept_fixture(output, lease_for(output), now_ms=156)
        wrong = r.deliver_fixture(observed(receipt, DeviceState(volume=22), when=157), now_ms=157)
        self.assertEqual(wrong.status, "wrong_readback_type")
        correct = SoundEffectState(100, 0, 0, 0, (1, 2, 3, 4, 5), 0)
        self.assertEqual(r.deliver_fixture(observed(receipt, correct, when=158), now_ms=158).status,
                         "matched")
        self.assertEqual(r.confirmed.eq_levels, (1, 2, 3, 4, 5))
        self.assertIsNotNone(r.accept_fixture(output, lease_for(output), now_ms=159))

    def test_invalid_readback_can_be_abandoned_without_confirming(self):
        r = self.runtime
        offer = self.volume_offer()
        receipt = r.accept_fixture(offer, lease_for(offer), now_ms=1)
        for data, status in (
            (DeviceState(), "no_relevant_values"),
            (DeviceState(volume=True), "invalid_readback_value"),
        ):
            result = r.deliver_fixture(observed(receipt, data), now_ms=3)
            self.assertEqual(result.status, status)
        self.assertTrue(r.abandon_fixture(receipt))
        self.assertFalse(r.abandon_fixture(receipt))
        self.assertEqual(r.confirmed.volume, 20)

    def test_new_mute_supersedes_accepted_volume_readback_without_publishing(self):
        r = self.runtime
        offered = self.volume_offer()
        older = r.accept_fixture(offered, lease_for(offered), now_ms=1)
        r.queue_mute(False, 2)
        (newer,) = r.offer_due(2)
        old_result = r.deliver_fixture(observed(older, DeviceState(volume=44, muted=False)), now_ms=3)
        self.assertTrue(old_result.consumed)
        self.assertEqual(old_result.status, "superseded")
        self.assertEqual((r.confirmed.volume, r.confirmed.muted), (20, True))
        accepted = r.accept_fixture(newer, lease_for(newer), now_ms=4)
        result = r.deliver_fixture(observed(accepted, DeviceState(muted=False), when=5), now_ms=5)
        self.assertEqual(result.status, "matched")
        self.assertEqual((r.confirmed.volume, r.confirmed.muted), (20, False))

    def test_unbounded_device_and_sound_readback_does_not_publish_any_values(self):
        r = self.runtime
        offered = self.volume_offer()
        receipt = r.accept_fixture(offered, lease_for(offered), now_ms=1)
        bad = r.deliver_fixture(observed(receipt, DeviceState(volume=999, muted=True)), now_ms=3)
        self.assertEqual(bad.status, "invalid_readback_value")
        self.assertFalse(bad.consumed)
        self.assertEqual((r.confirmed.volume, r.confirmed.muted), (20, True))
        r.abandon_fixture(receipt)
        r.queue_sound_mode(4, 4)
        offered, = r.offer_due(4)
        receipt = r.accept_fixture(offered, lease_for(offered), now_ms=5)
        for invalid in (
            SoundEffectState(4, 0, 0, 0, (1, 2, 3, 4, 99), 8),
            SoundEffectState(4, 0, 0, 0, (1, 2, 3, 4), 8),
            SoundEffectState(4, 0, False, 0, (1, 2, 3, 4, 5), 8),
            SoundEffectState(4, 0, 0, 0, (1, 2, 3, 4, 5), True),
        ):
            response = r.deliver_fixture(observed(receipt, invalid, when=6), now_ms=6)
            self.assertEqual(response.status, "invalid_readback_value")
            self.assertFalse(response.consumed)
            self.assertIsNone(r.confirmed.sound_mode)

    def test_mode_before_debounce_cancels_eq_and_dap_and_rebases_on_confirmed_bands(self):
        r = self.runtime
        r.queue_eq_band(2, 5, 0)
        r.queue_dap(DapParameter.SURROUND, 10, 1)
        r.queue_sound_mode(4, 2)
        mode, = r.offer_due(2)
        receipt = r.accept_fixture(mode, lease_for(mode), now_ms=3)
        self.assertEqual(mode.dispatch.command.parameter_map(), {"modeId": 4})
        with self.assertRaisesRegex(ValueError, "wait for the sound preset"):
            r.queue_eq_band(0, 8, 4)
        self.assertEqual(r.deliver_fixture(observed(
            receipt, SoundEffectState(4, 2, 3, 4, (-4, -3, 2, 1, 0), 8), when=5), now_ms=5).status,
                         "matched")
        self.assertEqual(r.offer_due(200), ())
        r.queue_eq_band(4, 7, 201, debounce_ms=0)
        eq, = r.offer_due(201)
        self.assertEqual(eq.dispatch.command.parameter_map(), {"eqLevels": [-4, -3, 2, 1, 7]})
