"""Pure Agent v2.0 artifact and provisioning decisions for the Python port.

Based on silence1422/GProCopilot v1.0.6 (MIT, see third_party/gprocopilot).
No download, ADB process, network discovery, or install is performed here.
"""
from dataclasses import dataclass
from enum import Enum
import hashlib
from hmac import compare_digest
import os
from pathlib import Path
import stat

@dataclass(frozen=True)
class AgentRelease:
    repository: str
    tag: str
    version_code: int
    sha256: str
    size_bytes: int | None = None

PINNED_AGENT = AgentRelease(
    "silence1422/GProCopilotAgent", "v2.0", 12,
    "2cbb9583207e5d4beb1592322fa42d1a5ae097c711769a847cf4ed05f58d3dcc",
    65_963,  # GProCopilotAgent.apk asset size in the pinned release metadata.
)
AGENT_PACKAGE = "com.silencelee.agent"
AGENT_TCP_PORT = 39876
_MAX_APK_BYTES = 16 * 1024 * 1024
_WINDOWS = os.name == "nt"

def verify_local_apk(path: Path, release: AgentRelease = PINNED_AGENT) -> None:
    """Check one stable, size-bounded regular file against a specified pin."""
    pin_size = release.size_bytes
    if pin_size is not None and (type(pin_size) is not int or not 0 < pin_size <= _MAX_APK_BYTES):
        raise ValueError("Invalid Agent release file size")
    expected = path.lstat()
    if not stat.S_ISREG(expected.st_mode) or not 0 < expected.st_size <= _MAX_APK_BYTES:
        raise ValueError("Agent APK must be a bounded regular file")
    if pin_size is not None and expected.st_size != pin_size:
        raise ValueError("Agent APK size does not match the pinned release")

    def identity(info: os.stat_result) -> tuple[int, int, int, int, int]:
        # Windows lstat gives creation time in st_ctime_ns, but fstat can
        # report metadata-change time. Use creation time across the two APIs.
        timestamp = (getattr(info, "st_birthtime_ns", info.st_ctime_ns)
                     if _WINDOWS else info.st_ctime_ns)
        return info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, timestamp

    def unchanged(before: os.stat_result, after: os.stat_result) -> bool:
        # Same-source checks can also compare the original ctime semantics.
        return (stat.S_ISREG(after.st_mode) and identity(before) == identity(after)
                and before.st_ctime_ns == after.st_ctime_ns)

    flags = os.O_RDONLY | getattr(os, "O_BINARY", 0) | getattr(os, "O_NOFOLLOW", 0)
    # If the path changes to a FIFO between lstat and open on POSIX, do
    # not wait for a writer; the fstat must still prove a regular file.
    flags |= getattr(os, "O_NONBLOCK", 0)
    fd = os.open(path, flags)
    try:
        initial = os.fstat(fd)
        if not stat.S_ISREG(initial.st_mode) or identity(initial) != identity(expected):
            raise ValueError("Agent APK changed before hashing")
        digest = hashlib.sha256()
        remaining = initial.st_size
        while remaining:
            chunk = os.read(fd, min(remaining, 128 * 1024))
            if not chunk:
                raise ValueError("Agent APK ended before its expected size")
            digest.update(chunk)
            remaining -= len(chunk)
        # Never read beyond the already verified byte count. Catch growth or
        # replacement without following the potentially changed final entry.
        last = path.lstat()
        if not unchanged(initial, os.fstat(fd)) or not unchanged(expected, last):
            raise ValueError("Agent APK changed while hashing")
        if not compare_digest(digest.hexdigest(), release.sha256):
            raise ValueError("Agent APK SHA-256 does not match the pinned release")
    finally:
        os.close(fd)


class ProvisionAction(Enum):
    NONE = "no_change"
    CONNECT = "connect"
    START = "start_service"
    INSTALL = "install_and_start"
    UPDATE = "update_and_start"
    BLOCKED = "blocked"

@dataclass(frozen=True)
class ProvisionPlan:
    action: ProvisionAction
    reason: str | None = None

def plan_provisioning(*, adb_connected: bool, tcp_ready: bool, package_installed: bool,
                      process_running: bool, apk_available: bool,
                      installed_version: int | None = None,
                      bundled_version: int | None = None) -> ProvisionPlan:
    """Port AgentProvisioning.plan as a pure decision, not permission to act."""
    for version in (installed_version, bundled_version):
        if version is not None and (type(version) is not int or version < 0):
            raise ValueError("Agent versionCode must be a nonnegative integer")
    outdated = (bundled_version is not None and bundled_version > 0 and
                installed_version is not None and installed_version < bundled_version)
    if outdated:
        if not adb_connected:
            return ProvisionPlan(ProvisionAction.BLOCKED, "adb_unavailable_for_update")
        if not apk_available:
            return ProvisionPlan(ProvisionAction.BLOCKED, "apk_unavailable")
        return ProvisionPlan(ProvisionAction.UPDATE if package_installed else ProvisionAction.INSTALL)
    if tcp_ready:
        return ProvisionPlan(ProvisionAction.NONE)
    if not adb_connected:
        return ProvisionPlan(ProvisionAction.BLOCKED, "adb_unavailable")
    if not package_installed:
        return (ProvisionPlan(ProvisionAction.INSTALL) if apk_available
                else ProvisionPlan(ProvisionAction.BLOCKED, "apk_unavailable"))
    return ProvisionPlan(ProvisionAction.CONNECT if process_running else ProvisionAction.START)

