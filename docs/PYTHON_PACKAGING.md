# Private portable Python build

This packages the Python application in Redmi Monitor Studio. It is a
platform-independent Python wheel, **not** a native Windows executable or a
claim of physical monitor parity. A compatible Python installation is still
required. Tk is optional for CLI/headless use and must be available in the
chosen Python distribution for the desktop preview.

## Build without network access

The declared Python minimum is 3.10. The offline test suite was run on Linux
with actual Python 3.10, 3.11, 3.12 and 3.13, and the included installer was
verified on 3.10 through 3.12. This does not verify Windows installation. Run
from the repository root. The build interpreter must already have setuptools
77 or later and wheel; the application needs neither as a runtime dependency.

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
gpro-copilot demo --headless --scenario paired --page overview
```

The existing `python -m redmi_monitor` diagnostic is unchanged and is also
exposed as `redmi-monitor`. It is **not** the offline preview: running it
with an address connects using ADB. Use `redmi-monitor --help` to check the
entry point without touching a device. The unified `gpro-copilot` entry point
does not silently connect on start; use its explicit read-only path only for
an authorized target.

## Verify and retain the offline wheel

Run the verification script from the repository root. It builds twice in clean
directories, checks file hashes inside the wheel, and exercises the installed
launcher outside the source checkout. Specify an existing local directory
to retain the verified wheel. The command never overwrites an earlier build.

```sh
mkdir ../verified-preview
python tooling/verify_offline_wheel.py --retain-dir ../verified-preview
```

The JSON result includes the retained wheel filename and its SHA-256 digest.
The check uses in-memory data and local files. It does not validate hardware.

To duplicate a named profile in an explicit local configuration:

```sh
gpro-copilot profiles --file profiles.json clone SOURCE_ID NEW_ID "Copy name"
```

The command copies the saved picture settings only; scheduled rules remain
bound to the original profile. It does not apply the copied settings.

To review the saved setting differences between two named profiles without
changing either one, run:

```sh
gpro-copilot profiles --file profiles.json compare LEFT_ID RIGHT_ID
```

An absent field is distinct from a recorded value of zero or false.

For a terminal-only simulation of controls, run `gpro-copilot exercise all`.
It shows fixture results for audio, brightness, source, light and Agent version
workflows (including expected failure cases). It does not run those operations
on a device; a simulated success is not physical verification.

To move one preset without its schedules or device metadata:
```sh
gpro-copilot profiles --file profiles.json export ID new-settings.json
```
The destination must be new. The saved JSON can be used as the settings input
to the existing `profiles import` command.

To inspect the saved profiles, schedule order and overlaps in an existing file:

```sh
gpro-copilot local-view --file profiles.json
gpro-copilot local-view --file profiles.json --headless
```

The first command requires Tk. The second prints the same model without opening
a window. Neither command saves changes, executes rules or connects to a monitor.

To move a saved rule up one priority slot, use
`gpro-copilot profiles --file profiles.json move-rule RULE_ID higher`.
Use `lower` to move it down. When enabled rules overlap, the higher priority
wins the local preview; neither command runs the rules.

When using a trusted preview ZIP that includes `install_offline_preview.py`,
extract the ZIP, then run `python install_offline_preview.py --target gpro-env`.
The target must be a new directory. The installer verifies the included wheel
against the bundle's checksum, installs with no index or dependencies into that
directory, and runs the offline fixture check. The checksum checks integrity,
not publisher authenticity. Use the Python installer only with a trusted bundle.
Installation needs Python's `venv` and `ensurepip`. If the prerequisite check
fails, the requested target is not created. The check does not guarantee that
the virtual environment can be created at the chosen path.
Before installing, run `python install_offline_preview.py --verify-only` to check
the wheel bytes against the bundled checksum without creating a directory or
running the wheel. If setup fails after creating the requested directory, the
installer reports the failed step and leaves that directory in place; retry
with a fresh target.

To adjust one saved picture setting without applying it to a monitor, use
`gpro-copilot profiles --file profiles.json set-setting PROFILE_ID brightness 0`.
The setting name and value must match a supported type and range. Use
`profiles compare` to review the saved result.

To save multiple settings together, use
`gpro-copilot profiles --file profiles.json set-settings PROFILE_ID --set brightness=31 --set lightSensor=true`.
All values must validate before the profile file changes. This is not an apply command.

Shortcut drafts can be saved without registering a system hotkey. For example:
```sh
gpro-copilot shortcuts add 8bbce4b7-67ec-4b50-8dfd-a9a536ef859b ambientLightToggle F2 --out shortcuts.json
gpro-copilot shortcuts --file shortcuts.json list
```
Add or remove entries by writing a new output file; existing drafts are not
overwritten. Native registration and shortcut-driven monitor control are not included.

To see the ordered picture-setting fields for a saved preset under a hypothetical input and signal:

```sh
gpro-copilot profile-plan --file profiles.json --profile PROFILE_ID --source dp --signal sdr
```

The planner only reads the selected file and does not contact a monitor. Use a file stored on a local drive if the operation must also avoid network filesystem I/O. The report does not establish compatibility or current signal.

To see which local rules and session markers a profile removal would affect without changing the file:
`gpro-copilot profiles --file profiles.json preview-remove PROFILE_ID`.

Both preview and deletion reject ambiguous duplicate profile IDs rather than choosing or deleting multiple rows.

To explain whether a saved profile's rules would win at a clock time, without
running them or modifying the profile file:

```sh
gpro-copilot profiles --file profiles.json rule-at 00:30 --profile PROFILE_ID
```

Priority follows saved order: a later matching rule wins. The explanation
distinguishes disabled rules, rules outside the window, and rules shadowed by
a higher-priority match.

To compare an explicitly saved upstream macOS release manifest against a version:

```sh
gpro-copilot update-check --manifest latest.json --current-version 1.0.6
```

This checks local metadata only. It does not fetch, authenticate or install a
release, and the upstream manifest is not a Windows release channel. The OS
can still access remote storage through a mapped drive or a linked parent
folder; use a manifest stored on a local drive if you need to avoid network
file I/O. Use `update-check --help` for automatic-policy
preview options; an automatic skip does not open the manifest.

To review representative values of one saved brightness calibration curve:

```sh
gpro-copilot brightness-curve --file curves.json --display DISPLAY_KEY --bucket sdr show
gpro-copilot brightness-curve --file curves.json --display DISPLAY_KEY --bucket sdr reset reset-curves.json
```

The reset command creates a new file, never altering the source, other curves,
OS preferences, or a monitor. Use explicit paths on a local drive. The source
must already contain a curve in the portable Codable format.

To add a measured calibration sample to a new copy of that file:

```sh
gpro-copilot brightness-curve --file curves.json --display DISPLAY_KEY --bucket sdr add-sample calibrated.json --internal-percent 51 --backlight 72
```

The command merges the selected sample using the same neighbor and monotonic
rules as the portable curve policy, reports the previous and new value at that
point, and never overwrites a saved file or applies to the monitor. The old
value can be null if that curve could not be evaluated.

To copy one profile and its associated rules from a portable archive into a
new library, without overwriting either input:

```sh
gpro-copilot profile-backup merge-profile active-library.json archive.json PROFILE_ID merged-library.json --priority higher
```

Use `higher` to place the imported rules after the base library's rules, or
`lower` to place them before. The saved order within each group is unchanged.
Conflicting IDs, profile names, or unsupported saved fields in the base are
rejected before writing. The new file is
a portable copy, not live session state; no device binding or active preset
is transferred.

To preview a nominal day of preset transitions, run
`gpro-copilot rule-day --file profiles.json --day 2026-12-19 --assume-starting-profile PROFILE_ID`.
The starting preset is the assumed state at midnight, with no carried-over
session. The report assumes the requested changes would succeed, models no DST
or manually intervening actions, and never applies a preset or alters the file.

For counts by severity in an existing upstream runtime log, run
`gpro-copilot log-summary --file /local/path/runtime.log` (or select
`runtime.1.log`). Reads at most the last 2 MiB; when trimmed, it skips the
leading line fragment through its first newline. Only newline-terminated
records with recognizable headers contribute to severity counts. Reports contain counts and truncation flags, not log text.
It does not capture new events or change the selected log.

To assemble a repeatable distribution ZIP from an already verified build,
retain the wheel and capture the verifier's JSON output as
`build-evidence.json` in the same directory. Run the verifier with
`--source-manifest FILE` pointing to a trusted Git manifest obtained for the
chosen commit (commit ID, tree ID, and the Git blob ID for each build input).
The manifest contains JSON keys `commit`, `tree`, and `blobs` (path-to-blob-ID
mapping for `redmi_monitor/**/*.py`, `pyproject.toml`,
`tooling/install_offline_preview.py` and `third_party/gprocopilot/LICENSE`). This checks the actual snapshot bytes before building; it does not
authenticate the manifest. Then assemble from the exact checkout:

```sh
python tooling/bundle_offline_preview.py --verified-dir VERIFIED_DIR \
  --readme README-zh.md --source-commit FULL_COMMIT --source-tree FULL_TREE \
  --output gprocopilot-python-preview-SHORT_COMMIT.zip
```

Use the first seven characters of the commit in the output filename. This
requires source-verified evidence for those exact Git IDs, checks the retained
wheel against that evidence and assembles
the same five members in fixed order with fixed metadata. The same bytes
and compressor version produce the same archive. It never overwrites a ZIP,
and requires an output filesystem that supports hard links. It does not build,
install, or independently authenticate the code; run the installed self-check
using the included installer after extraction.

An already paired monitor can produce the same allowlisted report in a terminal
without Tk. On an authorized private LAN endpoint only, use
`gpro-copilot inspect --host PRIVATE_IPV4 --evidence audio`.
It prompts for the paired device ID and token without echoing either, completes
one scoped refresh, closes the session, and prints only the v1 JSON report. No
report is produced if the page has no allowlisted observation. Save the output as
UTF-8 to use with `compare-read`; the default terminal redirection encoding can
vary. This command does not find or pair a monitor, change settings, or
independently verify the device's physical behavior.

Edit part of an existing saved rule without changing its enabled state or
priority: `gpro-copilot profiles --file profiles.json edit-rule RULE_ID --end 06:30`.
Supply one or more of `--profile`, `--start`, and `--end`. The command only
edits the selected local file, and does not run the schedule or start a session.

Preview a saved baseline and target in upstream application order:

```sh
gpro-copilot profile-plan --file profiles.json --from-profile BASE_ID --profile TARGET_ID --source hdmi1 --signal hdr
```

The opt-in comparison shows each applicable planned field as changed,
unchanged, or unavailable in the baseline. Add `--include-backlight` to
include backlight when saved. The target signal-family guard still applies.
This is a comparison of saved values, not of current monitor state or a
list of writes that can safely be skipped when applying a preset.

Copy one archived schedule to an existing preset in a different saved library:

```sh
gpro-copilot profile-backup merge-rule base.json archive.json RULE_ID new.json --target-profile BASE_PROFILE_ID --priority higher
```

This copies the selected rule's saved window and enabled state, not the
archive's preset or device/session bindings. Select `lower` to place it
before existing rules, or `higher` to place it after them. Duplicate rule
IDs are not renamed or overwritten. Both inputs remain unchanged.

To identify the model indicated by an **already saved binary EDID** without
opening a display or scanning the system, use
`gpro-copilot identify-edid --file saved-edid.bin`. This checks block
format and checksums and prints a vendor/product ID and registry role only,
not the serial, descriptor text or raw data. A match is not proof about the
current device, firmware or write compatibility.

To compare two saved rule libraries before keeping a merge or priority edit:

```sh
gpro-copilot rule-day --file before.json --compare candidate.json --day 2026-12-19
```

The report lists only nominal local-time spans whose winning rule or target
profile ID changes, including spans that gain or lose a winner. It compares
IDs, not preset settings or runtime session state. Neither library is changed
and nothing is scheduled or applied.

Exercise the portable launch, close, and reopen policies without Tk:

```sh
gpro-copilot demo --shell-preview --shell-launch login --shell-close hide --scenario paired --page light
```

The preview starts hidden for a simulated login launch, and a simulated
reopen displays the selected fixture page. A hide-close keeps the modeled
application running; use `--shell-close quit` to preview a terminated
application that cannot reopen without a new launch. This does not start a
real login item, install an OS menu, or change any preferences.

Run `gpro-copilot exercise schedule-wake` to inspect fixed-time wake scenarios.
Like the upstream wake handler, the exercise checks the winner at the current
minute rather than replaying elapsed windows. It also models restoring the
previous preset once the gate reopens after a window ends. The timestamps and
readbacks are fixtures; this does not observe operating-system sleep/wake or
apply presets.

`gpro-copilot picture-wire-fixture [match|mismatch|rejected|missing-readback|stale-readback]`
exercises the exact upstream brightness-setting JSON command and a separate
settings read with a fixed in-memory peer. It has no endpoint, credential or
arbitrary setting arguments. It shows why the write reply's echo does not
confirm the subsequent read. A matching fixture value is not a measured picture
effect and does not authorize a write adapter.

To compare an APK you already have on a local drive with the embedded
GProCopilot Agent v2.0 release pin, run
`gpro-copilot verify-agent-apk --file PATH_TO_APK`. It requires the release
asset's exact 65,963-byte size and SHA-256. It only compares bytes; it does not
parse the APK, verify an Android signing certificate, download or install it,
run ADB, or connect to the monitor. The tag and version code in the output
identify the expected release, not metadata parsed from the APK.

Capture and import a **simulated** complete preset to try the saved-profile workflow:

```sh
gpro-copilot capture-profile-fixture simulated-settings.json --include-backlight
gpro-copilot profiles --file my-fixture-library.json import demo "Simulated fixture" simulated-settings.json
```

The capture is produced from a fixed in-memory read fixture and writes only to
a new path. The resulting JSON contains portable settings, not device metadata
or proof of a monitor read. `--scenario incomplete` and `source-changed`
demonstrate failure without publishing a settings file. Keep these settings
separate from real monitor captures.
