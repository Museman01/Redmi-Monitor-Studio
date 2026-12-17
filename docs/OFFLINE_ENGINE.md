# Offline engine (Phase 1)

This is a testable Rust library and command-line example, not an actual virtual display driver or a hardware emulator. It does not create a Windows monitor or expose an ADB/BLE endpoint.

- Fleet: up to 32 isolated virtual device IDs, independent state, 2025/2026 capabilities, default DP, volume 40, backlight 65.
- Rule evaluation: explicit HDR boolean, foreground application basename string (ASCII case-insensitive), or minute of day 0–1439. One winning rule per target and parameter; priority descending, declaration order on ties. Execution order: target ID, then source, backlight, volume. Disabled rules do not execute. All input structure and target IDs are validated before dispatch.
- Failure semantics: reject invalid settings via Controller; inject offline, rejected write, ignored write, or lost readback. Failed action stops remaining actions on the same target for this dispatch, not other targets. No implicit retry, rollback or timer. A lost readback may leave changed state. Faults persist until explicitly cleared. Caller owns event edge detection, time zone, deduplication across event batches and scheduling.
- Operation journal: fixed capacity 128, monotonic sequence, target, rule, requested setting, confirmed state/error/skipped result. In-memory only; no sensitive physical endpoint data.
- Bound: maximum 64 rules per dispatch. No new dependency, service, polling thread or perpetual animation.

Run `cargo test --manifest-path experiments/rust-core/Cargo.toml` and `cargo run --manifest-path experiments/rust-core/Cargo.toml --example offline_lab`.

Native simulation IPC/UI and session-local rule editing are now available in the Automation page. The typed request API validates model, rule ID, trigger and setting before saving. Rule persistence is implemented with a versioned 64 KiB document, atomic same-directory replacement, validation before mutation, and explicit import confirmation. Invalid files are preserved until the next explicit successful edit. Logs, faults and virtual device state reset at startup. EventGate provides pure baseline/edge detection for HDR, foreground app and day/minute observations; OS listeners and scheduling are not yet connected. Multiple concurrently running app instances are not coordinated. Actual device registry and physical transports remain future work. Until those integrations are completed, no automatic hardware writes are enabled.

## Windows foreground observer

The opt-in native foreground hook uses SetWinEventHook(EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT), with a blocking Windows message loop and no polling timer. It stores only the current executable basename in memory, feeds EventGate, and dispatches only to the virtual LabStore. No window title, content, full path, telemetry or physical device writes are collected. Unreadable process identity rebaselines. Busy lab events are dropped rather than replayed. UI refresh is explicit, and stopping clears the latest name. Observer state is not persisted. Actual runtime verification (including elevated/UWP windows, fast switches and stop/start) remains necessary. HDR event sources require separate per-display identity and API verification; no HDR polling was introduced.

Reference: https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwineventhook

## Windows display output query

Read-only, explicit refresh of active CCD paths using QueryDisplayConfig and DisplayConfigGetDeviceInfo. Each output has an adapter LUID and target ID (session/topology identity, not durable hardware ID). New SDK advanced color mode distinguishes SDR/WCG/HDR; legacy advanced-color enabled is reported as unknown rather than assuming HDR. The 36-byte new SDK struct is manually defined because windows-sys 0.61 does not expose it; compile-time size and unit layout tests cover both native architectures. Topology races retry at most three times with bounded buffers. This query does not write settings or start the separately controlled HDR observer. Actual HDR/WCG output validation still requires Windows runtime testing. References: https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-querydisplayconfig and https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ne-wingdi-displayconfig_device_info_type.

## Local clock observer

Windows GetLocalTime supplies the local calendar date and minute. A cancellable native worker waits until the next minute boundary without sub-minute polling. It observes only the currently sampled minute; it does not enumerate skipped minutes. A monotonic local day/minute gate suppresses duplicate and backward times within the current observer session, including repeated DST hours. Enable/disable creates a new baseline. The worker uses try_lock and does not queue delayed rules. It dispatches only into the virtual LabStore, with no configuration save or full snapshot serialization. Native behavior across suspend, clock/timezone changes, and resource consumption remains to be measured.

## Current physical signal

The desktop display list distinguishes the source desktop resolution from the
target active signal resolution. Timing comes from the target mode's rational
vSync frequency and the connector from the current path. Mode entries must match
the adapter, target/source ID and union type. Missing modes or zero timing show
as unknown, never as the EDID preferred mode or the path's potentially virtual
refresh. The HDR observer's binding-only query is unchanged. This is a manual
read-only inspection; it does not enumerate supported modes, measure variable
refresh instantaneously, or change current display settings.

References: [Microsoft target path](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-displayconfig_path_target_info),
[signal timing](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-displayconfig_video_signal_info).

## Manual Windows HDR control

The live desktop display card can change Windows HDR on one connected output when the OS returns unambiguous HDR capability and current state via the modern advanced-color query. This changes the Windows output mode, not the monitor's internal HDR picture presets. Legacy systems and policy-limited, unidentifiable, or inconsistent outputs stay read-only. The browser preview and automation lab cannot invoke this control. The app shows the chosen display and a brief blackout warning before confirmation. Native code checks the current output path and expected state, issues one HDR-only request, and verifies by bounded readback. It never falls back to the legacy advanced-color write or retries a write. If the result is ambiguous, inspect Windows Display Settings before attempting another change. The display driver may renegotiate link parameters when HDR changes.

Platform references: [Microsoft device information types](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ne-wingdi-displayconfig_device_info_type) and [DisplayConfigSetDeviceInfo](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-displayconfigsetdeviceinfo).
