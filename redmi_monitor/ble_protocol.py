"""MonitorSwitch wire protocol, adapted to the shared Python core.

Protocol reference: MonitorSwitch (MIT), macOS BleProtocol.swift and
Windows BleProtocol.cpp. See third_party/monitorswitch/LICENSE.
"""
import json
from enum import Enum
from .profiles import Source

SERVICE_UUID = "7E3A0001-9B4C-4F12-A8D5-6C1E2B3A4D00"
COMMAND_UUID = "7E3A0002-9B4C-4F12-A8D5-6C1E2B3A4D00"
RESPONSE_UUID = "7E3A0003-9B4C-4F12-A8D5-6C1E2B3A4D00"

class Command(str, Enum):
    AUTH = "AUTH"
    STATE = "STATE"
    SOURCE = "SOURCE"
    VOLUME = "VOLUME"
    MUTE = "MUTE"
    BACKLIGHT = "BACKLIGHT"
    PING = "PING"

def bounded(value, low, high):
    if type(value) is not int or not low <= value <= high:
        raise ValueError("Value out of range")
    return value

def encode(command: Command, value=None) -> bytes:
    command = Command(command)
    if command is Command.AUTH:
        if not isinstance(value, str) or not value or any(ord(c) < 32 or ord(c) == 127 for c in value):
            raise ValueError("Invalid token")
    elif command is Command.SOURCE:
        if not isinstance(value, Source) and type(value) is not int:
            raise ValueError("Invalid source")
        value = int(Source(value))
    elif command is Command.VOLUME:
        bounded(value, 0, 100)
    elif command is Command.BACKLIGHT:
        bounded(value, 1, 100)
    elif value is not None:
        raise ValueError("Unexpected argument")
    line = (command.value + ("" if value is None else " " + str(value)) + "\n").encode("utf-8")
    if len(line) >= 120:
        raise ValueError("Command too long")
    return line

def decode(line: bytes) -> dict:
    if len(line) > 512:
        raise ValueError("Response too long")
    data = json.loads(line)
    if not isinstance(data, dict) or type(data.get("ok")) is not bool:
        raise ValueError("Invalid response")
    Command(data.get("cmd"))
    error = data.get("err")
    if data["ok"]:
        if error is not None:
            raise ValueError("Success contains error")
    elif not isinstance(error, str) or not error:
        raise ValueError("Missing error")
    for key, limits in {"volume": (0,100), "volumeMax": (100,100), "backlight": (1,100)}.items():
        if data.get(key) is not None:
            bounded(data[key], *limits)
    if data.get("source") is not None:
        Source(bounded(data["source"], 23, 30))
    if data.get("muted") is not None and type(data["muted"]) is not bool:
        raise ValueError("Invalid mute state")
    return data

class LineBuffer:
    def __init__(self):
        self.pending = bytearray()

    def append(self, fragment: bytes) -> list[bytes]:
        lines = []
        for byte in fragment:
            if byte == 10:
                lines.append(bytes(self.pending))
                self.pending.clear()
            elif len(self.pending) < 512:
                self.pending.append(byte)
            else:
                self.pending.clear()
                raise ValueError("Response too long")
        return lines
