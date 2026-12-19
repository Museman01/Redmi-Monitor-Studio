"""Portable validated profile persistence; no transport or physical control.

Baseline: GProCopilot v1.0.6 DisplayProfile.swift, copyright (c) 2026
silenceLee, MIT; see third_party/gprocopilot/LICENSE. Use the upstream Codable
field names and numeric dates (seconds since 2001); path selection is external.
"""
from __future__ import annotations

import json
import math
import os
from pathlib import Path
import stat
import tempfile
from typing import Any

from .gpro_profiles import ScheduleWindow, validate_profile_settings

_MAX_BYTES = 1024 * 1024

class ProfileStoreError(ValueError):
    pass

def _object(value: object, name: str) -> dict[str, Any]:
    if not isinstance(value, dict):
        raise ProfileStoreError(f"{name} must be an object")
    return value

def _text(value: object, name: str) -> None:
    if not isinstance(value,str) or not value.strip():
        raise ProfileStoreError(f"{name} must be nonempty text")

def _date(value: object, name: str) -> None:
    if type(value) not in (int,float) or not -1e13 <= value <= 1e13 or not math.isfinite(value):
        raise ProfileStoreError(f"{name} must be a finite Codable numeric date")

def _settings(value: object) -> None:
    validate_profile_settings(_object(value,"settings"),require_backlight=False)

def validate_config(value: object) -> dict[str, Any]:
    config=_object(value,"profile config")
    profiles=config.get("profiles")
    rules=config.get("rules")
    if not isinstance(profiles,list) or not isinstance(rules,list):
        raise ProfileStoreError("profiles and rules must be arrays")
    if type(config.get("applicationIncomplete")) is not bool:
        raise ProfileStoreError("applicationIncomplete must be Boolean")
    for item in profiles:
        profile=_object(item,"profile")
        _text(profile.get("id"),"profile id")
        _text(profile.get("name"),"profile name")
        _date(profile.get("updatedAt"),"updatedAt")
        _settings(profile.get("settings"))
    for item in rules:
        rule=_object(item,"rule")
        _text(rule.get("id"),"rule id")
        _text(rule.get("profileID"),"target profile id")
        win=_object(rule.get("window"),"rule window")
        if type(rule.get("enabled")) is not bool or not ScheduleWindow(
            win.get("startMinute"),win.get("endMinute")
        ).is_valid:
            raise ProfileStoreError("invalid rule window or enabled flag")
    for key in ("activeProfileID","activeDeviceIdentity"):
        if config.get(key) is not None:
            _text(config[key],key)
    if config.get("baseline") is not None:
        base=_object(config["baseline"],"baseline")
        _text(base.get("deviceIdentity"),"baseline device identity")
        _date(base.get("capturedAt"),"capturedAt")
        _settings(base.get("settings"))
    if config.get("session") is not None:
        session=_object(config["session"],"active schedule session")
        for k in ("ruleID","appliedTargetID"):
            _text(session.get(k),k)
        if session.get("previousProfileID") is not None:
            _text(session["previousProfileID"],"previousProfileID")
        _date(session.get("startedAt"),"startedAt")
    return config

def _read(path: Path) -> bytes | None:
    try:
        with path.open("rb") as f:
            data=f.read(_MAX_BYTES+1)
    except FileNotFoundError:
        return None
    if len(data)>_MAX_BYTES:
        raise ProfileStoreError("profile file too large")
    return data

def _read_existing(path: Path) -> bytes:
    """Read one stable, already selected regular file; absence is an error."""
    before = path.lstat()
    if not stat.S_ISREG(before.st_mode):
        raise ProfileStoreError("selected file is not a regular file")
    flags = os.O_RDONLY | getattr(os, "O_BINARY", 0)
    flags |= getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
    fd = os.open(path, flags)
    with os.fdopen(fd, "rb") as stream:
        opened = os.fstat(stream.fileno())
        if not stat.S_ISREG(opened.st_mode) or not os.path.samestat(before, opened):
            raise ProfileStoreError("selected file changed before reading")
        data = stream.read(_MAX_BYTES + 1)
        after = path.lstat()
        if (not os.path.samestat(opened, after) or opened.st_size != after.st_size
                or opened.st_mtime_ns != after.st_mtime_ns):
            raise ProfileStoreError("selected file changed during the read")
    if len(data) > _MAX_BYTES:
        raise ProfileStoreError("profile file too large")
    return data


def _unique_object(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
    obj: dict[str, Any] = {}
    for key, value in pairs:
        if key in obj:
            raise ProfileStoreError("duplicate saved profile JSON key")
        obj[key] = value
    return obj


def _finite_float(raw: str) -> float:
    value = float(raw)
    if not math.isfinite(value):
        raise ProfileStoreError("nonfinite saved profile JSON number")
    return value


def _decode(data: bytes | None) -> dict[str, Any]:
    if data is None:
        return {"profiles":[],"rules":[],"applicationIncomplete":False}
    return validate_config(json.loads(data, object_pairs_hook=_unique_object,
                                      parse_constant=_finite_float, parse_float=_finite_float))

class ProfileStore:
    """Keep corrupt bytes intact and reject external changes since load."""
    def __init__(self,path: Path, *, readonly_existing: bool = False):
        self.path=path
        self._readonly_existing = readonly_existing
        self._loaded: bytes | None = None
        self.load_error: str | None = None
        try:
            self._loaded=_read_existing(path) if readonly_existing else _read(path)
            self._current=_decode(self._loaded)
        except (OSError,ValueError,UnicodeError,RecursionError) as exc:
            self.load_error=str(exc)
            self._current=_decode(None)

    @property
    def config(self) -> dict[str,Any]:
        # The caller edits a detached draft; only save changes the store.
        return json.loads(json.dumps(self._current,allow_nan=False))

    def save(self,value: dict[str,Any]) -> None:
        if self._readonly_existing:
            raise ProfileStoreError("the selected profile library is read-only")
        if self.load_error is not None:
            raise ProfileStoreError("profile file could not be loaded; original bytes retained")
        data=(json.dumps(validate_config(value),ensure_ascii=False,allow_nan=False,sort_keys=True)+"\n").encode()
        candidate=_decode(data)
        if len(data)>_MAX_BYTES:
            raise ProfileStoreError("profile file too large")
        if _read(self.path)!=self._loaded:
            raise ProfileStoreError("profile file changed since it was loaded")
        fd,temp=tempfile.mkstemp(prefix=".gpro-profile-",dir=self.path.parent)
        temp_path=Path(temp)
        try:
            with os.fdopen(fd,"wb") as f:
                f.write(data)
                f.flush()
                os.fsync(f.fileno())
            if self._loaded is None:
                # Publish only if the path is still unclaimed, even if another
                # process created it while the complete draft was being synced.
                try:
                    os.link(temp_path, self.path)
                except FileExistsError as exc:
                    raise ProfileStoreError("profile file changed since it was loaded") from exc
            else:
                # Recheck after the expensive draft write/sync, just before replace.
                # This narrows the race; it is not an OS compare-and-swap.
                if _read(self.path) != self._loaded:
                    raise ProfileStoreError("profile file changed since it was loaded")
                os.replace(temp_path, self.path)
        finally:
            temp_path.unlink(missing_ok=True)
        self._loaded=data
        self._current=candidate

