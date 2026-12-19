"""No-hardware acceptance for the portable ordinary-control candidate."""
import asyncio
from dataclasses import replace
import unittest

from redmi_monitor.gpro_codec import InputSource
from redmi_monitor.gpro_ordinary_control import (
    AckStatus, Acknowledge, Backlight, ControlError, ControlMode, Mute, Opcode,
    OrdinaryControlService, SessionContext, StateRead, Status, TransportKind, Volume,
)
from redmi_monitor.gpro_write_context import WriteTarget, authorize
from redmi_monitor.gprocopilot import DeviceState


TARGET = WriteTarget("a" * 32, "XMI3009", "1.0.1.33", 1, InputSource.DP,
                     False, True, True, True)


def approved(offer, now):
    return authorize(offer.selection, explicit_confirmation=True, now=now, deadline=now + 1,
                     require_signal=offer.require_signal)


class RecordingFixture:
    kind = TransportKind.FIXTURE

    def __init__(self):
        self.clock = 0.0
        self.context = SessionContext(TARGET, "fixture-instance", 3, frozenset(Opcode))
        self.state = DeviceState(volume=23, muted=True, backlight=42)
        self.sequence = 0
        self.revision = 0
        self.calls = []
        self.read_exception = False
        self.stale_read_after_ack = False
        self.malformed_after_ack = False
        self.ack_without_state = False
        self.ack_status = AckStatus.ACCEPTED
        self.malformed_ack = False
        self.override = None
        self.gate = asyncio.Event()
        self.gate.set()
        self.dispatch_arrived = asyncio.Event()
        self.did_accept = False

    def _now(self):
        self.clock += .05
        return self.clock

    def set_state(self, new):
        self.state = new
        self.revision += 1

    async def read_state(self):
        self.calls.append("read_state")
        if self.read_exception and self.did_accept:
            raise OSError("fixture should not expose backend logs")
        now = self._now()
        if not (self.stale_read_after_ack and self.did_accept):
            self.sequence += 1
        state = self.state
        if self.malformed_after_ack and self.did_accept:
            state = replace(state, volume=999)
        return StateRead(self.context, self.sequence, self.revision, now, state)

    async def compare_and_send(self, expected, command, fence):
        self.calls.append("compare_and_send")
        self.dispatch_arrived.set()
        await self.gate.wait()
        now = self._now()
        if (not fence.active or expected.context != self.context
                or expected.state_revision != self.revision):
            return Acknowledge(expected.context, AckStatus.PRECONDITION, self.sequence, now)
        if self.ack_status is not AckStatus.ACCEPTED:
            return Acknowledge(self.context, self.ack_status, self.sequence, now)
        self.calls.append((command.opcode, command.parameters(), command.timeout_seconds))
        self.did_accept = True
        p = command.parameters()
        if not self.ack_without_state:
            if self.override is not None:
                state = self.override
            elif command.opcode is Opcode.VOLUME:
                state = replace(self.state, volume=p["value"],
                                muted=False if p["unmute"] else self.state.muted)
            elif command.opcode is Opcode.MUTE:
                state = replace(self.state, muted=p["muted"])
            else:
                state = replace(self.state, backlight=p["value"])
            self.set_state(state)
        barrier = 0 if self.malformed_ack else self.sequence
        return Acknowledge(self.context, AckStatus.ACCEPTED, barrier, now)


class OrdinaryControlTests(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        self.fake = RecordingFixture()
        self.service = OrdinaryControlService(self.fake, clock=lambda: self.fake.clock,
                                              mode=ControlMode.FIXTURE_ONLY)

    async def test_disabled_default_and_hardware_label_never_invoke_adapter(self):
        service = OrdinaryControlService(self.fake, clock=lambda: self.fake.clock)
        with self.assertRaisesRegex(ControlError, "live_or_disabled"):
            await service.prepare(Volume(44), expected_target=TARGET)
        self.fake.kind = TransportKind.HARDWARE
        with self.assertRaisesRegex(ControlError, "live_or_disabled"):
            await self.service.prepare(Volume(44), expected_target=TARGET)
        self.assertEqual(self.fake.calls, [])

    async def test_full_volume_mute_backlight_service_and_wire_shapes(self):
        vectors = (
            (Volume(27), Opcode.VOLUME, {"value": 27, "unmute": True}),
            (Mute(True), Opcode.MUTE, {"muted": True}),
            (Backlight(48), Opcode.BACKLIGHT, {"value": 48}),
        )
        for request, enum, values in vectors:
            with self.subTest(request=request):
                before = len(self.fake.calls)
                offer = await self.service.prepare(request, expected_target=TARGET)
                result = await self.service.execute(offer, approved(offer, self.fake.clock))
                self.assertIs(result.status, Status.CONFIRMED)
                self.assertTrue(result.accepted)
                self.assertTrue(result.fixture_only)
                self.assertEqual(self.fake.calls[before:], [
                    "read_state", "read_state", "compare_and_send", (enum, values, 10.0), "read_state",
                ])
        self.assertEqual(self.fake.state, DeviceState(volume=27, muted=True, backlight=48))

    async def test_ineligible_identity_firmware_caps_and_native_session_fail_closed(self):
        for target in (
            replace(TARGET, identity_verified=False), replace(TARGET, edid="XMI27B3"),
            replace(TARGET, firmware="1.0.1.34"), replace(TARGET, reported_profile_verified=False),
        ):
            with self.assertRaises(ControlError):
                await self.service.prepare(Volume(27), expected_target=target)
        self.assertEqual(self.fake.calls, [])
        original = self.fake.context
        for context in (
            replace(original, target=replace(TARGET, device_id="b" * 32)),
            replace(original, protocol_version=2), replace(original, instance_id=""),
            replace(original, operations=frozenset({Opcode.MUTE})),
            replace(original, preset_exclusive=True),
        ):
            self.fake.context = context
            with self.assertRaises(ControlError):
                await self.service.prepare(Volume(27), expected_target=TARGET)
        self.assertNotIn("compare_and_send", self.fake.calls)

    async def test_scope_changes_and_value_domain_guards(self):
        for intent in (Volume(True), Volume(101), Mute(1), Backlight(0), "jni.set"):
            with self.assertRaises(ControlError):
                await self.service.prepare(intent, expected_target=TARGET)
        with self.assertRaisesRegex(ControlError, "already_at_target"):
            await self.service.prepare(Backlight(42), expected_target=TARGET)
        unconfirmed_hdr = replace(TARGET, signal_hdr=None)
        self.fake.context = replace(self.fake.context, target=unconfirmed_hdr)
        with self.assertRaisesRegex(ControlError, "unknown_signal"):
            await self.service.prepare(Backlight(45), expected_target=unconfirmed_hdr)
        self.assertNotIn("compare_and_send", self.fake.calls)

    async def test_exact_nontransferable_consent_and_duplicate_offer(self):
        forward = await self.service.prepare(Volume(27), expected_target=TARGET)
        consent = approved(forward, self.fake.clock)
        other = await self.service.prepare(Backlight(48), expected_target=TARGET)
        self.assertIs((await self.service.execute(forward, consent)).status, Status.STALE)
        self.assertIs((await self.service.execute(other, consent)).status, Status.BLOCKED)
        wrong_signal_policy = replace(approved(other, self.fake.clock), require_signal=False)
        self.assertIs((await self.service.execute(other, wrong_signal_policy)).status, Status.BLOCKED)
        valid = approved(other, self.fake.clock)
        self.assertIs((await self.service.execute(other, valid)).status, Status.CONFIRMED)
        self.assertIs((await self.service.execute(other, valid)).status, Status.STALE)
        self.assertEqual(self.fake.calls.count("compare_and_send"), 1)

    async def test_preflight_prevents_observed_override_away_and_back(self):
        offer = await self.service.prepare(Volume(27), expected_target=TARGET)
        self.fake.set_state(replace(self.fake.state, volume=35))
        self.fake.set_state(replace(self.fake.state, volume=23))
        outcome = await self.service.execute(offer, approved(offer, self.fake.clock))
        self.assertIs(outcome.status, Status.STALE)
        self.assertEqual(outcome.reason, "preflight_changed")
        self.assertNotIn("compare_and_send", self.fake.calls)

    async def test_generation_cancellation_during_transport_never_commits_fixture(self):
        self.fake.gate.clear()
        offer = await self.service.prepare(Volume(27), expected_target=TARGET)
        task = asyncio.create_task(self.service.execute(offer, approved(offer, self.fake.clock)))
        await self.fake.dispatch_arrived.wait()
        self.service.invalidate()
        self.fake.gate.set()
        outcome = await task
        self.assertIs(outcome.status, Status.STALE)
        self.assertFalse(outcome.accepted)
        self.assertEqual(self.fake.state.volume, 23)

    async def test_commit_fence_rechecks_deadline_and_transport_context_atomically(self):
        for expired in (True, False):
            self.setUp()
            self.fake.gate.clear()
            offer = await self.service.prepare(Backlight(48), expected_target=TARGET)
            task = asyncio.create_task(self.service.execute(offer, approved(offer, self.fake.clock)))
            await self.fake.dispatch_arrived.wait()
            if expired:
                self.fake.clock += 5
            else:
                self.fake.context = replace(self.fake.context, instance_id="new-instance")
            self.fake.gate.set()
            outcome = await task
            self.assertIs(outcome.status, Status.STALE)
            self.assertEqual(self.fake.state.backlight, 42)

    async def test_ack_only_stale_malformed_and_failed_independent_reads(self):
        for toggle in ("ack_without_state", "stale_read_after_ack", "malformed_after_ack",
                       "read_exception"):
            self.setUp()
            setattr(self.fake, toggle, True)
            offer = await self.service.prepare(Volume(27), expected_target=TARGET)
            outcome = await self.service.execute(offer, approved(offer, self.fake.clock))
            self.assertIs(outcome.status, Status.UNVERIFIED)
            self.assertTrue(outcome.accepted)
            self.assertIsNone(outcome.observation)

    async def test_valid_mismatch_reports_only_independent_observation_and_no_retry(self):
        self.fake.override = replace(self.fake.state, volume=26, muted=True)
        offer = await self.service.prepare(Volume(27), expected_target=TARGET)
        outcome = await self.service.execute(offer, approved(offer, self.fake.clock))
        self.assertIs(outcome.status, Status.MISMATCH)
        self.assertEqual((outcome.observation.state.volume, outcome.observation.state.muted), (26, True))
        self.assertEqual(self.fake.calls.count("compare_and_send"), 1)

    async def test_malformed_ack_is_indeterminate_and_rejection_does_not_read_back(self):
        self.fake.malformed_ack = True
        offer = await self.service.prepare(Volume(27), expected_target=TARGET)
        self.assertIs((await self.service.execute(offer, approved(offer, self.fake.clock))).status,
                      Status.INDETERMINATE)
        self.assertEqual(self.fake.calls.count("read_state"), 2)
        self.setUp()
        self.fake.ack_status = AckStatus.REJECTED
        offer = await self.service.prepare(Backlight(48), expected_target=TARGET)
        outcome = await self.service.execute(offer, approved(offer, self.fake.clock))
        self.assertIs(outcome.status, Status.REJECTED)
        self.assertEqual(self.fake.calls.count("read_state"), 2)

    async def test_equal_but_forged_offer_does_not_execute_or_consume_consent(self):
        offer = await self.service.prepare(Backlight(1), expected_target=TARGET)
        consent = approved(offer, self.fake.clock)
        for altered in (
            replace(offer, command=replace(offer.command, fields=(("value", True),))),
            replace(offer, command=replace(offer.command, opcode="backlight.set")),
            replace(offer),
        ):
            self.assertEqual(altered, offer)
            self.assertIs((await self.service.execute(altered, consent)).status, Status.STALE)
        self.assertNotIn("compare_and_send", self.fake.calls)
        self.assertIs((await self.service.execute(offer, consent)).status, Status.CONFIRMED)
        params = next(call[1] for call in self.fake.calls if isinstance(call, tuple))
        self.assertIs(type(params["value"]), int)

    async def test_even_if_returned_handle_is_mutated_only_canonical_command_runs(self):
        offer = await self.service.prepare(Backlight(1), expected_target=TARGET)
        approval = approved(offer, self.fake.clock)
        object.__setattr__(offer.command, "fields", (("value", True),))
        self.assertIs((await self.service.execute(offer, approval)).status, Status.CONFIRMED)
        self.assertIs(type(self.fake.state.backlight), int)

    async def test_equivalent_malformed_context_never_passes_preflight(self):
        offer = await self.service.prepare(Backlight(48), expected_target=TARGET)
        consent = approved(offer, self.fake.clock)
        self.fake.context = replace(self.fake.context, preset_exclusive=0)
        self.assertEqual(offer.initial.context, self.fake.context)
        self.assertIs((await self.service.execute(offer, consent)).status, Status.STALE)
        self.assertNotIn("compare_and_send", self.fake.calls)

    async def test_equivalent_malformed_ack_does_not_confirm(self):
        offer = await self.service.prepare(Backlight(48), expected_target=TARGET)
        consent = approved(offer, self.fake.clock)
        normal = self.fake.compare_and_send

        async def malformed(expected, command, fence):
            ack = await normal(expected, command, fence)
            context = replace(ack.context, operations=frozenset(o.value for o in ack.context.operations))
            self.assertEqual(context, ack.context)
            return replace(ack, context=context)

        self.fake.compare_and_send = malformed
        result = await self.service.execute(offer, consent)
        self.assertIs(result.status, Status.INDETERMINATE)
        self.assertIsNone(result.observation)

    async def test_equivalent_malformed_readback_context_is_unverified(self):
        offer = await self.service.prepare(Backlight(48), expected_target=TARGET)
        consent = approved(offer, self.fake.clock)
        normal = self.fake.read_state

        async def malformed_readback():
            observed = await normal()
            if self.fake.did_accept:
                target = replace(observed.context.target, signal_hdr=0)
                context = replace(observed.context, target=target)
                self.assertEqual(context, observed.context)
                return replace(observed, context=context)
            return observed

        self.fake.read_state = malformed_readback
        result = await self.service.execute(offer, consent)
        self.assertIs(result.status, Status.UNVERIFIED)
        self.assertIsNone(result.observation)
