"""Authenticated GProCopilot Agent v3 read client (Python parity milestone).

Ported from GProCopilot v1.0.6, copyright (c) 2026 silenceLee (MIT).
See third_party/gprocopilot/LICENSE and UPSTREAM.md for provenance.
"""
from __future__ import annotations

import asyncio
from dataclasses import dataclass, field
import hmac
import json
import re
import time
from typing import Any, Awaitable, Callable, Protocol, TypeVar

MAX_LINE_BYTES = 1024 * 1024
_READ_COMMANDS = frozenset({
    "ping", "state", "subscribe", "setting.get", "setting.getBatch",
    "jni.batchGet", "video.info", "soundEffectGet",
})
_MAX_ID = (1 << 63) - 1


_T = TypeVar("_T")


def _discard_result(future: asyncio.Future) -> None:
    if not future.cancelled():
        future.exception()


async def _wait_read_operation(
    awaitable: Awaitable[_T], timeout: float,
    *, cancelled_failure: Callable[[], None] | None = None,
) -> _T:
    """Bound a read await without the older wait_for cancellation/result race."""
    future = asyncio.ensure_future(awaitable)
    try:
        done, _ = await asyncio.wait({future}, timeout=timeout)
        if not done:
            raise asyncio.TimeoutError()
        if future.cancelled():
            # The inner writer/reply ending is not external page cancellation.
            raise AgentError("agent read operation cancelled internally")
        return future.result()
    except asyncio.CancelledError:
        # Cancellation must win for the caller, but a coincident proven drain
        # failure still invalidates the writer before another request uses it.
        if (cancelled_failure is not None and future.done() and
                not future.cancelled() and future.exception() is not None):
            cancelled_failure()
        raise
    finally:
        if future.done():
            _discard_result(future)
        else:
            future.add_done_callback(_discard_result)
            future.cancel()


class AgentError(Exception):
    """Agent refused, disconnected, or returned invalid data."""


class AgentProtocolError(AgentError):
    pass


class AgentAuthenticationError(AgentError):
    pass


class AgentUnsupported(AgentError):
    pass


@dataclass(frozen=True)
class Credentials:
    device_id: str
    token: str = field(repr=False)

    def __post_init__(self) -> None:
        for value, width in ((self.device_id, 32), (self.token, 64)):
            if not isinstance(value, str) or not re.fullmatch(rf"[0-9a-f]{{{width}}}", value):
                raise ValueError("invalid lowercase hexadecimal pairing credentials")


def _integer(value: Any) -> int | None:
    return value if type(value) is int else None


def _boolean(value: Any) -> bool | None:
    return value if type(value) is bool else None


def _is_flag(value: Any) -> bool:
    return value is True or (type(value) is int and value == 1)


@dataclass(frozen=True)
class DeviceState:
    volume: int | None = None
    muted: bool | None = None
    backlight: int | None = None
    desktop_active: bool | None = None

    @classmethod
    def parse(cls, body: dict[str, Any]) -> DeviceState:
        return cls(_integer(body.get("volume")), _boolean(body.get("muted")),
                   _integer(body.get("backlight")), _boolean(body.get("desktopActive")))


@dataclass(frozen=True)
class StateEvent:
    seq: int
    ts: int
    source: str
    state: DeviceState


@dataclass(frozen=True)
class VideoSignalInfo:
    hdr_type: int
    is_hdr: bool


@dataclass(frozen=True)
class SoundEffectState:
    active_mode_id: int
    surround: int
    dialogue_enhance: int
    bass_enhance: int
    eq_levels: tuple[int, ...]
    output_device: int


class AgentConnector(Protocol):
    """Injected line transport for deterministic offline acceptance."""
    def __call__(self, host: str, port: int, *, limit: int) -> Awaitable[
        tuple[asyncio.StreamReader, asyncio.StreamWriter]
    ]: ...


class AgentClient:
    """Explicit authorized paired endpoint only. No scanning or writes.

    Reconnect is explicit. Create a new client to change endpoint or device.
    """
    def __init__(self, host: str, port: int, credentials: Credentials,
                 *, connector: AgentConnector | None = None):
        if not isinstance(host, str) or not host.strip() or host != host.strip():
            raise ValueError("invalid agent host")
        if type(port) is not int or not 0 < port <= 65535:
            raise ValueError("invalid agent port")
        self._host, self._port, self._credentials = host, port, credentials
        self._connector = connector
        self._reader: asyncio.StreamReader | None = None
        self._writer: asyncio.StreamWriter | None = None
        self._reader_task: asyncio.Task[None] | None = None
        self._generation = 0
        self._pending: dict[int, asyncio.Future[dict[str, Any]]] = {}
        self._events: asyncio.Queue[StateEvent | None] = asyncio.Queue(maxsize=128)
        self._lifecycle = asyncio.Lock()
        self._send = asyncio.Lock()
        self._caps: dict[str, Any] | None = None
        self._next_id = 1
        self._last_seq = -1

    @property
    def generation(self) -> int:
        """Sequence number of the last successfully authenticated connection."""
        return self._generation

    @property
    def connected(self) -> bool:
        return self._writer is not None and not self._writer.is_closing()

    def capability(self, key: str) -> bool:
        if not self.connected:
            return False
        # Upstream treats older absent-capability envelopes as provisional full support.
        if self._caps is None:
            return True
        optional = {"soundEffect", "usbCControl", "systemSettings", "videoSignal", "frontSightRefresh"}
        return _is_flag(self._caps.get(key, key not in optional))

    def _require(self, key: str) -> None:
        if not self.connected:
            raise AgentError("agent is not connected")
        if not self.capability(key):
            raise AgentUnsupported(key)

    @staticmethod
    async def _read_object(reader: asyncio.StreamReader) -> dict[str, Any]:
        def unique_object(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
            result: dict[str, Any] = {}
            for key, value in pairs:
                if key in result:
                    raise ValueError("duplicate JSON member")
                result[key] = value
            return result

        def reject_constant(_name: str) -> None:
            raise ValueError("non-finite JSON value")

        try:
            packet = await reader.readuntil(b"\n")
            line = packet[:-1].removesuffix(b"\r")
            if len(line) > MAX_LINE_BYTES:
                raise AgentProtocolError("agent frame exceeds line limit")
            frame = json.loads(line.decode("utf-8"),
                               object_pairs_hook=unique_object, parse_constant=reject_constant)
        except (asyncio.LimitOverrunError, UnicodeError, ValueError, RecursionError) as error:
            raise AgentProtocolError("malformed agent frame") from error
        except asyncio.IncompleteReadError as error:
            raise AgentProtocolError("truncated agent frame") from error
        if not isinstance(frame, dict):
            raise AgentProtocolError("expected agent JSON object")
        return frame

    @staticmethod
    def _queue_object(writer: asyncio.StreamWriter, obj: dict[str, Any]) -> None:
        data = json.dumps(obj, ensure_ascii=False, allow_nan=False,
                          separators=(",", ":")).encode("utf-8")
        if len(data) > MAX_LINE_BYTES:
            raise AgentProtocolError("request exceeds line limit")
        writer.write(data + b"\n")

    @classmethod
    async def _write_object(cls, writer: asyncio.StreamWriter, obj: dict[str, Any]) -> None:
        cls._queue_object(writer, obj)
        await asyncio.wait_for(writer.drain(), 5.0)

    async def connect(self) -> None:
        async with self._lifecycle:
            if self.connected:
                return
            reader, writer = await asyncio.wait_for(
                (self._connector or asyncio.open_connection)(
                    self._host, self._port, limit=MAX_LINE_BYTES + 1), 5.0)
            try:
                hello = await asyncio.wait_for(self._read_object(reader), 5.0)
                if hello.get("error") == "unpaired":
                    raise AgentAuthenticationError("agent has not been paired")
                ident = hello.get("deviceId")
                if (_integer(hello.get("v")) != 3 or not isinstance(ident, str)
                        or not re.fullmatch("[0-9a-f]{32}", ident)
                        or not hmac.compare_digest(ident, self._credentials.device_id)):
                    raise AgentAuthenticationError("agent version or device does not match pairing")
                nonce = hello.get("nonce")
                if not isinstance(nonce, str) or not re.fullmatch("[0-9a-f]{64}", nonce):
                    raise AgentProtocolError("invalid agent nonce")
                proof = hmac.digest(bytes.fromhex(self._credentials.token),
                                    bytes.fromhex(nonce), "sha256").hex()
                await self._write_object(writer, {"t": "auth", "proof": proof})
                response = await asyncio.wait_for(self._read_object(reader), 5.0)
                if response.get("ok") is not True:
                    raise AgentAuthenticationError("agent rejected authentication")
            except BaseException:
                writer.close()
                raise
            if isinstance(hello.get("caps"), dict):
                self._caps = hello["caps"]
            else:
                self._caps = None
            self._reader, self._writer = reader, writer
            self._next_id, self._last_seq = 1, -1
            self._events = asyncio.Queue(maxsize=128)
            self._generation += 1
            self._reader_task = asyncio.create_task(self._read_loop(reader, writer))

    def _drop(self, writer: asyncio.StreamWriter, error: AgentError) -> None:
        writer.close()
        if self._writer is not writer:
            return
        self._reader = self._writer = None
        self._caps = None
        for pending in self._pending.values():
            if not pending.done():
                pending.set_exception(error)
        self._pending.clear()
        # Subscribers must not consume queued values from a closed generation.
        while not self._events.empty():
            self._events.get_nowait()
        self._events.put_nowait(None)

    async def close(self) -> None:
        async with self._lifecycle:
            writer, task = self._writer, self._reader_task
            self._reader_task = None
            if writer is not None:
                self._drop(writer, AgentError("agent connection closed"))
            if task is not None and not task.done():
                task.cancel()
                await asyncio.gather(task, return_exceptions=True)
            if writer is not None:
                try:
                    await asyncio.wait_for(writer.wait_closed(), 1.0)
                except (OSError, asyncio.TimeoutError):
                    pass

    async def _read_loop(self, reader: asyncio.StreamReader, writer: asyncio.StreamWriter) -> None:
        try:
            while self._writer is writer:
                frame = await self._read_object(reader)
                kind, body = frame.get("t"), frame.get("b")
                if kind == "res":
                    ident, ok = _integer(frame.get("id")), _boolean(frame.get("ok"))
                    if ident is None or ident < 1 or ident > _MAX_ID or ok is None:
                        raise AgentProtocolError("invalid agent response")
                    pending = self._pending.pop(ident, None)
                    if pending is None or pending.done():
                        continue
                    if not ok:
                        pending.set_exception(AgentError("agent rejected read request"))
                    else:
                        body = body if isinstance(body, dict) else {}
                        transact = body.get("transact")
                        if transact is False or (type(transact) is int and transact == 0):
                            pending.set_exception(AgentError("agent did not execute read request"))
                        else:
                            pending.set_result(body)
                elif kind == "ev" and frame.get("ev") == "state" and isinstance(body, dict):
                    seq, ts, source = _integer(body.get("seq")), _integer(body.get("ts")), body.get("source")
                    if (seq is None or seq < 0 or seq <= self._last_seq or ts is None or ts < 0
                            or not isinstance(source, str) or not source):
                        continue
                    values = body.get("values")
                    event = StateEvent(seq, ts, source, DeviceState.parse(values if isinstance(values, dict) else {}))
                    self._last_seq = seq
                    if self._events.full():
                        self._events.get_nowait()
                    self._events.put_nowait(event)
                elif not isinstance(kind, str):
                    raise AgentProtocolError("missing agent frame type")
        except asyncio.CancelledError:
            raise
        except (OSError, AgentError) as error:
            self._drop(writer, error if isinstance(error, AgentError) else AgentError("agent transport closed"))

    async def _request(self, command: str, params: dict[str, Any], timeout: float) -> dict[str, Any]:
        if command not in _READ_COMMANDS:
            raise AgentUnsupported("only read operations are enabled")
        async with self._send:
            writer = self._writer
            if not self.connected or writer is None:
                raise AgentError("agent is not connected")
            ident = self._next_id
            if ident >= _MAX_ID:
                raise AgentError("request identifier space exhausted; reconnect")
            self._next_id += 1
            pending = asyncio.get_running_loop().create_future()
            self._pending[ident] = pending
            queued = False
            try:
                self._queue_object(writer, {"t": "req", "id": ident, "cmd": command, "p": params})
                queued = True
                await _wait_read_operation(
                    writer.drain(), 5.0,
                    cancelled_failure=lambda: self._drop(
                        writer, AgentError("agent write transport interrupted")),
                )
            except BaseException as error:
                self._pending.pop(ident, None)
                if pending.done() and not pending.cancelled():
                    pending.exception()
                else:
                    pending.cancel()
                # StreamWriter.write queued the whole delimited read frame
                # synchronously; cancellation of the drain only retires its reply.
                # Transport errors/timeouts still terminate the session.
                if not (queued and isinstance(error, asyncio.CancelledError)):
                    self._drop(writer, AgentError("agent write transport interrupted"))
                raise
        try:
            return await _wait_read_operation(pending, timeout)
        finally:
            if self._pending.get(ident) is pending:
                self._pending.pop(ident)

    async def ping(self) -> float:
        before = time.monotonic()
        await self._request("ping", {}, 3.0)
        return time.monotonic() - before

    async def read_state(self, *, include_desktop: bool = False) -> DeviceState:
        return DeviceState.parse(await self._request(
            "state", {"desktop": True} if include_desktop else {}, 10.0))

    async def subscribe_state(self) -> None:
        self._require("stateEvents")
        await self._request("subscribe", {"keys": ["volume", "backlight"]}, 3.0)

    async def next_state_event(self, *, timeout: float = 5.0) -> StateEvent:
        queue = self._events
        if not self.connected:
            raise AgentError("agent is not connected")
        item = await asyncio.wait_for(queue.get(), timeout)
        if item is None:
            queue.put_nowait(None)
            raise AgentError("agent connection closed")
        if queue is not self._events or not self.connected:
            raise AgentError("agent connection closed")
        return item

    def _namespace(self, namespace: str) -> None:
        if namespace not in ("global", "system"):
            raise ValueError("only upstream global and system settings are supported")
        if namespace == "system":
            self._require("systemSettings")

    @staticmethod
    def _string_value(value: Any) -> str | None:
        if type(value) is bool:
            return "1" if value else "0"
        if type(value) is int:
            return str(value)
        return value if isinstance(value, str) else None

    @classmethod
    def _values(cls, body: dict[str, Any]) -> dict[str, str]:
        entries = body.get("values")
        return ({key: value for key, raw in entries.items()
                 if (value := cls._string_value(raw)) is not None}
                if isinstance(entries, dict) else {})

    async def read_setting(self, key: str, *, namespace: str = "global") -> str:
        self._namespace(namespace)
        value = (await self._request("setting.get", {"key": key, "ns": namespace}, 10.0)).get("value")
        return self._string_value(value) or ""

    async def read_settings(self, keys: list[str], *, namespace: str = "global") -> dict[str, str]:
        if not keys:
            return {}
        self._namespace(namespace)
        return self._values(await self._request(
            "setting.getBatch", {"keys": keys, "ns": namespace}, 10.0))

    async def read_jni_settings(self, keys: list[str]) -> dict[str, str]:
        if not keys:
            return {}
        self._require("jniExec")
        return self._values(await self._request("jni.batchGet", {"keys": keys}, 12.0))

    async def video_signal_info(self) -> VideoSignalInfo:
        self._require("videoSignal")
        body = await self._request("video.info", {}, 5.0)
        hdr_type = _integer(body.get("hdrType"))
        if hdr_type is None:
            raise AgentProtocolError("video.info missing hdrType")
        flag = body.get("isHDR")
        return VideoSignalInfo(hdr_type, _is_flag(flag) if type(flag) in (bool, int) else hdr_type != 0)

    async def read_sound_effect(self) -> SoundEffectState:
        self._require("soundEffect")
        body = await self._request("soundEffectGet", {}, 10.0)
        fields = [_integer(body.get(key)) for key in (
            "activeModeId", "dapSurround", "dapDialogueEnhance", "dapBassEnhance", "outputDevice")]
        eq = body.get("eqLevels")
        if (any(value is None for value in fields) or not isinstance(eq, list)
                or len(eq) != 5 or any(_integer(value) is None for value in eq)):
            raise AgentProtocolError("invalid five-band soundEffectGet payload")
        active, surround, dialogue, bass, output = fields
        assert active is not None and surround is not None and dialogue is not None \
            and bass is not None and output is not None
        return SoundEffectState(active, surround, dialogue, bass, tuple(eq), output)
