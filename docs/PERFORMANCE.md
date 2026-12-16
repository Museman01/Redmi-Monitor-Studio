# Performance measurement

## Reproducible checks

- Run `cargo test --release --manifest-path experiments/rust-core/Cargo.toml benchmark_event_dispatch -- --ignored --nocapture`. Reports previous per-event compilation and validation versus prepared dispatch for 20,000 foreground events with 64 rules, both matching and nonmatching. Verifies final state and journal equality. Same process/runner, sequential samples; not end-to-end hardware latency.
- Run `npm run test:ui` in desktop. Tests lazy optional component loading, zero redundant storage writes, batched slider writes, glass blur count and animation constraints.
- Compare initial Vite JS chunk and asynchronous chunks using `npm run build`. Compare raw and gzip bytes separately.

## Native acceptance (not yet measured)

Test signed/unsigned builds under comparable Windows/WebView2 versions and hardware. Measure all process-tree private memory and working set (including WebView2), startup to visible usable UI, 60 s idle CPU with observers disabled and enabled, and frame times during sliders. Compare the default transparent/animated mode and reduced-effects mode. Do not infer native CPU or GPU performance from JS bundle size or the Rust microbenchmark. No target requires removing existing visual effects.

Current optimizations preserve the connection/authorization checks and all existing readback semantics. ADB process transport and BLE handshake remain separate potential bottlenecks; neither has been changed in this pass.
