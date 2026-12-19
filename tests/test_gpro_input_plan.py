"""Upstream MonitorInputPlanTests vectors and offline project gating."""
import unittest

from redmi_monitor.gpro_codec import InputSource
from redmi_monitor.gpro_input_plan import (
    InputPolicy, RawVrr, RegisterIntent, SignalDomainCheck, VrrState,
    compare_signal_domain, decode_vrr, parse_source, plan_source_switch,
    plan_vrr, register_target_satisfied, target_tuple,
)


QUALIFIED = InputPolicy("XMI3009", True, False, True, True, True)
HDMI_EDID = "g_fusion_picture__hdmi_edid_version"
HDMI_SYNC = "g_video__freesync_switch"
DP_EDID = "g_fusion_picture__dp_edid_version"
DP_SYNC = "g_video__dp_adaptive_sync"


class InputPlanTests(unittest.TestCase):
    def test_port_parsing_keeps_unknown_unknown(self):
        for raw in (None, "", "  ", "25", "0", "abc", True, 29.0, "２９", "2_9", "++29"):
            self.assertIsNone(parse_source(raw))
            self.assertEqual(decode_vrr(raw, RawVrr(5, 3)), VrrState(None, None))
            self.assertIsNone(target_tuple(raw, True, True))
        self.assertIs(parse_source(" +00029 "), InputSource.DP)
        self.assertIs(parse_source(30), InputSource.USB_C)

    def test_raw_tables_cover_all_four_combinations_on_both_families(self):
        flags = [(False, False), (False, True), (True, False), (True, True)]
        for source, expected in (
            (23, [(1, 0), (3, 1), (5, 0), (5, 3)]),
            (24, [(1, 0), (3, 1), (5, 0), (5, 3)]),
            (29, [(2, 0), (2, 1), (3, 0), (3, 1)]),
            (30, [(2, 0), (2, 1), (3, 0), (3, 1)]),
        ):
            self.assertEqual([target_tuple(source, *f) for f in flags],
                             [RawVrr(*pair) for pair in expected])

    def test_legacy_hdmi_registers_decode_but_never_satisfy_target(self):
        self.assertEqual(decode_vrr(23, RawVrr(6, 2)), VrrState(True, False))
        self.assertFalse(register_target_satisfied(23, RawVrr(6, 2), mode320=True, freesync=False))
        self.assertEqual(decode_vrr(30, RawVrr(6, 3)), VrrState(None, None))
        self.assertEqual(decode_vrr(29, RawVrr(True, True)), VrrState(None, None))
        for fs in (1, 3):
            self.assertTrue(register_target_satisfied(23, RawVrr(5, fs), mode320=True, freesync=True))
            self.assertFalse(register_target_satisfied(23, RawVrr(6, fs), mode320=True, freesync=True))

    def test_hdmi_stages_freesync_then_rechecks_before_edid(self):
        intent = plan_vrr(QUALIFIED, 23, RawVrr(5, 3), mode320=True, freesync=False)
        self.assertEqual(intent.first, (RegisterIntent(HDMI_SYNC, 0),))
        self.assertEqual(intent.recheck_edid_key, HDMI_EDID)
        self.assertEqual(intent.after_edid_read(1), (RegisterIntent(HDMI_EDID, 5),))
        self.assertEqual(intent.after_edid_read(5), ())
        self.assertEqual(intent.after_edid_read(None), ())
        legacy = plan_vrr(QUALIFIED, 23, RawVrr(6, 2), mode320=True, freesync=False)
        self.assertEqual(legacy.after_edid_read(None), (RegisterIntent(HDMI_EDID, 5),))

    def test_dp_edid_precedes_sync_and_skips_unchanged(self):
        plan = plan_vrr(QUALIFIED, 30, RawVrr(2, 0), mode320=True, freesync=True)
        self.assertEqual(plan.first, (RegisterIntent(DP_EDID, 3), RegisterIntent(DP_SYNC, 1)))
        self.assertIsNone(plan.recheck_edid_key)
        plan = plan_vrr(QUALIFIED, 29, RawVrr(3, 0), freesync=True)
        self.assertEqual(plan.first, (RegisterIntent(DP_SYNC, 1),))
        self.assertFalse(plan.confirms_registers(30, RawVrr(3, 1)))
        self.assertTrue(plan.confirms_registers(29, RawVrr(3, 1)))

    def test_noop_and_unknown_preserved_toggle(self):
        untouched = plan_vrr(QUALIFIED, 24, RawVrr(5, 1), mode320=True, freesync=True)
        self.assertEqual(untouched.first, ())
        with self.assertRaises(ValueError):
            plan_vrr(QUALIFIED, 24, RawVrr(1, None), mode320=True)
        with self.assertRaises(ValueError):
            plan_vrr(QUALIFIED, 25, RawVrr(1, 0), mode320=True, freesync=True)

    def test_source_switch_requires_capability_and_external_readback(self):
        plan = plan_source_switch(QUALIFIED, 30)
        self.assertEqual((plan.command, plan.timeout_seconds, plan.readback_delay_ms),
                         ("source.switch", 4.0, 800))
        self.assertEqual(plan.parameter_map(), {"input": 30})
        self.assertFalse(plan.confirms_source(30, desktop=True))
        self.assertFalse(plan.confirms_source(30, desktop=None))
        self.assertTrue(plan.confirms_source(30, desktop=False))
        with self.assertRaises(ValueError):
            plan_source_switch(InputPolicy("XMI3009", True, False), 30)

    def test_unqualified_and_read_only_guards_never_block_decoding(self):
        policies = (
            InputPolicy(None, True, False, True, True, True),
            InputPolicy("XMI27B3", True, False, True, True, True),
            InputPolicy("XMI3009", False, False, True, True, True),
            InputPolicy("XMI3009", True, True, True, True, True),
        )
        for policy in policies:
            with self.assertRaises(ValueError):
                plan_source_switch(policy, 23)
            with self.assertRaises(ValueError):
                plan_vrr(policy, 23, RawVrr(1, 0), mode320=True)
            self.assertEqual(decode_vrr(23, RawVrr(1, 0)), VrrState(False, False))

    def test_register_success_does_not_imply_actual_hdr_preserved(self):
        self.assertTrue(register_target_satisfied(23, RawVrr(5, 3), mode320=True, freesync=True))
        for source, after, expected in (
            (23, None, SignalDomainCheck.UNCONFIRMED),
            (24, True, SignalDomainCheck.UNCONFIRMED),
            (23, False, SignalDomainCheck.CHANGED),
            (23, True, SignalDomainCheck.PRESERVED),
        ):
            self.assertIs(compare_signal_domain(source=23, observed_source=source,
                                               before_hdr=True, after_hdr=after), expected)
