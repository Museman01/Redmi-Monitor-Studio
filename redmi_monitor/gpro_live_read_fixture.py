"""Inject the real read/controller stack into a strictly in-memory peer."""
from .gpro_demo import _OfflineAgent
from .gpro_live_read_bridge import LiveReadBridge
from .gpro_read_controller import ReadController
from .gpro_refresh import MonitorRefresher
from .gpro_view_state import ViewInputs
from .gprocopilot import AgentClient, Credentials

_FIXTURE_ADDRESS = "192.168.250.31"
_FIXTURE_PORT = 39876
_FIXTURE_CREDENTIALS = Credentials("0" * 32, "1" * 64)


def fixture_bridge() -> LiveReadBridge:
    def factory(host: str, port: int, credentials: Credentials) -> ReadController:
        if (host, port, credentials) != (_FIXTURE_ADDRESS, _FIXTURE_PORT, _FIXTURE_CREDENTIALS):
            raise ValueError("offline smoke requires exactly the synthetic endpoint")
        simulator = _OfflineAgent(credentials)
        client = AgentClient("offline.invalid", 1, credentials, connector=simulator.open_connection)
        return ReadController(MonitorRefresher(client), view=ViewInputs(sound_effect=True))

    return LiveReadBridge(factory)
