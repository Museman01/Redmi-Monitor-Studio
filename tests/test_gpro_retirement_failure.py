import asyncio
from queue import SimpleQueue
from threading import Event
import unittest

from redmi_monitor.gpro_live_read_bridge import LiveReadBridge, _Request
from redmi_monitor.gprocopilot import Credentials


class RetirementTests(unittest.IsolatedAsyncioTestCase):
    async def test_failed_retirement_preserves_owner_and_offers_explicit_disconnect_retry(self):
        class Owner:
            attempts = 0

            async def disconnect(self):
                self.attempts += 1
                if self.attempts == 1:
                    raise OSError("do not expose private endpoint")

        bridge = LiveReadBridge.__new__(LiveReadBridge)
        owner = bridge._owned = Owner()
        bridge._generation = 2
        bridge._closing = Event()
        bridge._outgoing = SimpleQueue()
        bridge._retiring_owner = False
        bridge._factory = lambda *_: self.fail("new target opened before old target closed")
        req = _Request(2, 4, "connect", target=("fixture", 39876, Credentials("1"*32, "2"*64)))
        await bridge._perform(req)
        self.assertEqual(bridge._outgoing.get_nowait().error, "disconnect_failed")
        self.assertIs(bridge._owned, owner)
        self.assertFalse(bridge._retiring_owner)
        await bridge._perform(_Request(3, 5, "disconnect"))
        self.assertIsNone(bridge._outgoing.get_nowait().error)
        self.assertIsNone(bridge._owned)
        self.assertEqual(owner.attempts, 2)

