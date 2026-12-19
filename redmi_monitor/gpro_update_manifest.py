"""Pure GProCopilot v1.0.6 manifest and integrity policy, not an updater.

Source commit 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d:
GitHubReleaseClient.swift 22ac9cc27738583c90126a0ae16e4487ba5fe639,
AppUpdateInstaller.swift b28bb04be1b01b7bb6c90d810c9a45ef1eb8aa64,
StaticReleaseManifestTests.swift 12c04960e00f5860a287f5c423078d164e2a6d59.
MIT copyright (c) 2026 silenceLee; see docs/GPROCOPILOT_IDENTITY_LICENSE.txt.
No requests, downloads, OS operations, installation, or inferred authenticity.
The upstream route is macOS release metadata, not a Windows package channel.
"""
from dataclasses import dataclass
from enum import Enum
from hashlib import sha256
from hmac import compare_digest
import json
import re
from typing import Iterable
from urllib.parse import unquote, urlsplit

from .gpro_update_policy import AppVersion

RELEASE_URL_PREFIX = "/silence1422/GProCopilot/releases/"
LATEST_MANIFEST_URL = "https://github.com" + RELEASE_URL_PREFIX + "latest/download/latest.json"
SCHEMA_VERSION = 1
MANIFEST_TIMEOUT_SECONDS = 10
DOWNLOAD_TIMEOUT_SECONDS = 300
_SHA256 = re.compile(r"[0-9a-fA-F]{64}")
_REQUIRED = ("tag_name", "version", "title", "body", "html_url", "download_url")


class ManifestReason(str, Enum):
    DECODING_FAILED = "decodingFailed"
    INVALID_VERSION = "invalidVersion"


class ManifestError(ValueError):
    def __init__(self, reason: ManifestReason, tag: str | None = None):
        self.reason = reason
        self.tag = tag
        super().__init__(reason.value)


@dataclass(frozen=True)
class ReleaseManifest:
    version: str
    tag_name: str
    title: str
    body: str
    html_url: str
    download_url: str
    sha256: str | None


def is_valid_sha256(value: str | None) -> bool:
    return isinstance(value, str) and _SHA256.fullmatch(value) is not None


def is_safe_release_url(value: str) -> bool:
    """Pinned upstream HTTPS origin/path; reject ambiguous network encodings.

    Deliberately reject raw control/space/backslash and double-encoded percent
    paths rather than depend on Foundation/transport normalization.
    """
    if not isinstance(value, str) or re.search(r"[\x00-\x20\x7f\\]", value):
        return False
    try:
        parsed = urlsplit(value)
        path = unquote(parsed.path, errors="strict")
        return (value.startswith("https://") and
                parsed.netloc in ("github.com", "github.com:443") and
                path.startswith(RELEASE_URL_PREFIX) and
                ".." not in path.split("/") and
                not re.search(r"[\x00-\x1f\x7f\\%]", path))
    except ValueError:
        return False


def _unique_object(entries: list[tuple[str, object]]) -> dict[str, object]:
    obj = {}
    for key, value in entries:
        if key in obj:
            raise ValueError("duplicate manifest field")
        obj[key] = value
    return obj


def _reject_constant(value: str) -> None:
    raise ValueError("not a JSON number")


def parse_manifest(payload: bytes | str) -> ReleaseManifest | None:
    """Parse an already obtained static payload. Known prereleases return None."""
    try:
        if not isinstance(payload, (bytes, str)):
            raise ValueError("invalid manifest payload type")
        data = json.loads(payload, object_pairs_hook=_unique_object, parse_constant=_reject_constant)
    except (ValueError, RecursionError) as exc:
        raise ManifestError(ManifestReason.DECODING_FAILED) from exc
    if (not isinstance(data, dict) or type(data.get("schema_version")) is not int
            or data["schema_version"] != SCHEMA_VERSION
            or any(not isinstance(data.get(key), str) for key in _REQUIRED)
            or not data["title"].strip()
            or not is_safe_release_url(data["html_url"]) or not is_safe_release_url(data["download_url"])):
        raise ManifestError(ManifestReason.DECODING_FAILED)
    digest = data.get("sha256")
    if digest is not None and not is_valid_sha256(digest):
        raise ManifestError(ManifestReason.DECODING_FAILED)
    version = AppVersion.parse(data["version"])
    tag = AppVersion.parse(data["tag_name"])
    if version is None or tag is None or version != tag:
        raise ManifestError(ManifestReason.INVALID_VERSION, data["tag_name"])
    if version.is_prerelease:
        return None
    return ReleaseManifest(version.display_string, data["tag_name"], data["title"], data["body"],
                           data["html_url"], data["download_url"],
                           digest.lower() if digest is not None else None)


class DigestResult(str, Enum):
    VERIFIED = "verified"
    MISSING = "missing"
    INVALID = "invalid"
    MISMATCH = "mismatch"


def check_asset_digest(expected: str | None, chunks: Iterable[bytes]) -> DigestResult:
    """Hash supplied in-memory chunks; caller owns stream provenance and transport."""
    if expected is None:
        return DigestResult.MISSING
    if not is_valid_sha256(expected):
        return DigestResult.INVALID
    digest = sha256()
    for chunk in chunks:
        digest.update(chunk)
    return (DigestResult.VERIFIED if compare_digest(digest.hexdigest(), expected.lower())
            else DigestResult.MISMATCH)


def asset_metadata_eligible(manifest: ReleaseManifest) -> bool:
    """A trusted metadata channel and native installer checks remain separate."""
    return is_safe_release_url(manifest.download_url) and is_valid_sha256(manifest.sha256)


def bundle_metadata_matches(*, app_entries: int, is_directory: bool, is_symlink: bool,
                            plist_is_inside: bool, actual_id: str | None, installed_id: str | None,
                            actual_version: str, manifest: ReleaseManifest) -> bool:
    """Evaluate upstream Mac bundle facts provided by a future platform adapter."""
    if (app_entries != 1 or not is_directory or is_symlink or not plist_is_inside
            or not installed_id or actual_id != installed_id):
        return False
    version = AppVersion.parse(actual_version)
    return version is not None and version == AppVersion.parse(manifest.version)
