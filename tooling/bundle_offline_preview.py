"""Package a previously verified Python wheel and its installer into a ZIP."""
from __future__ import annotations

import argparse
from hashlib import sha256
from io import BytesIO
import json
import os
from pathlib import Path
import re
import stat
import sys
from tempfile import NamedTemporaryFile
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

_WHEEL = re.compile(r"redmi_monitor_studio-[A-Za-z0-9.]+-py3-none-any\.whl")
_HASH = re.compile(r"[0-9a-f]{64}")
_COMMIT = re.compile(r"[0-9a-f]{40}")
_STAMP = (2020, 1, 1, 0, 0, 0)


def _read(path: Path, limit: int) -> bytes:
    if not stat.S_ISREG(path.lstat().st_mode):
        raise ValueError("input must be a regular file")
    with path.open("rb") as handle:
        blob = handle.read(limit + 1)
    if not blob or len(blob) > limit:
        raise ValueError("input is empty or larger than its limit")
    return blob


def assemble(*, verified: Path, readme: Path, commit: str, tree: str) -> tuple[bytes, str]:
    if not _COMMIT.fullmatch(commit) or not _COMMIT.fullmatch(tree):
        raise ValueError("expected exact Git commit and tree IDs")
    recorded = json.loads(_read(verified / "build-evidence.json", 128 * 1024))
    if not isinstance(recorded, dict):
        raise ValueError("build evidence must be a JSON object")
    wheel_name, digest = recorded.get("wheel"), recorded.get("sha256")
    check = recorded.get("installed_offline_check")
    if (type(wheel_name) is not str or not _WHEEL.fullmatch(wheel_name)
            or type(digest) is not str or not _HASH.fullmatch(digest)
            or recorded.get("record_verified") is not True
            or recorded.get("byte_identical") is not True
            or not isinstance(check, dict) or check.get("ok") is not True
            or check.get("simulation_only") is not True):
        raise ValueError("expected reproducibility and installed fixture evidence")
    wheel = _read(verified / wheel_name, 10 * 1024 * 1024)
    if sha256(wheel).hexdigest() != digest:
        raise ValueError("verified wheel does not match the evidence checksum")
    readme_bytes = _read(readme, 128 * 1024)
    readme_bytes.decode("utf-8")
    installer = _read(Path(__file__).with_name("install_offline_preview.py"), 128 * 1024)
    if recorded.get("installer_sha256") != sha256(installer).hexdigest():
        raise ValueError("installer does not match the verified source snapshot")
    for key, value in (("source_commit", commit), ("source_tree", tree)):
        if recorded.get("source_snapshot_verified") is not True or recorded.get(key) != value:
            raise ValueError("source-verified evidence must match the requested Git IDs")
    # Only attest to the offline verification performed by the input tool.
    for key in ("physical_display_verified", "native_windows_verified", "rust_port"):
        if key in recorded and recorded[key] is not False:
            raise ValueError("not a Python cloud-only preview record")
        recorded[key] = False
    members = (
        ("README-zh.md", readme_bytes),
        ("SHA256SUMS", f"{digest}  {wheel_name}\n".encode("ascii")),
        ("install_offline_preview.py", installer),
        ("build-evidence.json", (json.dumps(recorded, sort_keys=True, indent=2, ensure_ascii=True) + "\n").encode("ascii")),
        (wheel_name, wheel),
    )
    buffer = BytesIO()
    with ZipFile(buffer, "w") as archive:
        for name, data in members:
            info = ZipInfo(name, date_time=_STAMP)
            info.create_system = 3
            info.external_attr = (stat.S_IFREG | 0o644) << 16
            archive.writestr(info, data, compress_type=ZIP_DEFLATED, compresslevel=6)
    payload = buffer.getvalue()
    with ZipFile(BytesIO(payload)) as archive:
        if archive.namelist() != [name for name, _ in members] or archive.testzip() is not None:
            raise OSError("assembled archive failed integrity checks")
    return payload, wheel_name


def retain(output: Path, payload: bytes) -> None:
    """Publish complete bytes without replacing an existing destination."""
    if output.parent.is_symlink() or not output.parent.is_dir():
        raise ValueError("output directory must already exist and not be a symlink")
    temp = None
    try:
        with NamedTemporaryFile(dir=output.parent, prefix=".preview-bundle-", delete=False) as out:
            temp = Path(out.name)
            out.write(payload)
            out.flush()
            os.fsync(out.fileno())
        os.link(temp, output)
    finally:
        if temp is not None:
            temp.unlink(missing_ok=True)


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--verified-dir", type=Path, required=True)
    parser.add_argument("--readme", type=Path, required=True)
    parser.add_argument("--source-commit", required=True)
    parser.add_argument("--source-tree", required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args(argv)
    try:
        expected = f"gprocopilot-python-preview-{args.source_commit[:7]}.zip"
        if args.output.name != expected:
            raise ValueError("output basename must identify the source commit")
        payload, wheel = assemble(verified=args.verified_dir, readme=args.readme,
                                  commit=args.source_commit, tree=args.source_tree)
        retain(args.output, payload)
    except (OSError, ValueError, KeyError, OverflowError, RecursionError) as exc:
        print(f"Could not create preview bundle: {exc}", file=sys.stderr)
        return 2
    print(json.dumps({"archive": args.output.name, "sha256": sha256(payload).hexdigest(), "wheel": wheel},
                     sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
