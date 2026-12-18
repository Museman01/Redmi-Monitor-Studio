# Private portable Python build

This packages the Python application in Redmi Monitor Studio. It is a
platform-independent Python wheel, **not** a native Windows executable or a
claim of physical monitor parity. A compatible Python installation is still
required. Tk is optional for CLI/headless use and must be available in the
chosen Python distribution for the desktop preview.

## Build without network access

The declared Python minimum is 3.10; the clean install and runnable smoke were
verified with Python 3.12. Run from the repository root. The build interpreter
must already have setuptools 77 or later and wheel; the installed application
does not require either as a runtime dependency.

```sh
python -m pip wheel --no-index --no-deps --no-build-isolation --wheel-dir ../gpro-wheels .
```

## Install and run from a clean environment

```sh
python -m venv ../gpro-preview-env
../gpro-preview-env/bin/python -m pip install --no-index --no-deps ../gpro-wheels/redmi_monitor_studio-0.1.0a0-py3-none-any.whl
../gpro-preview-env/bin/gpro-copilot --help
../gpro-preview-env/bin/gpro-copilot --offline-check
../gpro-preview-env/bin/gpro-copilot --demo
```

On Windows, use `..\gpro-preview-env\Scripts\python.exe` and
`..\gpro-preview-env\Scripts\gpro-copilot.exe` (pip's Python entry-point
shim, not a standalone application). For a deterministic desktop-fixture view
without Tk or a display server, run:

```sh
python -m redmi_monitor.gpro_preview --headless --scenario paired --page overview
```

The existing `python -m redmi_monitor` diagnostic is unchanged and is also
exposed as `redmi-monitor`. It is **not** the offline preview: running it
with an address connects using ADB. Use `redmi-monitor --help` to check the
entry point without touching a device. The unified `gpro-copilot` entry point
does not silently connect on start; use its explicit read-only path only for
an authorized target.

## Verify a reproducible build

From the checked-out source on the cloud computer:

```sh
python -B tooling/verify_offline_wheel.py
```

The verifier builds twice in clean temporary directories, compares the complete archives, checks each RECORD digest, then runs the installed offline application from outside the source directory. It also verifies that installed profile and preference commands can save and reload a profile, overnight rule and theme in disposable local files without touching any device. It does not retain or publish the wheels. Within the verified Python 3.12.16 / setuptools 84.2.1 / wheel 0.48.0 / pip 26.3 / zlib 1.4 environment and fixed epoch 1797619200, the tested application wheel SHA-256 was `075eded61e539901bf8aa4f1be70823aeffd5ff51bc6481ae5492cb5e8b45f6a`. Only use `--expect-sha256` against the same application content and toolchain.

## Edit a local profile file

Use `gpro-copilot profiles --help` for imports, rename, removal, and scheduled-rule editing. For example, `gpro-copilot profiles --file ./profiles.json list` reads the explicitly chosen local file; `rule-at 03:00` previews the matching rule. The command never connects to a monitor and does not execute any schedule.

## Edit local preferences

`gpro-copilot preferences --path ./preferences.json show` reads defaults or stored preferences without writing. `gpro-copilot preferences --path ./preferences.json set --theme dark` updates only that file. It never applies OS login settings, changes monitor settings, or auto-connects.

## Transfer profiles without device bindings

Use `gpro-copilot profile-backup backup profiles.json new-archive.json`, then `gpro-copilot profile-backup inspect new-archive.json` or `gpro-copilot profile-backup restore new-archive.json new-profiles.json`. Backup and restore never overwrite an existing file, move device bindings, or run a schedule. The destination filesystem must support same-directory hard links for atomic no-overwrite publication; otherwise the operation fails without creating a destination.
