# GProCopilot Python parity branch

Baseline: upstream [v1.0.6](https://github.com/silence1422/GProCopilot/tree/6786a876f9ee5fbd31fbb037bb026ab93da6ca9d), Agent v2.0. This code is being integrated into Redmi Monitor Studio, not a separate product. See [behavior-by-behavior inventory](GPROCOPILOT_PARITY.md) and [acceptance gates](GPROCOPILOT_ACCEPTANCE.md).

## Run the current checkpoint

- `python -m unittest discover -s tests` runs offline tests without a monitor.
- `python -m redmi_monitor.gpro_demo dashboard --json` exercises authenticated, fixture-backed dashboard navigation and disconnect invalidation.
- `python -m redmi_monitor.gpro_demo status --json` uses only an in-memory mock Agent. Output is synthetic.
- `python -m redmi_monitor.gpro_demo pages --disconnected --json` previews the seven-page navigation model and tray without a monitor. Omit `--disconnected` to simulate the paired layout.
- `python -m redmi_monitor.gpro_preview` shows the read-only desktop mock. Use `--headless --scenario paired --page picture` for JSON, or `--smoke` to exercise Tk widgets without making a window visible.
- `python -m redmi_monitor.gpro_live_read` opens the optional paired-only read screen. It requires a known private IPv4, matching paired device ID and session token; it saves no token, sends no write requests, and does not discover or provision any monitor. The Agent's reply is not independent physical identification.
- `python -m redmi_monitor.gpro_inspect --help` documents the read-only one-shot inspection for an explicitly supplied, already paired LAN endpoint. Its optional `--page` renders values from one matching scope with writes disabled. It does not discover, provision, poll or write. No real endpoint has been tried in this migration.

## Implemented and observed

| Surface | Verified milestone |
| --- | --- |
| Agent and device identity | Offline v3 authenticated reads, capability gating, optional field handling, stale-session isolation, model identification and artifact/pairing decisions. |
| Display and sound | Offline input/VRR, USB-C, picture/HDR, gaming, audio/EQ and lighting plans; read-only refresh and typed decode, with authenticated generation and port checks around source-dependent reads. Picture, audio, input/VRR, USB-C and ambient-light transactions exercised with in-memory acknowledgments and independent readback, including stale/mismatched/incomplete cases. |
| Profiles and host behavior | Offline profile storage and timed restore decisions, brightness curves and sync policy, HDR dimming memory, shortcut configuration/routing, portable media-key routing and shell lifecycle decisions, seven-page and tray presentation model, update manifest/digest validation and log formatting. Profile capture, serialized page reads, prepared profile execution with independent readback, a timed apply/restore runner, and a brightness/HDR reconciliation runner have fixture evidence; the Agent upgrade and per-target write authorization are decision models, not execution. |
| Cross-platform | Checkpoint `d48ac49` passed 540 offline tests on each Linux cloud CPython 3.10, 3.11, 3.12 and 3.13. The bundled installer and installed launcher passed on cloud 3.10–3.12. A historical 408-test snapshot also passed on Windows 11 / Python 3.12.14; that is not evidence for the latest build or the native application. Historical fixture Tk smoke exercised panel mounting. The newer local viewer has a verified headless path, but its Tk rendering has not been validated. The cloud's dummy Xorg server could not open a local listening socket, so no window-rendering result was recorded. |
| Wine | Wine 10.0 installed to a private cloud workspace; local socket restrictions prevented actual Windows console/GUI execution. |

- Offline audio and brightness/HDR previews exercise independent readback and recovery; schedule editing uses local profile persistence. The profile runner verifies readback origin and handles transport loss. The desktop mock mounts the temporary schedule editor and includes audio, input/VRR, brightness/HDR, ambient lighting and Agent pairing/upgrade exercises. Portable preference and pairing persistence ports are exercised without OS or vault adapters. The typed volume/mute/sound-mode adapter exists for a fake device only. A reversible volume fixture verifies both changes independently and skips restore if the current setting or device changed. Ambient-light temperature now has an exact-consent fixture with independent readback. The portable backlight fixture exercises exact 42→48→42 and preserves observed intervening manual changes, even a return to the same value. The read-only application stack rejects a mismatched Agent before sending proof and discards stale results after replacement. No physical write adapter is bound to these new workflows. See the [operator checklist](GPROCOPILOT_READ_SMOKE.md) for the separate read-only hardware gate.

Use the [private Python packaging instructions](PYTHON_PACKAGING.md) and `gpro-copilot --offline-check` to verify the installed application. The reproducibility verifier independently validates both wheel contents and an out-of-tree off-network run of the installed launcher. The read-only panel clears stale values when the connection drops. The Overview and Game pages distinguish confirmed Desktop, confirmed external input, and last known connector; per-port Game fields are held back when the active source cannot be reconfirmed. No automatic reconnect. The typed ordinary-control service has no hardware transport enabled; it dispatches only its original internally validated command and rejects copied offers even where their Python values compare equal, and revalidates all subsequent contexts.

The installed launcher includes `gpro-copilot profiles` for durable local profile and schedule-rule editing, `gpro-copilot profile-backup` for transfer to new files without device/session bindings, and `gpro-copilot preferences` for local preference data without applying OS or device settings. The offline test suite was run on actual CPython 3.10, 3.11, 3.12 and 3.13 in the Linux cloud, including old-versus-current page selection against a serial-dispatch fixture. The pinned Agent processes requests one at a time per connection; the client does not preempt an already-issued read. This verifies the portable Python runtime, not native Windows or a physical monitor.

## What can be used now

| Task | Installed command | Verified result |
| --- | --- | --- |
| Verify or install the preview ZIP | `python install_offline_preview.py --verify-only` or `python install_offline_preview.py --target gpro-env` | Verify-only checks the checksum without running the wheel. Install mode checks it, installs without an index, and runs an in-memory self-check. Verified on Linux cloud only. |
| Review sample behavior without a monitor | `gpro-copilot demo --headless`, `gpro-copilot exercise all` | User-facing fixture outputs. The seven scripted cases cover both success and observable rejection; none are device runs. |
| Edit saved picture settings | `gpro-copilot profiles --file FILE set-setting PROFILE_ID brightness 0` | Records only the selected setting; installed comparison rechecks the result and confirms rule priority is unchanged. |
| Inspect local schedules | `gpro-copilot local-view --file FILE --headless`, `gpro-copilot rule-day --file FILE --day YYYY-MM-DD` | Reads explicitly selected local data. Priority can be changed and rechecked locally. Add `--assume-starting-profile ID` to preview one nominal day's apply/restore intents without running them. |
| Transfer one preset | `gpro-copilot profiles --file FILE export PROFILE_ID NEW_FILE`, or `gpro-copilot profile-backup merge-profile ...` | Export settings alone or copy one saved preset and its rules to a new library. |
| Compare reported values | `gpro-copilot compare-read --report REPORT.json --expected MANUAL.json` | Installed comparison accepts only allowlisted typed fields and reports agreement, mismatch or unknown. It does not connect to a display. |

## Remaining gates

Real device pairing/application, full interface and host-service integration, and compatible physical readback/visible-effects verification remain incomplete. Upstream hardware baseline is 27U 2026 / firmware 1.0.1.33. Model recognition of 27U 2025 is read-only and is not an acceptance substitute. The Python implementation is the portable behavior reference. Rust and Windows migration is tracked in the [D01–D22 table](../experiments/rust-core/docs/rust-migration-traceability.md); finish all implementation and offline cases before any physical testing.
