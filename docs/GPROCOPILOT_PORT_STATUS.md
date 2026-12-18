# GProCopilot Python parity branch

Source: GProCopilot v1.0.6 (`6786a876f9ee5fbd31fbb037bb026ab93da6ca9d`). Device-side build referenced by upstream: GProCopilotAgent v2.0, Android versionCode 12.

| Area | Current evidence | Remaining gate |
| --- | --- | --- |
| Agent v3 read path | File-backed loopback tests cover identity before proof, authentication, typed state/settings/video/audio reads and capability gating | Supported-device pairing, real readback, and the independent replay suite |
| Profile and time-window rules | Offline tests cover domain validation, legacy fields, HDR/custom RGB, timezone conversion, half-open overnight windows, last matching rule | Device-bound capture/apply/restore, persistent configuration and host clock integration |
| Wine | Wine 10.0 executable installed in an isolated cloud workspace and reports its version | Windows console/GUI launch remains blocked by local socket restrictions; no app launch passes |
| Complete parity | Not achieved | Upstream behavior inventory, remaining Python implementation and all acceptance evidence |

No real monitor has been contacted by these tests. The known upstream physical target is REDMI G Pro 27U 2026, firmware 1.0.1.33. Treat 2025 identification and reads as a separate path; do not apply 2026 write mappings to it. This branch does not start Rust or native Windows implementation before the Python parity gate.
