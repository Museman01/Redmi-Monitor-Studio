"""Compare fresh, typed profile readback with the promoted offline plan."""
from dataclasses import dataclass
from typing import Mapping

from .gpro_codec import MonitorSnapshot
from .gpro_picture_plan import PicturePlan

_NAMES = {
    "pictureMode": "picture_mode", "lightSensor": "light_sensor", "colorTemp": "color_temp",
    "localDimming": "local_dimming", "hdrToneMapping": "hdr_tone_mapping",
    "dynamicDefinition": "dynamic_definition", "responseTime": "response_time",
    "colorSpace": "color_space", "lowBlueLight": "low_blue_light", "gammaOffset": "gamma_offset",
    "blackStretch": "black_stretch", "hdmiRgbRange": "hdmi_rgb_range",
}

@dataclass(frozen=True)
class Readback:
    """A capture from the same session, stamped when its read started."""
    snapshot: MonitorSnapshot
    revision: int

@dataclass(frozen=True)
class VerificationIssue:
    field: str
    reason: str
    expected: object
    actual: object = None

@dataclass(frozen=True)
class PictureVerification:
    confirmed: tuple[str, ...]
    issues: tuple[VerificationIssue, ...]
    skipped: tuple[str, ...]

    @property
    def ok(self) -> bool:
        return bool(self.confirmed) and not self.issues

def verify_profile(
    expected: Mapping[str, object], plan: PicturePlan, readback: Readback | None, *,
    write_revision: int, completed: frozenset[str] | None = None,
) -> PictureVerification:
    """Only a fresh read that agrees with every issued step can confirm a plan.

    A caller that stops partway must supply the set of completed fields.
    A transport acknowledgement alone is not a readback.
    """
    confirmed, issues = [], []
    for step in plan.steps:
        field = step.field
        target = expected[field]
        if field == "rgbGains":
            target = tuple(target[c] for c in ("red","green","blue"))
        if completed is not None and field not in completed:
            issues.append(VerificationIssue(field,"not_applied",target))
            continue
        if readback is None:
            issues.append(VerificationIssue(field,"no_readback",target))
            continue
        if readback.revision <= write_revision:
            issues.append(VerificationIssue(field,"stale_readback",target))
            continue
        snap = readback.snapshot
        observed = ((snap.red_gain,snap.green_gain,snap.blue_gain) if field == "rgbGains"
                    else getattr(snap,_NAMES.get(field,field)))
        if field == "rgbGains":
            missing = any(v is None for v in observed)
            matches = all(type(v) is int for v in observed) and observed == target
        else:
            missing = observed is None
            matches = type(observed) is type(target) and observed == target
        if matches:
            confirmed.append(field)
        else:
            issues.append(VerificationIssue(field,"missing_field" if missing else "mismatch",
                                            target,observed))
    return PictureVerification(tuple(confirmed),tuple(issues),plan.skipped)

