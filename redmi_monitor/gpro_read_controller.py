"""Portable, explicit read-only page controls for a single selected refresher.

Composes MonitorRefresher with the Dashboard projection. No selection discovery,
polling, writes, GUI, automatic reconnect, or transport links of its own.
"""
from __future__ import annotations

import asyncio
from dataclasses import dataclass, replace
from enum import Enum
from types import MappingProxyType
from typing import Protocol

from .gpro_dashboard import ReadOnlyPage, page_scope, project_page
from .gpro_refresh import RefreshResult, RefreshScope
from .gpro_view_state import PAGES, Page, ViewInputs
from .gprocopilot import AgentError


class ReadRefresher(Protocol):
    @property
    def connected(self) -> bool: ...
    @property
    def generation(self) -> int: ...
    async def connect(self) -> None: ...
    async def close(self) -> None: ...
    async def refresh(self, scope: RefreshScope) -> RefreshResult: ...


class Connection(str, Enum):
    DISCONNECTED = "disconnected"
    CONNECTING = "connecting"
    CONNECTED = "connected"
    DISCONNECTING = "disconnecting"


@dataclass(frozen=True)
class ReadControllerState:
    connection: Connection
    selected: Page
    page: ReadOnlyPage
    refreshing: bool = False
    error: str | None = None


class ReadController:
    """Own a single dedicated Refresher and serialize all requested I/O.

    Page selection is local and immediate. Data is published only to the
    generation and page revision that requested it. Discarded operations return
    None, and queued stale pages never reach the Refresher.
    """
    def __init__(self, refresher: ReadRefresher, *, view: ViewInputs = ViewInputs()):
        self._refresher = refresher
        self._view = view
        self._gate = asyncio.Lock()
        self._close_task: asyncio.Task[ReadControllerState | None] | None = None
        self._connect_ready: asyncio.Event | None = None
        self._generation = 0
        self._transport_generation: int | None = None
        self._revision = 0
        self._connection = Connection.DISCONNECTED
        self._selected: Page = "overview"
        self._observation: tuple[RefreshScope, RefreshResult] | None = None
        self._refreshing = False
        self._error: str | None = None

    @property
    def state(self) -> ReadControllerState:
        self._check_transport()
        view = replace(self._view, connected=self._connection is Connection.CONNECTED,
                       connecting=self._connection is Connection.CONNECTING)
        projected = project_page(self._selected, view, self._observation)
        projected = replace(projected, values=MappingProxyType(dict(projected.values)))
        return ReadControllerState(self._connection, self._selected, projected,
                                   self._refreshing, self._error)

    def _check_transport(self) -> None:
        if self._connection is Connection.CONNECTED and (
            not self._refresher.connected or self._refresher.generation != self._transport_generation
        ):
            self._generation += 1
            self._transport_generation = None
            self._connection = Connection.DISCONNECTED
            self._invalidate()
            self._error = "connection_lost"

    def _invalidate(self) -> None:
        self._revision += 1
        self._observation = None
        self._refreshing = False
        self._error = None

    def select(self, page: Page) -> ReadControllerState:
        if page not in {spec.id for spec in PAGES}:
            raise ValueError("unknown dashboard page")
        self._invalidate()
        self._selected = page
        return self.state

    async def connect(self) -> ReadControllerState | None:
        self._check_transport()
        if self._connection is Connection.CONNECTED:
            return self.state
        if self._connection is Connection.CONNECTING:
            observed_generation = self._generation
            assert self._connect_ready is not None
            await self._connect_ready.wait()
            return self.state if observed_generation == self._generation else None
        self._generation += 1
        generation = self._generation
        ready = asyncio.Event()
        self._connect_ready = ready
        self._connection = Connection.CONNECTING
        self._invalidate()
        try:
            if self._close_task is not None and not self._close_task.done():
                await asyncio.shield(self._close_task)
            async with self._gate:
                if generation != self._generation:
                    return None
                try:
                    # Do not adopt a transport generation that the view did not open.
                    if self._refresher.connected:
                        await self._refresher.close()
                        if generation != self._generation:
                            return None
                    await self._refresher.connect()
                except (AgentError, OSError, asyncio.TimeoutError):
                    if generation != self._generation:
                        return None
                    self._invalidate()
                    self._connection = Connection.DISCONNECTED
                    self._error = "connect_failed"
                    return self.state
                if generation != self._generation:
                    return None
                self._transport_generation = self._refresher.generation
                self._connection = Connection.CONNECTED
                return self.state
        except asyncio.CancelledError:
            if generation == self._generation:
                self._invalidate()
                self._connection = Connection.DISCONNECTED
            raise
        finally:
            ready.set()

    async def disconnect(self) -> ReadControllerState | None:
        if self._connection is Connection.DISCONNECTED and not self._refresher.connected:
            return self.state
        if self._connection is Connection.DISCONNECTING:
            assert self._close_task is not None
            return await asyncio.shield(self._close_task)
        self._generation += 1
        generation = self._generation
        self._connection = Connection.DISCONNECTING
        self._invalidate()
        # Cancellation of a caller must not strand an open session.
        self._close_task = asyncio.create_task(self._close(generation))
        return await asyncio.shield(self._close_task)

    async def _close(self, generation: int) -> ReadControllerState | None:
        async with self._gate:
            try:
                await self._refresher.close()
            except (AgentError, OSError, asyncio.TimeoutError):
                if generation != self._generation:
                    return None
                self._invalidate()
                self._connection = Connection.DISCONNECTED
                self._error = "disconnect_failed"
                return self.state
            if generation != self._generation:
                return None
            self._connection = Connection.DISCONNECTED
            return self.state

    async def request(self, page: Page | None = None) -> ReadControllerState | None:
        """Select and read the requested page, or explicitly reload the current one."""
        self.select(self._selected if page is None else page)
        scope = page_scope(self._selected)
        if scope is None or self._connection not in (Connection.CONNECTED, Connection.CONNECTING):
            return self.state
        generation, revision = self._generation, self._revision
        ready = self._connect_ready if self._connection is Connection.CONNECTING else None
        self._refreshing = True

        def current() -> bool:
            return generation == self._generation and revision == self._revision

        try:
            if ready is not None:
                await ready.wait()
            async with self._gate:
                if not current():
                    return None
                self._check_transport()
                if self._connection is not Connection.CONNECTED:
                    self._refreshing = False
                    return self.state
                try:
                    result = await self._refresher.refresh(scope)
                except (AgentError, OSError, asyncio.TimeoutError):
                    if not current():
                        return None
                    self._error = "refresh_failed"
                else:
                    if not current():
                        return None
                    self._observation = scope, result
                self._refreshing = False
                return self.state
        finally:
            if current():
                self._refreshing = False

