from dataclasses import replace
from unittest import TestCase

from redmi_monitor.gpro_usb_c_plan import UsbCGates, UsbCStatus
from redmi_monitor.gpro_usb_c_sim import replay_usb_c_write


class UsbCReplayTests(TestCase):
    def setUp(self):
        self.gate = UsbCGates(connected=True, usb_c_control=True, system_settings=True)
        self.base = UsbCStatus(3, 5)

    def test_transfer_then_power_use_disjoint_intents_and_batch_readback(self):
        transfer = replay_usb_c_write(self.gate, self.base, "transfer", 4, ack=True,
                                      system_readback={"current_usb_c_type": "4",
                                                       "current_usb_power_supply": "5"})
        self.assertEqual(transfer.outcome, "confirmed")
        self.assertEqual(transfer.status, UsbCStatus(4, 5))
        self.assertEqual(transfer.events[0].fields, (("usbCType", 4),))
        self.assertEqual(transfer.events[-1].fields, (("ns", "system"), ("key", "current_usb_c_type"),
                                                     ("key", "current_usb_power_supply")))
        for power_code in (5, 6, 7):
            power = replay_usb_c_write(self.gate, transfer.status, "power", power_code, ack=True,
                                       system_readback={"current_usb_power_supply": str(power_code)})
            self.assertEqual(power.status, UsbCStatus(4, power_code))
            self.assertEqual(power.outcome, "confirmed")
            self.assertEqual(power.events[0].fields, (("usbPowerSupply", power_code),))

    def test_ack_alone_or_partial_readback_does_not_confirm_target(self):
        no_response = replay_usb_c_write(self.gate, self.base, "transfer", 4, ack=True)
        self.assertEqual(no_response.status, self.base)
        self.assertEqual(no_response.outcome, "readback_unavailable")
        other = replay_usb_c_write(self.gate, self.base, "transfer", 4, ack=True,
                                  system_readback={"current_usb_power_supply": "6"})
        self.assertEqual(other.status, UsbCStatus(3, 6))
        self.assertEqual(other.outcome, "readback_unavailable")
        mismatch = replay_usb_c_write(self.gate, self.base, "transfer", 4, ack=True,
                                     system_readback={"current_usb_c_type": "99"})
        self.assertEqual(mismatch.outcome, "mismatch")
        self.assertIsNone(mismatch.status.label("transfer"))

    def test_source_failure_and_picture_independent_system_batch(self):
        values = {"current_usb_c_type": "4"}
        source = replay_usb_c_write(self.gate, self.base, "transfer", 4, ack=True,
                                    refresh_available=False, system_readback=values)
        self.assertEqual(source.outcome, "readback_unavailable")
        self.assertEqual(source.status, self.base)
        self.assertNotIn("setting.getBatch", [event.kind for event in source.events])
        picture = replay_usb_c_write(self.gate, self.base, "transfer", 4, ack=True,
                                     scope="picture", refresh_available=False, system_readback=values)
        self.assertEqual(picture.outcome, "confirmed")
        self.assertEqual(picture.status.transfer, 4)
        self.assertNotIn("readGlobalSource", [event.kind for event in picture.events])

    def test_independent_capabilities_and_freshness(self):
        for no_write in (replace(self.gate, usb_c_control=False), replace(self.gate, connected=False),
                         replace(self.gate, preset_busy=True)):
            blocked = replay_usb_c_write(no_write, self.base, "transfer", 4, ack=True)
            self.assertEqual((blocked.outcome, blocked.events), ("blocked", ()))
        no_read = replay_usb_c_write(replace(self.gate, system_settings=False), self.base,
                                     "transfer", 4, ack=True, system_readback={"current_usb_c_type": "4"})
        self.assertEqual(no_read.outcome, "readback_unavailable")
        self.assertEqual(no_read.events[0].kind, "usbCSet")
        self.assertEqual(replay_usb_c_write(self.gate, self.base, "transfer", 8, ack=True).outcome,
                         "unsupported")
        self.assertEqual(replay_usb_c_write(self.gate, self.base, "transfer", 4, ack=False).outcome,
                         "rejected")
        self.assertEqual(replay_usb_c_write(self.gate, self.base, "transfer", 4, ack=True,
                                           same_session=False).outcome, "stale")
