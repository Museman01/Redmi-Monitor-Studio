# Ordinary Agent v3 request preparation (synthetic only)

`agent_control_request::prepare_fixture_request` accepts a typed, explicit
selection and matching synthetic fixture scope. The use classification must
be `SyntheticFixture`; disabled, read-only and live classifications produce
no bytes. Canonical fixture profile `XMI3009 / 1.0.1.33`, matching Agent ID,
session instance/generation, source and HDR context, v3, verification flags,
inactive preset exclusivity, and a per-operation negotiated allowlist are
required. No allowlist entries are inferred from a hello or a model name.

Only four requests exist:

- `backlight.set`: integer `value` from 1 through 100, with known HDR state.
- `volume.set`: integer `value` from 0 through 100 and boolean `unmute` from
  the fixture's known pre-edit mute state.
- `volume.mute`: boolean `muted`.
- `source.switch`: integer `input` from a D07 picker ticket, limited to
  HDMI1 (23), HDMI2 (24), DP (29), and USB-C (30).

The source path uses `select_fixture_source` and
`prepare_fixture_source_request`, not a bare port passed to the codec. The
fixture harness assigns the D07 session ID and generation from the selected
fixture instance and generation. Its selected source must match a fresh,
independently supplied external input observation: a missing/unknown input,
desktop status, or a display highlight is not a direction. HDR need not be
known, but the selected and fixture scopes must still agree. Both the
planner's source capability and the codec's source allowlist must be set.
The 2026 XMI3009 reference revision can produce tickets; the 2025 XMI27B3
separately projects its three ports but cannot prepare a switch frame.
Menu selection suppresses the current input; an explicit page selection
keeps D07's same-source forwarding behavior.

The private, single-use source ticket binds the scope, planner's unique
pending request and exact observation. Preparation rechecks the fixture
gates and refuses a different scope, planner, session, newer observation,
or request that is already acknowledged, expired, or rejected. Retain
`request_id()` before consuming the ticket if a later fixture ACK or
expiration needs it. The codec cannot confirm the requested input; that
still requires D07's independent post-ACK readback, not bytes or an ACK.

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
the operation and parameter spellings. For source selection and deferred
readback, see `Features/Shared/SourceSwitcher.swift`, the menu picker
guard, and `InputCoordinator.swift`.
`Infrastructure/Protocol/AgentClient.swift` supplies the v3 request
envelope; its session and I/O behavior are not ported.
The Python `46e01939865c12c9ce733152e87494bf2f5403b5`
`gpro_ordinary_control` fake acceptance vectors, `gpro_audio_plan`,
`gpro_write_context`, and `gprocopilot` pin typed inputs, rejection,
synthetic classification and compact framing. Its D07 `gpro_input_plan`,
`gpro_input_sim`, and `gpro_input_preview` fixtures pin the port codes,
supported profile, and independent source confirmation.

There is no CLI, transport, authorization, timer, response handling,
retry, or actual readback. The read-only bridge is unchanged.
Prepared bytes are not evidence of execution, observation, or causality.
