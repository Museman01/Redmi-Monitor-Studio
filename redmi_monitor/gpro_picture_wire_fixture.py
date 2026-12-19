"""Fixed picture-brightness wire exchange with a strictly in-memory fake peer.

Reference: GProCopilot v1.0.6 (6786a876), ControlPipeline.commitSlider,
MonitorSession.setSetting/getSetting and AgentClient request framing.
Agent v2.0 (7177a2bc), AgentService setting.get/setting.set cases.
These frames test the Settings value only, not an independently measured
picture effect or a real client's write authority.
"""
from __future__ import annotations

import argparse
import json
from typing import Sequence

from .gpro_codec import MonitorCodec, MonitorField

_KEY = "picture_brightness"
_REQUESTED = 46
_SCENARIOS = ("match", "mismatch", "rejected", "missing-readback", "stale-readback")


def _line(frame: dict[str, object]) -> bytes:
    return (json.dumps(frame, ensure_ascii=True, separators=(",", ":")) + "\n").encode("ascii")


def _request(request_id: int, command: str, **parameters: str) -> bytes:
    return _line({"t": "req", "id": request_id, "cmd": command,
                  "p": {"key": _KEY, "ns": "global", **parameters}})


def _response(raw: bytes, request_id: int) -> dict[str, object] | None:
    frame = json.loads(raw)
    if (type(frame) is dict and frame.get("t") == "res" and type(frame.get("id")) is int
            and frame["id"] == request_id and type(frame.get("ok")) is bool):
        return frame
    return None


class _PictureBrightnessPeer:
    """No endpoint, transport injection, generic dispatch, or Agent client."""

    def __init__(self, scenario: str) -> None:
        self._scenario = scenario
        self._stored = "32"
        self.requests: list[dict[str, object]] = []

    def exchange(self, line: bytes) -> bytes:
        frame = json.loads(line)
        self.requests.append(frame)
        if len(self.requests) == 1 and frame == {
            "t": "req", "id": 1, "cmd": "setting.set",
            "p": {"key": _KEY, "ns": "global", "value": "46"},
        }:
            accepted = self._scenario != "rejected"
            if accepted and self._scenario != "mismatch":
                self._stored = frame["p"]["value"]
            if accepted:
                # Android's setter echoes the request even if the subsequent
                # independent observation doesn't agree.
                return _line({"t": "res", "id": 1, "ok": True,
                              "b": {"key": _KEY, "value": frame["p"]["value"]}})
            return _line({"t": "res", "id": 1, "ok": False})
        if (len(self.requests) == 2 and self._scenario != "rejected" and frame == {
            "t": "req", "id": 2, "cmd": "setting.get", "p": {"key": _KEY, "ns": "global"},
        }):
            result = {"key": _KEY}
            if self._scenario != "missing-readback":
                result["value"] = self._stored
            return _line({"t": "res", "id": 1 if self._scenario == "stale-readback" else 2,
                          "ok": True, "b": result})
        raise RuntimeError("unexpected frame in fixed fixture")


def exercise(scenario: str) -> dict[str, object]:
    if scenario not in _SCENARIOS:
        raise ValueError("unknown fixture scenario")
    peer = _PictureBrightnessPeer(scenario)
    acknowledged = _response(peer.exchange(_request(1, "setting.set", value=str(_REQUESTED))), 1)
    observed = None
    if acknowledged is None:
        status = "dispatch_unverified"
    elif not acknowledged["ok"]:
        status = "rejected"
    else:
        # The echo in the acknowledgement is not an observation. The fake
        # Agent reads its fixture state separately, after the set response.
        read = _response(peer.exchange(_request(2, "setting.get")), 2)
        body = read.get("b") if read is not None and read["ok"] else None
        if type(body) is dict and body.get("key") == _KEY and type(body.get("value")) is str:
            value = MonitorCodec.decode_settings({_KEY: body["value"]}).get(MonitorField.BRIGHTNESS)
            if type(value) is int and 0 <= value <= 100:
                observed = value
        status = ("accepted_unverified" if observed is None else
                  ("readback_match" if observed == _REQUESTED else "readback_mismatch"))
    return {"simulation_only": True, "physical_effect_verified": False,
            "scenario": scenario, "status": status, "requested": _REQUESTED,
            "observed_fixture_setting": observed, "fixture_requests": peer.requests}


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="gpro-copilot picture-wire-fixture", description=__doc__)
    parser.add_argument("scenario", nargs="?", default="match", choices=_SCENARIOS)
    args = parser.parse_args(argv)
    print(json.dumps(exercise(args.scenario), ensure_ascii=True))
    return 0
