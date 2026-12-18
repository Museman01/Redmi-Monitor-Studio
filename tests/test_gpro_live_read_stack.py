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
        peers = []
        bridge = self.bridge(**{A: self.peer_factory(peers, caps={"jniExec": False})})
        bridge.connect(A, 39876, PAIR)
        self.assertEqual(self.reply(bridge).state.connection, Connection.CONNECTED)
        for page in ("picture", "audio", "game"):
            bridge.request(page)
            state = self.reply(bridge).state
            self.assertEqual(state.selected, page)
            self.assertNotIn("signal_is_hdr", state.page.values)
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
        bridge.request("audio")
        recovered = self.reply(bridge).state.page
        self.assertEqual(recovered.values["dap_dialogue_enhance"], 1)
        self.assertNotIn("sound_effect", recovered.unavailable)

    def test_new_page_does_not_wait_for_superseded_read_on_same_session(self):
        peers = []
        bridge = self.bridge(**{A: self.peer_factory(peers, block=True)})
        generation, _ = bridge.connect(A, 39876, PAIR)
        self.assertEqual(self.reply(bridge).state.connection, Connection.CONNECTED)
        bridge.request("picture")
        self.assertTrue(peers[0].started.wait(2))
        stamp = bridge.request("audio")
        result = self.reply(bridge)
        self.assertEqual((result.generation, result.revision), stamp)
        self.assertEqual(result.generation, generation)
        self.assertEqual(result.state.selected, "audio")
        self.assertEqual(result.state.page.values["volume"], 42)
        self.assertEqual(len(peers), 1)
        self.assertFalse(peers[0].closed.is_set())

    def test_page_superseded_during_queued_frame_drain_keeps_one_session(self):
        peers = []

        class DrainFixture(RecordingAgent):
            async def drain(self):
                if self.frames[-1][1] == "setting.getBatch":
                    self.started.set()
                    await asyncio.Event().wait()

        def create():
            peer = DrainFixture()
            peers.append(peer)
            return peer

        bridge = self.bridge(**{A: create})
        bridge.connect(A, 39876, PAIR)
        self.assertEqual(self.reply(bridge).state.connection, Connection.CONNECTED)
        bridge.request("picture")
        self.assertTrue(peers[0].started.wait(2))
        stamp = bridge.request("audio")
        result = self.reply(bridge)
        self.assertEqual((result.generation, result.revision), stamp)
        self.assertEqual(result.state.connection, Connection.CONNECTED)
        self.assertEqual(result.state.page.values["volume"], 42)
        self.assertEqual(len(peers), 1)
        self.assertFalse(peers[0].closed.is_set())

    def test_actual_drain_failure_still_drops_transport(self):
        peers = []

        class FailingDrain(RecordingAgent):
            async def drain(self):
                if self.frames[-1][1] == "setting.getBatch":
                    raise OSError("offline simulated transport failure")

        def create():
            peer = FailingDrain()
            peers.append(peer)
            return peer

        bridge = self.bridge(**{A: create})
        bridge.connect(A, 39876, PAIR)
        self.assertEqual(self.reply(bridge).state.connection, Connection.CONNECTED)
        bridge.request("picture")
        result = self.reply(bridge)
        self.assertEqual(result.state.connection, Connection.DISCONNECTED)
        self.assertTrue(peers[0].closed.wait(1))

    def test_late_retired_reply_cannot_complete_the_selected_page(self):
        peers = []

        class LateReplyFixture(RecordingAgent):
            retired_id = None
            late_reply_sent = False

            def write(self, data):
                frame = json.loads(data)
                command = frame.get("cmd")
                if command == "setting.getBatch":
                    self.retired_id = frame["id"]
                elif command == "state" and self.retired_id is not None:
                    # Deliberately plausible Audio values, but the obsolete
                    # request ID. The next frame holds the actual Audio state.
                    self._feed({"t": "res", "id": self.retired_id, "ok": True,
                                "b": {"volume": 99, "muted": True}})
                    self.late_reply_sent = True
                super().write(data)

        def create():
            peer = LateReplyFixture(block=True)
            peers.append(peer)
            return peer

        bridge = self.bridge(**{A: create})
        generation, _ = bridge.connect(A, 39876, PAIR)
        self.assertEqual(self.reply(bridge).state.connection, Connection.CONNECTED)
        bridge.request("picture")
        self.assertTrue(peers[0].started.wait(2))
        stamp = bridge.request("audio")
        reply = self.reply(bridge)
        self.assertTrue(peers[0].late_reply_sent)
        self.assertEqual((reply.generation, reply.revision), stamp)
        self.assertEqual(reply.generation, generation)
        self.assertEqual(reply.state.selected, "audio")
        self.assertEqual(reply.state.page.values["volume"], 42)
        self.assertIs(reply.state.page.values["muted"], False)
        self.assertFalse(peers[0].closed.is_set())
