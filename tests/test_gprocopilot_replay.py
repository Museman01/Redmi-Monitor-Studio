"""Offline v1.0.6 wire replay: fabricated credentials and no sockets."""
import asyncio
import hashlib
import hmac
import json
import unittest
from unittest.mock import patch
from redmi_monitor.gprocopilot import (
    AgentAuthenticationError, AgentClient, AgentError, AgentProtocolError,
    AgentUnsupported, Credentials,
)

DEVICE = "1a"*16
TOKEN = bytes(range(32)).hex()
NONCE = bytes(range(32,64)).hex()
PROOF = "62215de7bddcea7e2c4047ff6bb94f8d18262fc8b3f3648134bb7d44158ff84d"
TARGET = ("192.0.2.20", 39876)
HELLO = {"t":"hello","v":3,"deviceId":DEVICE,"nonce":NONCE,
         "caps":{"versionCode":12,"videoSignal":1}}
EVENT = {"t":"ev","ev":"state","b":{"seq":3,"ts":1000,"source":"device",
         "values":{"volume":55,"muted":False,"backlight":70}}}

class Replay:
    def __init__(self, greeting=None, *, auth_ok=True):
        self.reader = asyncio.StreamReader(limit=1024*1024+1)
        self.auth_ok = auth_ok
        self.transcript = []
        self.closed = self.authed = False
        self.replies = {"ping":{"pong":1},"subscribe":{},
                        "state":{"volume":42,"muted":False,"backlight":31,"desktopActive":True},
                        "video.info":{"hdrType":5,"isHDR":True}}
        if isinstance(greeting, bytes):
            self.reader.feed_data(greeting)
        else:
            self.feed(HELLO if greeting is None else greeting)

    async def open_connection(self, host, port, **kwargs):
        assert (host, port) == TARGET, "replay must not use a real host"
        return self.reader, self

    def feed(self, frame):
        self.reader.feed_data(json.dumps(frame,separators=(",",":")).encode()+b"\n")

    def write(self, payload):
        if self.closed:
            raise ConnectionError("replay closed")
        frame = json.loads(payload)
        self.transcript.append(frame)
        if frame.get("t") == "auth" and not self.authed:
            assert frame == {"t":"auth","proof":PROOF}
            self.authed = self.auth_ok
            self.feed({"t":"auth","ok":self.auth_ok})
            return
        assert self.authed and frame.get("t") == "req"
        assert type(frame.get("id")) is int and frame["id"] > 0
        assert isinstance(frame.get("p"),dict)
        assert frame["cmd"] in self.replies, "unexpected or mutating command in read-only replay"
        body = self.replies[frame["cmd"]]
        if body is not None:
            self.feed({"t":"res","id":frame["id"],"ok":True,"b":body})

    async def drain(self):
        await asyncio.sleep(0)

    def close(self):
        self.closed = True
        self.reader.feed_eof()

    async def wait_closed(self):
        pass

    def is_closing(self):
        return self.closed

    def requests(self, command):
        return [f for f in self.transcript if f.get("cmd") == command]

class PythonClientContract(unittest.IsolatedAsyncioTestCase):
    def client(self, peer):
        scope = patch("asyncio.open_connection",peer.open_connection)
        scope.start()
        self.addCleanup(scope.stop)
        client = AgentClient(*TARGET, Credentials(DEVICE,TOKEN))
        self.addAsyncCleanup(client.close)
        return client

    def test_fixed_proof(self):
        self.assertEqual(hmac.new(bytes.fromhex(TOKEN),bytes.fromhex(NONCE),hashlib.sha256).hexdigest(),PROOF)

    async def test_generation_advances_only_after_successful_auth(self):
        peers = iter((Replay(), Replay(auth_ok=False), Replay()))

        async def connect(*args, **kwargs):
            return await next(peers).open_connection(*args, **kwargs)

        client = AgentClient(*TARGET, Credentials(DEVICE, TOKEN), connector=connect)
        self.addAsyncCleanup(client.close)
        self.assertEqual(client.generation, 0)
        await client.connect()
        await client.connect()
        self.assertEqual(client.generation, 1)
        await client.close()
        with self.assertRaises(AgentAuthenticationError):
            await client.connect()
        self.assertEqual(client.generation, 1)
        await client.connect()
        self.assertEqual(client.generation, 2)

    async def test_reads_and_desktop(self):
        peer = Replay()
        client = self.client(peer)
        await client.connect()
        await client.ping()
        state = await client.read_state(include_desktop=True)
        self.assertEqual((state.volume,state.muted,state.backlight),(42,False,31))
        self.assertIs(state.desktop_active,True)
        self.assertEqual(peer.requests("state")[0]["p"],{"desktop":True})
        await client.video_signal_info()
        self.assertEqual(peer.requests("video.info")[0]["p"],{})

    async def test_bad_hello_never_receives_proof(self):
        cases = [({**HELLO,"deviceId":"ff"*16},AgentAuthenticationError),
                 ({**HELLO,"v":2},AgentAuthenticationError),
                 (b"not JSON\n",AgentProtocolError),
                 ({"t":"hello","v":3,"error":"unpaired"},AgentAuthenticationError)]
        for greeting, error in cases:
            with self.subTest(greeting=greeting):
                peer = Replay(greeting)
                client = self.client(peer)
                with self.assertRaises(error):
                    await client.connect()
                self.assertEqual(peer.transcript,[])
                self.assertTrue(peer.closed)

    async def test_auth_rejection(self):
        peer = Replay(auth_ok=False)
        client = self.client(peer)
        with self.assertRaises(AgentAuthenticationError):
            await client.connect()
        self.assertEqual([f["t"] for f in peer.transcript],["auth"])
        self.assertTrue(peer.closed)

    async def test_legacy_capability_blocks_video_wire_call(self):
        peer = Replay({**HELLO,"caps":{"versionCode":10,"versionName":"1.9"}})
        client = self.client(peer)
        await client.connect()
        with self.assertRaises(AgentUnsupported):
            await client.video_signal_info()
        self.assertEqual(peer.requests("video.info"),[])
        await client.ping()

    async def test_unknown_event_does_not_break_subscription(self):
        peer = Replay()
        client = self.client(peer)
        await client.connect()
        await client.subscribe_state()
        self.assertEqual(peer.requests("subscribe")[0]["p"],{"keys":["volume","backlight"]})
        peer.feed({"t":"ev","ev":"future","b":{}})
        peer.feed(EVENT)
        event = await client.next_state_event(timeout=1)
        self.assertEqual((event.seq,event.source,event.state.volume,event.state.muted,
                          event.state.backlight),(3,"device",55,False,70))

    async def test_late_reply_does_not_drop_session(self):
        peer = Replay()
        peer.replies["state"] = None
        client = self.client(peer)
        await client.connect()
        with self.assertRaises(asyncio.TimeoutError):
            await client._request("state",{},0.02)
        peer.feed({"t":"res","id":peer.requests("state")[0]["id"],"ok":True,"b":{"volume":90}})
        await client.ping()
        self.assertTrue(client.connected)

    async def test_explicit_reply_wait_cancel_retires_only_old_request_id(self):
        class WaitingReplay(Replay):
            def __init__(self):
                super().__init__()
                self.replies["state"] = None
                self.past_drain = asyncio.Event()

            async def drain(self):
                await super().drain()
                if self.requests("state"):
                    self.past_drain.set()

        peer = WaitingReplay()
        client = self.client(peer)
        await client.connect()
        pending = asyncio.create_task(client.read_state())
        await asyncio.wait_for(peer.past_drain.wait(), 1)
        # Let the public request settle into the response wait, not the
        # writer-drain phase which intentionally retires the stream on abort.
        for _ in range(4):
            await asyncio.sleep(0)
        cancelled_id = peer.requests("state")[0]["id"]
        pending.cancel()
        with self.assertRaises(asyncio.CancelledError):
            await pending
        self.assertTrue(client.connected)
        peer.feed({"t": "res", "id": cancelled_id, "ok": True, "b": {"volume": 96}})
        peer.replies["state"] = {"volume": 42, "muted": False}
        fresh = await client.read_state()
        self.assertEqual(fresh.volume, 42)
        self.assertGreater(peer.requests("state")[-1]["id"], cancelled_id)
        self.assertTrue(client.connected)

    async def test_close_does_not_deliver_queued_events(self):
        peer = Replay()
        client = self.client(peer)
        await client.connect()
        peer.feed(EVENT)
        await client.ping()
        await client.close()
        with self.assertRaises(AgentError):
            await client.next_state_event(timeout=0.1)

if __name__ == "__main__":
    unittest.main()

