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
