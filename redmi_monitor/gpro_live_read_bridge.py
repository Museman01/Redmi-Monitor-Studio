"""Thread/async bridge for explicit read-only UI actions; no Tk or auto-connect."""
from __future__ import annotations

import asyncio
from dataclasses import dataclass, field, replace
from queue import Empty, SimpleQueue
from threading import Event, Thread
from typing import Callable, Protocol

from .gpro_inspect import paired_lan_address, port_number
from .gpro_read_controller import Connection, ReadController, ReadControllerState
from .gpro_refresh import MonitorRefresher
from .gpro_view_state import PAGES, Page
from .gprocopilot import Credentials


class Controller(Protocol):
    async def connect(self) -> ReadControllerState | None: ...
    async def request(self, page: Page | None = None) -> ReadControllerState | None: ...
    async def disconnect(self) -> ReadControllerState | None: ...


def _controller(host: str, port: int, credentials: Credentials) -> Controller:
    return ReadController(MonitorRefresher.for_target(host, port, credentials))


@dataclass(frozen=True)
class Reply:
    generation: int
    revision: int
    action: str
    state: ReadControllerState | None = None
    error: str | None = None


@dataclass(frozen=True)
class _Request:
    generation: int
    revision: int
    action: str
    page: Page | None = None
    target: tuple[str, int, Credentials] | None = field(default=None, repr=False)


class LiveReadBridge:
    """UI methods belong to one caller thread. The controller belongs to its worker."""
    def __init__(self, factory: Callable[[str, int, Credentials], Controller] = _controller):
        self._factory = factory
        self._incoming: SimpleQueue[_Request] = SimpleQueue()
        self._outgoing: SimpleQueue[Reply] = SimpleQueue()
        self._stopped = Event()
        self._closing = Event()
        self._generation = self._revision = 0
        self._loop: asyncio.AbstractEventLoop | None = None
        self._wake: asyncio.Event | None = None
        self._active: asyncio.Task[None] | None = None
        self._active_request: _Request | None = None
        self._retiring_owner = False
        self._owned: Controller | None = None
        self._worker_generation = 0
        self._reported_connected = False
        self._thread = Thread(target=self._run, name="gpro-live-read", daemon=True)
        self._thread.start()

    def _submit(self, action: str, *, page: Page | None = None,
                target: tuple[str, int, Credentials] | None = None) -> tuple[int, int]:
        if self._closing.is_set():
            raise RuntimeError("read bridge is closed")
        if action != "page":
            self._generation += 1
        self._revision += 1
        req = _Request(self._generation, self._revision, action, page, target)
        self._incoming.put(req)
        self._signal()
        return req.generation, req.revision

    def connect(self, host: str, port: int, credentials: Credentials) -> tuple[int, int]:
        if not isinstance(credentials, Credentials):
            raise ValueError("a known pairing is required")
        return self._submit("connect", target=(paired_lan_address(host), port_number(str(port)), credentials))

    def request(self, page: Page) -> tuple[int, int]:
        if page not in {spec.id for spec in PAGES}:
            raise ValueError("unknown read page")
        return self._submit("page", page=page)

    def disconnect(self) -> tuple[int, int]:
        return self._submit("disconnect")

    def poll(self) -> tuple[Reply, ...]:
        """Drain only current-generation results; suppress superseded page responses."""
        replies = []
        while True:
            try:
                reply = self._outgoing.get_nowait()
            except Empty:
                return tuple(replies)
            if self._closing.is_set() or reply.generation != self._generation:
                continue
            if reply.action != "page" or reply.revision == self._revision:
                replies.append(reply)

    def close(self) -> None:
        """Request shutdown without blocking the UI; completion is exposed by stopped."""
        self._closing.set()
        self._signal()

    @property
    def stopped(self) -> bool:
        return self._stopped.is_set()

    def wait_closed(self, timeout: float | None = None) -> bool:
        """Join outside the UI thread or after stopped is true."""
        self._thread.join(timeout)
        return not self._thread.is_alive()

    def _signal(self) -> None:
        loop = self._loop
        if loop is not None:
            try:
                loop.call_soon_threadsafe(self._notify)
            except RuntimeError:
                pass  # Worker already finished.

    def _superseded(self, req: _Request) -> bool:
        return req.generation != self._generation or (
            req.action == "page" and req.revision != self._revision
        )

    def _notify(self) -> None:
        if self._wake is not None:
            self._wake.set()
        current = self._active_request
        if self._active is not None and (
            self._closing.is_set() or (
                current is not None and self._superseded(current)
                and current.action != "disconnect" and not self._retiring_owner
            )
        ):
            self._active.cancel()

    def _run(self) -> None:
        try:
            asyncio.run(self._serve())
        finally:
            self._stopped.set()

    async def _close_owned(self) -> ReadControllerState | None:
        if self._owned is None:
            return None
        state = await self._owned.disconnect()
        if state is not None and state.error == "disconnect_failed":
            raise RuntimeError("close failed")
        self._owned = None
        self._reported_connected = False
        return state

    async def _serve(self) -> None:
        self._wake = asyncio.Event()
        self._loop = asyncio.get_running_loop()
        try:
            while not self._closing.is_set():
                self._wake.clear()
                try:
                    req = self._incoming.get_nowait()
                except Empty:
                    if self._reported_connected:
                        try:
                            await asyncio.wait_for(self._wake.wait(), timeout=0.25)
                        except asyncio.TimeoutError:
                            self._publish_local_disconnect()
                    else:
                        await self._wake.wait()
                    continue
                if req.generation != self._generation:
                    continue
                if req.action == "page" and req.revision != self._revision:
                    continue
                self._active_request = req
                self._active = asyncio.create_task(self._perform(req))
                try:
                    await self._active
                except asyncio.CancelledError:
                    if not self._closing.is_set() and not self._superseded(req):
                        raise
                finally:
                    self._active = None
                    self._active_request = None
        finally:
            try:
                await asyncio.wait_for(self._close_owned(), timeout=6.0)
            except Exception:
                pass  # Shutdown may not expose transport or credential details.
            finally:
                self._owned = None
                while not self._incoming.empty():
                    self._incoming.get_nowait()
                self._loop = None

    def _publish_local_disconnect(self) -> None:
        # Only inspect local state on the worker. Never send an Agent request here.
        if self._owned is None or self._worker_generation != self._generation:
            return
        state = getattr(self._owned, "state", None)
        if (isinstance(state, ReadControllerState) and state.connection is Connection.DISCONNECTED
                and state.error == "connection_lost"):
            self._reported_connected = False
            self._outgoing.put(Reply(self._worker_generation, self._revision, "lifecycle", state))

    async def _perform(self, req: _Request) -> None:
        state = None
        error = None
        try:
            if req.action == "connect":
                self._retiring_owner = True
                try:
                    await self._close_owned()
                except Exception:
                    # Keep the previous owner for an explicit disconnect retry.
                    self._outgoing.put(Reply(req.generation, req.revision, req.action,
                                             error="disconnect_failed"))
                    return
                finally:
                    self._retiring_owner = False
                if self._closing.is_set() or req.generation != self._generation:
                    return
                assert req.target is not None
                self._owned = self._factory(*req.target)
                self._worker_generation = req.generation
                state = await self._owned.connect()
            elif req.action == "disconnect":
                state = await self._close_owned()
            elif self._owned is not None and self._worker_generation == req.generation:
                state = await self._owned.request(req.page)
            else:
                error = "not_connected"
        except Exception:
            error = {"connect": "connect_failed", "page": "read_failed",
                     "disconnect": "disconnect_failed"}[req.action]
        if isinstance(state, ReadControllerState):
            self._reported_connected = state.connection is Connection.CONNECTED
        if state is not None and state.error not in (
            None, "connection_lost", "connect_failed", "disconnect_failed", "refresh_failed",
        ):
            state = replace(state, error="read_failed")
        self._outgoing.put(Reply(req.generation, req.revision, req.action, state, error))


