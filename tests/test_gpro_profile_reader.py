import unittest
from redmi_monitor.gpro_codec import InputSource
from redmi_monitor.gpro_profile_capture import CaptureIncomplete
from redmi_monitor.gpro_profile_reader import capture_live_reads

SOURCE_KEY="mitv.tvplayer.hdmi.last.source"
SETTINGS={SOURCE_KEY:"29","picture_mode":"7","picture_backlight":"75",
          "picture_brightness":"42","picture_contrast":"51","picture_saturation":"52",
          "picture_hue":"53","picture_sharpness":"54","picture_color_temperature":"2",
          "picture_local_dimming":"2","picture_dynamic_definition":"1",
          "picture_response_time":"2","tv_picture_video_color_space":"0","tv_picture_light_sensor":"0"}
JNI={"g_video__dp_adaptive_sync":"1","g_video__clr_temp":"0","g_video__vid_insert_black":"3",
     "g_video__clr_gain_r":"600","g_video__clr_gain_g":"700","g_video__clr_gain_b":"800"}

class Reader:
    connected=True
    def __init__(self, final_source="29",cap=True):
        self.final_source=final_source
        self.cap=cap
        self.calls=[]
    def capability(self,k):
        return k=="jniExec" and self.cap
    async def read_settings(self,keys,*,namespace="global"):
        self.calls.append(("settings",tuple(keys)))
        if len(keys)==1:
            return {SOURCE_KEY:self.final_source}
        return {k:SETTINGS[k] for k in keys if k in SETTINGS}
    async def read_jni_settings(self,keys):
        self.calls.append(("jni",tuple(keys)))
        return {k:JNI[k] for k in keys if k in JNI}

class ProfileReaderTests(unittest.IsolatedAsyncioTestCase):
    async def test_capture_scope_and_jni_override(self):
        reader=Reader()
        c=await capture_live_reads(reader,expected_source=InputSource.DP,include_backlight=True)
        self.assertTrue(c["freesync"])
        self.assertEqual(c["dynamicDefinition"],3)
        self.assertEqual(c["rgbGains"],dict(red=600,green=700,blue=800))
        self.assertNotIn("g_video__vid_hdr_tone_mapping_mode",reader.calls[1][1])
        self.assertEqual([x[0] for x in reader.calls],["settings","jni","jni","settings"])
    async def test_mid_capture_source_change_rejected(self):
        reader=Reader(final_source="23")
        with self.assertRaisesRegex(CaptureIncomplete,"inputSourceChanged"):
            await capture_live_reads(reader,expected_source=InputSource.DP,include_backlight=True)
    async def test_jni_ineligible_reads_nothing(self):
        reader=Reader(cap=False)
        with self.assertRaisesRegex(CaptureIncomplete,"verifiedJniReadPath"):
            await capture_live_reads(reader,expected_source=InputSource.DP,include_backlight=True)
        self.assertEqual(reader.calls,[])

