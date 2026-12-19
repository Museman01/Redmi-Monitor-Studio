# D08: offline audio page and pending comparison

`audio_workflow` is a Rust library API for fixtures. It adds view and edit
semantics above the existing `agent_audio` parser (#95). It does not extend
media-key interception (#112), drive a monitor or PC, switch system audio,
encode requests, assume device privileges, or persist preferences.

## Page and preview

1. Supply a synthetic `Context` and optional basic and sound reply bodies
   to `project`. The page shows volume and mute, the monitor output picker,
   mode, three DAP effects, and five EQ bands. Missing and out-of-range
   values stay unknown. A rejected sound capability is unsupported, while
   an unverified capability is unknown. A reported integer outside the
   picker list survives exactly as unlisted and is not selectable.
2. Supply an opaque target and connection generation for scoped fixtures.
   Missing scope disables both groups; the preset-exclusive gate blocks both
   groups without clearing the visible observations. Advanced controls also
   require explicit advertised sound support. The monitor's output setting
   (speakers, headphones, HDMI eARC) is not the host's current default audio
   route. `HostRoute` is optional information supplied by the caller.
   Neither an eARC selection nor a classified host route proves the other;
   host routing does not gate manual audio-page edits.
3. `Workflow::begin` takes the current context, a pre-edit (not optimistic)
   fixture, and one edit. It returns a typed, inert intent and ticket. Volume
   bounds are 0–100 and produce an unmute expectation only if pre-edit
   mute was explicitly true. DAP levels bound to 0–10; EQ bounds are −10 to
   +10 in 120, 500, 1500, 4500, 10000 Hz order. The EQ preview is one
   five-band intent with last edit winning per band. Unknown untouched bands
   become zero **only in the edit preview**, not in the displayed values
   or in readback. An explicit reset is five zero gains. Pass coalesced
   edits if needed; this scope has no timers, debounce, or optimistic cache.

## Pending evidence

A fixture can supply an accepted ACK for the current ticket but this only
starts waiting for an independent synthetic capture. A raw action mirror
cannot establish confirmation even if the values are byte-for-byte correct.
The fixture harness must attach the current ticket when it independently
collects a post-acceptance `StateCapture` (volume/mute) or `SoundCapture`
(advanced). No function infers independent provenance from bytes. Feed
`reconcile` every time context changes, including transient loss of the
session or gate. Use the live synthetic context for each compare; do not
replace it with context from the evidence record.

Only expected fields are compared. For a volume preview that requires
unmute, both volume and mute=false must match in the same state capture.
For EQ, all five gains must appear and match in the same sound capture.
A definite mismatch wins over missing fields; it retires the comparison
as a mismatch. A complete match also retires it. No relevant observations,
partial, wrong body kind, an ACK alone, or a mirror leave it pending.
Partial captures can be retried without stitching samples or mutating page
state. A successful new preview supersedes the previous one; a newer
connection generation, changed target, or loss of applicability retires
the old expectation. Duplicate or foreign tickets cannot confirm.

## Pinned references

- [GProCopilot v1.0.6, 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d](https://github.com/silence1422/GProCopilot/tree/6786a876f9ee5fbd31fbb037bb026ab93da6ca9d/GProCopilot):
  `Features/Audio/AudioView.swift` defines the basic/advanced control groups.
  `Features/Shared/ControlOptionCatalog.swift` supplies mode IDs 0, 1, 2, 3,
  4, 100, output IDs 0, 5, 8 and EQ order. `Core/ControlPipeline.swift`
  supplies clamping, the pre-edit mute baseline, preset gate and whole EQ
  block. `Platform/SystemAudioRoute.swift`, `Platform/MonitorAutoMatch.swift`
  and `Core/Coordinators/InputCoordinator.swift` distinguish host-route
  classification for media keys from the monitor's output selection. No
  native route query, matching heuristic, or key capture is ported here.
  Copyright (c) 2026 silenceLee, MIT; the
  [upstream notice](../../../third_party/gprocopilot/LICENSE) is retained.
- [Python reference, 46e01939865c12c9ce733152e87494bf2f5403b5](https://github.com/Museman01/Redmi-Monitor-Studio/tree/46e01939865c12c9ce733152e87494bf2f5403b5/redmi_monitor):
  `gpro_audio_plan.py` (`e7ab7e9affec0f503707b820092eaa5fd9783b3f`) for typed
  arguments, bounds and pre-edit baselines, `gpro_audio_policy.py`
  (`24ee0fe94f87781008bdd165c78c7a4bcbbe0ae9`) for revisions,
  `gpro_audio_sim.py` (`e19a90fe299efcf15efaf392da3a116e42817b3a`) for
  generation/revision and independent, typed capture comparison. The pinned
  simulation can consume a partial result; this comparison scope keeps it
  pending and never promotes partial data to a mutable confirmed snapshot.
  Neither Swift's optimistic updates nor #95's provisional legacy support
  enable writes in this fixture API.

Run from `experiments/rust-core`:
`cargo test --locked --offline --test audio_workflow`.
Tests call the public library API with in-memory bodies; no hardware,
operating-system audio, or real agent is exercised.
