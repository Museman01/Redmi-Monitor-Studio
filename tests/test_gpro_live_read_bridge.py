import asyncio
from threading import Event, get_ident
import time
import unittest

from redmi_monitor.gpro_live_read_bridge import LiveReadBridge
from redmi_monitor.gprocopilot import Credentials


class Fixture:
    def __init__(self):
        self.calls = []
        self.started = Event()
        self.done = Event()
        self.block_page = False
        self.fail = False

    async def connect(self):
        self.calls.append(("connect", get_ident()))
        if self.fail:
            raise RuntimeError("DO NOT PUBLISH SECRET")

    async def request(self, page=None):
        self.calls.append((page, get_ident()))
        self.started.set()
        if self.block_page:
            await asyncio.Event().wait()

    async def disconnect(self):
        self.calls.append(("disconnect", get_ident()))
        self.done.set()


class BridgeTests(unittest.TestCase):
    def setUp(self):
        self.peer = Fixture()
        self.factory_calls = []
        def factory(host, port, credentials):
            self.factory_calls.append((host, port, credentials.device_id, get_ident()))
            return self.peer
        self.bridge = LiveReadBridge(factory)
        self.addCleanup(self.cleanup_bridge)
        self.credentials = Credentials("0" * 32, "1" * 64)

    def cleanup_bridge(self):
        self.bridge.close()
        self.assertTrue(self.bridge.wait_closed(2))

    def replies(self):
        deadline = time.monotonic() + 2
        while time.monotonic() < deadline:
            found = self.bridge.poll()
            if found:
                return found
            time.sleep(.005)
        self.fail("worker did not reply")

    def connect(self):
        return self.bridge.connect("192.168.1.50", 39876, self.credentials)

    def test_explicit_pairing_and_page_on_worker(self):
        self.assertEqual(self.factory_calls, [])
        with self.assertRaises(ValueError):
            self.bridge.connect("192.168.1.50", 39876, None)
        generation, revision = self.connect()
        reply, = self.replies()
        self.assertEqual((reply.generation, reply.revision, reply.action), (generation, revision, "connect"))
        gid, rid = self.bridge.request("audio")
        reply, = self.replies()
        self.assertEqual((reply.generation, reply.revision, reply.action), (gid, rid, "page"))
        self.assertEqual([c[0] for c in self.peer.calls], ["connect", "audio"])
        self.assertEqual({c[1] for c in self.peer.calls}, {self.factory_calls[0][3]})
        self.assertNotEqual(self.peer.calls[0][1], get_ident())

    def test_disconnect_discards_old_generation_replies(self):
        self.connect()
        self.replies()
        self.bridge.request("audio")
        self.assertTrue(self.peer.started.wait(2))
        gen, rev = self.bridge.disconnect()
        reply, = self.replies()
        self.assertEqual((reply.generation, reply.revision, reply.action), (gen, rev, "disconnect"))
        self.assertTrue(self.peer.done.is_set())

    def test_closed_worker_cancels_pending_page_and_closes_controller(self):
        self.peer.block_page = True
        self.connect()
        self.replies()
        self.bridge.request("audio")
        self.assertTrue(self.peer.started.wait(2))
        self.bridge.close()
        self.assertTrue(self.bridge.wait_closed(2))
        self.assertTrue(self.peer.done.is_set())
        self.assertEqual(self.bridge.poll(), ())
        with self.assertRaises(RuntimeError):
            self.bridge.request("picture")

    def test_exception_is_redacted(self):
        self.peer.fail = True
        self.connect()
        reply, = self.replies()
        self.assertEqual(reply.error, "connect_failed")
        self.assertNotIn("SECRET", repr(reply))
        self.assertNotIn(self.credentials.token, repr(reply))

    def test_explicit_disconnect_interrupts_a_blocked_page(self):
        self.peer.block_page = True
        self.connect()
        self.replies()
        self.bridge.request("audio")
        self.assertTrue(self.peer.started.wait(2))
        gen, rev = self.bridge.disconnect()
        reply, = self.replies()
        self.assertEqual((reply.action, reply.generation, reply.revision), ("disconnect", gen, rev))
        self.assertTrue(self.peer.done.is_set())

    def test_superseded_connect_never_creates_second_session_after_old_close(self):
        self.connect()
        self.replies()
        started, release = Event(), Event()
        original = self.peer.disconnect

        async def blocking_close():
            started.set()
            while not release.is_set():
                await asyncio.sleep(.002)
            await original()

        self.peer.disconnect = blocking_close
        try:
            self.bridge.connect("192.168.1.51", 39876, self.credentials)
            self.assertTrue(started.wait(2))
            generation, revision = self.bridge.disconnect()
        finally:
            release.set()
        reply, = self.replies()
        self.assertEqual((reply.action, reply.generation, reply.revision), ("disconnect", generation, revision))
        self.assertEqual([f[0] for f in self.factory_calls], ["192.168.1.50"])
        self.assertEqual([event[0] for event in self.peer.calls], ["connect", "disconnect"])
