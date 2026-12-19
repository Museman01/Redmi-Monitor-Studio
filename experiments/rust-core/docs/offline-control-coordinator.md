# D11: synthetic cross-surface control reconciliation

`offline_control::Coordinator` is a library-only experiment. It owns a single
in-memory fixture, with typed backlight (1–100) and volume (0–100) intents.
Overview, picture, and audio submit to the same queue; the newest waiting
intent of each field replaces the prior waiting intent in that slot. There
is one active attempt across both fields. `view()` keeps the last observed
value, active intent and waiting intent separate. None is a persisted setting.

A synthetic caller selects a target/context, establishes state with
`synthesize`, and provides an explicit intent using the current scope.
`start_next` consumes that intent and preflights the fixture itself; missing
and already-equal baselines do not start an attempt. The caller may simulate
an ACK, explicitly change the fixture, then capture and deliver an independent
sample. ACK means only accepted/rejected/indeterminate; acceptance cannot
change fixture state or confirm a value. Reconciliation requires a sample
from the same scope captured strictly after the ACK barrier with a newer
revision of the requested field. A different observed value is shown as a
mismatch; missing evidence is unverified. These outcomes never start another
attempt or reapply an intent. A fresh unsolicited refresh may update observed
state but cannot confirm a pending attempt or generate work.

Each coordinator instance and each reset/exclusive transition issues a new
scope, including reuse of the same numeric target/context key. Receipt
identity is additionally bound to the attempt. Old or foreign ACKs, samples,
and cancellation cannot mutate newer work. Refreshes captured during or
before pending changes cannot overwrite those fields; unaffected fields
still refresh. No timer, persistence, UI/CLI route, hardware integration, or
real dispatch is provided. Cancellation is logical, not a fixture rollback.

Reference points, implemented independently in Rust:

- MIT GProCopilot at [`6786a87`](https://github.com/silence1422/GProCopilot/tree/6786a876f9ee5fbd31fbb037bb026ab93da6ca9d):
  `Core/ControlPipeline.swift` pending/coalesced fields and session epoch;
  `App/AppState.swift` shared pipeline, snapshot and confirmed-state subscriptions;
  `App/AppState+Bindings.swift` consumers of that snapshot. This experiment
  does not reproduce Swift scheduling, optimistic rendering, restore,
  specialized controls, or event subscriptions.
- Python at `46e01939865c12c9ce733152e87494bf2f5403b5`:
  `gpro_ordinary_control.py` read barriers, revisions, and separate receipt/observation;
  `gpro_backlight_roundtrip.py` and `gpro_audio_roundtrip_{preview,view}.py`
  fixture display/audio presentation. This API is not a port of Python's
  permission, transport, or UI code.

Verify with `cargo test --locked --offline --test offline_control` from
`experiments/rust-core`.
