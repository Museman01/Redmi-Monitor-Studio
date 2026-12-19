import unittest
from unittest.mock import patch

from redmi_monitor.gpro_preview_exercises import (
    agent_exercise, audio_exercise, brightness_exercise, input_exercise, light_exercise,
)


class PreviewExerciseTests(unittest.TestCase):
    def test_audible_controls_use_only_offline_fixture_and_show_old_result_discard(self):
        with patch("socket.create_connection", side_effect=AssertionError("fixture only")):
            result = audio_exercise()
        self.assertTrue(result.simulation_only)
        self.assertEqual(result.rows[-1], ("旧模拟设备的结果被忽略", "音量 18%"))

    def test_agent_acknowledgment_does_not_establish_real_version(self):
        good = agent_exercise()
        bad = agent_exercise(wrong_version=True)
        self.assertTrue(good.simulation_only)
        self.assertEqual(good.rows[1], ("模拟安装报告", "版本 12，尚未确认"))
        self.assertEqual(good.rows[-1], ("模拟升级结果", "已确认"))
        self.assertEqual(bad.rows[-2], ("恢复模拟 ADB 初始状态", "已确认"))
        self.assertEqual(bad.rows[-1], ("模拟升级结果", "未通过版本验证"))

    def test_input_and_brightness_projections_show_mixed_outcomes(self):
        accepted = input_exercise("hdmi-safe")
        no_readback = input_exercise("ack-only")
        hdr = brightness_exercise()
        self.assertTrue(accepted.simulation_only and no_readback.simulation_only and hdr.simulation_only)
        self.assertEqual(accepted.rows[1:3], (("模拟输入源回读", "已确认"), ("模拟寄存器回读", "已确认")))
        self.assertNotEqual(accepted.rows[-1], no_readback.rows[-1])
        self.assertTrue(any("unverified" in result for _, result in hdr.rows))

    def test_lighting_ack_only_has_no_verified_result(self):
        result = light_exercise("ack-only")
        self.assertTrue(result.simulation_only)
        self.assertTrue(all(value == "acknowledged_only" for _, value in result.rows))
        self.assertTrue(any(value == "verified_offline" for _, value in light_exercise("mode-switch").rows))

    def test_lighting_exact_approval_requires_new_independent_read(self):
        outcomes = dict(light_exercise("exact-approved").rows)
        self.assertEqual(outcomes["模拟指令确认"], "acknowledged_only")
        self.assertEqual(outcomes["设置回显不算验证"], "awaiting_newer_independent_readback")
        self.assertEqual(outcomes["独立模拟回读"], "verified_offline")
