"""Shared hardware identifiers and input capabilities."""
from dataclasses import dataclass
from enum import IntEnum

class Source(IntEnum):
    HDMI1 = 23
    HDMI2 = 24
    DP = 29
    USBC = 30

@dataclass(frozen=True)
class Profile:
    year: int | None
    edid: str
    sources: frozenset[Source]

COMMON = frozenset((Source.HDMI1, Source.HDMI2, Source.DP))
ANDROID_FAMILY = Profile(None, "", COMMON)
PROFILES = {
    "XMI27B3": Profile(2025, "XMI27B3", COMMON),
    "XMI3009": Profile(2026, "XMI3009", COMMON | {Source.USBC}),
}

def identify(edid: str = "", model: str = "") -> Profile | None:
    key = edid.strip().upper()
    if key:
        return PROFILES.get(key)
    if model.strip().casefold() == "mitv-mffu1":
        return ANDROID_FAMILY
    return None

def validate_source(profile: Profile, source: Source) -> Source:
    source = Source(source)
    if source not in profile.sources:
        raise ValueError("Input is not available on this model")
    return source
