# Rust wire-core experiment

Dependency-free Rust implementation of BLE command encoding, typed input-source IDs and bounded streaming frame parsing. The original Python core remains the complete implementation. JSON response validation, ADB transport, actual GATT, state management and hardware I/O are outside this prototype.

Run: `cargo test --manifest-path experiments/rust-core/Cargo.toml --offline`.

Protocol reference: MonitorSwitch (MIT), see `third_party/monitorswitch/LICENSE`. This experiment does not replace the Python core or change any device settings.
