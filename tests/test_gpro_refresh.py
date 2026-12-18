"""Deterministic coordinator parity tests; recording fake has no write methods."""
import asyncio
import unittest
from collections import deque
from unittest.mock import patch

from redmi_monitor.gpro_codec import GamePreset
from redmi_monitor.gpro_refresh import MonitorRefresher, RefreshScope, SOURCE_SETTINGS_KEYS
from redmi_monitor.gprocopilot import AgentError, Credentials, DeviceState, SoundEffectState, VideoSignalInfo


SOURCE = SOURCE_SETTINGS_KEYS[0]
HDMI_KEYS = ("g_fusion_picture__hdmi_edid_version", "g_video__freesync_switch")
DP_KEYS = ("g_fusion_picture__dp_edid_version", "g_video__dp_adaptive_sync")
PRESET = "g_video__preset_picture_mode"


class RecordingSession:
    def __init__(self):
        self.connected = False
        self.calls = []
        self.caps = set()
        self.global_raw = {}
        self.system = {}
        self.jni = {}
        self.state = DeviceState(volume=40, muted=False, backlight=60)
        self.sound = SoundEffectState(4, 0, 5, 0, (-5, -3, 2, 2, -2), 8)
        self.video = VideoSignalInfo(0, False)
        self.scanned_sources = deque()
        self.fail = set()
        self.disconnect_on = set()
        self.jni_wait = None

    def capability(self, flag):
        return flag in self.caps

    async def connect(self):
        self.calls.append(("connect",))
        self.connected = True

    async def close(self):
        self.calls.append(("close",))
        self.connected = False

    def record(self, call, *args):
        self.calls.append((call, *args))
        if call in self.disconnect_on:
            self.connected = False
            raise AgentError("disconnected")
        if call in self.fail:
            raise AgentError("not available")

    async def read_settings(self, keys, *, namespace="global"):
        self.record(namespace, tuple(keys))
        values = self.global_raw.copy() if namespace == "global" else self.system.copy()
        if SOURCE in keys and namespace == "global" and self.scanned_sources:
            value = self.scanned_sources.popleft()
            if value is None:
                values.pop(SOURCE, None)
            else:
                values[SOURCE] = value
        return {key: values[key] for key in keys if key in values}

    async def read_jni_settings(self, keys):
        self.record("jni", tuple(keys))
        if self.jni_wait:
            await self.jni_wait.wait()
        return {key: self.jni[key] for key in keys if key in self.jni}

    async def read_state(self, *, include_desktop=False):
        self.record("state", include_desktop)
        return self.state

    async def read_sound_effect(self):
        self.record("sound")
        return self.sound

    async def video_signal_info(self):
        self.record("video")
        return self.video


class RefreshTests(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.session = RecordingSession()
        self.refresh = MonitorRefresher(self.session)
        await self.refresh.connect()

    def test_explicit_target_passes_exactly_once_without_connecting(self):
        creds = Credentials("a" * 32, "b" * 64)
        with patch("redmi_monitor.gpro_refresh.AgentClient", return_value=self.session) as ctor:
            refresher = MonitorRefresher.for_target("paired.example", 39876, creds)
        ctor.assert_called_once_with("paired.example", 39876, creds)
        self.assertEqual(self.session.calls, [("connect",)])
        self.assertIsNone(refresher.snapshot.volume)

    async def test_picture_reads_global_then_authoritative_jni_and_optional_domains(self):
        s = self.session
        s.caps = {"jniExec", "systemSettings", "videoSignal"}
        s.global_raw = {"picture_mode": "10", "picture_backlight": "44"}
        s.jni = {"g_video__picture_mode": "25", "g_disp__disp_back_light": "55"}
        s.system = {"current_usb_c_type": "3", "current_usb_power_supply": "6"}
        result = await self.refresh.refresh(RefreshScope.PICTURE)
        self.assertEqual(result.unavailable, ())
        self.assertEqual((result.snapshot.picture_mode, result.snapshot.backlight), (15, 55))
        self.assertFalse(result.snapshot.is_hdr)
        self.assertEqual((result.snapshot.usb_c_type, result.snapshot.usb_power_supply), (3, 6))
        self.assertEqual([x[0] for x in s.calls], ["connect", "global", "jni", "system", "video"])

    async def test_missing_capabilities_send_no_optional_calls(self):
        s = self.session
        s.global_raw = {"picture_mode": "25", "picture_backlight": "48", SOURCE: "23"}
        picture = (await self.refresh.refresh(RefreshScope.PICTURE)).snapshot
        self.assertTrue(picture.is_hdr)
        self.assertIsNone(picture.signal_is_hdr)
        await self.refresh.refresh(RefreshScope.GAME)
        await self.refresh.refresh(RefreshScope.AUDIO)
        await self.refresh.refresh(RefreshScope.SOURCE)
        self.assertEqual([x[0] for x in s.calls], ["connect", "global", "global", "state",
                                                     "global", "state"])
        self.assertEqual(s.calls[-1], ("state", True))

    async def test_game_uses_only_fresh_per_input_keys_and_clears_missing(self):
        s = self.session
        s.caps = {"jniExec"}
        s.jni = {HDMI_KEYS[0]: "6", HDMI_KEYS[1]: "2", DP_KEYS[0]: "2",
                 DP_KEYS[1]: "1", PRESET: "65"}
        s.global_raw = {"picture_mode": "10", SOURCE: "23"}
        hdmi = (await self.refresh.refresh(RefreshScope.GAME)).snapshot
        self.assertEqual((hdmi.mode320hz, hdmi.freesync, hdmi.game_preset),
                         (True, False, GamePreset.RPG))
        s.global_raw[SOURCE] = "30"
        dp = (await self.refresh.refresh(RefreshScope.GAME)).snapshot
        self.assertEqual((dp.mode320hz, dp.freesync), (False, True))
        del s.global_raw[SOURCE]
        unknown = (await self.refresh.refresh(RefreshScope.GAME)).snapshot
        self.assertEqual((unknown.input_source, unknown.mode320hz, unknown.freesync), (None, None, None))
        calls = [keys for name, *rest in s.calls if name == "jni" for keys in rest]
        self.assertEqual(calls, [(*HDMI_KEYS, PRESET), (*DP_KEYS, PRESET)])

    async def test_mid_refresh_source_switch_invalidates_registers_and_preset(self):
        s = self.session
        s.caps = {"jniExec"}
        s.scanned_sources.extend(("23", "29"))
        s.global_raw = {"picture_mode": "10", "picture_preset_scenario": "64"}
        s.jni = {HDMI_KEYS[0]: "6", HDMI_KEYS[1]: "3", PRESET: "65"}
        result = await self.refresh.refresh(RefreshScope.GAME)
        self.assertEqual(result.unavailable, ("game_source_changed",))
        self.assertEqual(result.snapshot.input_source, 29)
        self.assertIsNone(result.snapshot.mode320hz)
        self.assertIsNone(result.snapshot.freesync)
        self.assertIsNone(result.snapshot.picture_mode)
        self.assertIsNone(result.snapshot.game_preset)

    async def test_source_refresh_invalidates_cached_vrr_and_hdr(self):
        s = self.session
        s.caps = {"jniExec", "videoSignal"}
        s.global_raw = {SOURCE: "23"}
        s.jni = {HDMI_KEYS[0]: "6", HDMI_KEYS[1]: "3"}
        s.video = VideoSignalInfo(1, True)
        initial = (await self.refresh.refresh(RefreshScope.GAME)).snapshot
        self.assertTrue(initial.mode320hz)
        self.assertTrue(initial.signal_is_hdr)
        s.global_raw[SOURCE] = "24"
        s.state = DeviceState(desktop_active=True)
        latest = (await self.refresh.refresh(RefreshScope.SOURCE)).snapshot
        self.assertEqual(latest.active_source_name, "桌面")
        self.assertIsNone(latest.mode320hz)
        self.assertIsNone(latest.freesync)
        self.assertIsNone(latest.signal_is_hdr)

    async def test_independent_optional_failures_dont_hide_picture_or_core_audio(self):
        s = self.session
        s.caps = {"jniExec", "systemSettings", "videoSignal", "soundEffect"}
        s.global_raw = {"picture_backlight": "42"}
        s.fail = {"jni", "system", "video", "sound"}
        picture = await self.refresh.refresh(RefreshScope.PICTURE)
        self.assertEqual(picture.snapshot.backlight, 42)
        self.assertEqual(picture.unavailable, ("picture_jni", "system_settings", "video_signal"))
        audio = await self.refresh.refresh(RefreshScope.AUDIO)
        self.assertEqual(audio.snapshot.volume, 40)
        self.assertIsNone(audio.snapshot.sound_mode)
        self.assertEqual(audio.unavailable, ("sound_effect",))
        s.fail.clear()
        valid_audio = await self.refresh.refresh(RefreshScope.AUDIO)
        self.assertEqual(valid_audio.snapshot.eq_levels, (-5, -3, 2, 2, -2))
        s.caps.remove("soundEffect")
        cleared_audio = await self.refresh.refresh(RefreshScope.AUDIO)
        self.assertEqual(cleared_audio.snapshot.eq_levels, (None,) * 5)

    async def test_disconnect_and_reconnect_do_not_replay_prior_snapshot(self):
        s = self.session
        await self.refresh.refresh(RefreshScope.AUDIO)
        self.assertEqual(self.refresh.snapshot.volume, 40)
        s.caps = {"jniExec"}
        s.disconnect_on = {"jni"}
        s.global_raw = {"picture_backlight": "42"}
        with self.assertRaises(AgentError):
            await self.refresh.refresh(RefreshScope.PICTURE)
        self.assertIsNone(self.refresh.snapshot.volume)
        self.assertIsNone(self.refresh.snapshot.backlight)
        s.disconnect_on.clear()
        await self.refresh.connect()
        self.assertIsNone(self.refresh.snapshot.volume)
        await self.refresh.close()
        with self.assertRaises(AgentError):
            await self.refresh.refresh(RefreshScope.AUDIO)

    async def test_cancelled_refresh_is_atomic_and_unblocks_later_scope(self):
        s = self.session
        s.caps = {"jniExec"}
        s.global_raw = {"picture_backlight": "42"}
        s.jni_wait = asyncio.Event()
        task = asyncio.create_task(self.refresh.refresh(RefreshScope.PICTURE))
        await asyncio.sleep(0)
        self.assertEqual(s.calls[-1][0], "jni")
        self.assertIsNone(self.refresh.snapshot.backlight)
        task.cancel()
        with self.assertRaises(asyncio.CancelledError):
            await task
        self.assertIsNone(self.refresh.snapshot.backlight)
        s.global_raw["atmosphere_light_illumination"] = "27"
        light = await self.refresh.refresh(RefreshScope.LIGHT)
        self.assertEqual(light.snapshot.light_illumination, 27)
