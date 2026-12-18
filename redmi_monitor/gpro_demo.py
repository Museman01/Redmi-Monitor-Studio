"""Demonstrate the Agent client with synthetic values and no network."""
from __future__ import annotations

import argparse
import asyncio
from dataclasses import asdict
import hmac
import json
import secrets
from typing import Any

from .gpro_read_controller import ReadController
from .gpro_refresh import MonitorRefresher
from .gpro_view_state import PAGES, ViewInputs, sidebar_sections, sidebar_status, tray_view, view_for
from .gprocopilot import AgentClient, Credentials

_STATE = {"volume": 42, "muted": False, "backlight": 31, "desktopActive": True}
_CAPS = dict.fromkeys(("stateEvents", "videoSignal", "systemSettings", "jniExec", "soundEffect"), True)
_SETTINGS = {
    "demo_picture_mode": "standard", "demo_low_latency": True, "picture_mode": 7,
    "mitv.tvplayer.hdmi.last.source": 29, "picture_backlight": 31, "picture_brightness": 46,
    "g_video__preset_picture_mode": 64, "atmosphere_light_switcher_pm2": 2,
    "atmosphere_light_color_value": 3, "atmosphere_light_illumination": 9,
}
_SOUND = {"activeModeId": 1, "dapSurround": 0, "dapDialogueEnhance": 1,
          "dapBassEnhance": 2, "eqLevels": [0, 1, 0, -1, 0], "outputDevice": 0}


class _OfflineAgent:
    def __init__(self, credentials: Credentials) -> None:
        self._credentials = credentials
        self._nonce = secrets.token_bytes(32)
        self._reader = asyncio.StreamReader()
        self._closed = False
        self._authenticated = False

    async def open_connection(self, host: str, port: int, *, limit: int) -> tuple[Any, Any]:
        if (host, port) != ("offline.invalid", 1):
            raise ValueError("offline demo requires the synthetic endpoint")
        self._feed({"v": 3, "deviceId": self._credentials.device_id,
                    "nonce": self._nonce.hex(), "caps": _CAPS})
        return self._reader, self

    def _feed(self, frame: dict[str, Any]) -> None:
        self._reader.feed_data(json.dumps(frame).encode("utf-8") + b"\n")

    def write(self, data: bytes) -> None:
        frame = json.loads(data)
        if not self._authenticated:
            expected = hmac.digest(bytes.fromhex(self._credentials.token), self._nonce, "sha256").hex()
            self._authenticated = frame.get("t") == "auth" and hmac.compare_digest(
                frame.get("proof", ""), expected)
            self._feed({"ok": self._authenticated})
            return
        command, params = frame.get("cmd"), frame.get("p", {})
        body: dict[str, Any]
        if command in ("ping", "subscribe"):
            body = {}
        elif command == "state":
            body = _STATE
        elif command == "video.info":
            body = {"hdrType": 0, "isHDR": False}
        elif command == "soundEffectGet":
            body = _SOUND
        elif command == "setting.get":
            body = {"value": _SETTINGS.get(params.get("key"))}
        elif command in ("setting.getBatch", "jni.batchGet"):
            body = {"values": {key: _SETTINGS[key] for key in params["keys"] if key in _SETTINGS}}
        else:
            self._feed({"t": "res", "id": frame["id"], "ok": False})
            return
        self._feed({"t": "res", "id": frame["id"], "ok": True, "b": body})
        if command == "subscribe":
            self._feed({"t": "ev", "ev": "state", "b": {
                "seq": 1, "ts": 0, "source": "offline-demo",
                "values": {"volume": 43, "muted": False, "backlight": 31},
            }})

    async def drain(self) -> None:
        pass

    def is_closing(self) -> bool:
        return self._closed

    def close(self) -> None:
        if not self._closed:
            self._closed = True
            self._reader.feed_eof()

    async def wait_closed(self) -> None:
        pass


async def demo_status() -> dict[str, Any]:
    """Exercise the current read commands using a fake in-memory transport."""
    credentials = Credentials(secrets.token_hex(16), secrets.token_hex(32))
    simulator = _OfflineAgent(credentials)
    client = AgentClient("offline.invalid", 1, credentials, connector=simulator.open_connection)
    try:
        await client.connect()
        await client.ping()
        state = await client.read_state(include_desktop=True)
        video = await client.video_signal_info()
        sound = await client.read_sound_effect()
        setting = await client.read_setting("demo_picture_mode")
        settings = await client.read_settings(list(_SETTINGS), namespace="system")
        jni = await client.read_jni_settings(list(_SETTINGS))
        await client.subscribe_state()
        event = await client.next_state_event(timeout=1)
        return {"mode": "offline-demo", "simulated": True, "ping_ok": True,
                "state": asdict(state), "video": asdict(video), "sound": asdict(sound),
                "setting": setting, "settings": settings, "jni_settings": jni,
                "state_event": asdict(event)}
    finally:
        await client.close()


async def demo_dashboard() -> dict[str, Any]:
    """Navigate an authenticated fixture using the normal portable controller."""
    credentials = Credentials(secrets.token_hex(16), secrets.token_hex(32))
    simulator = _OfflineAgent(credentials)
    client = AgentClient("offline.invalid", 1, credentials, connector=simulator.open_connection)
    controller = ReadController(MonitorRefresher(client), view=ViewInputs(sound_effect=True))
    await controller.connect()
    try:
        views = {}
        for page in ("audio", "overview", "picture", "settings"):
            result = await controller.request(page)
            if result is None or result.error:
                raise RuntimeError("offline dashboard could not read the fixture")
            views[page] = {"sections": result.page.view.sections, "values": dict(result.page.values),
                           "unavailable": result.page.unavailable}
    finally:
        after = await controller.disconnect()
    return {"mode": "offline-dashboard", "simulated": True, "pages": views,
            "after_disconnect": {"status": after.connection.value, "values": dict(after.page.values)}}


def demo_pages(*, offline: bool) -> dict[str, Any]:
    """Render a reference navigation model using only local, fabricated capability flags."""
    view = ViewInputs() if offline else ViewInputs(
        connected=True, attached=True, sound_effect=True, colorful_led=True,
        usb_c_control=True, brightness_controller=True, can_switch_source=True, light_mode=2,
    )
    return {"mode": "offline-pages", "simulated": True,
            "fixture": "disconnected" if offline else "paired",
            "status": asdict(sidebar_status(view)),
            "navigation": [asdict(section) for section in sidebar_sections(connected=view.connected)],
            "pages": [asdict(view_for(page.id, view)) for page in PAGES],
            "tray": asdict(tray_view(view))}


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Show simulated Agent status without a network or monitor.")
    parser.add_argument("command", nargs="?", choices=["status", "pages", "dashboard"], default="status")
    parser.add_argument("--json", action="store_true", help="output JSON instead of a status summary")
    parser.add_argument("--disconnected", action="store_true", help="show disconnected layout in pages")
    args = parser.parse_args(argv)
    if args.disconnected and args.command != "pages":
        parser.error("--disconnected is only available with pages")
    if args.command == "pages":
        result = demo_pages(offline=args.disconnected)
    elif args.command == "dashboard":
        result = asyncio.run(demo_dashboard())
    else:
        result = asyncio.run(demo_status())
    if args.json:
        print(json.dumps(result, ensure_ascii=False, sort_keys=True))
    elif args.command == "pages":
        print(f"OFFLINE PAGES (simulated; no monitor connected): {result['fixture']}")
        for group in result["navigation"]:
            for page, enabled in group["entries"]:
                status = "available" if enabled else "unavailable"
                print(f"{page['id']:12} {status}")
    elif args.command == "dashboard":
        print("OFFLINE DASHBOARD (authenticated fixture; no monitor connected)")
        for page, view in result["pages"].items():
            print(f"{page}: {len(view['values'])} observed values")
        print("Disconnected; no cached values displayed.")
    else:
        state, video = result["state"], result["video"]
        print(f"OFFLINE DEMO (simulated; no monitor connected)\n"
              f"Agent ping: OK | Volume: {state['volume']} | Backlight: {state['backlight']} | "
              f"HDR: {'on' if video['is_hdr'] else 'off'}\n"
              f"State event: volume changed to {result['state_event']['state']['volume']}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

