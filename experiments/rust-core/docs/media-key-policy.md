# D20: offline media-key replay

This Rust library module is a value-only fixture reducer. It accepts simulated
media inputs, route evidence, an explicit clock, and simulated results. It does
not consume operating-system events and is not connected to the CLI, tray,
custom shortcut registrar, built-in brightness service, or any control adapter.

## Replay

1. Set a `Context` with independent opt-ins and capture capability, a locally
   attached target, and pointer/default sound-output evidence. All are caller
   inputs; this does not probe the system. Brightness and audio fail closed
   separately. A matching pointer or audio name does not replace attachment.
2. Feed a `press` with one logical press ID shared across duplicate encodings,
   a synthetic timestamp and observed state. A distinct held-key repeat has its
   own ID. Key releases, unrecognized events, custom shortcuts and tray actions
   pass through. This is a classification, not an instruction to intercept an
   OS event. A repeated mute is suppressed in the fixture rather than toggling
   repeatedly. IDs are fixture-supplied; no real-event correlation is claimed.
3. Call `advance` with the fixture clock before later presses to drain due
   queued intents. Backlight and audio have separate 40 ms trailing windows.
   Accepted repeats step the speculative lane value; a volume burst retains its
   original unmute intent. Explicit mute is immediate and drops queued volume.
   It toggles from the pending volume intent's optimistic unmuted state as in
   Swift's mutable pipeline, not from Python's stateless input snapshot.
   Dropping route proof or switching the target retires the affected lane.
4. Supply the dispatched ticket to the same reducer with a fake readback.
   Only a current, matching, successful result yields an inert HUD descriptor.
   It is single-use. Pass the latest confirmed snapshot on subsequent presses.
   Tickets are process-local and bound to their issuing reducer instance. A
   foreign ticket cannot consume an identical current intent.

When follow owns brightness, built-in brightness keys pass through. A valid,
awake built-in brightness sample is a separate observation, not an inferred
result of pressing a key. The existing brightness-sync module owns the follow
decision beyond that boundary. The external backlight intent carries 220 ms
ramp metadata, not a ramp runner. The HUD descriptor carries title, symbol,
level, text and visible/fade durations, not geometry, animation or rendering.

## Source evidence and deliberate differences

- [GProCopilot v1.0.6, exact Swift tree](https://github.com/silence1422/GProCopilot/tree/6786a876f9ee5fbd31fbb037bb026ab93da6ca9d):
  `Core/Coordinators/InputCoordinator.swift`, `Core/ControlPipeline.swift`,
  `Platform/MediaKeyInterception.swift`, `Platform/MediaKeyTap.swift`,
  `Platform/MediaKeyLevels.swift`, `Platform/MonitorAutoMatch.swift`,
  `Platform/SystemAudioRoute.swift`, `Platform/BuiltinBrightness.swift`,
  `Platform/TopCapsuleHUD.swift`, and `Sync/BrightnessSyncPolicy.swift`.
  The pinned code names the interceptor policy `MediaKeyInterception` and the
  event implementation `MediaKeyTap`; neither is brought into Rust.
  Copyright (c) 2026 silenceLee, MIT. Upstream notice is retained in
  [third_party/gprocopilot/LICENSE](../../../third_party/gprocopilot/LICENSE).
- [Python reference, exact commit](https://github.com/Museman01/Redmi-Monitor-Studio/tree/46e01939865c12c9ce733152e87494bf2f5403b5/redmi_monitor):
  `gpro_media_policy.py` for key routing, steps and feedback literals;
  `gpro_brightness_policy.py` for follow policy context; `gpro_shortcut_policy.py`
  and `gpro_lighting_plan.py` distinguish control/status shortcut semantics
  from media keys. `gpro_audio_policy.py` was checked as adjacent audio policy,
  not as a substitute for Swift's default-output guard.
- In contrast to the pinned Swift/Python name helper's empty-alias wildcard,
  an absent name or aliases cannot establish positive target evidence here.
  Explicit valid display IDs take precedence; built-in and unclassified
  screens cannot authorize external backlight. Name fallback uses a
  locale-independent lowercase substring and does not promise Swift locale or
  Python full case-fold equivalence.
- Upstream media HUD is optimistic; this port deliberately emits feedback
  only after matching simulated readback. Synthetic duplicate IDs and mute
  repeat suppression are replay safeguards, not claims of upstream behavior.

Test: `cargo test --locked --offline --test media_key_policy` from
`experiments/rust-core`. No live device, input capture, native Windows event
mapping, native HUD, system permission, or OS settings tests.
