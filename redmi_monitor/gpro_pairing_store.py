"""Portable pairing persistence boundary for future secure local adapters.

Only validated public routing metadata is serialized. Tokens are handed to an
injected credential vault; there is intentionally no plaintext vault fallback,
hardware discovery, socket work, keychain implementation, or credential input.
"""
from __future__ import annotations

from dataclasses import dataclass, replace
import ipaddress
import json
import re
from threading import RLock
from typing import Protocol

from .gprocopilot import Credentials

_ID = re.compile(r"[0-9a-f]{32}")
_REF = re.compile(r"[A-Za-z0-9_-]{1,48}")  # opaque; not the 64-hex token representation
_LABEL = re.compile(r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?")


class PairingError(ValueError):
    """Pairing failed without exposing secret inputs or backend messages."""


class CredentialVault(Protocol):
    """Secure adapter contract: fresh opaque IDs, never recycle; delete is idempotent."""
    def create(self, credentials: Credentials) -> str: ...
    def load(self, reference: str) -> Credentials | None: ...
    def delete(self, reference: str) -> None: ...


class PairingMetadata(Protocol):
    """Dedicated metadata namespace; compare and set is atomic, including on failure."""
    def load(self) -> str | None: ...
    def compare_and_set(self, expected: str | None, replacement: str) -> bool: ...


@dataclass(frozen=True)
class Endpoint:
    host: str
    port: int

    def __post_init__(self) -> None:
        if type(self.port) is not int or not 1 <= self.port <= 65535:
            raise PairingError("invalid pairing endpoint")
        if (not isinstance(self.host, str) or not self.host
                or self.host != self.host.strip() or "%" in self.host):
            raise PairingError("invalid pairing endpoint")
        host = self.host
        try:
            canonical = str(ipaddress.ip_address(host))
        except ValueError:
            canonical = host.lower().removesuffix(".")
            if (not canonical.isascii() or len(canonical) > 253
                    or not all(_LABEL.fullmatch(label) for label in canonical.split("."))
                    or canonical.replace(".", "").isdigit()):
                raise PairingError("invalid pairing endpoint") from None
        object.__setattr__(self, "host", canonical)


@dataclass(frozen=True)
class SessionEvidence:
    """Supplied by an authenticated connector, never obtained from metadata itself."""
    endpoint: Endpoint
    device_id: str
    generation: int
    authenticated: bool


@dataclass(frozen=True)
class PairingRecord:
    endpoint: Endpoint
    device_id: str
    credential_ref: str


@dataclass(frozen=True)
class PairingIndex:
    pairings: tuple[PairingRecord, ...] = ()
    selected: str | None = None
    retired: tuple[str, ...] = ()


@dataclass(frozen=True)
class ForgetResult:
    removed: bool
    cleanup_pending: bool = False


def _device(value: object) -> bool:
    return isinstance(value, str) and _ID.fullmatch(value) is not None


def _reference(value: object) -> bool:
    return isinstance(value, str) and _REF.fullmatch(value) is not None


def encode_index(index: PairingIndex) -> str:
    # This schema deliberately contains neither credentials nor cached auth state.
    serialized = json.dumps({
        "schema": 1,
        "selected": index.selected,
        "pairings": [{
            "host": record.endpoint.host, "port": record.endpoint.port,
            "device_id": record.device_id, "credential_ref": record.credential_ref,
        } for record in index.pairings],
        "retired": list(index.retired),
    }, sort_keys=True, separators=(",", ":"))
    decode_index(serialized)
    return serialized


def decode_index(raw: str | None) -> PairingIndex:
    if raw is None:
        return PairingIndex()
    try:
        data = json.loads(raw, object_pairs_hook=_unique_object)
        if type(data) is not dict or set(data) != {"schema", "selected", "pairings", "retired"}:
            raise ValueError
        if type(data["schema"]) is not int or data["schema"] != 1:
            raise ValueError
        if not isinstance(data["pairings"], list) or not isinstance(data["retired"], list):
            raise ValueError
        records = []
        ids: set[str] = set()
        endpoints: set[Endpoint] = set()
        refs: set[str] = set()
        for entry in data["pairings"]:
            if type(entry) is not dict or set(entry) != {"host", "port", "device_id", "credential_ref"}:
                raise ValueError
            device_id, ref = entry["device_id"], entry["credential_ref"]
            endpoint = Endpoint(entry["host"], entry["port"])
            if (not _device(device_id) or not _reference(ref) or device_id in ids
                    or endpoint in endpoints or ref in refs):
                raise ValueError
            ids.add(device_id)
            endpoints.add(endpoint)
            refs.add(ref)
            records.append(PairingRecord(endpoint, device_id, ref))
        for ref in data["retired"]:
            if not _reference(ref) or ref in refs:
                raise ValueError
            refs.add(ref)
        selected = data["selected"]
        if selected is not None and (not _device(selected) or selected not in ids):
            raise ValueError
        return PairingIndex(tuple(records), selected, tuple(data["retired"]))
    except (TypeError, ValueError):
        raise PairingError("invalid pairing metadata") from None


def _unique_object(pairs: list[tuple[str, object]]) -> dict[str, object]:
    data = {}
    for key, value in pairs:
        if key in data:
            raise ValueError
        data[key] = value
    return data


class PairingStore:
    """Fail closed on endpoint/Agent ID mismatch and on unavailable vault data.

    Calls are serialized per instance. Metadata CAS prevents unrelated changes
    from being overwritten by another instance. Credential cleanup is journaled
    separately from active bindings, so failed deletes never revive a pairing.
    """
    def __init__(self, metadata: PairingMetadata, vault: CredentialVault):
        self._metadata = metadata
        self._vault = vault
        self._lock = RLock()

    def _read(self) -> tuple[str | None, PairingIndex]:
        try:
            raw = self._metadata.load()
        except Exception:
            raise PairingError("pairing metadata unavailable") from None
        return raw, decode_index(raw)

    def _commit(self, expected: str | None, new: PairingIndex) -> None:
        serialized = encode_index(new)
        try:
            succeeded = self._metadata.compare_and_set(expected, serialized)
        except Exception:
            raise PairingError("pairing metadata could not be saved") from None
        if succeeded is not True:
            raise PairingError("pairing index changed; retry")

    @staticmethod
    def _check_evidence(endpoint: Endpoint, credentials: Credentials, proof: SessionEvidence) -> None:
        if (not isinstance(endpoint, Endpoint) or not isinstance(credentials, Credentials)
                or not isinstance(proof, SessionEvidence) or proof.authenticated is not True
                or type(proof.generation) is not int or proof.generation <= 0
                or proof.endpoint != endpoint or proof.device_id != credentials.device_id):
            raise PairingError("authenticated pairing evidence does not match")

    @staticmethod
    def _record(index: PairingIndex, device_id: str) -> PairingRecord | None:
        return next((record for record in index.pairings if record.device_id == device_id), None)

    def index(self) -> PairingIndex:
        with self._lock:
            return self._read()[1]

    def selected(self) -> PairingRecord | None:
        index = self.index()
        return self._record(index, index.selected) if index.selected is not None else None

    def _bind(self, raw: str | None, index: PairingIndex, endpoint: Endpoint,
              credentials: Credentials, old: PairingRecord | None) -> PairingRecord:
        if any(record.endpoint == endpoint and record != old for record in index.pairings):
            raise PairingError("endpoint already belongs to another device")
        try:
            ref = self._vault.create(credentials)
        except Exception:
            raise PairingError("credential vault unavailable") from None
        if (not _reference(ref) or ref in index.retired
                or any(record.credential_ref == ref for record in index.pairings)):
            raise PairingError("credential vault returned an invalid or reused reference")
        record = PairingRecord(endpoint, credentials.device_id, ref)
        records = tuple(record if item == old else item for item in index.pairings)
        if old is None:
            records += (record,)
        retired = index.retired + ((old.credential_ref,) if old is not None else ())
        new = replace(index, pairings=records, retired=retired)
        try:
            self._commit(raw, new)
        except PairingError:
            try:
                self._vault.delete(ref)
            except Exception:
                # No index references this secret; surface the recovery issue.
                raise PairingError("pairing not saved; unused vault entry requires cleanup") from None
            raise
        if old is not None:
            self._cleanup_best_effort(old.credential_ref)
        return record

    def pair(self, endpoint: Endpoint, credentials: Credentials, proof: SessionEvidence, *,
             replace_token: bool = False) -> PairingRecord:
        self._check_evidence(endpoint, credentials, proof)
        with self._lock:
            raw, index = self._read()
            old = self._record(index, credentials.device_id)
            if old is not None and old.endpoint != endpoint:
                raise PairingError("explicit endpoint rebind required")
            if old is not None and replace_token is not True:
                raise PairingError("explicit replacement of existing pairing required")
            return self._bind(raw, index, endpoint, credentials, old)

    def rebind(self, *, old_endpoint: Endpoint, new_endpoint: Endpoint,
               credentials: Credentials, proof: SessionEvidence,
               explicit_confirmation: bool) -> PairingRecord:
        if explicit_confirmation is not True:
            raise PairingError("explicit endpoint rebind confirmation required")
        self._check_evidence(new_endpoint, credentials, proof)
        with self._lock:
            raw, index = self._read()
            old = self._record(index, credentials.device_id)
            if old is None or old.endpoint != old_endpoint or old.endpoint == new_endpoint:
                raise PairingError("saved pairing does not match rebind request")
            return self._bind(raw, index, new_endpoint, credentials, old)

    def select(self, device_id: str) -> PairingRecord:
        with self._lock:
            raw, index = self._read()
            record = self._record(index, device_id)
            if record is None:
                raise PairingError("unknown paired device")
            if index.selected != device_id:
                self._commit(raw, replace(index, selected=device_id))
            return record

    def credentials_for(self, endpoint: Endpoint, *, expected_device_id: str) -> Credentials:
        """Release a secret to the caller only for an exact saved endpoint and Agent ID."""
        with self._lock:
            raw, index = self._read()
            record = self._record(index, expected_device_id)
            if record is None or record.endpoint != endpoint:
                raise PairingError("saved pairing does not match requested endpoint and device")
            try:
                credentials = self._vault.load(record.credential_ref)
            except Exception:
                raise PairingError("credential vault unavailable") from None
            if not isinstance(credentials, Credentials) or credentials.device_id != record.device_id:
                raise PairingError("paired credential missing or invalid")
            if self._read()[0] != raw:
                raise PairingError("pairing index changed; retry")
            return credentials

    def forget(self, endpoint: Endpoint, *, expected_device_id: str) -> ForgetResult:
        with self._lock:
            raw, index = self._read()
            record = self._record(index, expected_device_id)
            if record is None:
                return ForgetResult(False)
            if record.endpoint != endpoint:
                raise PairingError("saved pairing does not match requested endpoint and device")
            selected = None if index.selected == record.device_id else index.selected
            self._commit(raw, replace(index, selected=selected,
                                      pairings=tuple(item for item in index.pairings if item != record),
                                      retired=index.retired + (record.credential_ref,)))
            pending = self._cleanup_best_effort(record.credential_ref)
            return ForgetResult(True, pending is None or record.credential_ref in pending)

    def retry_cleanup(self) -> tuple[str, ...]:
        """Retry outstanding vault deletion; return references still pending."""
        with self._lock:
            return self._cleanup()

    def _cleanup(self, only: str | None = None) -> tuple[str, ...]:
        raw, index = self._read()
        remaining = []
        for ref in index.retired:
            if only is not None and ref != only:
                remaining.append(ref)
                continue
            try:
                self._vault.delete(ref)
            except Exception:
                remaining.append(ref)
        pending = tuple(remaining)
        if pending != index.retired:
            self._commit(raw, replace(index, retired=pending))
        return pending

    def _cleanup_best_effort(self, reference: str) -> tuple[str, ...] | None:
        try:
            return self._cleanup(only=reference)
        except PairingError:
            return None
