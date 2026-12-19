from dataclasses import replace
from unittest import TestCase
from uuid import UUID

from redmi_monitor.gpro_shortcut_policy import (
    ACTION_CHOICES, PREFERENCE_KEY, ShortcutBinding, add_binding, chord, conflicts,
    decode_bindings, encode_bindings, record_binding, registration_candidates,
    remove_binding, route_action, update_binding,
)


class ShortcutPolicyTests(TestCase):
    def setUp(self):
        self.one = ShortcutBinding(UUID(int=1))
        self.two = ShortcutBinding(UUID(int=2), "ambientLightCycle")

    def test_preferences_and_exact_four_actions(self):
        self.assertEqual(PREFERENCE_KEY, "gpro.input.shortcuts")
        self.assertEqual(tuple(name for name, _ in ACTION_CHOICES),
                         ("localDimmingToggle", "localDimmingCycle", "ambientLightToggle", "ambientLightCycle"))
        self.assertEqual(self.one.key, "无")
        self.assertFalse(self.one.enabled)

    def test_catalog_aliases_and_physical_conflicts(self):
        for key in ("F1", "F12", "F01", "F+1"):
            self.assertTrue(replace(self.one, key=key).enabled)
        for key in ("F0", "F13", "f1", "PageUp", "A", "+"):
            self.assertFalse(replace(self.one, key=key).enabled)
        a = replace(self.one, modifier="Cmd + Option", key="a")
        b = replace(self.two, modifier="Win + Alt", key="A")
        self.assertTrue(conflicts(a, b))
        self.assertFalse(conflicts(a, replace(b, modifier="Ctrl")))
        self.assertFalse(conflicts(self.one, self.two))
        self.assertEqual(chord(replace(self.one, modifier="Shift", key="→")),
                         ("→", frozenset({"shift"})))

    def test_crud_filters_registration_and_defends_conflicts(self):
        values = add_binding(add_binding((), self.one), self.two)
        with self.assertRaisesRegex(ValueError, "已存在"):
            add_binding(values, self.one)
        with self.assertRaisesRegex(ValueError, "普通按键"):
            record_binding(values, self.one.id, "无", "X")
        recorded = record_binding(values, self.one.id, "Option", "PageUp")
        with self.assertRaisesRegex(ValueError, "占用"):
            record_binding(recorded, self.two.id, "Alt", "PageUp")
        self.assertEqual(registration_candidates(recorded), (recorded[0],))
        self.assertEqual(update_binding(recorded, replace(recorded[0], action="localDimmingCycle"))[0].key, "PageUp")
        self.assertEqual(record_binding(values, UUID(int=999), "nonsense", "X"), values)
        self.assertEqual(remove_binding(recorded, self.one.id), (self.two,))

    def test_codables_and_corruption(self):
        entries = (replace(self.one, key="F1"), replace(self.two, modifier="Win", key="→"))
        self.assertEqual(decode_bindings(encode_bindings(entries)), entries)
        self.assertEqual(decode_bindings(encode_bindings(entries).replace("ambientLightCycle", "invalid")), ())
        self.assertEqual(decode_bindings('{"id":"wrong"}'), ())
        self.assertEqual(decode_bindings(encode_bindings((replace(self.one, key="F13"),)))[0].enabled,
                         False)

    def test_routing_dimming_and_ambient_confirmed_memory(self):
        self.assertIsNone(route_action("localDimmingToggle", can_control=False).intent)
        self.assertEqual(route_action("localDimmingToggle", can_control=True).intent.value, 3)
        self.assertEqual(route_action("localDimmingToggle", can_control=True, dimming=7).intent.value, 0)
        self.assertEqual([route_action("localDimmingCycle", can_control=True, dimming=i).intent.value
                          for i in range(4)], [1, 2, 3, 0])
        cycle = route_action("ambientLightCycle", can_control=True, light_mode=1, confirmed_light=1)
        self.assertEqual((cycle.intent.value, cycle.intent.hud_title, cycle.intent.hud_value_after_success),
                         (2, "氛围灯", "纯色"))
        self.assertEqual(cycle.memory_after_result(False), 1)
        self.assertEqual(cycle.memory_after_result(True), 2)
        self.assertEqual(route_action("ambientLightToggle", can_control=True, light_mode=4, last_non_off=2).intent.value, 2)
