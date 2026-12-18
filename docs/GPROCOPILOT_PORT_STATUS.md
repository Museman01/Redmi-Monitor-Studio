# GProCopilot Python parity branch

Baseline: upstream [v1.0.6](https://github.com/silence1422/GProCopilot/tree/6786a876f9ee5fbd31fbb037bb026ab93da6ca9d), Agent v2.0. This code is being integrated into Redmi Monitor Studio, not a separate product. See [behavior-by-behavior inventory](GPROCOPILOT_PARITY.md) and [acceptance gates](GPROCOPILOT_ACCEPTANCE.md).

## Run the current checkpoint

- `python -m unittest discover -s tests` runs offline tests without a monitor.
- `python -m redmi_monitor.gpro_demo status --json` uses only an in-memory mock Agent. Output is synthetic.
- `python -m redmi_monitor.gpro_demo pages --disconnected --json` previews the seven-page navigation model and tray without a monitor. Omit `--disconnected` to simulate the paired layout.
- `python -m redmi_monitor.gpro_preview` shows the read-only desktop mock. Use `--headless --scenario paired --page picture` for JSON, or `--smoke` to exercise Tk widgets without making a window visible.
- `python -m redmi_monitor.gpro_inspect --help` documents the read-only one-shot inspection for an explicitly supplied, already paired LAN endpoint. Its optional `--page` renders values from one matching scope with writes disabled. It does not discover, provision, poll or write. No real endpoint has been tried in this migration.

## Implemented and observed

| Surface | Verified milestone |
| --- | --- |
| Agent and device identity | Offline v3 authenticated reads, capability gating, optional field handling, stale-session isolation, model identification and artifact/pairing decisions. |
| Display and sound | Offline input/VRR, USB-C, picture/HDR, gaming, audio/EQ and lighting plans; read-only refresh and typed decode, with authenticated generation and port checks around source-dependent reads. Picture, audio, input/VRR, USB-C and ambient-light transactions exercised with in-memory acknowledgments and independent readback, including stale/mismatched/incomplete cases. |
| Profiles and host behavior | Offline profile storage and timed restore decisions, brightness curves and sync policy, HDR dimming memory, shortcut configuration/routing, portable media-key routing and shell lifecycle decisions, seven-page and tray presentation model, update manifest/digest validation and log formatting. Profile capture, serialized page reads, prepared profile execution with independent readback and a timed apply/restore runner have fixture evidence; the Agent upgrade and per-target write authorization are decision models, not execution. |
| Cross-platform | Cloud suite passed 277 tests. The prior identical 221-test snapshot passed on cloud and native Windows 11 / Python 3.12.14, as did its simulated CLI launch. Archive SHA-256 `ad7ee73e46508f2951b78093a3126854085e354851db7f57d78db01dfd7ad303`. |
| Wine | Wine 10.0 installed to a private cloud workspace; local socket restrictions prevented actual Windows console/GUI execution. |

## Remaining gates

Real device pairing/application, full interface and host-service integration, and compatible physical readback/visible-effects verification remain incomplete. Upstream hardware baseline is 27U 2026 / firmware 1.0.1.33. Model recognition of 27U 2025 is read-only and is not an acceptance substitute. Rust and native Windows integration remain on hold until complete Python parity.
