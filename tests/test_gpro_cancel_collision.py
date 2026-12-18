import asyncio
import unittest

from redmi_monitor.gprocopilot import AgentError, _wait_read_operation


class CancellationCollisionTests(unittest.IsolatedAsyncioTestCase):
    async def test_drain_completion_and_outer_cancel_same_turn(self):
        started = asyncio.Event()
        release = asyncio.Event()

        async def drain():
            started.set()
            await release.wait()
            caller.cancel()
            return "queued"

        caller = asyncio.create_task(_wait_read_operation(drain(), 1))
        await started.wait()
        release.set()
        with self.assertRaises(asyncio.CancelledError):
            await caller

    async def test_reply_future_completion_and_outer_cancel_same_turn(self):
        loop = asyncio.get_running_loop()
        reply = loop.create_future()
        caller = asyncio.create_task(_wait_read_operation(reply, 1))
        await asyncio.sleep(0)
        reply.set_result("late reply")
        caller.cancel()
        with self.assertRaises(asyncio.CancelledError):
            await caller

    async def test_real_timeout_error_and_inner_cancel_remain_distinct(self):
        loop = asyncio.get_running_loop()
        inner = loop.create_future()
        with self.assertRaises(asyncio.TimeoutError):
            await _wait_read_operation(inner, 0)
        self.assertTrue(inner.cancelled())

        inner = loop.create_future()
        inner.set_exception(OSError("fixture transport failure"))
        with self.assertRaises(OSError):
            await _wait_read_operation(inner, 1)

        inner = loop.create_future()
        inner.cancel()
        with self.assertRaises(AgentError):
            await _wait_read_operation(inner, 1)

    async def test_cancel_still_reports_proven_coincident_drain_error_to_transport(self):
        loop = asyncio.get_running_loop()
        drain = loop.create_future()
        signaled = []
        caller = asyncio.create_task(_wait_read_operation(
            drain, 1, cancelled_failure=lambda: signaled.append("drop"),
        ))
        await asyncio.sleep(0)
        drain.set_exception(OSError("fixture failure"))
        caller.cancel()
        with self.assertRaises(asyncio.CancelledError):
            await caller
        self.assertEqual(signaled, ["drop"])
