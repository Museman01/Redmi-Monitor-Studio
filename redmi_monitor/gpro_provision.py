"""Pure Agent v2.0 artifact and provisioning decisions for the Python port.

Based on silence1422/GProCopilot v1.0.6 (MIT, see third_party/gprocopilot).
No download, ADB process, network discovery, or install is performed here.
"""
from dataclasses import dataclass
from enum import Enum
import hashlib
from hmac import compare_digest
from pathlib import Path

@dataclass(frozen=True)
class AgentRelease:
    repository: str
    tag: str
    version_code: int
    sha256: str

PINNED_AGENT = AgentRelease(
    "silence1422/GProCopilotAgent", "v2.0", 12,
    "2cbb9583207e5d4beb1592322fa42d1a5ae097c711769a847cf4ed05f58d3dcc",
)
AGENT_PACKAGE = "com.silencelee.agent"
AGENT_TCP_PORT = 39876

def verify_local_apk(path: Path, release: AgentRelease = PINNED_AGENT) -> None:
    """Check a local APK against the trusted digest before later deployment."""
    digest = hashlib.sha256()
    with path.open("rb") as fh:
        # Keep the streaming check available on the supported Python 3.10.
        for chunk in iter(lambda: fh.read(128 * 1024), b""):
            digest.update(chunk)
    if not compare_digest(digest.hexdigest(), release.sha256):
        raise ValueError("Agent APK SHA-256 does not match the pinned release")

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

