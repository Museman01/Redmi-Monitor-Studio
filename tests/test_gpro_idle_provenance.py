"""Offline schedule fixture: new target selected while old idle state is sampled."""
from queue import SimpleQueue
from threading import Event
import unittest

from redmi_monitor.gpro_dashboard import ReadOnlyPage
from redmi_monitor.gpro_live_read_bridge import LiveReadBridge
from redmi_monitor.gpro_read_controller import Connection, ReadControllerState
from redmi_monitor.gpro_view_state import PageView


class IdleProvenanceTests(unittest.TestCase):
    def test_old_idle_disconnect_never_gets_new_target_stamp(self):
        bridge = LiveReadBridge.__new__(LiveReadBridge)
        bridge._closing = Event()
        bridge._outgoing = SimpleQueue()
        bridge._worker_generation = bridge._generation = 1
        bridge._revision = 3
        bridge._reported_connected = True

        class OldOwner:
            @property
            def state(self):
                bridge._generation, bridge._revision = 2, 4
                return ReadControllerState(Connection.DISCONNECTED, "overview",
                                           ReadOnlyPage(PageView("overview", ()), {}),
                                           error="connection_lost")

        bridge._owned = OldOwner()
        bridge._publish_local_disconnect()
        self.assertEqual(bridge.poll(), ())

