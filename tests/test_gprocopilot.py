"""Loopback-only tests for the Python GProCopilot parity milestone."""
import asyncio
import hmac
import json
import unittest

from redmi_monitor.gprocopilot import (
    AgentAuthenticationError, AgentClient, AgentError, AgentProtocolError,
    AgentUnsupported, Credentials, DeviceState, SoundEffectState,
    StateEvent, VideoSignalInfo,
)

_DEVICE = "cd" * 16
_TOKEN = bytes(range(32)).hex()
_NONCE = bytes(range(32, 64)).hex()
# GProCopilotTests/AgentAuthTests.swift, v1.0.6.
_PROOF = "62215de7bddcea7e2c4047ff6bb94f8d18262fc8b3f3648134bb7d44158ff84d"


async def send(writer, frame):
    writer.write(json.dumps(frame).encode("utf-8") + b"\r\n")
    await writer.drain()


class AgentClientTests(unittest.IsolatedAsyncioTestCase):
    async def run_session(self, flow, *, hello=None, auth_ok=True):
        records = []
        errors = []
        stopped = asyncio.Event()

        async def on_connection(reader, writer):
            try:
                await send(writer, hello if hello is not None else {
                    "v": 3, "deviceId": _DEVICE, "nonce": _NONCE,
                    "caps": {"videoSignal": True, "soundEffect": 1, "systemSettings": True,
                             "stateEvents": True, "jniExec": True},
                })
                auth = await reader.readline()
                records.append(auth)
                if auth:
                    if json.loads(auth) != {"t": "auth", "proof": _PROOF}:
                        raise AssertionError("unexpected auth")
                    await send(writer, {"ok": auth_ok})
                    if auth_ok:
                        await flow(reader, writer)
            except Exception as error:
                errors.append(error)
            finally:
                writer.close()
                await writer.wait_closed()
                stopped.set()

        server = await asyncio.start_server(on_connection, "127.0.0.1", 0)
        port = server.sockets[0].getsockname()[1]
        client = AgentClient("127.0.0.1", port, Credentials(_DEVICE, _TOKEN))

        async def close():
            await client.close()
            server.close()
            await server.wait_closed()
            await asyncio.wait_for(stopped.wait(), 2)
            if errors:
                raise errors[0]

        self.addAsyncCleanup(close)
        return client, records

    def test_upstream_fixed_vectors_and_secret_repr(self):
        self.assertEqual(hmac.digest(bytes.fromhex(_TOKEN), bytes.fromhex(_NONCE), "sha256").hex(), _PROOF)
        self.assertEqual(hmac.digest(b"Jefe", b"what do ya want for nothing?", "sha256").hex(),
                         "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843")
        self.assertNotIn(_TOKEN, repr(Credentials(_DEVICE, _TOKEN)))
        with self.assertRaises(ValueError):
            Credentials(_DEVICE, "EF" * 32)

    async def test_typed_reads_events_and_wire_format(self):
        expected = [
            ("ping", {}, {}),
            ("state", {"desktop": True}, {"volume": 42, "muted": False, "backlight": 31,
                                         "desktopActive": True}),
            ("subscribe", {"keys": ["volume", "backlight"]}, {}),
            ("video.info", {}, {"hdrType": 2}),
            ("setting.get", {"key":"picture_mode","ns":"system"}, {"value": True}),
            ("setting.getBatch", {"keys":["picture_mode"],"ns":"global"},
             {"values":{"picture_mode":2,"omitted":None}}),
            ("jni.batchGet", {"keys":["g_video__picture_mode"]}, {"values":{"g_video__picture_mode":"2"}}),
            ("soundEffectGet", {}, {"activeModeId": 1, "dapSurround": 0, "dapDialogueEnhance": 2,
                                   "dapBassEnhance": 3, "eqLevels": [0, -1, 0, 1, 2], "outputDevice": 0}),
        ]

        async def flow(reader, writer):
            for ident, (cmd, params, body) in enumerate(expected, 1):
                self.assertEqual(json.loads(await reader.readline()),
                                 {"t":"req","id":ident,"cmd":cmd,"p":params})
                await send(writer, {"t":"res","id":ident,"ok":True,"b":body})
                if cmd == "subscribe":
                    await send(writer, {"t":"ev","ev":"state","b":{
                        "seq": 2,"ts":1,"source":"test","values":{"volume":99,"muted":False}}})
            await reader.read()

        client, records = await self.run_session(flow)
        await client.connect()
        self.assertGreaterEqual(await client.ping(), 0)
        self.assertEqual(await client.read_state(include_desktop=True), DeviceState(42, False, 31, True))
        await client.subscribe_state()
        self.assertEqual(await client.next_state_event(), StateEvent(2, 1, "test", DeviceState(99, False)))
        self.assertEqual(await client.video_signal_info(), VideoSignalInfo(2, True))
        self.assertEqual(await client.read_setting("picture_mode", namespace="system"), "1")
        self.assertEqual(await client.read_settings(["picture_mode"]), {"picture_mode":"2"})
        self.assertEqual(await client.read_jni_settings(["g_video__picture_mode"]), {"g_video__picture_mode":"2"})
        self.assertEqual(await client.read_sound_effect(), SoundEffectState(1,0,2,3,(0,-1,0,1,2),0))
        with self.assertRaises(AgentUnsupported):
            await client._request("source.switch", {}, 1)
        self.assertEqual(len(records), 1)

    async def test_wrong_device_never_receives_auth(self):
        async def flow(reader, writer):
            self.fail("unexpected request after wrong device identity")

        client, records = await self.run_session(flow, hello={
            "v":3,"deviceId":"ff"*16,"nonce":_NONCE,
        })
        with self.assertRaises(AgentAuthenticationError):
            await client.connect()
        self.assertFalse(client.connected)
        await asyncio.sleep(0)
        self.assertFalse(any(records))

    async def test_auth_refusal_leaves_client_disconnected(self):
        async def flow(reader, writer):
            self.fail("unexpected request after auth rejected")

        client, _ = await self.run_session(flow, auth_ok=False)
        with self.assertRaises(AgentAuthenticationError):
            await client.connect()
        self.assertFalse(client.connected)

    async def test_capabilities_block_optional_reads(self):
        async def flow(reader, writer):
            self.assertEqual(await reader.read(), b"")

        client, _ = await self.run_session(flow, hello={
            "v":3,"deviceId":_DEVICE,"nonce":_NONCE,"caps":{"jniExec":False},
        })
        await client.connect()
        for read in (client.video_signal_info(), client.read_sound_effect(), client.read_jni_settings(["a"])):
            with self.assertRaises(AgentUnsupported):
                await read

    async def test_failed_transact_and_malformed_frame(self):
        async def flow(reader, writer):
            self.assertEqual(json.loads(await reader.readline())["cmd"], "state")
            await send(writer, {"t":"res","id":1,"ok":True,"b":{"transact":False}})
            self.assertEqual(json.loads(await reader.readline())["cmd"], "ping")
            await send(writer, {"t":"res","id":True,"ok":True})
            await reader.read()

        client, _ = await self.run_session(flow)
        await client.connect()
        with self.assertRaisesRegex(AgentError, "did not execute"):
            await client.read_state()
        with self.assertRaises(AgentProtocolError):
            await client.ping()
        self.assertFalse(client.connected)


if __name__ == "__main__":
    unittest.main()
