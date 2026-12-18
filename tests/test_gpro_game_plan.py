import unittest
from redmi_monitor.gpro_game_plan import (FEATURES,GamePreset,Step,crosshair_plan,
    crosshair_restore_plan,game_feature_plan,preset_plan)

class GamePlanTests(unittest.TestCase):
    def test_preset_domains(self):
        for hdr,raws in ((False,(10,64,65,66,67,68)),(True,(16,25,26,27,28,29))):
            for preset,raw in zip(GamePreset,raws):
                with self.subTest(hdr=hdr,preset=preset):
                    plan=preset_plan(preset,cached_hdr=not hdr,signal_hdr=hdr)
                    self.assertEqual(GamePreset.from_raw_mtk(raw),preset)
                    self.assertEqual((plan.ui_mode,plan.raw_mode),(15 if hdr else 4,raw))
                    self.assertEqual(plan.steps[0],Step("jni","g_video__preset_picture_mode",raw,3))
                    self.assertEqual([s.value for s in plan.steps[1:3]],[str(raw)]*2)
                    self.assertTrue(plan.confirms(str(raw)))
                    self.assertFalse(plan.confirms("unknown"))
                    self.assertEqual((plan.confirm_attempts,plan.confirm_interval_ms),(8,100))
        self.assertIsNone(GamePreset.from_raw_mtk(24))

    def test_native_refresh_does_not_change_picture_mode(self):
        for val in (0,3):
            self.assertEqual(crosshair_plan(val,native_refresh=True,in_game_mode=True),
                             (Step("setting","front_sight_index",str(val)),
                              Step("front_sight_refresh",best_effort=True)))

    def test_legacy_crosshair_restore_tracks_latest_domain(self):
        self.assertEqual([s.value for s in crosshair_plan(2,native_refresh=False,in_game_mode=True)],
                         ["2","14",450,None])
        restore=crosshair_restore_plan(GamePreset.FPS,cached_hdr=False,initial_signal_hdr=False,
                                      latest_signal_hdr=True)
        self.assertEqual([(s.kind,s.value) for s in restore],[("jni",25),("setting","25"),("setting","25")])
        self.assertEqual(crosshair_restore_plan(None,cached_hdr=False,initial_signal_hdr=None,
                                                latest_signal_hdr=None,request_valid=False),())

    def test_quick_refresh_for_ineligible_retrigger(self):
        for overrides in ({"in_game_mode":False},{"vrr_transition":True},
                          {"signal_hdr":True},{"retrigger":False}):
            self.assertEqual(crosshair_plan(2,native_refresh=False,
                                            **({"in_game_mode":True}|overrides))[-1].kind,"pq_refresh")

    def test_assist_keys_and_options(self):
        for name,(key,values) in FEATURES.items():
            for value in values:
                self.assertEqual(game_feature_plan(name,value),
                                 (Step("setting",key,str(value)),Step("pq_refresh",best_effort=True)))
        for name,value in (("scope",2),("timer",1),("fps_counter",True)):
            with self.assertRaises(ValueError):
                game_feature_plan(name,value)
        with self.assertRaises(ValueError):
            crosshair_plan(6,native_refresh=True)

