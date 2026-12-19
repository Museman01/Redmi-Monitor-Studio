from dataclasses import replace
import unittest
from redmi_monitor.gpro_codec import InputSource, MonitorSnapshot
from redmi_monitor.gpro_picture_plan import plan_profile
from redmi_monitor.gpro_picture_verify import Readback, verify_profile

PROFILE=dict(pictureMode=7,lightSensor=False,backlight=35,brightness=13,contrast=51,
    saturation=52,hue=53,sharpness=54,colorTemp=3,rgbGains=dict(red=600,green=700,blue=800),
    localDimming=1,dynamicDefinition=2,responseTime=3,colorSpace=2,hdrToneMapping=0,
    freesync=True,gammaOffset=-4)
SOURCE=MonitorSnapshot(picture_mode=7,light_sensor=False,backlight=35,brightness=13,
    contrast=51,saturation=52,hue=53,sharpness=54,color_temp=3,red_gain=600,green_gain=700,
    blue_gain=800,local_dimming=1,dynamic_definition=2,response_time=3,color_space=2,
    hdr_tone_mapping=0,freesync=True,gamma_offset=-4)

class VerificationTests(unittest.TestCase):
    def check(self,snapshot=SOURCE,revision=3,*,backlight=True,completed=None):
        plan=plan_profile(PROFILE,source=InputSource.DP,include_backlight=backlight)
        return verify_profile(PROFILE,plan,None if snapshot is None else Readback(snapshot,revision),
                              write_revision=2,completed=completed)
    def test_matching_fresh_capture(self):
        result=self.check()
        self.assertTrue(result.ok)
        self.assertIn("rgbGains",result.confirmed)
        self.assertIn("hdrToneMapping",result.confirmed)
    def test_missing_values_or_wrong_types(self):
        r=self.check(replace(SOURCE,light_sensor=0,blue_gain=None,picture_mode=8))
        self.assertFalse(r.ok)
        self.assertEqual({i.field:i.reason for i in r.issues},
                         {"lightSensor":"mismatch","rgbGains":"missing_field","pictureMode":"mismatch"})
    def test_no_readback_and_stale_are_not_success(self):
        for r,reason in ((self.check(None),"no_readback"),(self.check(revision=2),"stale_readback")):
            self.assertFalse(r.ok)
            self.assertEqual(r.confirmed,())
            self.assertEqual({i.reason for i in r.issues},{reason})
    def test_skips_and_partial(self):
        r=self.check(replace(SOURCE,backlight=None),backlight=False)
        self.assertTrue(r.ok)
        self.assertIn("backlight",r.skipped)
        r=self.check(completed=frozenset({"pictureMode"}))
        self.assertFalse(r.ok)
        self.assertEqual(r.confirmed,("pictureMode",))
        self.assertEqual({i.reason for i in r.issues},{"not_applied"})

