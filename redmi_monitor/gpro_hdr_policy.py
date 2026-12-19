"""Pure precision-dimming HDR/SDR binding from GProCopilot v1.0.6.

Source: silence1422/GProCopilot, 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d:
Core/Coordinators/HDRDimmingCoordinator.swift, Core/ControlPipeline.swift
(validateWriteGate, setLocalDimming, refreshSignalDomain), App/AppState.swift,
Infrastructure/Storage/AppPreferenceKey.swift, and HDRDimmingCoordinatorTests.swift.
Copyright (c) 2026 silenceLee (MIT). No I/O, timers, or hardware dispatch.
"""
from dataclasses import dataclass, replace
from typing import Mapping

ENABLED_KEY = "gpro.binding.hdrDimmingEnabled"
HDR_LEVEL_KEY = "gpro.binding.hdrDimmingHDRLevel"
SDR_LEVEL_KEY = "gpro.binding.hdrDimmingSDRLevel"


def _valid_level(level: object, hdr: bool) -> bool:
    return type(level) is int and int(hdr) <= level <= 3


@dataclass(frozen=True)
class DimmingMemory:
    enabled: bool = False
    hdr_level: int = 3
    sdr_level: int = 0

    @classmethod
    def from_preferences(cls, preferences: Mapping[str, object]) -> "DimmingMemory":
        hdr = preferences.get(HDR_LEVEL_KEY)
        sdr = preferences.get(SDR_LEVEL_KEY)
        return cls(
            enabled=preferences.get(ENABLED_KEY) is True,
            hdr_level=hdr if _valid_level(hdr, True) else 3,
            sdr_level=sdr if _valid_level(sdr, False) else 0,
        )

    def preferences(self) -> dict[str, bool | int]:
        return {ENABLED_KEY: self.enabled, HDR_LEVEL_KEY: self.hdr_level,
                SDR_LEVEL_KEY: self.sdr_level}


@dataclass(frozen=True)
class DimmingSnapshot:
    # Real Agent video.info domain only. None means unknown; never use picture_mode.
    signal_is_hdr: bool | None = None
    local_dimming: int | None = None


@dataclass(frozen=True)
class DimmingEligibility:
    connected: bool = False
    preset_busy: bool = False
    preset_exclusive: bool = False
    vrr_transition: bool = False

    @property
    def automatic_allowed(self) -> bool:
        return (self.connected and not self.preset_busy and not self.preset_exclusive
                and not self.vrr_transition)


@dataclass(frozen=True)
class DimmingIntent:
    following_signal_hdr: bool
    level: int
    jni_key: str = "g_video__vid_local_dimming"
    jni_update: int = 3

    def on_jni_success(self) -> tuple[tuple[str, str], ...]:
        """Best-effort OSD mirrors in order; source then refreshes PQ."""
        return (("picture_local_dimming", str(self.level)),
                ("tv_picture_video_local_dimming", str(self.level)))


def decide(memory: DimmingMemory, gates: DimmingEligibility, snapshot: DimmingSnapshot,
           *, event_is_hdr: bool | None) -> DimmingIntent | None:
    if not memory.enabled or not gates.automatic_allowed or type(event_is_hdr) is not bool:
        return None
    if snapshot.signal_is_hdr is not event_is_hdr:
        return None
    target = memory.hdr_level if event_is_hdr else memory.sdr_level
    if not _valid_level(target, event_is_hdr) or snapshot.local_dimming == target:
        return None
    return DimmingIntent(event_is_hdr, target)


def edit_level(memory: DimmingMemory, gates: DimmingEligibility, snapshot: DimmingSnapshot,
               *, hdr: bool, level: int) -> tuple[DimmingMemory, DimmingIntent | None]:
    """Only an explicit binding option edit updates remembered levels."""
    if type(hdr) is not bool or not _valid_level(level, hdr):
        return memory, None
    edited = replace(memory, **{"hdr_level" if hdr else "sdr_level": level})
    return edited, decide(edited, gates, snapshot, event_is_hdr=hdr)


def allow_at_commit(intent: DimmingIntent, gates: DimmingEligibility,
                    snapshot: DimmingSnapshot, *, same_session: bool = True) -> bool:
    """Recheck what may have changed since event handling before a caller commits."""
    return (same_session and gates.automatic_allowed
            and snapshot.signal_is_hdr is intent.following_signal_hdr
            and _valid_level(intent.level, intent.following_signal_hdr)
            and snapshot.local_dimming != intent.level)


def manual_level(memory: DimmingMemory, snapshot: DimmingSnapshot,
                 level: int) -> tuple[DimmingMemory, DimmingSnapshot]:
    """Project a confirmed manual change; never learn binding or alter signal domain."""
    if type(level) is not int:
        return memory, snapshot
    return memory, replace(snapshot, local_dimming=min(max(level, 0), 3))
