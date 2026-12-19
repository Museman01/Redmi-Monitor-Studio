# GProCopilot parity acceptance

Baseline: upstream v1.0.6 at `6786a876f9ee5fbd31fbb037bb026ab93da6ca9d`. See [the full inventory](GPROCOPILOT_PARITY.md) for source anchors.

Evidence tags: F = deterministic fixture; H = supported physical display; M = macOS reference behavior; W = native Windows behavior in an isolated, hardware-free environment; Wine = process smoke only. Capture candidate SHA, test ID, model, EDID, firmware, input and true signal domain, baseline, stimulus, independent observation, readback, restore and result. A fixture, cache hit or Wine launch is not physical evidence.

| Scope | Required evidence and cases |
| --- | --- |
| Connection and setup | F/H: selected device, verify device identity before proof, capability gating, replacement, timeout, subscription, warm reconnect, signed Agent install/upgrade with consent, restore ADB state. |
| Picture, video and inputs | F/H: per-mode and per-input mapping, valid ranges, capability gates, EOTF separate from host HDR, source switch, 320 Hz and VRR active link; verify actual OSD or signal and restore. |
| Audio, gaming and lighting | F/H: audio routes, volume/mute, presets, every EQ band, visible overlays and timers, each lighting mode and applicable controls. Confirm sound or visible state independently. |
| Presets and automation | F/H/M where appropriate: capture/apply/restore, stable input/domain, write order, readback and mismatch behavior, overnight schedules and priority, brightness curves/follow, HDR and FreeSync state. |
| Desktop and updates | F/M first, then hardware-free W: windows and close/exit, tray controls, shortcuts and media routing, HUD, opt-in login behavior, themes/preferences, fake updater transport and checksums, native equivalence later. |

## Supported hardware procedure

No scans or writes occur in background runs. Arrange an explicit test with a compatible 2026 27U, EDID XMI3009, and upstream-known firmware 1.0.1.33. Check identity and capabilities; record the baseline with independent controls. Run read-only checks first, then one authorized reversible operation at a time. Use a local remote or independent input before changing input, HDR or VRR. Observe effect plus readback, then restore and check baseline. Stop a case on identity or signal drift, inconsistent reads or loss of recovery. REDMI G Pro 27U 2025 / XMI27B3 is an independent identification and read-only row, never a substitute for 2026 write verification. Unknown models stay outside hardware write coverage.

### How to record a physical acceptance case

1. Start a new case only on a separately authorized test monitor, not the owner's daily-use monitor. Record the migration commit, installed build checksum, matrix case ID, confirmed model and firmware, input and actual signal domain. Keep the pairing information out of the case record.
2. Save the initial independent observation and the matching read-only report for the page under test. If they disagree, investigate that mismatch before attempting a change. Never treat EDID alone as firmware, active-signal, or write-compatibility evidence.
3. Record four observations separately: the accepted or rejected command, the subsequent settings readback, the independent visible or measured effect, and the verified return to baseline. A successful response or matching settings readback cannot replace the effect or restoration. For source and HDR checks, record the input and signal again after both the change and the restoration.
4. Mark the case `passed` only when all required observations match. Use `not run` for an unavailable fixture, `inconclusive` for an unobservable effect or recovery, and `failed` for an observed mismatch. An inconclusive recovery stops subsequent cases; it is not a cue to retry the command.

## When to start physical testing

1. Use the portable Python implementation at commit `46e01939865c12c9ce733152e87494bf2f5403b5` as the behavioral reference. The upstream baseline remains the Swift project pinned above. Migrate all D01–D22 workflows into the existing Windows application, then verify their offline cases on the same candidate. Cover visible behavior and negative paths, not just matching protocol fields. Keep each missing implementation or offline test marked open.
2. Build and link that candidate for Windows. Record link results separately from a cross-target compiler check and from runtime results. Use an isolated Windows environment with no target-monitor or Agent access for Windows runtime cases that can be exercised offline. Do not run a physical test for an individual workflow while other migration or offline cases remain open.
3. Only after all workflows are migrated and verified offline, start physical acceptance under the authorization and supported hardware procedure above. Physical evidence remains required for physical parity. Passing the offline gate neither authorizes hardware testing nor completes physical parity or establishes device support.

The [Rust migration traceability table](../experiments/rust-core/docs/rust-migration-traceability.md) maps the reference behaviors to the implementation and remaining checks.

### What stock Agent v2.0 can verify

The stock Agent accepts unconditional setters and provides a separate settings
or state read. Its state reply has no mutation revision, and subscription
sequence numbers order notices rather than all changes. A serial socket does
not prevent local controls or another session from changing the monitor.
See pinned [Agent commands and replies](https://github.com/silence1422/GProCopilotAgent/blob/7177a2bcb0e1b6159463481e6f56c95d3f2b3deb/src/com/silencelee/agent/AgentService.java#L456-L530)
and the [state payload](https://github.com/silence1422/GProCopilotAgent/blob/7177a2bcb0e1b6159463481e6f56c95d3f2b3deb/src/com/silencelee/agent/AgentService.java#L835-L846).

The host can correlate a separately requested read with its own currently
selected connection. That can establish the value the Agent reported at that
read, not atomic compare-and-set, which actor caused the value, or an observable
display effect. Keep the stronger atomic fixture contract separate from the
stock transport; a read immediately before a write does not make it atomic.
