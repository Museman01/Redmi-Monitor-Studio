# Ordinary Agent v3 request preparation (synthetic only)

`agent_control_request::prepare_fixture_request` accepts a typed, explicit
selection and matching synthetic fixture scope. The use classification must
be `SyntheticFixture`; disabled, read-only and live classifications produce
no bytes. Canonical fixture profile `XMI3009 / 1.0.1.33`, matching Agent ID,
session instance/generation, source and HDR context, v3, verification flags,
inactive preset exclusivity, and a per-operation negotiated allowlist are
required. No allowlist entries are inferred from a hello or a model name.

Only three requests exist:

- `backlight.set`: integer `value` from 1 through 100, with known HDR state.
- `volume.set`: integer `value` from 0 through 100 and boolean `unmute` from
  the fixture's known pre-edit mute state.
- `volume.mute`: boolean `muted`.

The codec rejects, rather than clamps, out-of-domain input. It emits one
compact JSON line. IDs must be positive and below signed 64-bit max; their
allocation and reuse are outside the codec. No scope metadata enters the
frame. Reported profile/identity flags are synthetic inputs, not proof of
a verified session. No dispatch adapter is implemented or enabled.

Sources: MIT GProCopilot v1.0.6 at
[`6786a876`](https://github.com/silence1422/GProCopilot/tree/6786a876f9ee5fbd31fbb037bb026ab93da6ca9d)
(copyright (c) 2026 silenceLee, see `third_party/gprocopilot/LICENSE`).
`Core/ControlPipeline.swift` provides value ranges and pre-edit volume
mute behavior. `Infrastructure/Session/MonitorSession.swift` provides
the three operation and parameter spellings.
`Infrastructure/Protocol/AgentClient.swift` supplies the v3 request
envelope; its session and I/O behavior are not ported.
The Python `46e01939865c12c9ce733152e87494bf2f5403b5`
`gpro_ordinary_control` fake acceptance vectors, `gpro_audio_plan`,
`gpro_write_context`, and `gprocopilot` pin typed inputs, rejection,
synthetic classification and compact framing.

There is no CLI, transport, authorization, revision/clock tracking,
response handling, retry, or readback. The read-only bridge is unchanged.
Prepared bytes are not evidence of execution, observation, or causality.
