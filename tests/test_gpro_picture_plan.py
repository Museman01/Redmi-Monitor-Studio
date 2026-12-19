import unittest
from redmi_monitor.gpro_codec import InputSource
from redmi_monitor.gpro_picture_plan import PictureCommand, plan_profile

BASE=dict(pictureMode=0,lightSensor=False,backlight=35,brightness=13,
          contrast=51,saturation=52,hue=53,sharpness=54,colorTemp=1,
          localDimming=1,dynamicDefinition=2,responseTime=3,colorSpace=2)

class PicturePlanTests(unittest.TestCase):
    def build(self, source=InputSource.DP, include_backlight=True, **changes):
        return plan_profile(BASE | changes,source=source,include_backlight=include_backlight)

    def test_order_freesync_mode_and_backlight(self):
        d=self.build(freesync=True)
        self.assertEqual([s.field for s in d.steps[:5]],
                         ["freesync","pictureMode","lightSensor","backlight","brightness"])
        self.assertEqual(d.steps[0].commands[0],PictureCommand("jni","g_video__dp_adaptive_sync",1,3))
        self.assertEqual(self.build(InputSource.HDMI1,freesync=True).steps[0].commands[0],
                         PictureCommand("jni","g_video__freesync_switch",3,3))
        self.assertEqual(d.steps[1].commands,(PictureCommand("jni","g_video__picture_mode",7,3),
                                             PictureCommand("setting","picture_mode","7")))
        backlight=d.steps[3].commands
        self.assertEqual([c.kind for c in backlight],["jni","refresh_pq","setting","setting"])
        self.assertEqual(backlight[-1].key,"xiaomi_picture_backlight")

    def test_hdr_and_nontrivial_mappings(self):
        h=self.build(pictureMode=7,colorTemp=3,rgbGains={"red":600,"green":700,"blue":800},
                     hdrToneMapping=0,gammaOffset=-4)
        self.assertTrue(h.picture_hdr)
        by_name={s.field:s.commands for s in h.steps}
        self.assertEqual(by_name["rgbGains"][2].value,(600,700,800))
        self.assertEqual(by_name["gammaOffset"][0].value,4)
        self.assertEqual(by_name["hdrToneMapping"][0].value,5)
        self.assertEqual(by_name["hdrToneMapping"][2].value,"0")
        self.assertEqual([s.field for s in h.steps[-3:]],["dynamicDefinition","responseTime","colorSpace"])

    def test_missing_optional_keep_existing_no_invented_values(self):
        d=self.build(include_backlight=False)
        self.assertFalse(d.picture_hdr)
        self.assertEqual(d.skipped,("freesync","backlight","rgbGains","hdrToneMapping"))
        self.assertNotIn("gammaOffset",[s.field for s in d.steps])

    def test_guards_unknown_source_and_picture_mode(self):
        with self.assertRaises(ValueError):
            self.build(source=1)
        with self.assertRaises(ValueError):
            self.build(pictureMode=40)

