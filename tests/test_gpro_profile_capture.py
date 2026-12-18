import unittest
from dataclasses import replace
from redmi_monitor.gpro_codec import InputSource,MonitorSnapshot
from redmi_monitor.gpro_profile_capture import CaptureIncomplete,capture_profile
from redmi_monitor.gpro_picture_plan import plan_profile

SNAP=MonitorSnapshot(input_source=29,picture_mode=0,light_sensor=False,backlight=70,
    brightness=40,contrast=50,saturation=55,hue=40,sharpness=20,color_temp=1,
    local_dimming=3,dynamic_definition=1,response_time=2,color_space=0,freesync=False)

class ProfileCaptureTests(unittest.TestCase):
    def test_capture_then_plan_without_hardware(self):
        p=capture_profile(SNAP,expected_source=InputSource.DP,include_backlight=True)
        self.assertEqual(p["backlight"],70)
        self.assertNotIn("rgbGains",p)
        self.assertNotIn("hdrToneMapping",p)
        self.assertEqual(plan_profile(p,source=InputSource.DP,include_backlight=True).steps[0].field,"freesync")

    def test_capture_handles_conditional_and_legacy_settings(self):
        snap=replace(SNAP,picture_mode=7,color_temp=3,red_gain=530,green_gain=1100,
                     blue_gain=1500,hdr_tone_mapping=0,gamma_offset=-4)
        p=capture_profile(snap,expected_source=InputSource.DP,include_backlight=False)
        self.assertNotIn("backlight",p)
        self.assertEqual(p["rgbGains"],dict(red=530,green=1100,blue=1500))
        self.assertEqual(p["hdrToneMapping"],0)
        self.assertEqual(p["gammaOffset"],-4)
        s=replace(SNAP,hdr_tone_mapping=2)
        self.assertNotIn("hdrToneMapping",capture_profile(s,expected_source=InputSource.DP,include_backlight=True))

    def test_missing_readbacks_stop_capture_explicitly(self):
        no=replace(SNAP,picture_mode=7,color_temp=3,freesync=None)
        with self.assertRaises(CaptureIncomplete) as r:
            capture_profile(no,expected_source=InputSource.DP,include_backlight=True)
        self.assertEqual(set(r.exception.fields),
                         {"freesync","rgbGains.red","rgbGains.green","rgbGains.blue","hdrToneMapping"})
        with self.assertRaises(CaptureIncomplete) as r:
            capture_profile(SNAP,expected_source=InputSource.HDMI2,include_backlight=True)
        self.assertEqual(r.exception.fields,("inputSource",))

