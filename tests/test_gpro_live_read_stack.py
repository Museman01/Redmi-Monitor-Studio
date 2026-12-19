"""Headless real bridge/controller/client stack against a no-socket Agent fixture."""
import asyncio
import json
from threading import Event
import time
import unittest
from unittest.mock import patch

from redmi_monitor.gpro_demo import _OfflineAgent
from redmi_monitor.gpro_live_read_bridge import LiveReadBridge
from redmi_monitor.gpro_read_controller import Connection, ReadController
from redmi_monitor.gpro_refresh import MonitorRefresher
from redmi_monitor.gprocopilot import AgentClient, Credentials


A, B = "192.168.100.1", "192.168.100.2"
PAIR = Credentials("1" * 32, "2" * 64)


class RecordingAgent(_OfflineAgent):
    """Store frame names only; never retain any proof, payload, or real token."""
    def __init__(self, *, hello_id=PAIR.device_id, caps=None, block=False):
        super().__init__(PAIR)
        self.hello_id, self.caps, self.block = hello_id, caps or {}, block
        self.started, self.closed = Event(), Event()
        self.frames = []

    async def open_connection(self, host, port, *, limit):
        self.loop = asyncio.get_running_loop()
        self._feed({"v": 3, "deviceId": self.hello_id, "nonce": self._nonce.hex(),
                    "caps": self.caps})
        return self._reader, self

    def write(self, data):
        frame = json.loads(data)
        self.frames.append((frame.get("t"), frame.get("cmd"), frame.get("p", {}).get("ns")))
        if self.block and frame.get("cmd") == "setting.getBatch":
            self.started.set()
            return  # Simulate a pending reply until the bridge supersedes the session.
        super().write(data)

    def close(self):
        super().close()
        self.closed.set()


class LiveReadStackTests(unittest.TestCase):
    def setUp(self):
        self.offline = patch.object(asyncio, "open_connection",
                                    side_effect=AssertionError("socket forbidden"))
        self.network = self.offline.start()
        self.addCleanup(self.offline.stop)

    def bridge(self, **agents):
        def factory(host, port, credentials):
            peer = agents[host]()  # Construct StreamReader in the bridge loop.
            client = AgentClient(host, port, credentials, connector=peer.open_connection)
            return ReadController(MonitorRefresher(client))
        bridge = LiveReadBridge(factory)
        def cleanup():
            bridge.close()
            self.assertTrue(bridge.wait_closed(3))
            self.network.assert_not_called()
        self.addCleanup(cleanup)
        return bridge

    def reply(self, bridge):
        deadline = time.monotonic() + 3
        while time.monotonic() < deadline:
            items = bridge.poll()
            if items:
                self.assertEqual(len(items), 1)
                return items[0]
            time.sleep(.005)
        self.fail("no reply from real bridge")

    @staticmethod
    def peer_factory(box, **kwargs):
        def create():
            peer = RecordingAgent(**kwargs)
            box.append(peer)
            return peer
        return create

    def test_wrong_hello_id_emits_no_client_frame_and_closes(self):
        peers = []
        bridge = self.bridge(**{A: self.peer_factory(peers, hello_id="3" * 32)})
        bridge.connect(A, 39876, PAIR)
        result = self.reply(bridge)
        self.assertEqual(result.state.connection, Connection.DISCONNECTED)
        self.assertEqual(result.state.error, "connect_failed")
        self.assertTrue(peers[0].closed.wait(1))
        self.assertEqual(peers[0].frames, [])

    def test_missing_optional_caps_and_disabled_jni_never_read_gated_domains(self):
        from redmi_monitor.gpro_live_read import reply_view

        peers = []
        bridge = self.bridge(**{A: self.peer_factory(peers, caps={"jniExec": False})})
        bridge.connect(A, 39876, PAIR)
        self.assertEqual(self.reply(bridge).state.connection, Connection.CONNECTED)
        for page in ("picture", "audio", "game"):
            bridge.request(page)
            reply = self.reply(bridge)
            state = reply.state
            self.assertEqual(state.selected, page)
            self.assertNotIn("signal_is_hdr", state.page.values)
            if page == "audio":
                self.assertIn("sound_effect_not_advertised", state.page.unavailable)
                self.assertNotIn("sound_effect", state.page.unavailable)
                self.assertEqual(state.page.values["volume"], 42)
                self.assertIn("当前 Agent 未声明音效读取能力", reply_view(reply)[3])
            else:
                self.assertNotIn("sound_effect_not_advertised", state.page.unavailable)
        actual = peers[0].frames
        self.assertIn(("auth", None, None), actual)
        self.assertIn(("req", "state", None), actual)
        self.assertNotIn("system", [ns for _, _, ns in actual])
        self.assertNotIn("jni.batchGet", [cmd for _, cmd, _ in actual])
        self.assertNotIn("video.info", [cmd for _, cmd, _ in actual])
        self.assertNotIn("soundEffectGet", [cmd for _, cmd, _ in actual])

    def test_interrupted_generation_closes_old_peer_and_publishes_only_new_target(self):
        first, second = [], []
        bridge = self.bridge(**{A: self.peer_factory(first, block=True),
                                B: self.peer_factory(second)})
        old, _ = bridge.connect(A, 39876, PAIR)
        self.assertEqual(self.reply(bridge).generation, old)
        bridge.request("picture")
        self.assertTrue(first[0].started.wait(2))
        new, _ = bridge.connect(B, 39876, PAIR)
        reply = self.reply(bridge)
        self.assertEqual((reply.generation, reply.action), (new, "connect"))
        self.assertTrue(first[0].closed.wait(1))
        bridge.request("audio")
        reply = self.reply(bridge)
        self.assertEqual((reply.generation, reply.state.selected), (new, "audio"))
        self.assertEqual(reply.state.page.values["volume"], 42)
        self.assertEqual(len(second), 1)

    def test_explicit_target_replacement_retires_peer_during_paused_drain(self):
        first, second = [], []

        class PausedAgent(RecordingAgent):
            async def drain(self):
                if self.frames[-1][1] == "setting.getBatch":
                    self.started.set()
                    await asyncio.Event().wait()
                await super().drain()

        def create_first():
            peer = PausedAgent(block=False)
            first.append(peer)
            return peer

        def create_second():
            self.assertTrue(first[0].closed.is_set())
            peer = RecordingAgent()
            second.append(peer)
            return peer

        bridge = self.bridge(**{A: create_first, B: create_second})
        bridge.connect(A, 39876, PAIR)
        self.assertEqual(self.reply(bridge).state.connection, Connection.CONNECTED)
        bridge.request("picture")
        self.assertTrue(first[0].started.wait(2))
        new, _ = bridge.connect(B, 39876, PAIR)
        reply = self.reply(bridge)
        self.assertEqual((reply.generation, reply.action), (new, "connect"))
        self.assertEqual(reply.state.connection, Connection.CONNECTED)
        self.assertEqual(len(second), 1)

    def test_idle_drop_clears_display_without_network_probe_or_reconnect(self):
        peers = []
        bridge = self.bridge(**{A: self.peer_factory(peers)})
        generation, _ = bridge.connect(A, 39876, PAIR)
        self.assertEqual(self.reply(bridge).state.connection, Connection.CONNECTED)
        bridge.request("audio")
        self.assertEqual(self.reply(bridge).state.page.values["volume"], 42)
        peer = peers[0]
        frames = list(peer.frames)
        peer.loop.call_soon_threadsafe(peer._reader.feed_eof)
        self.assertTrue(peer.closed.wait(1))
        reply = self.reply(bridge)
        self.assertEqual((reply.action, reply.generation), ("lifecycle", generation))
        self.assertEqual((reply.state.connection, reply.state.error), (
            Connection.DISCONNECTED, "connection_lost"))
        self.assertEqual(reply.state.page.values, {})
        self.assertEqual(peer.frames, frames)
        self.assertEqual(len(peers), 1)

    def test_idle_wait_continues_with_distinct_timeout_type_as_in_python_310(self):
        class LegacyTimeout(Exception):
            pass

        original, native_timeout = asyncio.wait_for, asyncio.TimeoutError
        tick = Event()

        async def wait_for_with_legacy_idle_timeout(awaitable, timeout):
            if timeout == .25:
                try:
                    return await original(awaitable, timeout=.03)
                except native_timeout as exc:
                    tick.set()
                    raise LegacyTimeout from exc
            return await original(awaitable, timeout=timeout)

        peers = []
        with patch.object(asyncio, "TimeoutError", LegacyTimeout), patch.object(
                asyncio, "wait_for", wait_for_with_legacy_idle_timeout):
            bridge = self.bridge(**{A: self.peer_factory(peers)})
            bridge.connect(A, 39876, PAIR)
            self.assertEqual(self.reply(bridge).state.connection, Connection.CONNECTED)
            self.assertTrue(tick.wait(1))
            bridge.request("audio")
            state = self.reply(bridge).state
            self.assertEqual(state.page.values["volume"], 42)
            self.assertFalse(bridge.stopped)
            bridge.close()
            self.assertTrue(bridge.wait_closed(2))

    def test_audio_page_projects_all_dap_values_from_paired_fixture(self):
        peers = []
        bridge = self.bridge(**{A: self.peer_factory(peers, caps={"soundEffect": True})})
        bridge.connect(A, 39876, PAIR)
        self.assertEqual(self.reply(bridge).state.connection, Connection.CONNECTED)
        bridge.request("audio")
        page = self.reply(bridge).state.page
        self.assertEqual({key: value for key, value in page.values.items()
                          if key.startswith("dap_")}, {
            "dap_surround": 0, "dap_dialogue_enhance": 1, "dap_bass_enhance": 2,
        })
        self.assertFalse(any(control.enabled for control in page.view.controls))
        self.assertEqual([cmd for kind, cmd, _ in peers[0].frames if kind == "req"],
                         ["state", "soundEffectGet"])

    def test_invalid_basic_state_cannot_override_valid_overview_mirror(self):
        peers = []
        bridge = self.bridge(**{A: self.peer_factory(peers)})
        bridge.connect(A, 39876, PAIR)
        self.assertEqual(self.reply(bridge).state.connection, Connection.CONNECTED)
        with patch("redmi_monitor.gpro_demo._STATE", {"volume": 999, "muted": False, "backlight": 0}):
            bridge.request("overview")
            page = self.reply(bridge).state.page
            self.assertEqual(page.values["backlight"], 31)
            self.assertNotIn("volume", page.values)
            self.assertIs(page.values["muted"], False)

    def test_audio_refresh_clears_invalid_dap_and_eq_without_discarding_valid_fields(self):
        peers = []
        bridge = self.bridge(**{A: self.peer_factory(peers, caps={"soundEffect": True})})
        bridge.connect(A, 39876, PAIR)
        self.assertEqual(self.reply(bridge).state.connection, Connection.CONNECTED)
        bridge.request("audio")
        first = self.reply(bridge).state.page
        self.assertEqual(first.values["dap_dialogue_enhance"], 1)
        with patch("redmi_monitor.gpro_demo._SOUND", {
            "activeModeId": 1, "outputDevice": 0, "dapSurround": 0,
            "dapDialogueEnhance": 99, "dapBassEnhance": 10,
            "eqLevels": [-11, -10, 0, 10, 11],
        }):
            bridge.request("audio")
            page = self.reply(bridge).state.page
        self.assertNotIn("dap_dialogue_enhance", page.values)
        self.assertNotIn("eq_band120", page.values)
        self.assertNotIn("eq_band10000", page.values)
        self.assertEqual(page.values["dap_surround"], 0)
        self.assertEqual(page.values["dap_bass_enhance"], 10)
        self.assertEqual([page.values[key] for key in ("eq_band500", "eq_band1500", "eq_band4500")],
                         [-10, 0, 10])
        self.assertIn("sound_effect", page.unavailable)
        self.assertNotIn("sound_effect_not_advertised", page.unavailable)
        bridge.request("audio")
        recovered = self.reply(bridge).state.page
        self.assertEqual(recovered.values["dap_dialogue_enhance"], 1)
        self.assertNotIn("sound_effect", recovered.unavailable)

    def test_serial_agent_does_not_receive_more_stale_pages_behind_active_request(self):
        peers = []

        class SerialAgent(RecordingAgent):
            pending_frame = None
            sent_while_busy = False

            def write(self, data):
                frame = json.loads(data)
                if self.pending_frame is not None and frame.get("t") == "req":
                    self.sent_while_busy = True
                if frame.get("cmd") == "setting.getBatch" and not self.started.is_set():
                    self.pending_frame = data
                    self.frames.append((frame.get("t"), frame.get("cmd"), None))
                    self.started.set()
                    return
                super().write(data)

            def release(self):
                frame = self.pending_frame
                self.pending_frame = None
                _OfflineAgent.write(self, frame)

        def create():
            peer = SerialAgent(caps={"jniExec": False})
            peers.append(peer)
            return peer

        bridge = self.bridge(**{A: create})
        generation, _ = bridge.connect(A, 39876, PAIR)
        self.assertEqual(self.reply(bridge).state.connection, Connection.CONNECTED)
        bridge.request("picture")
        self.assertTrue(peers[0].started.wait(2))
        bridge.request("light")
        latest = bridge.request("audio")
        peers[0].loop.call_soon_threadsafe(peers[0].loop.call_later, .02, peers[0].release)
        reply = self.reply(bridge)
        self.assertEqual((reply.generation, reply.revision), latest)
        self.assertEqual(reply.generation, generation)
        self.assertEqual(reply.state.selected, "audio")
        self.assertEqual(reply.state.page.values["volume"], 42)
        self.assertFalse(peers[0].sent_while_busy)
        self.assertEqual([cmd for kind, cmd, _ in peers[0].frames if kind == "req"],
                         ["setting.getBatch", "setting.getBatch", "state"])

    def test_lighting_page_shows_only_dependencies_of_current_observed_mode(self):
        from datetime import datetime, timezone
        from redmi_monitor.gpro_demo import _SETTINGS
        from redmi_monitor.gpro_read_evidence import Scope, from_reply
        peers = []
        bridge = self.bridge(**{A: self.peer_factory(peers)})
        bridge.connect(A, 39876, PAIR)
        self.assertEqual(self.reply(bridge).state.connection, Connection.CONNECTED)
        for mode, expected in (
            (2, {"light_mode": 2, "light_illumination": 9, "light_color_value": 3}),
            (0, {"light_mode": 0, "light_illumination": 9, "light_color_temp": 1}),
            (1, {"light_mode": 1}),
            (3, {"light_mode": 3}),
            (4, {"light_mode": 4}),
            ("N/A", {}),
        ):
            with self.subTest(mode=mode), patch("redmi_monitor.gpro_demo._SETTINGS", {
                **_SETTINGS, "atmosphere_light_switcher_pm2": mode, "atmosphere_light_color_temp": 1,
            }):
                stamp = bridge.request("light")
                reading = self.reply(bridge)
                self.assertEqual(reading.state.page.values, expected)
                evidence = from_reply(reading, Scope.LIGHT, current_revision=stamp,
                                      observed_at=datetime(2001, 1, 1, tzinfo=timezone.utc),
                                      expected={"light_illumination": 9}).to_dict()
                self.assertEqual(evidence["comparison"], "pass" if mode in (0, 2) else "unknown")
                self.assertEqual(evidence["fields"][0]["observed"], 9 if mode in (0, 2) else None)
        self.assertEqual([cmd for kind, cmd, _ in peers[0].frames if kind == "req"],
                         ["setting.getBatch"] * 6)

    def test_overview_desktop_readback_overrides_last_external_input_then_clears(self):
        from redmi_monitor.gpro_demo import _STATE
        peers = []

        class DesktopFixture(RecordingAgent):
            def write(self, raw):
                frame = json.loads(raw)
                if frame.get("cmd") == "state":
                    self.state_params.append(frame["p"])
                super().write(raw)

        def create():
            peer = DesktopFixture()
            peer.state_params = []
            peers.append(peer)
            return peer

        bridge = self.bridge(**{A: create})
        bridge.connect(A, 39876, PAIR)
        self.assertEqual(self.reply(bridge).state.connection, Connection.CONNECTED)

        for desktop, intended in ((True, {"is_desktop_source": True}),
                                  (False, {"input_source": 29}),
                                  (None, {"last_external_source": 29})):
            with patch("redmi_monitor.gpro_demo._STATE", {**_STATE, "desktopActive": desktop}):
                bridge.request("overview")
                values = self.reply(bridge).state.page.values
                self.assertEqual({k: values[k] for k in ("input_source", "is_desktop_source", "last_external_source")
                                  if k in values}, intended)
        with patch("redmi_monitor.gpro_demo._STATE", {**_STATE, "desktopActive": None}):
            for _ in range(2):
                bridge.request("game")
                values = self.reply(bridge).state.page.values
                self.assertEqual(values["last_external_source"], 29)
                self.assertFalse(set(values) & {"input_source", "mode320hz", "freesync"})
        bridge.request("audio")
        self.assertEqual(self.reply(bridge).state.selected, "audio")
        self.assertEqual(peers[0].state_params, [{"desktop": True}] * 5 + [{}])
        self.assertEqual(len(peers), 1)

    def test_picture_mode_keeps_only_applicable_hdr_tone_and_custom_rgb(self):
        from redmi_monitor.gpro_demo import _SETTINGS

        class PicturePeer(RecordingAgent):
            hdr = False
            def write(self, raw):
                frame = json.loads(raw)
                if frame.get("cmd") == "video.info":
                    self.frames.append(("req", "video.info", None))
                    self._feed({"t": "res", "id": frame["id"], "ok": True,
                                "b": ({"hdrType": int(self.hdr), "isHDR": self.hdr}
                                      if self.hdr is not None else {})})
                else:
                    super().write(raw)

        peers = []
        def create():
            peer = PicturePeer(caps={"videoSignal": True, "jniExec": False})
            peers.append(peer)
            return peer

        bridge = self.bridge(**{A: create})
        bridge.connect(A, 39876, PAIR)
        self.assertEqual(self.reply(bridge).state.connection, Connection.CONNECTED)
        settings = {**_SETTINGS, "settings_display_hdr_color_tone": 2,
                    "picture_red_gain": 1524, "picture_green_gain": 524, "picture_blue_gain": 0}
        for hdr, raw_mode, temperature, show_tone in ((False, 59, 0, False), (True, 7, 2, True),
                                                     (None, 59, 0, True)):
            peers[0].hdr = hdr
            with patch("redmi_monitor.gpro_demo._SETTINGS", {
                **settings, "picture_mode": raw_mode, "picture_color_temperature": temperature,
            }):
                bridge.request("picture")
                page = self.reply(bridge).state.page
                self.assertIs(page.values.get("signal_is_hdr"), hdr)
                if show_tone:
                    self.assertEqual(page.values["hdr_tone_mapping"], 2)
                else:
                    self.assertNotIn("hdr_tone_mapping", page.values)
                if temperature == 0:
                    self.assertEqual([page.values[f] for f in ("red_gain", "green_gain")], [1524, 524])
                else:
                    self.assertNotIn("red_gain", page.values)
                    self.assertNotIn("green_gain", page.values)
                self.assertNotIn("blue_gain", page.values)
                self.assertFalse(any(control.enabled for control in page.view.controls))
        self.assertEqual([command for kind, command, _ in peers[0].frames if kind == "req"],
                         ["setting.getBatch", "video.info", "setting.getBatch"] * 3)

    def test_picture_usb_c_readback_labels_do_not_claim_current_power_or_write_support(self):
        from redmi_monitor.gpro_demo import _SETTINGS
        from redmi_monitor.gpro_live_read import display_observation, reply_view
        from redmi_monitor.gpro_read_evidence import Scope, from_reply
        from datetime import datetime, timezone

        peers = []
        bridge = self.bridge(**{A: self.peer_factory(peers, caps={"systemSettings": True, "jniExec": False})})
        bridge.connect(A, 39876, PAIR)
        self.assertEqual(self.reply(bridge).state.connection, Connection.CONNECTED)
        for transfer, power, expected_transfer, expected_power in (
            ("4", "6", "外设数据优先", "65W"),
            ("3", "7", "视频画质优先", "仅数据传输"),
            ("81", "82", "未知设置（81）", "未知设置（82）"),
        ):
            with patch("redmi_monitor.gpro_demo._SETTINGS", {
                **_SETTINGS, "current_usb_c_type": transfer, "current_usb_power_supply": power,
            }):
                revision = bridge.request("picture")
                reply = self.reply(bridge)
                values = reply_view(reply)[2]
                transfer_label, transfer_value = display_observation("usb_c_type", values["usb_c_type"])
                power_label, power_value = display_observation("usb_power_supply", values["usb_power_supply"])
                self.assertIn("设备设置", transfer_label)
                self.assertIn("非实测功率", power_label)
                self.assertEqual((transfer_value, power_value), (expected_transfer, expected_power))
                self.assertTrue(all(not control.enabled for control in reply.state.page.view.controls))
                evidence = from_reply(reply, Scope.PICTURE, observed_at=datetime.now(timezone.utc),
                                      current_revision=revision).to_dict()
                self.assertFalse({"usb_c_type", "usb_power_supply"}.intersection(
                    field["field"] for field in evidence["fields"]))
        self.assertEqual([ns for kind, cmd, ns in peers[0].frames if kind == "req" and cmd == "setting.getBatch"],
                         ["global", "system", "global"] * 3)
        self.assertEqual({cmd for kind, cmd, _ in peers[0].frames if kind == "req"}, {"setting.getBatch"})

    def test_display_projects_current_bounded_picture_details_without_extending_evidence(self):
        from datetime import datetime, timezone
        from redmi_monitor.gpro_demo import _SETTINGS
        from redmi_monitor.gpro_live_read import display_observation, reply_view
        from redmi_monitor.gpro_read_evidence import Scope, from_reply

        peers = []
        bridge = self.bridge(**{A: self.peer_factory(peers, caps={"jniExec": True})})
        bridge.connect(A, 39876, PAIR)
        self.assertEqual(self.reply(bridge).state.connection, Connection.CONNECTED)
        details = {"hue": 0, "sharpness": 100, "dynamic_definition": 0, "response_time": 3}
        with patch("redmi_monitor.gpro_demo._SETTINGS", {
            **_SETTINGS, "picture_hue": "0", "picture_sharpness": "100",
            "picture_dynamic_definition": "0", "picture_response_time": "1",
            "g_video__vid_od_response_time": "3",
        }):
            revision = bridge.request("picture")
            reply = self.reply(bridge)
            active, values = reply_view(reply)[1:3]
            self.assertTrue(active)
            self.assertEqual({key: values[key] for key in details}, details)
            self.assertEqual(display_observation("hue", values["hue"]), ("色调", "0"))
            self.assertEqual(display_observation("sharpness", values["sharpness"]), ("锐度", "100"))
            self.assertEqual(display_observation("dynamic_definition", values["dynamic_definition"]), ("动态清晰度", "关"))
            self.assertEqual(display_observation("response_time", values["response_time"]),
                             ("灰阶响应时间（设备设置）", "高速"))
            evidence = from_reply(reply, Scope.PICTURE, observed_at=datetime.now(timezone.utc),
                                  current_revision=revision).to_dict()
            self.assertFalse(set(details).intersection(field["field"] for field in evidence["fields"]))
        with patch("redmi_monitor.gpro_demo._SETTINGS", {
            **_SETTINGS, "picture_hue": "101", "picture_sharpness": "-1",
            "picture_dynamic_definition": "4",
        }):
            bridge.request("picture")
            self.assertFalse(set(details).intersection(reply_view(self.reply(bridge))[2]))
        self.assertEqual([cmd for kind, cmd, _ in peers[0].frames if kind == "req"],
                         ["setting.getBatch", "jni.batchGet", "setting.getBatch"] * 2)

    def test_ambient_light_operator_levels_preserve_raw_evidence_and_hide_invalid_fields(self):
        from datetime import datetime, timezone
        from redmi_monitor.gpro_demo import _SETTINGS
        from redmi_monitor.gpro_live_read import display_observation, reply_view
        from redmi_monitor.gpro_read_evidence import Scope, from_reply

        peers = []
        bridge = self.bridge(**{A: self.peer_factory(peers)})
        bridge.connect(A, 39876, PAIR)
        self.assertEqual(self.reply(bridge).state.connection, Connection.CONNECTED)
        for mode, brightness, temp, color, expected_fields, expected_labels, expected_raw in (
            (0, 0, 2, 3, {"light_mode", "light_illumination", "light_color_temp"},
             ["照明", "1/15", "6500 K"], 0),
            (2, 14, 0, 3, {"light_mode", "light_illumination", "light_color_value"},
             ["纯色", "15/15", "草地"], 14),
            (0, 15, -1, 3, {"light_mode"}, ["照明"], None),
            (2, -1, 2, 5, {"light_mode"}, ["纯色"], None),
            (4, 7, 2, 3, {"light_mode"}, ["关闭"], None),
            (7, 7, 2, 3, {"light_mode"}, ["未知模式（7）"], None),
        ):
            with self.subTest(mode=mode, brightness=brightness), patch("redmi_monitor.gpro_demo._SETTINGS", {
                **_SETTINGS, "atmosphere_light_switcher_pm2": mode,
                "atmosphere_light_illumination": brightness, "atmosphere_light_color_temp": temp,
                "atmosphere_light_color_value": color,
            }):
                stamp = bridge.request("light")
                reply = self.reply(bridge)
                values = reply_view(reply)[2]
                self.assertEqual(set(values), expected_fields)
                self.assertEqual([display_observation(k, v)[1] for k, v in values.items()], expected_labels)
                evidence = from_reply(reply, Scope.LIGHT, current_revision=stamp,
                                      observed_at=datetime(2001, 1, 1, tzinfo=timezone.utc)).to_dict()
                self.assertEqual(evidence["fields"][0]["observed"], expected_raw)
        self.assertEqual([cmd for kind, cmd, _ in peers[0].frames if kind == "req"],
                         ["setting.getBatch"] * 6)
    def test_supplemental_state_diagnostics_do_not_replace_canonical_values_or_evidence(self):
        from datetime import datetime, timezone
        from redmi_monitor.gpro_demo import _STATE
        from redmi_monitor.gpro_live_read import display_observation, reply_view
        from redmi_monitor.gpro_read_evidence import Scope, from_reply

        peers = []
        bridge = self.bridge(**{A: self.peer_factory(peers, caps={"jniExec": False})})
        bridge.connect(A, 39876, PAIR)
        self.assertEqual(self.reply(bridge).state.connection, Connection.CONNECTED)
        for state_fields, expected, canonical in (
            ({"max": 15, "volume": 7, "backlight": 25, "xiaomi_backlight": 28},
             {"volume_max": 15, "xiaomi_backlight": 28, "backlight_mirror_status": "mismatch"}, 25),
            ({"max": 15, "volume": 7, "backlight": 25, "xiaomi_backlight": 25},
             {"volume_max": 15, "xiaomi_backlight": 25, "backlight_mirror_status": "match"}, 25),
            ({"max": True, "volume": 7, "backlight": -1, "xiaomi_backlight": 31},
             {"xiaomi_backlight": 31, "backlight_mirror_status": "unknown"}, 31),
            ({"max": 6, "volume": 7, "backlight": -1, "xiaomi_backlight": "31"}, {}, 31),
        ):
            with self.subTest(fields=state_fields), patch("redmi_monitor.gpro_demo._STATE", {
                **_STATE, **state_fields,
            }):
                stamp = bridge.request("overview")
                reply = self.reply(bridge)
                values = reply_view(reply)[2]
                fields = {"volume_max", "xiaomi_backlight", "backlight_mirror_status"}
                self.assertEqual({k: v for k, v in values.items() if k in fields}, expected)
                self.assertEqual((values["backlight"], values["volume"]), (canonical, 7))
                evidence = from_reply(reply, Scope.OVERVIEW, current_revision=stamp,
                                      observed_at=datetime.now(timezone.utc)).to_dict()
                self.assertFalse(fields.intersection(row["field"] for row in evidence["fields"]))
        with patch("redmi_monitor.gpro_demo._STATE", {**_STATE, "volume": 7, "max": 15}):
            bridge.request("audio")
            values = reply_view(self.reply(bridge))[2]
            self.assertEqual(values["volume_max"], 15)
            self.assertNotIn("backlight_mirror_status", values)
        self.assertIn("非音量百分比", display_observation("volume_max", 15)[0])
        self.assertEqual(display_observation("backlight_mirror_status", "unknown")[1], "未能比对")
        self.assertIn("非实测亮度", display_observation("backlight_mirror_status", "mismatch")[0])
        self.assertEqual([cmd for kind, cmd, _ in peers[0].frames if kind == "req"],
                         ["setting.getBatch", "state", "setting.getBatch"] * 4 + ["state"])
