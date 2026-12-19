"""CLI path validation for explicitly selected local JSON files."""
import argparse
from pathlib import Path
import stat


def local_path(value: str) -> Path:
    if value.replace(chr(92), "/").startswith("//") or "://" in value:
        raise argparse.ArgumentTypeError("an explicit local file path is required")
    return Path(value)


def require_regular_or_missing(path: Path, *, missing: bool = True) -> None:
    """Refuse existing symlinks and special files (for example a FIFO)."""
    try:
        info = path.lstat()
    except FileNotFoundError:
        if missing:
            return
        raise
    if not stat.S_ISREG(info.st_mode):
        raise ValueError("path must point to a regular local file")
