# Rust core experiment

Rust implementation of BLE command encoding, bounded streaming frame parsing, strict JSON response validation, typed 2025/2026 device profiles and verified control. The transport trait separates hardware I/O from the control and session layers. JSON uses serde and serde_json; duplicate keys are rejected at every depth.

Run: `cargo test --manifest-path experiments/rust-core/Cargo.toml`.

The session requires a new transport connection after ambiguous failures. Transport implementations must authenticate the actual device, enforce timeouts and discard stale notifications. A command name alone cannot distinguish delayed replies to repeated commands. No actual GATT, ADB subprocess transport, UI or advanced hardware features are implemented yet. Python remains the reference; tests use simulated devices.

Protocol reference: MonitorSwitch (MIT), see `third_party/monitorswitch/LICENSE`.
