"""Check an existing file against the built-in Agent v2.0 release pin."""
from __future__ import annotations

import argparse
import json
import sys
from typing import Sequence

from .gpro_local_path import local_path
from .gpro_provision import PINNED_AGENT, verify_local_apk


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="gpro-copilot verify-agent-apk", description=__doc__)
    parser.add_argument("--file", required=True, type=local_path, help="existing APK on a local drive")
    args = parser.parse_args(argv)
    try:
        # No path, size or digest override is accepted from release metadata
        # files or the environment. Only the supported embedded pin is used.
        verify_local_apk(args.file, PINNED_AGENT)
    except OSError:
        print("Could not read the selected local Agent APK.", file=sys.stderr)
        return 2
    except ValueError:
        print("The selected file is not a stable regular file matching the Agent v2.0 size and SHA-256 pin.",
              file=sys.stderr)
        return 2
    print(json.dumps({"matched_embedded_release_pin": True, "signature_verified": False,
                      "pinned_repository": PINNED_AGENT.repository, "pinned_tag": PINNED_AGENT.tag,
                      "pinned_version_code": PINNED_AGENT.version_code,
                      "size_bytes": PINNED_AGENT.size_bytes, "sha256": PINNED_AGENT.sha256},
                     ensure_ascii=True, sort_keys=True))
    return 0
