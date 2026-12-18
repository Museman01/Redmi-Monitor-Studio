#!/usr/bin/env python3
"""Consumer startup smoke for a known Redmi Monitor Studio x64 portable ZIP."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import re
import struct
import subprocess
import tempfile
import time
import zipfile

LOADER = "WebView2Loader.dll"
SUMS = "SHA256SUMS.txt"
HEX = re.compile(r"[a-f0-9]{64}\Z")
MAX_ARCHIVE = 200 * 1024 * 1024


def portable_payload(path, sha256):
    if not HEX.fullmatch(sha256) or path.stat().st_size > MAX_ARCHIVE:
        raise ValueError("A trusted ZIP SHA-256 and bounded archive are required")
    if hashlib.sha256(path.read_bytes()).hexdigest() != sha256:
        raise ValueError("ZIP SHA-256 mismatch")
    with zipfile.ZipFile(path) as archive:
        entries = archive.infolist()
        names = [e.filename for e in entries]
        if len(set(names)) != len(names) or sum(e.file_size for e in entries) > MAX_ARCHIVE:
            raise ValueError("Duplicate paths or oversized ZIP")
        if any("/" in n or "\\" in n or ":" in n or n in (".", "..") for n in names):
            raise ValueError("Only flat portable ZIP entries are allowed")
        exe = [n for n in names if re.fullmatch(r"Redmi-Monitor-Studio-(?:windows-x64|[a-z0-9-]+-win-x64-dev)\.exe", n)]
        if len(exe) != 1 or SUMS not in names:
            raise ValueError("Missing unique x64 app or checksums")
        runtime = {exe[0]} | ({LOADER} if LOADER in names else set())
        if exe[0].endswith("-dev.exe") and LOADER not in runtime:
            raise ValueError("Missing WebView2Loader from the GNU development ZIP")
        if any(Path(n).suffix.lower() != ".md" for n in set(names) - runtime - {SUMS}):
            raise ValueError("Unexpected archive entry")
        expected = {}
        for line in archive.read(SUMS).decode("ascii").splitlines():
            digest, name = line.split(maxsplit=1)
            if name in expected or name not in runtime or not HEX.fullmatch(digest):
                raise ValueError("Invalid file checksum manifest")
            expected[name] = digest
        if set(expected) != runtime:
            raise ValueError("Incomplete file checksum manifest")
        payload = {}
        for name in sorted(runtime):
            data = archive.read(name)
            if hashlib.sha256(data).hexdigest() != expected[name]:
                raise ValueError("File checksum mismatch")
            offset = struct.unpack_from("<I", data, 0x3C)[0]
            if (data[:2] != b"MZ" or data[offset:offset + 6] != b"PE\0\0\x64\x86"
                    or struct.unpack_from("<H", data, offset + 24)[0] != 0x20B):
                raise ValueError("Expected x64 PE32+ executable or DLL")
            payload[name] = data
        return exe[0], payload


def smoke(exe_name, payload, timeout):
    if os.name != "nt":
        raise RuntimeError("Native Windows required; archive validation alone is not startup")
    with tempfile.TemporaryDirectory(prefix="rms-portable-smoke-") as root:
        root = Path(root)
        profile = root / "rms-measure-smoke"
        appdata = root / "appdata"
        localdata = root / "localappdata"
        for directory in (profile, appdata, localdata):
            directory.mkdir()
        for name, data in payload.items():
            (root / name).write_bytes(data)
        env = dict(os.environ, WEBVIEW2_USER_DATA_FOLDER=str(profile),
                   RMS_MEASURE_MEMORY_TARGET="normal", APPDATA=str(appdata),
                   LOCALAPPDATA=str(localdata))
        env.pop("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", None)
        marker = profile / "rms-ui-ready.txt"
        started = time.monotonic()
        proc = subprocess.Popen([str(root / exe_name)], cwd=root, env=env)
        try:
            while time.monotonic() - started < timeout:
                code = proc.poll()
                if code is not None:
                    raise RuntimeError(f"App exited before readiness: {code:#x}")
                if marker.is_file():
                    try:
                        ms = float(marker.read_text("ascii").strip())
                    except (ValueError, OSError):
                        ms = math.nan
                    if math.isfinite(ms) and 0 <= ms <= 60000 and proc.poll() is None:
                        return {"status": "webview-render-ready", "navigationReadyMs": ms,
                                "elapsedMs": round((time.monotonic() - started) * 1000)}
                time.sleep(.1)
            raise TimeoutError("No app-generated WebView readiness marker before deadline")
        finally:
            if proc.poll() is None:
                taskkill = Path(os.environ["SystemRoot"]) / "System32" / "taskkill.exe"
                try:
                    subprocess.run([str(taskkill), "/PID", str(proc.pid), "/T", "/F"],
                                   check=False, timeout=8, capture_output=True)
                finally:
                    if proc.poll() is None:
                        proc.kill()
                    proc.wait(timeout=8)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("zip", type=Path)
    parser.add_argument("--sha256", required=True)
    parser.add_argument("--timeout", type=int, default=60, choices=range(5, 121), metavar="5..120")
    parser.add_argument("--verify-only", action="store_true")
    args = parser.parse_args()
    name, payload = portable_payload(args.zip, args.sha256)
    result = {"status": "archive-verified-only"} if args.verify_only else smoke(name, payload, args.timeout)
    print(json.dumps(dict(result, zipSha256=args.sha256, executable=name), sort_keys=True))


if __name__ == "__main__":
    main()
