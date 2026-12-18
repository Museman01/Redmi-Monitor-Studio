import unittest

from redmi_monitor.gpro_dashboard import ReadOnlyPage
from redmi_monitor.gpro_live_read import reply_view
from redmi_monitor.gpro_live_read_bridge import Reply
from redmi_monitor.gpro_read_controller import Connection, ReadControllerState
from redmi_monitor.gpro_view_state import PageView


class LiveReadPresenterTests(unittest.TestCase):
    def test_read_only_presenter_shows_exact_typed_values_without_physical_identity_claim(self):
        page = ReadOnlyPage(PageView("audio", ()), {"volume": 0, "muted": False}, ("soundEffect",))
        state = ReadControllerState(Connection.CONNECTED, "audio", page)
        desc, active, values, missing = reply_view(Reply(1, 3, "page", state))
        self.assertTrue(active)
        self.assertIn("物理显示器型号未独立确认", desc)
        self.assertEqual(values, {"volume": 0, "muted": False})
        self.assertEqual(missing, ("soundEffect",))

    def test_stale_values_and_raw_exception_text_are_not_displayed(self):
        page = ReadOnlyPage(PageView("audio", ()), {"volume": 99})
        for state, error in (
            (ReadControllerState(Connection.DISCONNECTED, "audio", page, error="SECRET"), None),
            (ReadControllerState(Connection.CONNECTED, "audio", page), "SECRET"),
        ):
            desc, _, values, _ = reply_view(Reply(2, 9, "page", state, error))
            self.assertEqual(values, {})
            self.assertNotIn("SECRET", desc)
