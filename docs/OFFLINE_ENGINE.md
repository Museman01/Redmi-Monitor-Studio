# Offline engine (Phase 1)

This is a testable Rust library and command-line example, not an actual virtual display driver or a hardware emulator. It does not create a Windows monitor or expose an ADB/BLE endpoint.

- Fleet: up to 32 isolated virtual device IDs, independent state, 2025/2026 capabilities, default DP, volume 40, backlight 65.
- Rule evaluation: explicit HDR boolean, foreground application basename string (ASCII case-insensitive), or minute of day 0–1439. One winning rule per target and parameter; priority descending, declaration order on ties. Execution order: target ID, then source, backlight, volume. Disabled rules do not execute. All input structure and target IDs are validated before dispatch.
- Failure semantics: reject invalid settings via Controller; inject offline, rejected write, ignored write, or lost readback. Failed action stops remaining actions on the same target for this dispatch, not other targets. No implicit retry, rollback or timer. A lost readback may leave changed state. Faults persist until explicitly cleared. Caller owns event edge detection, time zone, deduplication across event batches and scheduling.
- Operation journal: fixed capacity 128, monotonic sequence, target, rule, requested setting, confirmed state/error/skipped result. In-memory only; no sensitive physical endpoint data.
- Bound: maximum 64 rules per dispatch. No new dependency, service, polling thread or perpetual animation.

Run `cargo test --manifest-path experiments/rust-core/Cargo.toml` and `cargo run --manifest-path experiments/rust-core/Cargo.toml --example offline_lab`.

Native simulation IPC/UI and session-local rule editing are now available in the Automation page. The typed request API validates model, rule ID, trigger and setting before saving. Rule persistence is implemented with a versioned 64 KiB document, atomic same-directory replacement, validation before mutation, and explicit import confirmation. Invalid files are preserved until the next explicit successful edit. Logs, faults and virtual device state reset at startup. EventGate provides pure baseline/edge detection for HDR, foreground app and day/minute observations; OS listeners and scheduling are not yet connected. Multiple concurrently running app instances are not coordinated. Actual device registry and physical transports remain future work. Until those integrations are completed, no automatic hardware writes are enabled.
