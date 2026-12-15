"""Standard Android ADB transport and read-only device diagnostics."""
import ipaddress
import subprocess
from dataclasses import dataclass
from .profiles import identify

def normalize_address(raw: str) -> str:
    host, sep, port = raw.strip().partition(":")
    addr = ipaddress.IPv4Address(host)
    if not sep:
        port = "5555"
    if not port.isascii() or not port.isdecimal() or not 1 <= int(port) <= 65535:
        raise ValueError("Invalid ADB port")
    return f"{addr}:{int(port)}"

@dataclass
class Adb:
    address: str
    executable: str = "adb"
    timeout: float = 10.0

    def __post_init__(self):
        self.address = normalize_address(self.address)

    def _run(self, *args):
        result = subprocess.run([self.executable, *args], capture_output=True,
                                text=True, timeout=self.timeout, check=True)
        return result.stdout.strip()

    def connect(self):
        result = self._run("connect", self.address)
        if self._run("-s", self.address, "get-state") != "device":
            raise RuntimeError("ADB device not authorized or unavailable")
        return result

    def _read(self, *args):
        return self._run("-s", self.address, "shell", *args)

    def profile(self, edid=""):
        return identify(edid, self._read("getprop", "ro.product.model"))

    def diagnose(self):
        commands = {
            "model": ("getprop", "ro.product.model"),
            "fingerprint": ("getprop", "ro.build.fingerprint"),
            "android": ("getprop", "ro.build.version.release"),
            "kernel": ("uname", "-r"),
            "size": ("wm", "size"),
            "density": ("wm", "density"),
            "graphics_4kui": ("getprop", "ro.feature.graphics_4kui"),
            "source": ("settings", "get", "global", "mitv.tvplayer.hdmi.last.source"),
            "audio_pcm": ("cat", "/proc/asound/pcm"),
        }
        result = {}
        for key, args in commands.items():
            try:
                result[key] = {"value": self._read(*args)}
            except (subprocess.SubprocessError, OSError) as exc:
                result[key] = {"error": str(exc)}
        return result
