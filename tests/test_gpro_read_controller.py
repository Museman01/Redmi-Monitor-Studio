"""Offline selected-session/UI-projection integration; no native or live I/O."""
import asyncio
import unittest

from redmi_monitor.gpro_codec import MonitorSnapshot
from redmi_monitor.gpro_read_controller import Connection, ReadController
from redmi_monitor.gpro_refresh import MonitorRefresher, RefreshResult, RefreshScope
from redmi_monitor.gpro_view_state import ViewInputs
from redmi_monitor.gprocopilot import AgentError, DeviceState, SoundEffectState, VideoSignalInfo


class FakeRefresher:
    def __init__(self):
        self.calls = []
        self.connected = False
        self.refresh_started = asyncio.Event()
        self.refresh_release = asyncio.Event()
        self.refresh_release.set()
        self.connect_release = asyncio.Event()
        self.connect_release.set()
        self.fail_connect = False
        self.fail_refresh = False
        self.generation = 0
        self.active = 0
        self.peak = 0

    def _begin(self, call):
        self.calls.append(call)
        self.active += 1
        self.peak = max(self.peak, self.active)

    async def connect(self):
        self._begin("connect")
        try:
            await self.connect_release.wait()
            if self.fail_connect:
                raise AgentError("sensitive device details")
            self.generation += 1
            self.connected = True
        finally:
            self.active -= 1

    async def close(self):
        self._begin("close")
        self.connected = False
        self.active -= 1

    async def refresh(self, scope):
        self._begin(scope)
        try:
            assert self.connected
            self.refresh_started.set()
            await self.refresh_release.wait()
            if self.fail_refresh:
                raise AgentError("sensitive device details")
            return RefreshResult(MonitorSnapshot(
                volume=self.generation, brightness=66, input_source=23,
            ), ("fixture_notice",))
        finally:
            self.active -= 1


class FakeReadSession:
    def __init__(self):
        self.connected = False
        self.generation = 0
        self.calls = []

    async def connect(self):
        self.calls.append("connect")
        self.connected = True
        self.generation += 1

    async def close(self):
        self.calls.append("close")
        self.connected = False

    def capability(self, key):
        return key in ("soundEffect", "videoSignal")

    async def read_settings(self, keys, *, namespace="global"):
        self.calls.append(namespace)
        values = {"mitv.tvplayer.hdmi.last.source": "23", "picture_brightness": "67"}
        return {k: values[k] for k in keys if k in values}

    async def read_jni_settings(self, keys):
        raise AssertionError("no JNI capability")

    async def read_state(self, *, include_desktop=False):
        self.calls.append("state")
        return DeviceState(volume=45, muted=False, backlight=55)

    async def read_sound_effect(self):
        self.calls.append("sound")
        return SoundEffectState(4, 0, 5, 0, (1, 2, 3, 4, 5), 8)

    async def video_signal_info(self):
        self.calls.append("video")
        return VideoSignalInfo(0, False)


class ReadControllerTests(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.fake = FakeRefresher()
        self.controller = ReadController(self.fake)

    async def test_disconnected_and_nondata_pages_do_not_read(self):
        page = await self.controller.request("picture")
        self.assertEqual(page.selected, "picture")
        self.assertEqual(page.page.view.page, "overview")
        self.assertEqual(page.page.values, {})
        await self.controller.connect()
        await self.controller.request("settings")
        await self.controller.request("automation")
        await asyncio.sleep(0)
        self.assertEqual(self.fake.calls, ["connect"])

    async def test_explicit_pages_project_only_matching_values_read_only(self):
        await self.controller.connect()
        self.controller.select("audio")
        self.assertEqual(self.fake.calls, ["connect"])
        audio = await self.controller.request()
        self.assertEqual(dict(audio.page.values), {"volume": 1})
        self.assertEqual(audio.page.unavailable, ("fixture_notice",))
        self.assertTrue(all(not control.enabled for control in audio.page.view.controls))
        with self.assertRaises(TypeError):
            audio.page.values["volume"] = 90
        picture = await self.controller.request("picture")
        self.assertEqual(dict(picture.page.values), {"brightness": 66})
        overview = await self.controller.request("overview")
        self.assertEqual(dict(overview.page.values), {"volume": 1, "last_external_source": 23})
        self.assertEqual(self.fake.calls,
                         ["connect", RefreshScope.AUDIO, RefreshScope.PICTURE, RefreshScope.OVERVIEW])

    async def test_rapid_navigation_drops_inflight_data_and_skips_superseded_queue(self):
        await self.controller.connect()
        self.fake.refresh_release.clear()
        first = asyncio.create_task(self.controller.request("audio"))
        await self.fake.refresh_started.wait()
        skipped = asyncio.create_task(self.controller.request("picture"))
        await asyncio.sleep(0)
        latest = asyncio.create_task(self.controller.request("overview"))
        await asyncio.sleep(0)
        self.assertEqual(self.controller.state.selected, "overview")
        self.assertEqual(self.controller.state.page.values, {})
        self.assertTrue(self.controller.state.refreshing)
        self.fake.refresh_release.set()
        self.assertIsNone(await first)
        self.assertIsNone(await skipped)
        final = await latest
        self.assertEqual(final.page.view.page, "overview")
        self.assertEqual(self.fake.calls, ["connect", RefreshScope.AUDIO, RefreshScope.OVERVIEW])
        self.assertEqual(self.fake.peak, 1)

    async def test_disconnection_and_reconnection_discard_old_generation_page(self):
        await self.controller.connect()
        self.fake.refresh_release.clear()
        old = asyncio.create_task(self.controller.request("audio"))
        await self.fake.refresh_started.wait()
        closing = asyncio.create_task(self.controller.disconnect())
        await asyncio.sleep(0)
        self.assertIs(self.controller.state.connection, Connection.DISCONNECTING)
        self.assertEqual(self.controller.state.page.values, {})
        reconnecting = asyncio.create_task(self.controller.connect())
        await asyncio.sleep(0)
        newer = asyncio.create_task(self.controller.request("audio"))
        await asyncio.sleep(0)
        self.fake.refresh_release.set()
        self.assertIsNone(await old)
        self.assertIsNone(await closing)
        self.assertIs((await reconnecting).connection, Connection.CONNECTED)
        new_page = await newer
        self.assertEqual(new_page.page.values["volume"], 2)
        self.assertEqual(self.fake.calls, ["connect", RefreshScope.AUDIO, "close", "connect",
                                         RefreshScope.AUDIO])
        self.assertEqual(self.fake.peak, 1)

    async def test_cancelling_disconnect_waiter_still_closes(self):
        await self.controller.connect()
        self.fake.refresh_release.clear()
        first = asyncio.create_task(self.controller.request("audio"))
        await self.fake.refresh_started.wait()
        closing = asyncio.create_task(self.controller.disconnect())
        await asyncio.sleep(0)
        closing.cancel()
        with self.assertRaises(asyncio.CancelledError):
            await closing
        self.fake.refresh_release.set()
        self.assertIsNone(await first)
        self.assertIs((await self.controller.disconnect()).connection, Connection.DISCONNECTED)
        self.assertEqual(self.fake.calls, ["connect", RefreshScope.AUDIO, "close"])

    async def test_connect_dedupes_and_error_not_exposed_as_device_details(self):
        self.fake.connect_release.clear()
        first = asyncio.create_task(self.controller.connect())
        await asyncio.sleep(0)
        second = asyncio.create_task(self.controller.connect())
        self.fake.fail_connect = True
        self.fake.connect_release.set()
        one, two = await asyncio.gather(first, second)
        self.assertEqual(one.error, "connect_failed")
        self.assertIs(two.connection, Connection.DISCONNECTED)
        self.assertEqual(self.fake.calls, ["connect"])
        self.fake.fail_connect = False
        await self.controller.connect()
        self.fake.fail_refresh = True
        failed = await self.controller.request("audio")
        self.assertEqual(failed.error, "refresh_failed")
        self.assertEqual(failed.page.values, {})
        self.assertFalse(failed.refreshing)

    async def test_select_without_refresh_invalidates_outstanding_observation(self):
        await self.controller.connect()
        self.fake.refresh_release.clear()
        first = asyncio.create_task(self.controller.request("audio"))
        await self.fake.refresh_started.wait()
        changed = self.controller.select("settings")
        self.assertIs(changed.connection, Connection.CONNECTED)
        self.assertEqual(changed.page.values, {})
        self.fake.refresh_release.set()
        self.assertIsNone(await first)
        self.assertEqual(self.controller.state.page.view.page, "settings")
        self.assertEqual(self.fake.calls, ["connect", RefreshScope.AUDIO])

    async def test_typed_refresher_and_dashboard_end_to_end_on_recording_session(self):
        fake = FakeReadSession()
        controller = ReadController(MonitorRefresher(fake), view=ViewInputs(sound_effect=True))
        await controller.connect()
        audio = await controller.request("audio")
        picture = await controller.request("picture")
        overview = await controller.request("overview")
        self.assertEqual(audio.page.values["sound_mode"], 4)
        self.assertEqual(audio.page.values["eq_band1500"], 3)
        self.assertEqual(picture.page.values["brightness"], 67)
        self.assertIs(overview.page.values["signal_is_hdr"], False)
        self.assertEqual(overview.page.values["last_external_source"], 23)
        disconnected = await controller.disconnect()
        self.assertEqual(disconnected.page.values, {})
        self.assertEqual(fake.calls, ["connect", "state", "sound", "global", "video",
                                     "global", "global", "state", "video", "global", "close"])

    async def test_transport_drop_revokes_visible_page_even_without_refresh(self):
        await self.controller.connect()
        page = await self.controller.request("audio")
        self.assertEqual(page.page.values["volume"], 1)
        self.fake.connected = False
        invalidated = self.controller.state
        self.assertIs(invalidated.connection, Connection.DISCONNECTED)
        self.assertEqual(invalidated.error, "connection_lost")
        self.assertEqual(invalidated.page.values, {})
        await self.controller.connect()
        self.assertEqual((await self.controller.request("audio")).page.values["volume"], 2)

    async def test_unexpected_transport_generation_rejects_inflight_read(self):
        await self.controller.connect()
        self.fake.refresh_release.clear()
        task = asyncio.create_task(self.controller.request("audio"))
        await self.fake.refresh_started.wait()
        self.fake.generation += 1
        self.fake.refresh_release.set()
        invalidated = await task
        self.assertEqual(invalidated.error, "connection_lost")
        self.assertIs(invalidated.connection, Connection.DISCONNECTED)
        self.assertEqual(invalidated.page.values, {})

    async def test_explicit_close_after_generation_drift_clears_orphan_transport(self):
        await self.controller.connect()
        self.fake.generation += 1
        self.assertEqual(self.controller.state.error, "connection_lost")
        await self.controller.disconnect()
        self.assertFalse(self.fake.connected)
        self.assertEqual(self.fake.calls, ["connect", "close"])

    async def test_failed_close_can_be_retried_in_disconnected_ui(self):
        await self.controller.connect()
        close = self.fake.close
        calls = 0

        async def flaky_close():
            nonlocal calls
            calls += 1
            if calls == 1:
                raise AgentError("close interrupted")
            await close()

        self.fake.close = flaky_close
        self.assertEqual((await self.controller.disconnect()).error, "disconnect_failed")
        self.assertTrue(self.fake.connected)
        await self.controller.disconnect()
        self.assertFalse(self.fake.connected)
        self.assertEqual(calls, 2)

    async def test_explicit_reconnect_replaces_alien_transport_generation(self):
        await self.controller.connect()
        self.fake.generation += 1
        self.assertEqual(self.controller.state.error, "connection_lost")
        await self.controller.connect()
        self.assertEqual(self.fake.calls, ["connect", "close", "connect"])
        self.assertEqual((await self.controller.request("audio")).page.values["volume"], 3)

    async def test_disconnect_during_stale_transport_close_does_not_reopen(self):
        await self.controller.connect()
        self.fake.generation += 1
        started, release = asyncio.Event(), asyncio.Event()
        close = self.fake.close
        async def delayed_close():
            started.set()
            await release.wait()
            await close()
        self.fake.close = delayed_close
        reopen = asyncio.create_task(self.controller.connect())
        await started.wait()
        closing = asyncio.create_task(self.controller.disconnect())
        await asyncio.sleep(0)
        release.set()
        self.assertIsNone(await reopen)
        self.assertIs((await closing).connection, Connection.DISCONNECTED)
        self.assertEqual(self.fake.calls.count("connect"), 1)
        self.assertFalse(self.fake.connected)

