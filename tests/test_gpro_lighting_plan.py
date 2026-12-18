import unittest

from redmi_monitor.gpro_lighting_plan import (
    COLOR_LABELS, MODE_DISPLAY_ORDER, MODE_LABELS, TEMPERATURE_K, ConfirmedLighting,
    LightingGate, enabled_fields, illumination_for_ui, observe_confirmed_light_mode,
    plan_light, resolve_light, shortcut_mode,
)


class LightingTests(unittest.TestCase):
    def setUp(self):
        self.gate = LightingGate(monitor_control_allowed=True, colorful_led=True)
        self.confirmed = ConfirmedLighting(mode=0, illumination=4, color_temp=2, color_value=3)

    def test_exact_mode_mapping_and_default_hardware_then_osd_fixture(self):
        empty = ConfirmedLighting()
        for mode, name in enumerate(("lighting", "ambient", "solid", "cycle", "off")):
            with self.subTest(mode=mode):
                plan = plan_light(self.gate, empty, None, "mode", mode)
                self.assertEqual(plan.payload(), {"mode": name, "illumination": 9, "colorTemp": 1, "colorValue": 0})
                self.assertEqual(plan.debounce_ms, 0)
                outcome = resolve_light(empty, plan, hardware_success=True, same_session=True)
                self.assertEqual(outcome.confirmed.mode, mode)
                self.assertEqual(outcome.mirror_after_hardware, ("atmosphere_light_switcher_pm2", str(mode)))
        with self.assertRaises(ValueError):
            plan_light(self.gate, empty, None, "mode", 99)
        with self.assertRaises(ValueError):
            plan_light(self.gate, empty, None, "mode", True)

    def test_ui_catalog_and_controls_gate(self):
        self.assertEqual(MODE_DISPLAY_ORDER, (4, 0, 2, 1, 3))
        self.assertEqual(MODE_LABELS[3], "七彩梦境")
        self.assertEqual(TEMPERATURE_K, (2700, 4000, 6500))
        self.assertEqual(COLOR_LABELS, ("冰蓝", "流金", "天青", "草地", "日落"))
        for mode in (None, 1, 3, 4, 99):
            self.assertEqual(enabled_fields(self.gate, mode), {"mode"})
            self.assertIsNone(plan_light(self.gate, self.confirmed, mode, "illumination", 10))
        self.assertEqual(enabled_fields(self.gate, 0), {"mode", "illumination", "color_temp"})
        self.assertEqual(enabled_fields(self.gate, 2), {"mode", "illumination", "color_value"})
        for gate in (LightingGate(), LightingGate(True, True, True), LightingGate(True, False, False)):
            self.assertFalse(enabled_fields(gate, 0))
            self.assertIsNone(plan_light(gate, self.confirmed, 0, "mode", 2))

    def test_confirmed_zero_does_not_fall_back(self):
        vals = ConfirmedLighting(illumination=0, color_temp=0, color_value=0)
        plan = plan_light(self.gate, vals, 0, "mode", 2)
        self.assertEqual(plan.payload(), {"mode": "solid", "illumination": 0, "colorTemp": 0, "colorValue": 0})

    def test_slider_protocol_translation_and_debounce(self):
        self.assertIsNone(illumination_for_ui(None))
        self.assertEqual(illumination_for_ui(0), 1)
        self.assertEqual(illumination_for_ui(14), 15)
        for ui, raw in ((-1, 0), (1, 0), (8, 7), (15, 14), (99, 14)):
            plan = plan_light(self.gate, self.confirmed, 2, "illumination", ui)
            self.assertEqual(plan.payload(), {"mode": "solid", "illumination": raw, "colorTemp": 2, "colorValue": 3})
            self.assertEqual(plan.debounce_ms, 60)
            outcome = resolve_light(self.confirmed, plan, hardware_success=True, same_session=True)
            self.assertEqual(outcome.mirror_after_hardware, ("atmosphere_light_illumination", str(raw)))

    def test_dependencies_use_confirmed_baseline_and_omit_irrelevant_parameter(self):
        confirmed = ConfirmedLighting(illumination=5)
        pending = plan_light(self.gate, confirmed, 0, "illumination", 15)
        temp = plan_light(self.gate, confirmed, 0, "color_temp", 30)
        color = plan_light(self.gate, confirmed, 2, "color_value", 8)
        self.assertEqual(pending.illumination, 14)
        self.assertEqual(temp.payload(), {"mode": "lighting", "illumination": 5, "colorTemp": 2})
        self.assertEqual(color.payload(), {"mode": "solid", "illumination": 5, "colorValue": 4})
        self.assertEqual(resolve_light(confirmed, temp, hardware_success=True, same_session=True).mirror_after_hardware,
                         ("atmosphere_light_color_temp", "2"))
        self.assertEqual(resolve_light(confirmed, color, hardware_success=True, same_session=True).mirror_after_hardware,
                         ("atmosphere_light_color_value", "4"))

    def test_failure_or_stale_completion_does_not_mirror(self):
        plan = plan_light(self.gate, self.confirmed, 0, "mode", 4)
        for success, session, revision in ((False, True, True), (True, False, True), (True, True, False)):
            result = resolve_light(self.confirmed, plan, hardware_success=success,
                                   same_session=session, current_revision=revision)
            self.assertEqual(result.confirmed, self.confirmed)
            self.assertIsNone(result.mirror_after_hardware)

    def test_light_hotkeys_cycle_all_and_restore_confirmed(self):
        self.assertEqual(shortcut_mode("toggle", 4), 0)
        self.assertEqual(shortcut_mode("toggle", None), 0)
        self.assertEqual(shortcut_mode("toggle", 2, confirmed_mode=2), 4)
        self.assertEqual(shortcut_mode("toggle", 4, last_non_off=2, confirmed_mode=4), 2)
        self.assertEqual(shortcut_mode("toggle", 4, confirmed_mode=3), 3)
        self.assertEqual([shortcut_mode("cycle", i) for i in range(5)], [1, 2, 3, 4, 0])
        self.assertEqual(observe_confirmed_light_mode(2, None), 2)
        self.assertEqual(observe_confirmed_light_mode(2, 1), 1)
