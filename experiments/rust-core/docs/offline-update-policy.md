# D21: fixture-only update card and check policy

The Rust library exposes `offline_update_policy`. It models app release
availability and the choices a UI can offer, not firmware or an application
updater. It is not wired into a command, desktop UI, service or scheduler.

## Source pins

- MIT GProCopilot v1.0.6, `silence1422/GProCopilot@6786a876f9ee5fbd31fbb037bb026ab93da6ca9d`.
  Under `GProCopilot/`: `Infrastructure/Update/AppVersion.swift`
  (`0e206ff`), `AppUpdatePolicy.swift` (`26ec7e1`),
  `AppUpdateService.swift` (`8826449`), `GitHubReleaseClient.swift`
  (`22ac9cc`); `App/AppState.swift` (`ec09fa9`);
  `Features/Settings/UpdateCard.swift` (`c38c719`) and
  `ReleaseNotesSheet.swift` (`2412333`). IDs in parentheses are Git blob
  prefixes from the pinned source.
- Python `46e0193`: `redmi_monitor/gpro_update_policy.py` for version
  semantics, request/result binding and quiet automatic checks;
  `gpro_update_manifest.py` for the single stable metadata result boundary;
  `gpro_update_cli.py` for explicit supplied installed version and the
  128-byte/ASCII version ceiling. No Python file/manifest or integrity path
  is used by the Rust module.

## Behavior and deliberate limits

- A manual UI or automatic scheduler role requests a check. Both are blocked
  while a request is pending. Automatic checks are additionally subject to
  the preference, the supplied backoff deadline and the 24-hour interval
  since the last successful check began. Manual checks can retry immediately.
  Success consumes the request, records its start time and clears backoff.
  A rate-limit fixture supplies its deadline; other failures preserve prior
  timing. Only manual failures surface an error. Time is caller-injected
  whole seconds, not a system clock or floating-point timestamp.
- One exact synthetic catalog row can be selected from one result. Every
  field must match, not only its ID or its equivalent version. A modeled
  compatibility label must match and a stable release must be newer than the
  supplied installed fixture version. No fallback catalog scan or comparison
  across release channels is performed. On a manual check, no stable release,
  an incompatible result, or an older/equal result is labeled separately;
  an automatic check returns to Idle. These fixture labels prove nothing about
  real platform compatibility. The version comparator pads missing numeric
  components with zero, sorts stable after its prereleases and matches
  Python's ASCII case-insensitive natural suffix order, not Foundation
  locale-specific collation or SemVer.
- A manual selection opens notes immediately. An automatic selection exposes
  the update without automatically opening notes. Later only dismisses
  notes. Skip dismisses and suppresses that equivalent version on subsequent
  automatic checks, but not manual checks. Manual presentation of an ignored
  version does not restore the unignored badge. The currently selected
  fixture and its opaque selection identity are required for notes actions.
- Only a result holder with the current opaque request can complete a check.
  Duplicate, previous, or foreign requests cannot affect status, backoff,
  or the success timestamp. A new check also invalidates the previous UI
  selection. These are in-process role/state boundaries, not authentication.
  The installed version is validated at construction instead of lazily.
- Upstream notes, download fallback and failure index actions are modeled
  only as local intent values: fixture ID or the fixed symbolic index.
  Download fallback dismisses notes; full notes leaves them open. No URL is
  accepted or returned. The UI can recover from failure via another manual
  check; no installer or install retry exists. There is no API for native
  launch, fetch, download, package or firmware verification, filesystem
  updates, persistence, logging, publication, or device interaction.
- Tests use the public library entry point and only fixture data:
  `cargo test --offline --locked --test offline_update_policy`.

## Upstream license

MIT License

Copyright (c) 2026 silenceLee

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

## Windows package staging (no install)

The independent `offline_update_policy::package` boundary covers only
explicit selection, staging and verified byte handoff. A desktop host must
supply exact release/asset IDs, tag/version, target architecture, digest and
size obtained independently from an owner-approved Windows metadata channel.
The package source only gets the exact selected identity; its returned bytes
are not trusted. Fixture selections, the upstream macOS release URL, and a
digest supplied by the package source cannot act as approvals. The pinned
Python manifest policy and GProCopilot v1.0.6
`Infrastructure/Update/AppUpdateInstaller.swift` (blob `b28bb04b`)
motivate digest checking; Windows channel selection and bounded staging are new
platform policy, not a port of the macOS install mechanism.

The stager takes one explicit selection token, rejects a different channel,
architecture or an older/equal/prerelease version, caps the staged size at
256 MiB, and rejects truncated, excess, or digest-mismatched data. The
same file handle is rewound and handed off once through a Rust read-only
view (the OS handle itself is not read-only). There is no path or native handle
exposure. Linux uses an unnamed or unlinked temp file; the pinned tempfile
Windows backend uses a named file with DELETE_ON_CLOSE and share_mode(0).
The owner supplies an appropriate private staging directory.

A stager has one file slot: it is occupied before storage or fetch, held for
the entire staging operation, and retained inside the staged or handed-off
handle until that file closes. Concurrent or reentrant staging cannot fetch
another copy. Errors release the slot; reselecting or revoking invalidates the
grant but does not free the slot until the existing staged artifact drops.
Revocation cannot claw back already handed-off bytes or release their slot.
The quota is per stager; the owner must reuse one stager for its update flow. Hash verification is integrity against
the supplied approval, not publisher authentication or package inspection.
It does not bound an uncooperative source's call latency.

No metadata provider, HTTP source, default/UI wiring, cancellation service,
installer, package inspection, publisher verification, relaunch, or rollback
is included. Tests use only an in-memory source and a temporary fixture
directory; Windows is checked at compile time only.
