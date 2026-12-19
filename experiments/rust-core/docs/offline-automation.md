# Rust offline automation supervisor

The `automation_supervisor` library module composes three fixture policies.
It is not a CLI, daemon, runtime switch, transport, or permission to write.
It has no clock, timer, callback, command encoder, or device access. The
production and Python entry points are unchanged.

1. Build a `Catalog` from a decoded in-memory profile library. Set
   `sync_owns_backlight` only when modelling an enabled and available sync
   controller. This choice is fixed for that catalog. The profile plan
   supplies ordered, typed effects; sync ownership excludes only
   `backlight`, not the preset's separate picture `brightness`.
2. Call `Supervisor::step` with synthetic local civil day/minute, monotonic
   elapsed time, connection/generation and gate facts, and independently
   observed effects. A caller may report wake, a signal event, or a manual
   event; a wake evaluates only the current window, not every missed window.
   A known HDR/SDR signal is required; the saved picture mode determines
   only the preset's own applicability. No timezone conversion or DST
   resolution is included: provide local labels for a consistent zone
   and separate monotonic elapsed time across repeated or skipped labels.
3. Resolve the returned proposal with `complete` using an independently
   observed synthetic answer. The echoed opaque proposal, ack and observed
   effect(s) must match; backlight permits the reference ±1 tolerance.
   Do not wire this interface to a write or use it as dispatch authority.
   Finish fixture readback before advancing unrelated frame observations
   that would supersede the proposal.

## Evidence and deliberate fixture safety rules

- Pinned upstream [GProCopilot v1.0.6](https://github.com/silence1422/GProCopilot/tree/6786a876f9ee5fbd31fbb037bb026ab93da6ca9d):
  `ProfileCoordinator.swift` (blob `a10e4c0b…`) reconciles current
  windows on wake, preserves the preceding profile across overlap,
  and uses an exclusive transaction. `AppState.swift` checks schedules on
  connection initialization and excludes preset backlight while
  `BrightnessSyncCoordinator.swift` (`bb04b053…`) reports enabled with
  a controller. The same app wiring suspends HDR binding during
  preset/VRR work. `HDRDimmingCoordinator.swift` (`9771b312…`)
  requires a matching actual signal event and does not learn levels
  from manual local-dimming changes.
- The Python fixture reference is `46e01939865c12c9ce733152e87494bf2f5403b5`
  (`gpro_schedule_runner.py`, `gpro_brightness_runner.py`,
  `gpro_brightness_policy.py`, `gpro_hdr_policy.py`, `gpro_picture_plan.py`).
  Rust retains current-window suppression on manual preset or disconnect,
  typed independent verification and brightness's in-memory per-display,
  per-domain calibration. It does not fabricate a missing internal
  brightness sample or assume an unknown signal is SDR.
- The supervisor stages manual events ahead of all automation. A preset
  supersedes both pending scalar proposals and holds their resources
  while pending. With no preset transaction, backlight and dimming are
  independent proposals, not prioritized against each other. Missed HDR
  events are not queued or replayed. Local dimming is part of a preset
  transaction, not permanently reserved by the HDR binding.
- This is conservative where behavior is not established upstream:
  a reconnect, scope/gate change, wake, manual override, or superseding
  winner invalidates affected pending work. Supersession withdraws a
  **proposal known not to have run**, not an uncertain outcome. Unverified
  preset outcomes clear ownership and suppress that occurrence; unverified
  scalar outcomes do not repeat unchanged targets within the same context; a
  withdrawn unexecuted proposal does not count as a consumed outcome.
  Tracking, capturing the previous preset, and restoring all require current complete readback
  matching the current owned preset. Missing or divergent custody
  drops the old ownership, including if another coordinator modified a shared
  preset field. A running schedule that loses custody suppresses the
  owned occurrence instead of blindly reapplying; a different winner or
  later occurrence may still proceed. An unowned pre-window
  baseline does not prevent a first apply, but cannot seed its restore.
  No saved active ID is trusted by itself.
- A manual backlight edit only invalidates preset custody if presets own
  backlight. Sync instead learns a valid, independently supplied reading
  in the appropriate curve; on an incomplete sample it waits for changed
  host input. Manual dimming invalidates preset custody and holds the
  binding until a new connection or known different signal domain. An
  intervening unknown signal does not end the manual hold.

This slice does not implement settings mutation during a supervisor's life,
transport/session security, polling, disconnected operation queues,
retry dispatch, native brightness/VRR/HDR notifications, or persistence.
Run its fake-clock/device-observation integration tests with
`cargo test --offline --locked --test automation_supervisor`.

## Civil-time display preview

`schedule_policy::civil::CivilPreview` is callable by the desktop host without
enabling a scheduler or mutating any device policy. Supply trusted resolved
local calendar labels and the host's UTC offset for the actual instant,
including the specific offset during a fall-back fold. The host must supply
monotonically sequenced events from that trusted source, and explicitly
advance the zone/observer generation when the Windows timezone rules or event
source change. The adapter does not read or validate the host's timezone
database and must not be fed unsourced wall-clock text. The current Windows
virtual lab time observer is separate and has not been rewired.

Gregorian validation gives the scheduler consecutive day numbers even through
month/year boundaries. A new generation's first valid observation only sets a
baseline; old delivery sequences and wrong generations cannot advance it.
The normal clock suppresses repeated local minutes (including fall-back) and
UTC regression; unresolved folds and nonexistent labels cannot preview. An
explicit resume on an established baseline previews only the current window,
including a fallback fold if resolved, once per observed UTC minute. There is
no scan or replay of time skipped by sleep, clock changes or DST. This follows
the pinned Swift/Python current-window reconciliation while keeping distinct
the desktop observer's conservative duplicate policy. The returned rule is a
read-only winner, not execution, gate authority, or a pending preset.

Fixtures supply all dates/offsets/events in memory; no actual clock, native
notification, device access or settings change is required.

### Explicit Desktop minute-rule preview command

The Tauri command `preview_civil_rule_event` reads the current in-memory
Desktop automation rules from `LabStore`. It returns matching rule IDs and
`executed: false`; it does not run the time observer, dispatch a virtual
event, create a physical/host-action receipt, or expose action payloads.
The caller supplies facts for this preview; this command is not an OS clock
source and cannot establish a trusted physical trigger.

Use `status` for the current process-local rule revision, generation and
sequence; `rebaseline` with that revision and a strictly newer generation
when authoritatively changing zone/observer or correcting a backward UTC
clock; `observe` supplies an ordered civil event after that baseline;
`inspect` selects a configured virtual target for the last admitted preview.
An explicit `refresh` after a committed rule edit reruns only the winner
selection for the same admitted current minute, without reprocessing a
trigger. An exact same-occurrence duplicate can keep that minute; a
different offset in a repeated fold cannot reuse it. A backwards UTC
sample invalidates the prior preview, latches `requiresRebaseline` in
`status` and rejects later ticks and resumes from the same generation.
The new generation always establishes a baseline rather than replaying.

Requests with stale revision, generation or delivery sequence fail before
presentation. Presentation responses echo those counters and the exact virtual target; the frontend must compare the
echo with its latest request and configuration state before presenting an
asynchronously received response. This patch registers the explicit command
but does not add a UI consumer, platform capture or subscriptions.
