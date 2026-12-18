"""Pure GProCopilot v1.0.6 identity rules. No OS reads or writes.

Upstream commit: 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d.
MonitorModelRegistry.swift blob d73267fa70d0735980d5bb088b6b4f11ed2a88e5;
MonitorEDIDIdentity.swift blob 56710563004044a64422ba831759557e35856a33;
ConnectionCoordinator.swift blob da63dd098c94c77c532d570642803ab5e4e34b27.
MonitorEDID.swift blob f0e9f97f6a22674ae431d2156677737597eb0a63.
Registry data and matching rules adapted from GProCopilot (MIT),
copyright (c) 2026 silenceLee. See docs/GPROCOPILOT_IDENTITY_LICENSE.txt.

The raw parser assumes bytes from a trusted display reader; like the upstream
parser it is not a full EDID validator. A recognized model is not evidence of
current attachment, identity of an Agent, firmware or command capabilities.
"""
from dataclasses import dataclass
from datetime import datetime
from enum import Enum
import re
from typing import Iterable, Mapping

UPSTREAM_COMMIT = "6786a876f9ee5fbd31fbb037bb026ab93da6ca9d"
EDID_PRODUCT_NAME = "Mi Monitor"
UNKNOWN_DISPLAY_NAME = "MiMonitor"


@dataclass(frozen=True)
class MonitorModel:
    id: str
    display_name: str
    edid_identifier: str | None
    subtitle: str | None

    @property
    def is_identified(self) -> bool:
        return self.edid_identifier is not None


G_PRO_27U_2026 = MonitorModel("G Pro 27U 2026", "G Pro 27U 2026", "XMI3009", "4K Mini LED Monitor")
# Upstream uses no year in this label; the older/2025 candidate is not the 2026 revision.
G_PRO_27U = MonitorModel("G Pro 27U", "G Pro 27U", "XMI27B3", "4K Mini LED Monitor")
G_PRO_32U_2026 = MonitorModel("G Pro 32U 2026", "G Pro 32U 2026", None, None)
UNIDENTIFIED = MonitorModel("Unknown", UNKNOWN_DISPLAY_NAME, None, "Monitor")
ALL_MODELS = (G_PRO_27U_2026, G_PRO_27U, G_PRO_32U_2026)
MATCHED_MODELS = tuple(m for m in ALL_MODELS if m.is_identified)
_BY_EDID = {m.edid_identifier: m for m in MATCHED_MODELS}
_BY_ID = {m.id: m for m in (*ALL_MODELS, UNIDENTIFIED)}


def _vendor(value: object) -> str | None:
    normalized = value.strip() if isinstance(value, str) else ""
    return normalized.upper() if re.fullmatch(r"[A-Za-z]{3}", normalized) else None


def edid_identifier(manufacturer: str | None, product_id: int | None) -> str | None:
    vendor = _vendor(manufacturer)
    if vendor is None or type(product_id) is not int or not 0 <= product_id <= 0xFFFF:
        return None
    return f"{vendor}{product_id:04X}"


def normalize_edid_identifier(identifier: str | None) -> str | None:
    value = identifier.strip() if isinstance(identifier, str) else ""
    return value.upper() if re.fullmatch(r"[A-Za-z]{3}[0-9A-Fa-f]{4}", value) else None


def model_for_edid(identifier: str | None) -> MonitorModel | None:
    return _BY_EDID.get(normalize_edid_identifier(identifier))


def model_for_id(model_id: str | None) -> MonitorModel | None:
    return _BY_ID.get(model_id) if isinstance(model_id, str) else None


def _decode_pnp(raw: int) -> str | None:
    letters = tuple((raw >> shift) & 31 for shift in (10, 5, 0))
    if all(1 <= code <= 26 for code in letters):
        return "".join(chr(64 + code) for code in letters)
    return None


def _manufacturer_attribute(product: Mapping[str, object]) -> str | None:
    manufacturer = product.get("ManufacturerID")
    if direct := _vendor(manufacturer):
        return direct
    if isinstance(manufacturer, str) and re.fullmatch(r"(?:[0-9A-Fa-f]{2}-){2}[0-9A-Fa-f]{2}", manufacturer.strip()):
        first, second, _ = manufacturer.strip().split("-")
        if decoded := _decode_pnp(int(first + second, 16)):
            return decoded
    legacy = product.get("LegacyManufacturerID")
    if type(legacy) is int:
        if decoded := _decode_pnp(legacy & 0xFFFF):
            return decoded
    return _vendor(product.get("ManufacturerName"))


def _product_attribute(value: object) -> int | None:
    if isinstance(value, str):
        normalized = value.strip()
        if not re.fullmatch(r"[+-]?[0-9]{1,19}", normalized):
            return None
        value = int(normalized)
    return value if type(value) is int and 0 <= value <= 0xFFFF else None


def _raw_name(raw: bytes) -> str | None:
    if len(raw) >= 128:
        for start in range(54, 109, 18):
            if raw[start + 3] == 0xFC:
                name = re.split(rb"[\n\x00]", raw[start + 5:start + 18], maxsplit=1)[0]
                if decoded := name.decode("utf-8", errors="replace").strip():
                    return decoded
    return None


@dataclass(frozen=True)
class EDIDIdentity:
    manufacturer: str | None
    product_id: int | None
    product_name: str | None
    edid_uuid: str | None

    @property
    def identifier(self) -> str | None:
        return edid_identifier(self.manufacturer, self.product_id)

    @property
    def is_xiaomi_monitor(self) -> bool:
        return _vendor(self.manufacturer) == "XMI" or EDID_PRODUCT_NAME.casefold() in (self.product_name or "").casefold()


def parse_edid_identity(
    attributes: Mapping[str, object] | None = None, *,
    display_uuid: str | None = None, raw_edid: bytes | None = None,
) -> EDIDIdentity | None:
    """Parse supplied bytes/attributes; never enumerate displays."""
    product = (attributes or {}).get("ProductAttributes")
    if not isinstance(product, Mapping):
        product = {}
    raw = raw_edid or b""
    manufacturer = _decode_pnp(int.from_bytes(raw[8:10], "big")) if len(raw) >= 10 else None
    manufacturer = manufacturer or _manufacturer_attribute(product)
    product_id = int.from_bytes(raw[10:12], "little") if len(raw) >= 12 else _product_attribute(product.get("ProductID"))
    name = product.get("ProductName")
    name = name.strip() if isinstance(name, str) else _raw_name(raw)
    if manufacturer is None and product_id is None and not name:
        return None
    return EDIDIdentity(manufacturer, product_id, name, display_uuid or None)


@dataclass(frozen=True)
class EDIDSnapshot:
    identity: EDIDIdentity
    supports_backlight_control: bool


def select_external_xiaomi(snapshots: Iterable[EDIDSnapshot]) -> EDIDIdentity | None:
    """Use supplied candidates; unlike upstream first-match, ambiguity is unavailable."""
    eligible = [s.identity for s in snapshots
                if not s.supports_backlight_control and s.identity.is_xiaomi_monitor]
    return eligible[0] if len(eligible) == 1 else None


class ResolutionKind(str, Enum):
    IDENTIFIED = "identified"
    UNKNOWN = "unknown"
    UNAVAILABLE = "unavailable"


@dataclass(frozen=True)
class ModelResolution:
    kind: ResolutionKind
    model: MonitorModel | None = None
    identifier: str | None = None


def resolve_model(identity: EDIDIdentity | None) -> ModelResolution:
    if identity is None:
        return ModelResolution(ResolutionKind.UNAVAILABLE)
    identifier = identity.identifier
    model = model_for_edid(identifier)
    return ModelResolution(ResolutionKind.IDENTIFIED if model else ResolutionKind.UNKNOWN, model, identifier)


@dataclass(frozen=True)
class MonitorIdentityProfile:
    edid_identifier: str | None
    model_id: str
    display_name: str
    last_verified_at: datetime
    product_name: str | None
    edid_uuid: str | None

    @classmethod
    def from_edid(cls, identity: EDIDIdentity | None, *, verified_at: datetime) -> "MonitorIdentityProfile | None":
        if identity is None:
            return None
        resolution = resolve_model(identity)
        model = resolution.model or UNIDENTIFIED
        return cls(resolution.identifier, model.id, model.display_name,
                   verified_at, identity.product_name, identity.edid_uuid)

    @property
    def resolved_model(self) -> MonitorModel | None:
        model = model_for_id(self.model_id)
        if model == UNIDENTIFIED:
            return model
        if model is None or model.edid_identifier is None:
            return None
        return model if normalize_edid_identifier(self.edid_identifier) == model.edid_identifier else None

    @property
    def safe_display_name(self) -> str:
        return (self.resolved_model or UNIDENTIFIED).display_name


@dataclass(frozen=True)
class SessionIdentity:
    """Host is canonicalized by the authenticated transport, not by this module."""
    host: str
    port: int
    device_id: str


def trusted_cached_profile(
    profile: MonitorIdentityProfile | None, *,
    saved: SessionIdentity | None, authenticated: SessionIdentity | None,
) -> MonitorIdentityProfile | None:
    """Use cache only on a current trusted endpoint and exact Agent ID match.

    The caller must supply authenticated session evidence and clear it on
    disconnect. The returned record is historical, not live EDID or capabilities.
    """
    if (saved is None or authenticated is None or saved != authenticated
            or not saved.host.strip() or not saved.device_id.strip()
            or type(saved.port) is not int or not 1 <= saved.port <= 65535
            or profile is None or profile.resolved_model is None):
        return None
    return profile


def refresh_cached_profile(
    profile: MonitorIdentityProfile | None,
    identity: EDIDIdentity | None, *,
    saved: SessionIdentity | None, authenticated: SessionIdentity | None,
    verified_at: datetime,
) -> MonitorIdentityProfile | None:
    """Return a replacement in memory; unavailable data preserves trusted cache."""
    candidate = (MonitorIdentityProfile.from_edid(identity, verified_at=verified_at)
                 if identity is not None else profile)
    return trusted_cached_profile(candidate, saved=saved, authenticated=authenticated)
