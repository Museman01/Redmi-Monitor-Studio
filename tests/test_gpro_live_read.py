import unittest

from redmi_monitor.gpro_dashboard import ReadOnlyPage
from redmi_monitor.gpro_live_read import display_observation, reply_view
from redmi_monitor.gpro_live_read_bridge import Reply
from redmi_monitor.gpro_read_controller import Connection, ReadControllerState
from redmi_monitor.gpro_view_state import PageView


class LiveReadPresenterTests(unittest.TestCase):
    def test_read_only_presenter_shows_exact_typed_values_without_physical_identity_claim(self):
        page = ReadOnlyPage(PageView("audio", ()), {"volume": 0, "muted": False}, ("sound_effect",))
        state = ReadControllerState(Connection.CONNECTED, "audio", page)
        desc, active, values, missing = reply_view(Reply(1, 3, "page", state))
        self.assertTrue(active)
        self.assertIn("物理显示器型号未独立确认", desc)
        self.assertEqual(values, {"volume": 0, "muted": False})
        self.assertEqual(missing, ("音效设置",))
        self.assertIn("本次仅取得部分读数", desc)

    def test_stale_values_and_raw_exception_text_are_not_displayed(self):
        page = ReadOnlyPage(PageView("audio", ()), {"volume": 99})
        for state, error in (
            (ReadControllerState(Connection.DISCONNECTED, "audio", page, error="SECRET"), None),
            (ReadControllerState(Connection.CONNECTED, "audio", page), "SECRET"),
        ):
            desc, _, values, _ = reply_view(Reply(2, 9, "page", state, error))
            self.assertEqual(values, {})
            self.assertNotIn("SECRET", desc)


    def test_connect_or_pending_read_never_displays_cached_observation(self):
        page = ReadOnlyPage(PageView("audio", ()), {"volume": 99})
        for action, refreshing in (("connect", False), ("page", True)):
            state = ReadControllerState(Connection.CONNECTED, "audio", page, refreshing=refreshing)
            self.assertEqual(reply_view(Reply(1, 1, action, state))[1:], (True, {}, ()))

    def test_selected_page_must_match_completed_projection(self):
        page = ReadOnlyPage(PageView("picture", ()), {"brightness": 99}, ("video_signal",))
        state = ReadControllerState(Connection.CONNECTED, "audio", page)
        status, active, values, labels = reply_view(Reply(2, 3, "page", state))
        self.assertTrue(active)
        self.assertIn("不属于当前页面", status)
        self.assertEqual((values, labels), ({}, ()))

    def test_empty_read_and_partial_warning_are_safe_and_explicit(self):
        page = ReadOnlyPage(PageView("picture", ()), {},
                            ("input_source_changed", "PRIVATE_DETAIL", "PRIVATE_OTHER"))
        state = ReadControllerState(Connection.CONNECTED, "picture", page)
        status, active, values, labels = reply_view(Reply(1, 1, "page", state))
        self.assertTrue(active)
        self.assertIn("本次没有取得有效读数", status)
        self.assertEqual(values, {})
        self.assertEqual(labels, ("读取期间输入源已变化", "部分读数不可用"))


    def test_signal_and_requested_320_mode_remain_distinct(self):
        self.assertEqual(display_observation("signal_is_hdr", False), ("输入信号（Agent 回读）", "SDR"))
        self.assertEqual(display_observation("signal_is_hdr", True), ("输入信号（Agent 回读）", "HDR"))
        self.assertIn("非实测刷新率", display_observation("mode320hz", True)[0])
        self.assertEqual(display_observation("input_source", 23), ("当前输入源", "HDMI 1"))
        self.assertEqual(display_observation("input_source", 99), ("当前输入源", "未知输入源（99）"))


class LiveReadIntegratedFixtureTests(unittest.TestCase):
    def test_real_agent_stack_on_injected_fixture_without_socket(self):
        import time
        from unittest.mock import patch
        from redmi_monitor.gpro_live_read_fixture import (
            _FIXTURE_ADDRESS, _FIXTURE_CREDENTIALS, _FIXTURE_PORT, fixture_bridge,
        )

        def wait(bridge):
            deadline = time.monotonic() + 2
            while time.monotonic() < deadline:
                if replies := bridge.poll():
                    return replies[-1]
                time.sleep(.005)
            self.fail("fixture bridge did not respond")

        with patch("asyncio.open_connection", side_effect=AssertionError("no live transport")):
            bridge = fixture_bridge()
            try:
                bridge.connect(_FIXTURE_ADDRESS, _FIXTURE_PORT, _FIXTURE_CREDENTIALS)
                self.assertTrue(reply_view(wait(bridge))[1])
                for selected, field, expected in (
                    ("overview", "is_desktop_source", True), ("picture", "brightness", 46),
                    ("audio", "volume", 42), ("game", "is_desktop_source", True),
                    ("light", "light_mode", 2),
                ):
                    bridge.request(selected)
                    reply = wait(bridge)
                    self.assertEqual(reply.state.selected, selected)
                    displayed = reply_view(reply)[2]
                    self.assertEqual(displayed[field], expected)
                    if selected in ("overview", "game"):
                        self.assertNotIn("input_source", displayed)
                        self.assertEqual(display_observation(field, displayed[field])[1], "桌面")
                    if selected == "game":
                        self.assertNotIn("mode320hz", displayed)
                        self.assertNotIn("freesync", displayed)
                    if "signal_is_hdr" in displayed:
                        self.assertEqual(display_observation("signal_is_hdr", displayed["signal_is_hdr"])[1], "SDR")
                bridge.disconnect()
                self.assertEqual(reply_view(wait(bridge))[1:3], (False, {}))
            finally:
                bridge.close()
                self.assertTrue(bridge.wait_closed(2))
