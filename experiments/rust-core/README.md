# Rust core

Rust implementation of BLE wire encoding, bounded framing, strict JSON response validation, typed device profiles, verified controls, BLE session lifecycle and ADB subprocess diagnostics. JSON uses serde and serde_json; duplicate keys are rejected at every depth. Temporary files prevent subprocess output-pipe deadlocks.

### D05: offline connection and overview replay

`offline_overview::OfflineOverview` projects a synthetic connection feed and
atomic overview refreshes into a read-only snapshot. It follows the pinned
GProCopilot v1.0.6 overview/card order and connection distinctions, and Python
`gpro_dashboard.py`, `gpro_view_state.py`, and `gpro_refresh.py` at `46e0193`
for scoped, partial observations. It is a Rust library entry point, not a CLI
or a Windows view.

- A monitor/session change takes a new generation. Sequence connection updates
  and refresh starts in one monotonically increasing revision space per
  generation. New work supersedes old tickets; only an overview ticket from
  that exact model can publish an overview. Another page's start invalidates
  the overview but cannot populate it. Disconnect drops the report completely.
- Waiting and stale are separate from offline. Stale carries only the old
  report stamp, not reusable values. A completed partial refresh exposes
  missing, failed, unsupported and unconfirmed values separately; it does not
  fill gaps from older results.
- Input source comes from agreeing before/after fixture samples. A matching
  port mirror without a desktop discriminator is only a last-external hint;
  changing or unconfirmed active source suppresses source-bound picture and
  signal values. Signal HDR outranks an explicitly labeled picture-mode
  inference. Backlight mirror comparison uses only the two members of one
  supplied state body; native volume is not converted to a percentage.
  When state backlight is missing, the same overview refresh may display a
  bounded global settings backlight as a hint, even with only a stable last
  external connector. It never fills the state backlight or diagnostic pair.
  Unlike the Python overview, Rust does not project other picture or HDR
  observations from connector stability alone when desktop status is unknown.
- Every report and its connection/capability context is synthetic. Automation
  and version are section markers only. This does not bind shell controls,
  device setup, source switching, host attachment, OS HDR, builtin brightness,
  or automation; neither fixture connection status nor capability metadata
  grants authority to do any of them. No transport or hardware was exercised.

## Run

    cargo test --manifest-path experiments/rust-core/Cargo.toml
    cargo run --manifest-path experiments/rust-core/Cargo.toml -- 192.168.2.100

Classify a previously saved binary EDID without ADB, display enumeration, or an explicit device connection:

    cargo run --manifest-path experiments/rust-core/Cargo.toml -- identify-edid --file saved-edid.bin

Choose a file from a known local directory. The path checks do not identify network mounts or promise isolation from concurrent file replacement. This offline subcommand reports a registry candidate only. It rejects malformed blocks and non-regular files and never reports the source path, descriptor text, serial, or raw bytes. It cannot verify current attachment, firmware, or write compatibility. Python's installed `gpro-copilot identify-edid` remains the reference; this is the separate experimental Rust CLI.

Compare a saved v1 read report with a separate local JSON observation file:

    cargo run --manifest-path experiments/rust-core/Cargo.toml -- compare-read --report read-report.json --expected observations.json

The result reports `pass`, `mismatch`, or `unknown` for selected fields. Exit 0 means the comparison ran, not that all readings matched. It checks the saved schema and never writes the inputs or verifies physical display effects.

View five points on a saved SDR or HDR brightness curve beside the defaults:

    cargo run --manifest-path experiments/rust-core/Cargo.toml -- brightness-curve --file curves.json --display DISPLAY_ID --bucket sdr show

To reset or add one calibration sample, choose a new output file:

    cargo run --manifest-path experiments/rust-core/Cargo.toml -- brightness-curve --file curves.json --display DISPLAY_ID --bucket sdr reset reset-copy.json
    cargo run --manifest-path experiments/rust-core/Cargo.toml -- brightness-curve --file curves.json --display DISPLAY_ID --bucket hdr add-sample learned-copy.json --internal-percent 51 --backlight 72

These commands never change the source or replace an existing destination. Only the selected curve changes in the new copy. Choose a known local directory on a filesystem that supports hard links; the complete file is published there in one step. The values describe the curve, not measured brightness or live device changes.

Check the size and digest of an already saved Agent APK:

    cargo run --manifest-path experiments/rust-core/Cargo.toml -- verify-agent-apk --file Agent.apk

This uses the embedded v2.0 release pin. It does not download or install anything, and a match is not Android signature verification.

Preview a nominal 1,440-minute rule day from an explicitly selected saved profile library:

    cargo run --manifest-path experiments/rust-core/Cargo.toml -- rule-day --file profiles.json --day 2024-02-29
    cargo run --manifest-path experiments/rust-core/Cargo.toml -- rule-day --file profiles.json --day 2024-02-29 --compare proposed.json
    cargo run --manifest-path experiments/rust-core/Cargo.toml -- rule-day --file profiles.json --day 2024-02-29 --assume-starting-profile PROFILE_ID

The last two options are mutually exclusive. Compare reports only changes to the winning rule and target IDs; transition preview starts at midnight without a session and assumes every simulated action succeeds. The date must be canonical Gregorian `YYYY-MM-DD` (unlike Python, no compact or ISO week date). There is no clock, timezone, DST, scheduler, monitor connection, or file write. The command validates the saved library, including persistence fields, but does not use saved active state, baseline or session to seed the preview or offer round-trip persistence. Explicit regular inputs are limited to 1 MiB each and reports to 256 KiB. Invalid input produces no report and errors do not expose selected paths, IDs or file contents. Choose files from a known local directory; the path check cannot identify network mounts. Rust additionally rejects invalid Unicode/lone surrogates and deeply nested extension JSON beyond its parser limit.

Explain how two saved profiles differ under a hypothetical input and signal:

    cargo run --manifest-path experiments/rust-core/Cargo.toml -- profile-plan --file profiles.json --profile TARGET --from-profile BASELINE --source dp --signal sdr

The report compares saved applicable values only. It is not a write filter and does not connect to or change a monitor.

Inspect a saved profile library without changing it:

    cargo run --manifest-path experiments/rust-core/Cargo.toml -- profiles --file profiles.json list
    cargo run --manifest-path experiments/rust-core/Cargo.toml -- profiles --file profiles.json rule-at 22:30 --profile PROFILE_ID

The list displays rules chronologically but keeps saved priority numbers. The optional profile explanation requires an existing file; plain list and winner lookup treat a missing library as empty and do not create it. List reports are bounded to 8 MiB and explanations to 64 KiB; oversized results produce no report. Nothing schedules or applies a setting.

The positional address diagnostics command is read-only. It requires an authorized ADB connection; a custom executable can be selected with --adb. The source backend checks the independently known 2025 Android model before writing. Last-source readback does not establish visual success.

The BLE session requires a fresh connection after ambiguous failures. Actual GATT, MTK helpers, advanced picture controls and 2026 firmware writes still require integration and hardware verification. Python remains the reference; the new ADB integration test runs a compiled simulated ADB executable, not monitor hardware.

Protocol reference: MonitorSwitch (MIT), see third_party/monitorswitch/LICENSE.

### Export one saved profile (offline)

    cargo run --manifest-path experiments/rust-core/Cargo.toml -- profiles --file profiles.json export PROFILE_ID new-settings.json

Use an existing explicit local profile library, an exact ID matching one profile,
and a new destination in an existing directory. Like Python's `profiles export`,
the output contains only approved picture settings (only red/green/blue within
RGB gains). Unknown fields, profile metadata, rules, and device/session data are
intentionally excluded; the original library is never edited. Explicit nulls
and approved integer values are preserved. The destination filesystem must
support hard links; existing files and symlinks are never replaced.

Uses the Rust saved-profile decoder's 1 MiB input limit and 128-level nesting
limit; malformed Unicode (including lone JSON surrogates) is rejected, even in
excluded fields. Output is UTF-8 JSON, at most 1 MiB. This is not backup, import,
apply, or monitor access.

### Back up, inspect, restore, or merge a portable profile library (offline)

    cargo run --manifest-path experiments/rust-core/Cargo.toml -- profile-backup backup profiles.json new-backup.json
    cargo run --manifest-path experiments/rust-core/Cargo.toml -- profile-backup inspect new-backup.json
    cargo run --manifest-path experiments/rust-core/Cargo.toml -- profile-backup restore new-backup.json new-profiles.json
    cargo run --manifest-path experiments/rust-core/Cargo.toml -- profile-backup merge-profile base.json new-backup.json PROFILE_ID merged.json --priority higher
    cargo run --manifest-path experiments/rust-core/Cargo.toml -- profile-backup merge-rule base.json new-backup.json RULE_ID merged-rule.json --target-profile BASE_PROFILE_ID --priority lower

The version-1 archive keeps named profiles, approved settings and rules in
their original order. It excludes device identity, active bindings, baseline,
session and other extensions, and clears the incomplete-application flag.
Inspect validates the portable archive and reports counts without writing.
Restore requires the same strict v1 archive as inspect and writes its portable
library (without the archive envelope) to a new file. It cannot recover data
excluded by backup. Merge copies one exact archived profile ID and only its
rules to a new library. `--priority higher` puts imported rules after all base
rules (last matching rule wins); `--priority lower` puts them before. Both inputs
stay unchanged. Output strips documented runtime state and resets
`applicationIncomplete`; unsupported saved data in the base is rejected
rather than silently dropped. ID or case-folded profile-name collisions are
rejected. Merge-rule copies one exact archived rule, preserving its ID, enabled
flag and window while replacing its target with the explicit existing base
profile. It imports no profiles or settings. A rule ID collision is rejected.
No command applies settings or runs a schedule. `import-config` is not
implemented here.

Use explicit regular local inputs and an unused destination in an existing
directory on a filesystem that supports hard links. Input and output each
have a 1 MiB limit; the parser rejects duplicate JSON keys, invalid Unicode
and nesting beyond the shared Rust decoder limit. The backup matches Python's
version-1 archive structure; equivalent date floats may use different JSON
spellings. Name uniqueness uses full Unicode 15.0 case folding (as in
CPython 3.12); earlier or later Python versions may fold some names differently.
See [Unicode license](../../third_party/unicode-casefold/LICENSE).
No error includes selected file paths or library content.

### Show saved application preferences (offline)

    cargo run --manifest-path experiments/rust-core/Cargo.toml -- preferences --path prefs-fixture.json show

Use an explicitly selected synthetic file in a known local directory. This ports
only Python's `preferences` CLI `show` action. It displays theme, close behavior,
restore-on-connect preference, and autostart **intent**, not OS login-item status.
An initially missing path displays defaults without creating anything. An existing
file must pass the bounded regular-file reader (64 KiB max). Unknown fields are
not shown; missing or individually invalid recognized values default as in Python.
Failures do not include the path or file contents. No `set`, implicit path,
settings mutation, login-item action, or device operation is implemented.

Use UTF-8 JSON without a BOM. The Rust parser is stricter than Python for, e.g.,
UTF-16/32, unpaired surrogate escapes, excess nesting, and numbers outside its
finite representable range; errors are generic. This does not implement Python's
argument abbreviations. The shared path guard rejects URL/UNC-style paths and
final symlinks/special files; it does not detect network mounts or reject symlinked
ancestor directories. Select a known local fixture directory.

### Summarize a saved runtime log (offline)

    cargo run --manifest-path experiments/rust-core/Cargo.toml -- log-summary --file path/to/runtime.log

Choose a local synthetic file named exactly `runtime.log` or `runtime.1.log`.
Only counts and completeness flags are printed, never tags, timestamps, messages
or file paths. The reader streams at most the final 2 MiB in fixed-size chunks.
For an oversized file it always discards the first tail record, even if the
cut happens to align with a record boundary. Incomplete final lines are omitted
and flagged; only LF terminates a line. Current-level and legacy patterns
match Python's byte rules, without decoding the log or validating dates.

This command does not discover, follow, or write logs. The shared local-file
guard refuses URL/UNC paths and special files or symlinks at the final path
component, checks file identity and size/mtime around the read, and does not
detect network mounts or symlinks in ancestor directories. Only the canonical
`--file` spelling is supported (including `--file=PATH`); usage and I/O errors
are generic and do not echo user input.

### Offline display control catalog (D06 slice)

`display_catalog::project` models the pinned GProCopilot v1.0.6 DisplayView
and ControlOptionCatalog for picture modes, brightness/contrast/backlight,
local dimming, HDR tone mapping, color temperature/gamut/RGB, and picture
detail controls. Catalog labels/order are presentation rules, not proof of
hardware support. Options and slider bounds intersect the caller's negotiated
capabilities; missing capabilities, unresolved dependencies, inactive controls,
empty domains, and missing or out-of-domain readbacks stay distinct. Hidden
scenes can retain their display label without becoming selectable.

An explicitly observed signal takes precedence over the preset, as in the
pinned Python snapshot. With neither a signal nor a recognized Python scene,
this projection leaves HDR unresolved instead of displaying SDR by default;
upstream scene labels alone (e.g. 44) do not prove the signal. Inputs must all
come from the same already-scoped observation. Writability is metadata only.
No UI, hardware verification, gamma, USB-C, automations, or transport is
implemented by this module.

Dependency inference requires a recognized readback consistent with the
parent's negotiated capability. Explicit observed HDR still wins over preset
inference, and out-of-domain scene labels remain display-only when the mode
domain is otherwise available. The pinned decoder's hidden color IDs 4/5 are
known non-custom readings, not new selectable options. Missing parent support,
contradictory evidence, and unknown IDs do not activate dependent controls.
The caller must omit stale observations; this pure function cannot date them.

### D03: Offline provisioned Agent identity

`agent_identity` parses a bare host/port and a 32-lowercase-hex Agent ID. Load
an explicit, trusted local allowlist of exact endpoint/Agent ID pairs before
asking a `KnownDeviceStore` for one provisioned key. Canonical aliases are
matched syntactically; no DNS lookup, hardware/model inference, implicit
selection, or sibling fallback is performed. Duplicate endpoints or device
IDs are rejected. The adapter returns an opaque handle and its saved scope;
missing, malformed, unavailable and mismatched records fail without exposing
backend details. Re-check the current target before consuming the handle, and
rebuild the snapshot/re-run lookup after configuration changes.

The Rust boundary has no persistent store, native vault, authentication,
credential formats or network integration. A saved handle says nothing about
the identity or capabilities of a live peer. Existing scripted Agent reads
remain independent; this is not an alternate route to a connected session.
Run `cargo test --offline --locked --test agent_identity --test agent_read`.

Source scope: Python `gpro_pairing_store.py` at 46e0193 for endpoint/pairing
checks and `gpro_identity.py` for separation of cached display metadata and
authenticated session identity. GProCopilot v1.0.6 (`6786a876`, MIT) supplies
the per-device lookup/output ID check in `AgentCredentialsStore.swift`, the
separate peer identity check in `AgentClient.swift`, and the distinct lifetime
of a session in `MonitorSession.swift`. There is no `AgentClientAuth.swift` in
that pinned tree. Neither storage implementation nor session/authentication
logic is ported here.

[Windows Agent credential source seam](docs/windows-agent-credential-source.md):
opt-in source contract only, with no native store or persisted format.

### D02: Offline Agent provisioning and upgrade replay

`agent_provision_lifecycle` previews the no-change/connect/start/install/update
decision and replays a synthetic upgrade or restoration attempt. An outdated
installed version takes precedence over TCP readiness. Install/update require
a matching fixture pin observation; this is not verification evidence. Use the
existing strict APK byte/file checks separately; the fixture reducer changes
neither of them.

Upgrade readiness requires a saved authenticated fixture owner, an older
positive version, the pinned release, and no matching recovery obligation or
retry cooldown. The attempt records an off baseline's recovery obligation
before the temporary-access phase; an on baseline creates no obligation and
an unknown baseline is rejected. A fresh authenticated handshake at the pinned
version or newer is needed for success. A matching authenticated off readback,
not a successful write acknowledgement, clears the obligation. Cancellation or
ownership change stops the attempt without clearing debt. Replaying recovery
requires a fresh owner for the same device and host; retry clears cooldown only.
Attempt tickets and workflow generations keep late observations out of later
attempts. These guarantees apply to observations supplied by the replay caller,
not to any real device or session.

This is an in-memory, library-only reducer: no CLI, wire commands, installation,
downloads, ADB/socket calls, persistent recovery, native authorization, or
credential access. An attempt is neither permission nor proof of actual work.
Run `cargo test --offline --locked --test agent_provision_lifecycle --test agent_apk_cli`.

Sources: GProCopilot v1.0.6 (`6786a876`, MIT), specifically
`AgentProvisioning.swift`, `AdbProvisioner.swift`,
`AgentUpgradeCoordinator.swift`, and `ConnectionCoordinator.swift`; the
stricter observation-only restoration rules follow Python `gpro_provision.py`
and `gpro_agent_upgrade.py` at `46e0193`. No shell fallback is ported.

### Replay a built-in offline session

    cargo run --offline --locked --manifest-path experiments/rust-core/Cargo.toml -- fixture-session normal
    cargo run --offline --locked --manifest-path experiments/rust-core/Cargo.toml -- fixture-session partial
    cargo run --offline --locked --manifest-path experiments/rust-core/Cargo.toml -- fixture-session disconnected

Opening the model tray requests a synthetic refresh. The accepted overview
feeds the shell/tray, display and gaming projections; the audio page uses
the same batch's synthetic reply bodies. Each run prints a JSON trace.
`partial` first shows the healthy frame, then loses the Agent read and source
confirmation; the settings backlight is only a hint. `disconnected` shows the
healthy frame, disconnects while a refresh is pending and rejects that
retired result. Only the three scenario names are accepted. No files,
addresses, live devices, real tray, or OS integration are involved.
This is a validation entry for offline models, not evidence of runtime or
hardware readiness.

    cargo test --offline --locked --manifest-path experiments/rust-core/Cargo.toml --test fixture_session_cli
