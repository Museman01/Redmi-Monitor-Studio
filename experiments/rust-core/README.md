# Rust core experiment

Dependency-free Rust BLE command encoding, bounded streaming frame parsing, typed 2025/2026 profiles and basic controller with a transport trait. The controller validates settings before I/O, deduplicates volume/backlight writes, always activates requested input sources, verifies readback, and does not replay ambiguous writes.

Run: `cargo test --manifest-path experiments/rust-core/Cargo.toml --offline`.

The controller uses exclusive mutable access; a shared owner may wrap it in a mutex. Backend implementations must bind the actual device, authenticate and provide trustworthy readback. No actual GATT, ADB process transport, strict JSON decoding, UI or advanced hardware features are implemented in this experiment. Python remains the reference implementation. Tests use a fake backend, not monitor hardware.

Protocol reference: MonitorSwitch (MIT), see `third_party/monitorswitch/LICENSE`.
