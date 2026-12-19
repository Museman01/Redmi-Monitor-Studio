"""Offline parity cases from MonitorSnapshotTests, MonitorInputPlanTests and AudioExpansionTests."""
import unittest

from redmi_monitor.gpro_codec import (
    AudioOutputDevice, GamePreset, InputKind, MonitorCodec as Codec,
    MonitorField as F, MonitorSnapshot, ReadCapabilities, SoundMode,
    UsbCPowerSupply, UsbCTransferMode, input_kind, input_read_keys,
)
from redmi_monitor.gprocopilot import DeviceState, SoundEffectState, VideoSignalInfo


class CodecTests(unittest.TestCase):
    def test_upstream_hidden_picture_mappings(self):
        for raw, expected, hdr in ((14, 2, False), (18, 22, True), (7, 0, False),
                                   (3, 5, False), (15, 7, True), (19, 16, True),
                                   (12345, 12345, False)):
            with self.subTest(raw=raw):
                snapshot = MonitorSnapshot().with_updates(
                    Codec.decode_jni({"g_video__picture_mode": str(raw)}))
                self.assertEqual(snapshot.picture_mode, expected)
                self.assertEqual(snapshot.is_hdr, hdr)

    def test_video_signal_overrides_stale_modes_and_can_clear(self):
        for mode, signal in ((15, False), (4, True)):
            base = MonitorSnapshot(picture_mode=mode)
            snapshot = base.with_updates(Codec.decode_video_signal(VideoSignalInfo(int(signal), signal)))
            self.assertIs(snapshot.is_hdr, signal)
            self.assertIs(snapshot[F.SIGNAL_IS_HDR], signal)
            cleared = snapshot.with_updates({F.SIGNAL_IS_HDR: None})
            self.assertEqual(cleared, base)
            self.assertIs(cleared.is_hdr, not signal)
        self.assertIsNone(MonitorSnapshot().signal_is_hdr)

    def test_global_fallback_happens_before_range_check(self):
        raw = {"picture_backlight": "null", "xiaomi_picture_backlight": " 72 ",
               "picture_local_dimming": "0", "tv_picture_video_local_dimming": "2",
               "tv_picture_advanced_video_color_space": "N/A", "tv_picture_video_color_space": "+4"}
        self.assertEqual(Codec.decode_settings(raw), {
            F.BACKLIGHT: 72, F.LOCAL_DIMMING: 0, F.COLOR_SPACE: 4,
        })
        raw["picture_backlight"] = "101"
        self.assertNotIn(F.BACKLIGHT, Codec.decode_settings(raw))

    def test_normalized_picture_values_and_missing_are_distinct(self):
        raw = {"picture_color_temperature": "0", "picture_gamma": "4",
               "picture_gamma_mode": "257", "tv_picture_light_sensor": "2",
               "picture_brightness": "1_0", "picture_contrast": "９",
               "picture_hue": "9223372036854775808", "picture_saturation": "-9223372036854775808"}
        self.assertEqual(Codec.decode_settings(raw), {
            F.COLOR_TEMP: 3, F.GAMMA_OFFSET: -4, F.GAMMA: 1, F.LIGHT_SENSOR: False,
            F.SATURATION: -9223372036854775808,
        })
        snapshot = MonitorSnapshot().with_updates(Codec.decode_settings(raw))
        snapshot = snapshot.with_updates(Codec.decode_jni({
            "g_video__clr_temp": "6", "g_video__vid_hdr_tone_mapping_mode": "5",
            "g_disp__disp_gamma": "99", "g_disp__disp_back_light": "0",
        }))
        self.assertEqual((snapshot.color_temp, snapshot.hdr_tone_mapping, snapshot.gamma_offset),
                         (8, 0, -4))
        self.assertIsNone(snapshot.backlight)

    def test_game_preset_priority_and_stale_clear(self):
        initial = MonitorSnapshot().with_updates(Codec.decode_settings({
            "picture_mode": "10", "picture_preset_scenario": "64",
        }))
        self.assertIs(initial.game_preset, GamePreset.FPS)
        self.assertIs(MonitorSnapshot(preset_scenario=26).game_preset, GamePreset.RPG)
        self.assertFalse(MonitorSnapshot(picture_mode=0, preset_scenario=26).is_game_mode)
        self.assertIs(MonitorSnapshot(picture_mode=4, game_preset_raw=10).game_preset,
                      GamePreset.INDIVIDUAL)
        changed = initial.with_updates(Codec.decode_jni({"g_video__preset_picture_mode": "14"}))
        self.assertEqual(changed.game_preset_raw, 14)
        self.assertIsNone(changed.game_preset)
        self.assertFalse(MonitorSnapshot().game_mode_known)

    def test_hdmi_and_dp_read_vectors_and_unknown_port(self):
        hdmi, hdmi_fs = input_read_keys(23)
        dp, dp_fs = input_read_keys(29)
        self.assertEqual((hdmi, hdmi_fs), (
            "g_fusion_picture__hdmi_edid_version", "g_video__freesync_switch"))
        self.assertEqual((dp, dp_fs), (
            "g_fusion_picture__dp_edid_version", "g_video__dp_adaptive_sync"))
        for source, mode_key, fs_key, edid, fs, expected in (
            (23, hdmi, hdmi_fs, 6, 2, {F.MODE320HZ: True, F.FREESYNC: False}),
            (24, hdmi, hdmi_fs, 5, 3, {F.MODE320HZ: True, F.FREESYNC: True}),
            (24, hdmi, hdmi_fs, 3, 1, {F.MODE320HZ: False, F.FREESYNC: True}),
            (23, hdmi, hdmi_fs, 2, 4, {}),
            (29, dp, dp_fs, 3, 1, {F.MODE320HZ: True, F.FREESYNC: True}),
            (30, dp, dp_fs, 2, 0, {F.MODE320HZ: False, F.FREESYNC: False}),
            (30, dp, dp_fs, 5, 3, {}),
            (25, hdmi, hdmi_fs, 6, 2, {}),
            (None, hdmi, hdmi_fs, 6, 2, {}),
        ):
            with self.subTest(source=source, edid=edid, fs=fs):
                self.assertEqual(Codec.decode_jni({mode_key: str(edid), fs_key: str(fs)}, source),
                                 expected)
        self.assertEqual(input_read_keys(25), ())
        self.assertIs(input_kind(30), InputKind.DISPLAY_PORT)

    def test_source_priority_and_system_fields(self):
        snapshot = MonitorSnapshot().with_updates(
            Codec.decode_settings({"mitv.tvplayer.hdmi.last.source": "24"}))
        snapshot = snapshot.with_updates(Codec.decode_system_settings({
            "current_usb_c_type": "3", "current_usb_power_supply": "6"}))
        self.assertEqual(snapshot.active_source_name, "HDMI 2")
        self.assertEqual(snapshot.usb_c_type, UsbCTransferMode.VIDEO_PRIORITY)
        self.assertEqual(snapshot.usb_power_supply, UsbCPowerSupply.WATTS_65)
        self.assertEqual(snapshot.with_updates({F.IS_DESKTOP_SOURCE: True}).active_source_name, "桌面")
        self.assertEqual(MonitorSnapshot(input_source=99).active_source_name, "输入 99")
        self.assertEqual(MonitorSnapshot().active_source_name, "未知")

    def test_upstream_audio_expansion_readback(self):
        state = DeviceState(volume=40, muted=False, backlight=60)
        sound = SoundEffectState(4, 0, 5, 0, (-5, -3, 2, 2, -2), 8)
        snapshot = MonitorSnapshot().with_updates(Codec.decode_state(state))
        snapshot = snapshot.with_updates(Codec.decode_audio(sound))
        self.assertEqual(snapshot.volume, 40)
        self.assertIs(snapshot.muted, False)
        self.assertEqual(snapshot.sound_mode, SoundMode.OPERA)
        self.assertEqual(snapshot.dap_dialogue_enhance, 5)
        self.assertEqual(snapshot.eq_levels, (-5, -3, 2, 2, -2))
        self.assertEqual(snapshot.audio_output_device, AudioOutputDevice.HDMI_EARC)

    def test_basic_state_admits_real_endpoints_and_rejects_wrong_types(self):
        for volume, backlight in ((0, 1), (100, 100)):
            self.assertEqual(
                Codec.decode_state(DeviceState(volume, False, backlight, True)),
                {F.VOLUME: volume, F.BACKLIGHT: backlight, F.MUTED: False,
                 F.IS_DESKTOP_SOURCE: True})
        self.assertEqual(Codec.decode_state(DeviceState(-1, 1, 101, "true")), {})
        self.assertEqual(Codec.decode_state(DeviceState(True, "false", True, 0)), {})

    def test_capabilities_match_wire_flags_and_never_do_io(self):
        calls = []

        def capable(name):
            calls.append(name)
            return name in {"jniExec", "systemSettings"}

        capabilities = ReadCapabilities.from_query(capable)
        self.assertEqual(calls, ["jniExec", "soundEffect", "systemSettings", "videoSignal"])
        self.assertEqual(capabilities, ReadCapabilities(True, False, True, False))

    def test_typed_updates_do_not_treat_bool_as_int(self):
        base = MonitorSnapshot()
        self.assertEqual(base.with_updates({F.VOLUME: 0, F.MUTED: False}).volume, 0)
        with self.assertRaises(TypeError):
            base.with_updates({F.VOLUME: False})
        with self.assertRaises(TypeError):
            base.with_updates({F.MUTED: 1})
