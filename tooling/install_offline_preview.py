"""Verify or install the supplied Python preview without an index."""
from __future__ import annotations

import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory
from typing import Sequence


def verify_bundle(folder: Path) -> tuple[str, bytes]:
    manifest = folder / "SHA256SUMS"
    if manifest.is_symlink() or not manifest.is_file() or manifest.stat().st_size > 256:
        raise ValueError("missing or invalid SHA256SUMS")
    entry = re.fullmatch(
        r"([0-9a-f]{64})  (redmi_monitor_studio-[A-Za-z0-9.]+-py3-none-any\.whl)\n?",
        manifest.read_text(encoding="ascii"),
    )
    if entry is None:
        raise ValueError("expected one preview wheel in SHA256SUMS")
    expected, filename = entry.groups()
    wheel = folder / filename
    if wheel.is_symlink() or not wheel.is_file() or wheel.stat().st_size > 10 * 1024 * 1024:
        raise ValueError("expected a regular preview wheel under 10 MiB")
    with wheel.open("rb") as stream:
        data = stream.read(10 * 1024 * 1024 + 1)
    if len(data) > 10 * 1024 * 1024 or sha256(data).hexdigest() != expected:
        raise ValueError("wheel checksum mismatch")
    return filename, data


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument("--target", type=Path, help="new directory for the preview virtual environment")
    action.add_argument("--verify-only", action="store_true",
                        help="check the bundled wheel checksum without installing or running it")
    options = parser.parse_args(argv)
    phase = "checking Python version"
    created = False
    try:
        if sys.version_info < (3, 10):
            raise ValueError("Python 3.10 or newer is required")
        phase = "verifying the bundle checksum"
        wheel_name, wheel_bytes = verify_bundle(Path(__file__).resolve().parent)
        if options.verify_only:
            print(json.dumps({"checksum_verified": True, "installed": False,
                              "wheel": wheel_name, "sha256": sha256(wheel_bytes).hexdigest()}, ensure_ascii=True))
            return 0
        phase = "creating the target directory"
        target = options.target.absolute()
        if os.path.lexists(target):
            raise FileExistsError("expected a new target directory")
        env = {k: v for k, v in os.environ.items() if not k.upper().startswith(("PYTHON", "PIP_"))}
        env.update(PIP_NO_INDEX="1", PIP_CONFIG_FILE=os.devnull, PIP_DISABLE_PIP_VERSION_CHECK="1")

        def run(*args):
            return subprocess.run(args, cwd=target, env=env, check=True, capture_output=True,
                                  text=True, encoding="utf-8", timeout=120).stdout

        phase = "checking for Python venv and ensurepip"
        subprocess.run(
            (sys.executable, "-I", "-c", "import venv; import ensurepip; ensurepip.version()"),
            env=env, check=True, capture_output=True, timeout=30,
        )
        phase = "creating the target directory"
        target.mkdir(exist_ok=False)
        created = True
        phase = "creating the Python virtual environment"
        run(sys.executable, "-I", "-m", "venv", str(target))
        bin_dir = target / ("Scripts" if os.name == "nt" else "bin")
        python = bin_dir / ("python.exe" if os.name == "nt" else "python")
        executable = bin_dir / ("gpro-copilot.exe" if os.name == "nt" else "gpro-copilot")
        phase = "installing the verified wheel offline"
        with TemporaryDirectory(prefix="verified-preview-", dir=target) as scratch:
            wheel = Path(scratch) / wheel_name
            wheel.write_bytes(wheel_bytes)
            run(str(python), "-I", "-m", "pip", "install", "--no-index", "--no-deps", "--no-cache-dir", str(wheel))
        phase = "running the installed offline fixture"
        check = json.loads(run(str(executable), "--offline-check"))
        if (not isinstance(check, dict) or check.get("ok") is not True
                or check.get("simulation_only") is not True or check.get("authentication") != "fixture"
                or check.get("read_scopes") != ["overview", "picture", "audio", "game", "light"]
                or check.get("disconnect") != "cleared"):
            raise ValueError("installed preview did not produce the offline fixture result")
    except (OSError, ValueError, subprocess.SubprocessError) as exc:
        suffix = (" The new directory may contain a partial install; choose a different new target for a retry."
                  if created else " No target directory was created.")
        if phase == "checking for Python venv and ensurepip":
            suffix += " Use a Python installation with venv and ensurepip available."
        print(f"Preview setup failed while {phase} ({type(exc).__name__}).{suffix}", file=sys.stderr)
        return 2
    print(json.dumps({"installed": True, "executable": str(executable), "self_check": check},
                     ensure_ascii=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
