import unittest

from redmi_monitor.gpro_usb_c_plan import (
    PowerOptions, TransferOptions, UsbCGates, UsbCStatus, after_write,
    decode_readback, plan_read, plan_write,
)


class UsbCPlanTests(unittest.TestCase):
    def test_exact_ui_options_and_wire_payload(self):
        gates = UsbCGates(connected=True, usb_c_control=True)
        self.assertEqual(TransferOptions, ((3, "视频画质优先"), (4, "外设数据优先")))
        self.assertEqual(PowerOptions, ((5, "90W"), (6, "65W"), (7, "仅数据传输")))
        for field, param, options in (("transfer", "usbCType", TransferOptions),
                                       ("power", "usbPowerSupply", PowerOptions)):
            for value, _ in options:
                plan = plan_write(gates, field, value)
                self.assertEqual((plan.command, plan.timeout_seconds), ("usbCSet", 15))
                self.assertEqual(plan.params(), {param: value})
        for bad in (True, "4", 5.0, 0, 5):
            with self.assertRaises(ValueError):
                plan_write(gates, "transfer", bad)
        with self.assertRaises(ValueError):
            plan_write(gates, "power", 4)

    def test_capabilities_are_independent_and_writes_follow_gate(self):
        read_only = UsbCGates(connected=True, system_settings=True)
        self.assertFalse(read_only.show_card)
        read = plan_read(read_only)
        self.assertEqual((read.command, read.namespace, read.keys),
                         ("setting.getBatch", "system", ("current_usb_c_type", "current_usb_power_supply")))
        self.assertIsNone(plan_write(read_only, "transfer", 4))
        self.assertIsNone(plan_write(UsbCGates(usb_c_control=True), "transfer", 4))
        self.assertIsNone(plan_write(UsbCGates(True, True, True, True), "transfer", 4))
        writable = UsbCGates(connected=True, usb_c_control=True)
        self.assertTrue(writable.show_card)
        self.assertIsNone(plan_read(writable))

    def test_status_decoding_preserves_unknown_and_invalid_values(self):
        result = decode_readback({"current_usb_c_type": " 4 ", "current_usb_power_supply": "6"})
        self.assertEqual(result, UsbCStatus(4, 6))
        self.assertEqual(result.label("transfer"), "外设数据优先")
        self.assertEqual(result.label("power"), "65W")
        result = decode_readback({"current_usb_c_type": "98", "current_usb_power_supply": "N/A"},
                                 previous=result)
        self.assertEqual(result, UsbCStatus(98, 6))
        self.assertIsNone(result.label("transfer"))
        self.assertEqual(decode_readback({"current_usb_c_type": "9223372036854775808",
                                         "current_usb_power_supply": "1_0"}, previous=result), result)

    def test_readback_freshness_and_success_refresh(self):
        before = UsbCStatus(3, 5)
        self.assertEqual(decode_readback({"current_usb_c_type": "4", "current_usb_power_supply": "6"},
                                         previous=before, current_transfer=False), UsbCStatus(3, 6))
        self.assertEqual(after_write(success=True, same_session=True), "refreshSource")
        self.assertEqual(after_write(success=False, same_session=True), "rollback")
        self.assertEqual(after_write(success=True, same_session=False), "ignored")
        self.assertEqual(after_write(success=False, same_session=True, current_revision=False), "ignored")
